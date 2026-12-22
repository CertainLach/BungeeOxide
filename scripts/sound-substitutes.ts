import { NONE, readTable, Registry, Row, writeTable } from "./sound-table.ts";

const [data, renames, table, mode] = Deno.args;
if (!data || !renames || !table || (mode && mode !== "accept")) {
	throw new Error("usage: sound-substitutes.ts <registry data dir> <renames.rs> <sound-substitutes.tsv> [accept]");
}

const registry = new Registry(data);
const rows = readTable(table);

if (mode === "accept") {
	const proposed = rows.filter((r) => r.origin === "proposed");
	for (const r of proposed) {
		r.origin = "own";
		r.note = undefined;
	}
	writeTable(table, rows, registry.order);
	console.log(`accepted ${proposed.length} proposals`);
	Deno.exit();
}

const renamed: Record<string, Map<string, string>> = {};
for (const [, kind, body] of Deno.readTextFileSync(renames).matchAll(/pub const (\w+): [^=]+= &\[\n([\s\S]*?)\n\];/g)) {
	const entries = body.matchAll(/\(\s*Version::V(\w+),\s*"([^"]+)",\s*"([^"]+)",?\s*\)/g);
	renamed[kind] = new Map([...entries].map(([, v, a, b]) => [`${v.replaceAll("_", ".")} ${a}`, b]));
}

const MATERIALS: [RegExp, string][] = [
	[/glass|ice(_|$)/, "glass"],
	[/leaves|grass|fern|flower|bush|shrub|mushroom|roots|sapling|vine|crop/, "grass"],
	[/plank|wood|log|bamboo|shelf|sign|chest|door/, "wood"],
	[/wool|carpet|bed$|cushion/, "wool"],
	[/copper|iron|gold|chain|bars/, "metal"],
	[/stone|brick|granite|diorite|andesite|calcite|slate|shale|ore$/, "stone"],
];
const CLASSES = [/loop|riding|flying|inside/, /mood|cave/, /ambient|idle|additions|imitate/, /hurt/, /death/, /step/];

const words = (name: string) => name.split(/[._]/);
const unique = (names: string[]) => [...new Set(names)];
const kindOf = (name: string) => name.startsWith("music_disc.") ? "music" : name.split(".")[0];
const classOf = (name: string) => CLASSES.findIndex((c) => c.test(name.slice(name.indexOf("."))));

function pairs(text: string): Set<string> {
	return new Set([...` ${text}`].map((c, i) => c + (text[i] ?? " ")));
}

function likeness(a: string, b: string): number {
	const [x, y] = [pairs(a), pairs(b)];
	return 2 * x.intersection(y).size / (x.size + y.size);
}

function shortened(name: string): string[] {
	const w = name.split("_");
	const out: string[] = [];
	for (let n = w.length; n > 0; n--) {
		for (let i = 0; i + n <= w.length; i++) out.push(w.slice(i, i + n).join("_"));
	}
	return out;
}

function fromTables(name: string, into: string, old: Set<string>, siblings: Row[]): string[] {
	const lookup = (kind: string, n: string) => renamed[kind].get(`${into} ${n}`);
	const [kind, subject = "", ...rest] = name.split(".");
	const action = rest.join(".");
	const exists = (names: string[]) => unique(names.filter((n) => old.has(n)));
	if (kind === "music_disc") {
		const disc = lookup("ITEMS", `music_disc_${subject}`)?.replace(/^music_disc_/, "music_disc.");
		return exists(disc ? [disc] : []);
	}
	if (name.startsWith("entity.parrot.imitate.")) {
		const mob = rest[1];
		return exists([mob, lookup("ENTITIES", mob) ?? mob].flatMap((m) => [
			`entity.parrot.imitate.${m}`,
			`entity.${m}.ambient`,
		]));
	}
	const actions = unique([action, action.split("_")[0]]);
	const subjects = [subject, subject.replace(/^(small|baby)_/, "")];
	const to = subjects.flatMap((s) =>
		kind === "entity" ? [lookup("ENTITIES", s)] : kind === "block" ? [lookup("BLOCKS", s)] : [lookup("ITEMS", s)]
	).filter((s) => s !== undefined);
	const counts = new Map<string, number>();
	for (const r of siblings) {
		const [k, s, ...a] = r.substitute.split(".");
		if (r.sound.startsWith(`${kind}.${subject}.`) && k === kind && r.sound.endsWith(`.${a.join(".")}`)) {
			counts.set(s, (counts.get(s) ?? 0) + 1);
		}
	}
	const used = [...counts].sort((a, b) => b[1] - a[1]).map(([s]) => s);
	const materials = kind === "block"
		? [...to, subject].flatMap((s) => MATERIALS.filter(([p]) => p.test(s)).map(([, m]) => m))
		: [];
	return exists([...used, ...to.flatMap(shortened), ...materials].flatMap((s) => actions.map((a) => `${kind}.${s}.${a}`)));
}

function fromFamily(name: string, old: Set<string>): string[] {
	const w = words(name);
	const within = (n: string) => {
		let at = 0;
		for (const x of words(n)) {
			at = w.indexOf(x, at) + 1;
			if (!at) return false;
		}
		return true;
	};
	return [...old]
		.filter((n) => classOf(n) === classOf(name) && words(n).length > 2 && within(n))
		.sort((a, b) => words(b).length - words(a).length);
}

function fromNames(name: string, old: Set<string>): string[] {
	const [subject, action] = [name.split(".")[1] ?? "", name.split(".").slice(2).join(".")];
	const score = (n: string) => {
		const [s, a] = [n.split(".")[1] ?? "", n.split(".").slice(2).join(".")];
		return likeness(subject, s) + 2 * likeness(action, a);
	};
	return [...old]
		.filter((n) => kindOf(n) === kindOf(name) && classOf(n) === classOf(name))
		.map((n): [string, number] => [n, score(n)])
		.sort((a, b) => b[1] - a[1])
		.slice(0, 4)
		.map(([n]) => n);
}

const known = new Map(rows.map((r) => [`${r.into} ${r.sound}`, r]));
let [added, unusable] = [0, 0];
for (const { into, from } of registry.steps()) {
	const old = new Set(registry.names(into));
	const siblings = rows.filter((r) => r.into === into);
	for (const sound of registry.names(from)!) {
		if (old.has(sound) || old.has(renamed.OTHER.get(`${into} ${sound}`) ?? "")) continue;
		const row = known.get(`${into} ${sound}`);
		if (row && (row.substitute === NONE || old.has(row.substitute))) continue;
		if (row) {
			unusable++;
			console.log(`${from} -> ${into}: ${sound} has substitute ${row.substitute}, unknown to ${into}`);
			continue;
		}
		const found = [
			...fromTables(sound, into, old, siblings).map((n) => [n, "table"]),
			...fromFamily(sound, old).map((n) => [n, "family"]),
			...(sound.includes(".") ? fromNames(sound, old).map((n) => [n, "name"]) : []),
		];
		const [substitute, how] = found[0] ?? [NONE, "nothing alike"];
		const others = unique(found.map(([n]) => n)).filter((n) => n !== substitute).slice(0, 4);
		rows.push({ into, sound, substitute, origin: "proposed", note: [how, ...others].join(" ") });
		console.log(`${from} -> ${into}: ${sound} -> ${substitute} (${how})`);
		added++;
	}
}
writeTable(table, rows, registry.order);
const waiting = rows.filter((r) => r.origin === "proposed").length;
console.log(`${added} new proposals, ${waiting} to review in ${table}`);
if (unusable) Deno.exit(1);
