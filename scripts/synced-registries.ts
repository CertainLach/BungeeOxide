import { writeIndex } from "./registry-index.ts";
import { Registry } from "./registry-data.ts";

const [datapack, version, data, ...flags] = Deno.args;
if (!datapack || !version || !data) {
	throw new Error("usage: synced-registries.ts <data/minecraft of an unpacked server jar> <version> <registry data dir> [--check]");
}

type Json = null | boolean | number | string | Json[] | { [key: string]: Json };
type Typed = { type: string; value: unknown };
type List = { type: string; value: unknown[] };
type Entry = { key: string; value?: Typed };
type Codec = Record<string, { id: string; entries: Entry[] }>;
type Login = Record<string, Json> & { dimensionCodec: Codec };

const serverOnly = new Map(Object.entries({
	"worldgen/biome": ["carvers", "creature_spawn_probability", "features", "spawn_costs", "spawners"],
	...Object.fromEntries(["cat", "chicken", "cow", "frog", "pig", "wolf", "zombie_nautilus"].map((n) => [`${n}_variant`, ["spawn_conditions"]])),
}));

const uncaptured = new Map(Object.entries({
	"dimension_type/cloud_height": "int",
	"worldgen/biome/effects/dry_foliage_color": "int",
	"worldgen/biome/effects/music[]/data/max_delay": "int",
	"worldgen/biome/effects/music[]/data/min_delay": "int",
	"worldgen/biome/effects/music[]/weight": "int",
	"worldgen/biome/effects/music_volume": "float",
}));

const registry = new Registry(data);
const at = registry.order.indexOf(version);
if (at < 0) throw new Error(`${version} is not in ${data}/versions.tsv`);
const read = (folder: string) => JSON.parse(Deno.readTextFileSync(`${data}/${folder}/loginPacket.json`)) as Login;
const own = registry.folder(version, "loginPacket");
const near = [...new Set(
	registry.order
		.map((v, i) => [Math.abs(i - at), registry.folder(v, "loginPacket")] as const)
		.sort(([a], [b]) => a - b)
		.map(([, folder]) => folder)
		.filter((f): f is string => f !== undefined && f !== version),
)];
const captured = near
	.map((folder) => ({ folder, login: read(folder) }))
	.filter(({ login }) => Object.values(login.dimensionCodec).every((r) => Array.isArray(r.entries)));

const kind = (v: Json) => v === null ? "null" : Array.isArray(v) ? "list" : typeof v === "object" ? "compound" : typeof v;
const kinds: Record<string, string> = {
	byte: "number",
	short: "number",
	int: "number",
	long: "number",
	float: "number",
	double: "number",
	string: "string",
	list: "list",
	compound: "compound",
};

type Seen = { numbers: Map<string, string>; lists: Map<string, string> };
function learn(path: string, { type, value }: Typed, seen: Seen) {
	if (kinds[type] === "number") seen.numbers.set(path, type);
	if (type.endsWith("Array")) seen.lists.set(path, type);
	if (type === "compound") {
		for (const [k, v] of Object.entries(value as Record<string, Typed>)) learn(`${path}/${k}`, v, seen);
	} else if (type === "list") {
		const list = value as List;
		seen.lists.set(path, list.type);
		for (const item of list.value) learn(`${path}[]`, { type: list.type, value: item }, seen);
	}
}

const learned = captured.map(({ login }) => {
	const seen: Seen = { numbers: new Map(), lists: new Map() };
	for (const [id, { entries }] of Object.entries(login.dimensionCodec)) {
		for (const e of entries) if (e.value) learn(bare(id), e.value, seen);
	}
	return seen;
});

function bare(name: string): string {
	return name.replace(/^minecraft:/, "");
}

function known(kind: keyof Seen, path: string): string | undefined {
	for (const seen of learned) {
		const type = seen[kind].get(path);
		if (type !== undefined) return type;
	}
}

