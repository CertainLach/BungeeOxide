import { BOXES, COMMON, ENTITIES, KEYS, RELEASES, RENAMED, SERIALIZERS, SHARED, UNLISTED } from "./entity-keys/names.ts";
import { parseContents, stringsOf } from "./registry-contents.ts";
import { canonicalNames, compareVersions, parseLists, readIfExists, update } from "./registry-lists.ts";
import { Doc, format } from "./registry-syntax.ts";

export type Classes = Record<string, { parent: string; keys: [key: string, type: string, of: string][] }>;
export type Vanilla = { types: Record<string, string>; serializers: string[]; classes: Classes };
export type Mappings = { classes: Map<string, string>; fields: Map<string, string> };
type Key = { name: string; type: string; index?: number };
export type Table = Map<string, { parent?: string; keys: Key[] }>;
type Canonical = (name: string) => string;

const MAPPED = "1.14.4";
const LISTED = "1.19.4";
const HEAD = "registry(entity_type, keys: true) => (";

const before = (a: string, b: string) => compareVersions(a, b) < 0;
const snake = (name: string) => name.replace(/.*[.\/$]/, "").replace(/(?<=[a-z])(?=[A-Z])/g, "_").toLowerCase();

export function parseMappings(text: string): Mappings {
	const [classes, fields] = [new Map<string, string>(), new Map<string, string>()];
	let owner = "";
	for (const line of text.split("\n")) {
		const [, name, short] = line.match(/^(\S+) -> (\S+):$/) ?? [];
		if (name) classes.set(owner = short, name);
		const [, field, key] = line.match(/^ {4}\S+ (\w+) -> (\w+)$/) ?? [];
		if (field) fields.set(`${owner} ${key}`, field);
	}
	return { classes, fields };
}

export function line(classes: Classes, name: string): string[] {
	const out = [];
	for (let c = name; classes[c]; c = classes[c].parent) out.push(c);
	return out;
}

function classNames(classes: Classes, typed: Map<string, string>, mappings: Mappings | undefined): Map<string, string> {
	const all = [...typed.values()];
	const names = new Map([...typed].filter(([, c]) => all.indexOf(c) === all.lastIndexOf(c)).map(([name, c]) => [c, name]));
	const unnamed = () => Object.keys(classes).filter((c) => classes[c].keys.length && !names.has(c));
	if (mappings) {
		for (const c of unnamed()) {
			const name = snake(mappings.classes.get(c) ?? c);
			names.set(c, typed.has(name) ? `abstract_${name}` : ENTITIES[name] ?? name);
		}
		return names;
	}
	const of = (name: string) => line(classes, typed.get(name) ?? "");
	const [living, root] = of("pig").slice(-2);
	names.set(root, "entity");
	if (!names.has(living)) names.set(living, "living_entity");
	for (const [name, a, b] of COMMON) {
		const common = of(a).find((c) => of(b).includes(c));
		if (common && unnamed().includes(common)) names.set(common, name);
	}
	for (const c of unnamed()) names.set(c, line(classes, c).includes(living) ? "player" : "fishing_bobber");
	return names;
}

function keyName(owner: string, field: string): string {
	const name = field.replace(/^(DATA_)?(ID_)?/, "").replace(/_ID(?=_|$)/, "").toLowerCase();
	return RENAMED[`${owner} ${name}`] ?? RENAMED[name] ?? name;
}

function serializerNames(version: string, count: number): string[] {
	return SERIALIZERS.filter((s) => s !== "optional_component" || !before(version, "1.13")).slice(0, count);
}

export function tableOf(version: string, found: Vanilla, mappings: Mappings | undefined, canonical: Canonical, newer?: Table): Table {
	const { classes, serializers } = found;
	const typed = new Map(Object.entries(found.types).map(([name, c]) => [ENTITIES[name] ?? canonical(name), c]));
	const names = classNames(classes, typed, mappings);
	const twice = [...names.values()].find((n, i, all) => all.indexOf(n) !== i);
	if (twice) throw new Error(`${version}: two classes are ${twice}`);
	const keyed = (from: string) => names.get(line(classes, from).find((c) => classes[c].keys.length) ?? "");
	const table: Table = new Map();
	const mapped = [...mappings?.classes ?? []].find(([, name]) => name.endsWith(".EntityDataSerializers"))?.[0];
	const listed = serializerNames(version, serializers.length);
	const typeName = (type: string) => {
		const name = mapped ? mappings!.fields.get(`${mapped} ${type}`)!.toLowerCase() : listed[serializers.indexOf(type)] ?? type.toLowerCase();
		return name === "block_state" && before(version, LISTED) ? "optional_block_state" : name;
	};
	for (const [c, name] of names) {
		const given = classes[c].keys;
		const parent = keyed(classes[c].parent);
		if (!serializers.length) {
			const keys = given.map(([key, type, call]) => ({ name: "", type: call === "(II)V" ? "item_stack" : BOXES[type] ?? "rotations", index: Number(key) }));
			table.set(name, { parent, keys: keys.sort((a, b) => a.index - b.index) });
		} else {
			const wrong = given.find(([, , of]) => of !== c);
			if (wrong && names.get(wrong[2]) !== SHARED[name]) throw new Error(`${version}: a key of ${name} belongs to ${names.get(wrong[2])}`);
			const keys = given.map(([field, type]) => ({ name: mappings ? keyName(name, mappings.fields.get(`${c} ${field}`) ?? field) : "", type: typeName(type) }));
			table.set(name, { parent, keys });
		}
	}
	for (const [name, c] of typed) if (!table.has(name)) table.set(name, { parent: keyed(c), keys: [] });
	if (mappings) return table;
	for (const [name, { keys }] of table) {
		const kind = (k: Key) => k.index ?? k.type;
		const old = newer?.get(name)?.keys ?? [];
		const given = KEYS[version]?.[name]?.split(" ") ?? (keys.map(kind).join() === old.map(kind).join() ? old.map((k) => k.name) : []);
		if (given.length !== keys.length) throw new Error(`${version}: ${name} has the keys ${keys.map(kind).join(", ")}, names are ${given.join(", ")}`);
		keys.forEach((k, i) => k.name = given[i]);
	}
	return table;
}

