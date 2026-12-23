import type { Source } from "./mcdata.ts";
import { Contents, loginContents, Nbt, parseContents, withContents, withData } from "./registry-contents.ts";
import { Doc, format, NAME, quoted, showValues, split, unquoted, Values } from "./registry-syntax.ts";

type List = { name: string; kind: string; from?: string; until?: string; flat?: string };
type Properties = [name: string, values: string[]][];
type Entry = [id: number, name: string, properties?: Properties, defaults?: Values];
export type Named = { id: number; name: string; type?: string; metadataKeys?: string[] };
type Canonical = (kind: string, name: string) => string;
type StateList = { name: string; type: string; num_values: number; values?: string[] };
type Block = Named & { minStateId: number; maxStateId: number; defaultState: number; states?: StateList[] };
export type BlockStates = { id: number; name: string; first: number; last: number; fallback: number; properties: Properties };
export type Entries = Map<string, Map<string, string[]>>;
export type Registered = { metadata: boolean; entries: Entries };

const FLAT = "1.13";
const ATTRIBUTE_OWNERS = /^(generic|player|zombie)\./;

export const LISTS: List[] = [
	{ name: "block", kind: "blocks", from: "1.7", flat: FLAT },
	{ name: "item", kind: "items", from: "1.7", flat: FLAT },
	{ name: "mob_effect", kind: "effects" },
	{ name: "potion", kind: "potions", flat: "1.9" },
	{ name: "entity_type", kind: "entities" },
	{ name: "object", kind: "objects" },
	{ name: "particle_type", kind: "particles" },
	{ name: "sound_event", kind: "sounds" },
	{ name: "enchantment", kind: "enchantments", until: "1.20.5" },
	{ name: "worldgen/biome", kind: "biomes", until: "1.16.1" },
	{ name: "attribute", kind: "attributes", from: "1.20.5" },
	{ name: "block_entity_type", kind: "block_entities", from: "1.18" },
	{ name: "command_argument_type", kind: "parsers", from: "1.19", until: "1.19" },
	{ name: "game_rule", kind: "game_rules", from: "26.4.1" },
	{ name: "fluid", kind: "fluids", from: "1.13" },
	{ name: "game_event", kind: "game_events", from: "1.17" },
	{ name: "banner_pattern", kind: "banner_patterns", from: "1.19", until: "1.20.3" },
	{ name: "cat_variant", kind: "cat_variants", from: "1.19", until: "1.21.4" },
	{ name: "frog_variant", kind: "frog_variants", from: "1.19", until: "1.21.4" },
	{ name: "instrument", kind: "goat_horns", from: "1.19", until: "1.21.1" },
	{ name: "painting_variant", kind: "painting_variants", from: "1.19", until: "1.20.5" },
];

const DATA = ["entity_type", "particle_type", "enchantment", "item", "object", "attribute"];

const OBJECTS: Record<number, string> = {
	11: "chest_minecart",
	12: "furnace_minecart",
	74: "falling_dragon_egg",
	92: "tipped_arrow",
};

export const place = (registry: string) => LISTS.findIndex((l) => l.name === registry);

const LIST = new RegExp(String.raw`^registry\((${NAME})(, metadata: true)?\) => \[\n([\s\S]*?)^\];\n`, "gm");

export const compareVersions = (a: string, b: string) => a.localeCompare(b, "en", { numeric: true });

const listed = ({ from, until }: List, version: string) =>
	!(from && compareVersions(version, from) < 0) && !(until && compareVersions(version, until) > 0);

export function readIfExists(path: string): string {
	try {
		return Deno.readTextFileSync(path);
	} catch (e) {
		if (e instanceof Deno.errors.NotFound) return "";
		throw e;
	}
}

export function canonicalNames(aliases: string): Canonical {
	const known = new Map(
		Deno.readTextFileSync(aliases).split("\n").filter(Boolean).map((l) => l.split("\t")).map(([kind, name, to]) => [`${kind} ${name}`, to]),
	);
	return (kind, name) => {
		if (kind === "sounds") return name;
		if (kind === "attributes") return name.replace(ATTRIBUTE_OWNERS, "");
		return known.get(`${kind === "objects" ? "entities" : kind} ${name}`) ?? name.replace(/(?<=.)[A-Z]/g, "_$&").toLowerCase();
	};
}