function typed(path: string, v: Json): Typed {
	switch (kind(v)) {
		case "boolean":
			return { type: "byte", value: v ? 1 : 0 };
		case "string":
			return { type: "string", value: v };
		case "number": {
			const type = known("numbers", path) ?? uncaptured.get(path);
			if (!type) throw new Error(`${path}: number ${v} of an unknown type`);
			if (type === "float") return { type, value: Math.fround(v as number) };
			if (type === "long") {
				const n = BigInt(v as number);
				return { type, value: [Number(BigInt.asIntN(32, n >> 32n)), Number(BigInt.asIntN(32, n))] };
			}
			return { type, value: v };
		}
		case "list": {
			const array = known("lists", path);
			if (array?.endsWith("Array")) return { type: array, value: v };
			const items = (v as Json[]).map((x) => typed(`${path}[]`, x));
			const types = new Set(items.map((i) => i.type));
			if (types.size > 1) throw new Error(`${path}: a list of ${[...types].join(" and ")}`);
			return { type: "list", value: { type: items[0]?.type ?? "end", value: items.map((i) => i.value) } };
		}
		case "compound":
			return { type: "compound", value: Object.fromEntries(Object.entries(v as Record<string, Json>).map(([k, x]) => [k, typed(`${path}/${k}`, x)])) };
		default:
			throw new Error(`${path}: null`);
	}
}

function files(name: string): string[] | undefined {
	try {
		return [...Deno.readDirSync(`${datapack}/${name}`)]
			.filter((f) => f.isFile && f.name.endsWith(".json"))
			.map((f) => f.name.slice(0, -".json".length))
			.sort();
	} catch (e) {
		if (e instanceof Deno.errors.NotFound) return undefined;
		throw e;
	}
}

const order: string[] = [];
for (const { login } of [...captured].sort((a, b) => registry.order.indexOf(b.folder) - registry.order.indexOf(a.folder))) {
	const ids = Object.keys(login.dimensionCodec);
	ids.forEach((id, i) => {
		if (!order.includes(id)) order.splice(i === 0 ? 0 : order.indexOf(ids[i - 1]) + 1, 0, id);
	});
}

const dimensionCodec: Codec = {};
const failed: string[] = [];
for (const id of order) {
	const name = bare(id);
	const names = files(name);
	if (!names) continue;
	const dropped = serverOnly.get(name) ?? [];
	dimensionCodec[id] = {
		id,
		entries: names.flatMap((n) => {
			const json = JSON.parse(Deno.readTextFileSync(`${datapack}/${name}/${n}.json`)) as Record<string, Json>;
			for (const key of dropped) delete json[key];
			try {
				return [{ key: `minecraft:${n}`, value: typed(name, json) }];
			} catch (e) {
				failed.push(`${id} ${n}: ${e instanceof Error ? e.message : e}`);
				return [];
			}
		}),
	};
}
if (failed.length) throw new Error(["these values were never captured, add their types by hand:", ...failed].join("\n\t"));

function canonical(v: unknown): string {
	return JSON.stringify(v, (_, x) => x && typeof x === "object" && !Array.isArray(x) ? Object.fromEntries(Object.entries(x).sort()) : x);
}

if (flags.includes("--check")) {
	const sent = read(own!).dimensionCodec;
	let different = 0;
	for (const id of new Set([...Object.keys(sent), ...Object.keys(dimensionCodec)])) {
		const [a, b] = [sent[id]?.entries ?? [], dimensionCodec[id]?.entries ?? []];
		if (canonical(a.map((e) => e.key)) !== canonical(b.map((e) => e.key))) {
			different++;
			console.log(`${id}: ${a.length} entries in ${own}, ${b.length} in the datapack`);
		}
		for (const e of b) {
			const other = a.find((x) => x.key === e.key);
			if (other && canonical(other) !== canonical(e)) {
				different++;
				console.log(`${id} ${e.key}: other values than in ${own}`);
			}
		}
	}
	console.log(`${version}: ${different} differences from ${own}, ${Object.values(dimensionCodec).reduce((n, r) => n + r.entries.length, 0)} entries in ${Object.keys(dimensionCodec).length} registries`);
	Deno.exit(different ? 1 : 0);
}

const login = { ...read(own ?? near[0]), dimensionCodec };
const text = JSON.stringify(login) + "\n";
const same = captured.find(({ login: l }) => canonical(l.dimensionCodec) === canonical(dimensionCodec));
if (!same) {
	Deno.mkdirSync(`${data}/${version}`, { recursive: true });
	Deno.writeTextFileSync(`${data}/${version}/loginPacket.json`, text);
}
const kept = (name: string) =>
	Deno.readTextFileSync(`${data}/${name}`).split("\n").filter((l) => l.startsWith(`${version}\t`)).map((l) => l.split("\t"));
const rows = kept("versions.tsv").map(([v, k, folder]) => [v, k, k === "loginPacket" ? same?.folder ?? version : folder]);
writeIndex(data, rows, kept("data-versions.tsv"));
console.log(`${version}: ${Object.values(dimensionCodec).map((r) => `${bare(r.id)} ${r.entries.length}`).join(", ")}${same ? ` (same as ${same.folder})` : ""}`);