export function shown(table: Table): Map<string, Doc> {
	return new Map([...table].sort(([a, x], [b, y]) => Number(!!x.parent) - Number(!!y.parent) || a.localeCompare(b, "en")).map(([name, { parent, keys }]): [string, Doc] => {
		if (!keys.length) return [name, `${name}: ${parent}`];
		const items = keys.map(({ name, type, index }, i) => {
			const next = keys[i - 1]?.index;
			return `${name}: ${type}${index === undefined || index === (next === undefined ? undefined : next + 1) ? "" : `(${index})`}`;
		});
		return [name, { open: `${name}: (`, items: parent ? [`extends: ${parent}`, ...items] : items, close: ")" }];
	}));
}

const same = (a?: Doc, b?: Doc) => JSON.stringify(a) === JSON.stringify(b);

export function withKeys(text: string, lines: Doc[]): string {
	const kept = text.split(/\n{2,}/).map((s) => s.trim()).filter((s) => s && !s.startsWith(HEAD));
	const at = kept.findIndex((s) => /^registry\(.*\) => \(/.test(s));
	if (lines.length) kept.splice(at < 0 ? kept.length : at, 0, `${format({ open: HEAD, items: lines, close: ")" }, 0)};`);
	return kept.map((s) => `${s}\n`).join("\n");
}

export function namesOf(table: Table, name: string): string[] {
	const { parent, keys } = table.get(name) ?? { keys: [] };
	return [...(parent ? namesOf(table, parent) : []), ...keys.map((k) => k.name)];
}

async function extract(jars: string[]): Promise<Vanilla[]> {
	const { success, stdout, stderr } = await new Deno.Command("java", {
		args: [new URL("./entity-keys/EntityKeys.java", import.meta.url).pathname, ...jars],
	}).output();
	const text = (b: Uint8Array) => new TextDecoder().decode(b);
	if (!success) throw new Error(text(stderr));
	return text(stdout).trim().split("\n").map((l) => JSON.parse(l));
}

async function main([cache, lists, aliases]: string[]) {
	if (!aliases) throw new Error("usage: entity-keys.ts <cache of Mojang downloads> <registry lists dir> <aliases.tsv>");
	const { download, meta } = await import("./e2e/mojang.ts");
	const all = canonicalNames(aliases);
	const canonical = (name: string) => all("entities", name);
	const versions = [...Deno.readDirSync(lists)].map((f) => f.name.replace(/\.pds$/, "")).sort(compareVersions);
	const jars: string[] = [];
	const mappings: (Mappings | undefined)[] = [];
	for (const version of versions) {
		const release = await meta(cache, RELEASES[version] ?? version);
		const { server, client, server_mappings } = release.downloads;
		jars.push(await download(server ?? client, `${cache}/versions/${release.id}-${server ? "server" : "client"}.jar`));
		const text = server_mappings && await Deno.readTextFile(await download(server_mappings, `${cache}/versions/${release.id}-server.txt`));
		mappings.push(before(version, MAPPED) ? undefined : parseMappings(text ?? ""));
	}
	const vanilla = await extract(jars);
	const tables: Table[] = [];
	for (const i of versions.keys().toArray().reverse()) tables[i] = tableOf(versions[i], vanilla[i], mappings[i], canonical, tables[i + 1]);
	const known = new Map<string, Doc>();
	const wrong: string[] = [];
	for (const [i, version] of versions.entries()) {
		const text = readIfExists(`${lists}/${version}.pds`);
		const registered = ["entity_type", "object"].flatMap((r) => [...parseLists(text).get(r)?.entries.keys() ?? []]);
		if (before(version, LISTED)) {
			for (const name of registered.filter((n) => !tables[i].has(n))) {
				if (UNLISTED[name]) tables[i].set(name, { parent: UNLISTED[name], keys: [] });
				else wrong.push(`${version}: ${name} has no class`);
			}
			const changed = [...shown(tables[i])].filter(([name, line]) => !same(known.get(name), line));
			for (const [name, line] of changed) known.set(name, line);
			update(lists, version, (text) => withKeys(text, changed.map(([, line]) => line)));
		} else {
			for (const [name, facts] of parseContents(text, true).get("entity_type") ?? []) {
				const [given, found] = [stringsOf(facts).get("metadata") ?? [], namesOf(tables[i], name)].map((l) => l.join(" "));
				if (given !== found) wrong.push(`${version}: ${name} has the metadata ${given}, vanilla ${found}`);
			}
		}
	}
	if (wrong.length) throw new Error(wrong.join("\n"));
}

if (import.meta.main) await main(Deno.args);