export function parseLists(text: string): Map<string, Registered> {
	const lists = [...text.matchAll(LIST)].filter(([, registry]) => !text.includes(`registry(${registry}) => (`));
	return new Map(lists.map(([, registry, metadata, body]) => {
		const entries = split(body, 0, body.length, ",").filter((e) => !/^\d+$/.test(e.text)).map(({ text }): [string, Map<string, string[]>] => {
			const properties = [...text.matchAll(/(\w+):\s*\[([^\]]*)\]/g)];
			return [
				unquoted(text.match(NAME)![0]),
				new Map(properties.map(([, name, values]) => [name, values.match(new RegExp(NAME, "g"))!.map(unquoted)])),
			];
		});
		return [unquoted(registry), { metadata: !!metadata, entries: new Map(entries) }];
	}));
}

function entry([, name, properties = [], defaults = []]: Entry): Doc {
	if (!properties.length) return quoted(name);
	const items: Doc[] = properties.map(([property, items]) => ({ open: `${property}: [`, items, close: "]" }));
	if (defaults.length) items.push({ open: "default: (", items: defaults.map((v) => showValues([v])), close: ")" });
	return { open: `${quoted(name)}(`, items, close: ")" };
}

export function withList(text: string, registry: string, entries: Entry[], metadata = false): string {
	let next = 0;
	const lines = entries.toSorted(([a], [b]) => a - b).flatMap((e) => {
		const jump = e[0] === next ? [] : [`\t${e[0]},\n`];
		next = e[0] + 1;
		return [...jump, `\t${format(entry(e), 1)},\n`];
	});
	const list = `registry(${quoted(registry)}${metadata ? ", metadata: true" : ""}) => [\n${lines.join("")}];\n`;
	const lists = [...text.matchAll(LIST)];
	const old = lists.find(([, name]) => unquoted(name) === registry);
	if (old) return text.slice(0, old.index) + list + text.slice(old.index + old[0].length);
	const records = text.match(/^registry\(.*\) => \(/m)?.index ?? text.length;
	const after = lists.find((l) => l.index < records && place(unquoted(l[1])) > place(registry))?.index ?? records;
	if (after < text.length) return `${text.slice(0, after)}${list}\n${text.slice(after)}`;
	return text ? `${text}\n${list}` : list;
}

export function writeLists(dir: string, version: string, entries: (list: List) => Entry[] | undefined) {
	update(dir, version, (text) => {
		for (const list of LISTS) {
			const found = listed(list, version) ? entries(list) : undefined;
			const metadata = !!list.flat && compareVersions(version, list.flat) < 0;
			if (found?.length) text = withList(text, list.name, found, metadata);
		}
		return text;
	});
}

export function update(dir: string, version: string, change: (text: string) => string) {
	const path = `${dir}/${version}.pds`;
	const old = readIfExists(path);
	const text = change(old);
	if (text !== old) Deno.writeTextFileSync(path, text);
}

const stateValues = (s: StateList) =>
	s.type === "bool" ? ["true", "false"] : s.values ?? [...Array(s.num_values).keys()].map(String);

export function blockEntries(version: string, blocks: BlockStates[]): Entry[] {
	let next = 0;
	return blocks.toSorted((a, b) => a.id - b.id).map(({ id, name, first, last, fallback, properties }, i) => {
		const count = properties.reduce((n, [, values]) => n * values.length, 1);
		if (id !== i) throw new Error(`${version}: block ${name} has id ${id}, expected ${i}`);
		if (first !== next || last !== first + count - 1) {
			throw new Error(`${version}: ${name} has states ${first} to ${last}, expected ${next} to ${next + count - 1} from its properties`);
		}
		if (fallback < first || fallback > last) throw new Error(`${version}: default state ${fallback} of ${name} is not one of its own`);
		next = last + 1;
		let state = fallback - first;
		const defaults: Values = [];
		for (const [property, values] of properties.toReversed()) {
			const at = state % values.length;
			state = Math.floor(state / values.length);
			if (at) defaults.unshift([property, values[at]]);
		}
		return [id, name, properties, defaults];
	});
}

const rowsOf = (kind: string, data: Named[]) =>
	data.filter(({ type }) => kind === "objects" ? type === "object" : kind !== "entities" || type !== "object");

function fromData(version: string, kind: string, data: Named[], blocks: Named[], canonical: Canonical): Entry[] {
	const flat = compareVersions(version, FLAT) >= 0;
	if (kind === "blocks" && flat) {
		return blockEntries(version, (data as Block[]).map((b) => ({
			id: b.id,
			name: canonical(kind, b.name),
			first: b.minStateId,
			last: b.maxStateId,
			fallback: b.defaultState,
			properties: (b.states ?? []).map((s) => [s.name, stateValues(s)]),
		})));
	}
	const own = rowsOf(kind, data);
	const first = kind === "sounds" ? Math.min(...own.map((x) => x.id)) : 0;
	const entries = own.map(({ id, name }): Entry => [id - first, kind === "objects" && OBJECTS[id] || canonical(kind, name)]);
	if (kind === "items" && !flat) {
		const [ids, names] = [new Set(entries.map(([id]) => id)), new Set(entries.map(([, name]) => name))];
		const only = blocks.map(({ id, name }): Entry => [id, canonical("blocks", name)]);
		entries.push(...only.filter(([id, name]) => !ids.has(id) && !names.has(name)));
	}
	return kind === "items" && !entries.some(([id]) => id === 0) ? [[0, "air"], ...entries] : entries;
}

const strings = (value: Record<string, string | string[] | undefined>): Nbt & { type: "compound" } => ({
	type: "compound",
	value: Object.entries(value).flatMap(([key, v]): [string, Nbt][] => {
		if (!v?.length) return [];
		return [[key, typeof v === "string" ? { type: "string", value: v } : { type: "list", value: v.map((value) => ({ type: "string", value })) }]];
	}),
});

export function writeData(dir: string, version: string, rows: (list: List) => Named[] | undefined, canonical: Canonical) {
	const facts = (name: string) => {
		const list = LISTS[place(name)];
		return (listed(list, version) ? rows(list) : undefined)?.toSorted((a, b) => a.id - b.id).flatMap((x): Contents["entries"] => {
			const plain = canonical(list.kind, x.name);
			if (name === "object" && (OBJECTS[x.id] ?? plain) !== plain) return [];
			const facts = strings({
				name: x.name === plain ? undefined : x.name,
				...(name === "entity_type" ? { category: x.type, metadata: x.metadataKeys } : {}),
			});
			return facts.value.length ? [[plain, facts]] : [];
		});
	};
	const found = DATA.map((name) => ({ registry: name, entries: facts(name) }));
	update(dir, version, (text) => {
		const old = parseContents(text, true);
		return withData(text, found.map(({ registry, entries }) => ({ registry, entries: entries ?? old.get(registry) ?? [] })));
	});
}

export function updateDataVersions(path: string, versions: string[], rows: string[][]) {
	const kept = Deno.readTextFileSync(path).split("\n").filter(Boolean).map((l) => l.split("\t")).filter(([v]) => !versions.includes(v));
	const merged = [...rows, ...kept].sort(([a], [b]) => compareVersions(a, b));
	Deno.writeTextFileSync(path, merged.map((r) => r.join("\t")).join("\n") + "\n");
}

type Container<T> = ["container", { name: string; type: T }[]];
type Attributes = Container<["array", { type: Container<["mapper", { mappings: Record<string, string> }]> }]>;
type Protocol = { play: { toClient: { types: { packet_entity_update_attributes: Attributes } } } };

function attributes(version: string, protocol: unknown): Named[] {
	const [, fields] = (protocol as Protocol).play.toClient.types.packet_entity_update_attributes;
	const [, { type: [, items] }] = fields.find((f) => f.name === "properties")!.type;
	const [, { mappings }] = items.find((f) => f.name === "key")!.type;
	const owned = compareVersions(version, "1.21.1") <= 0;
	return Object.entries(mappings).map(([id, name]) => ({ id: Number(id), name: owned ? name : name.replace(ATTRIBUTE_OWNERS, "") }));
}

export async function importLists(
	source: Source,
	paths: Record<string, Record<string, string>>,
	versions: string[],
	aliases: string,
	dir: string,
) {
	const canonical = canonicalNames(aliases);
	for (const version of versions) {
		const data = new Map<string, Named[]>();
		for (const { kind } of LISTS.filter((l) => listed(l, version))) {
			const file = { objects: "entities", attributes: "protocol" }[kind] ?? kind;
			const folder = paths[version]?.[file];
			if (!folder) continue;
			const path = `${folder}/${file}.json`;
			if (kind === "attributes") data.set(kind, attributes(version, JSON.parse(await source.rawText(path) ?? "")));
			else data.set(kind, await source.json(path) as Named[]);
		}
		writeLists(dir, version, ({ kind }) => data.has(kind) ? fromData(version, kind, data.get(kind)!, data.get("blocks") ?? [], canonical) : undefined);
		const login = paths[version]?.loginPacket;
		if (login) {
			const { dimensionCodec } = await source.json(`${login}/loginPacket.json`) as { dimensionCodec: Parameters<typeof loginContents>[0] };
			const contents = loginContents(dimensionCodec);
			update(dir, version, (text) => withContents(text, contents));
		}
		writeData(dir, version, ({ kind }) => data.has(kind) ? rowsOf(kind, data.get(kind)!) : undefined, canonical);
	}
}
