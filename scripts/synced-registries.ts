import { Contents, Nbt, parseContents, withContents } from "./registry-contents.ts";
import { compareVersions, readIfExists, update } from "./registry-lists.ts";

const [datapack, version, dir, ...flags] = Deno.args;
if (!datapack || !version || !dir) {
	throw new Error("usage: synced-registries.ts <data/minecraft of an unpacked server jar> <version> <registry lists dir> [--check]");
}

type Json = null | boolean | number | string | Json[] | { [key: string]: Json };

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

const versions = [...Deno.readDirSync(dir)].filter((f) => f.name.endsWith(".pds")).map((f) => f.name.slice(0, -".pds".length));
const order = [...new Set([...versions, version])].sort(compareVersions);
const own = parseContents(readIfExists(`${dir}/${version}.pds`));
const others = order
	.filter((v) => v !== version)
	.map((v) => ({ at: order.indexOf(v), contents: parseContents(readIfExists(`${dir}/${v}.pds`)) }))
	.reverse();

type Seen = Map<string, Nbt["type"]>;
function learn(path: string, nbt: Nbt, seen: Seen) {
	if (nbt.type === "compound") {
		for (const [k, v] of nbt.value) learn(`${path}/${k}`, v, seen);
	} else if (nbt.type === "list") {
		for (const v of nbt.value) learn(`${path}[]`, v, seen);
	} else if (nbt.type !== "string") seen.set(path, nbt.type);
}

const distance = (at: number) => Math.abs(at - order.indexOf(version));
const learned = others.toSorted((a, b) => distance(a.at) - distance(b.at)).map(({ contents }) => {
	const seen: Seen = new Map();
	for (const [name, entries] of contents) {
		for (const [, nbt] of entries) learn(name, nbt, seen);
	}
	return seen;
});
const known = (path: string) => learned.find((seen) => seen.has(path))?.get(path);

function typed(path: string, v: Json): Nbt {
	if (typeof v === "boolean") return { type: "byte", value: Number(v) };
	if (typeof v === "string") return { type: "string", value: v };
	if (typeof v === "number") {
		const type = known(path) ?? uncaptured.get(path);
		switch (type) {
			case "byte":
			case "short":
			case "int":
			case "double":
				return { type, value: v };
			case "float":
				return { type, value: Math.fround(v) };
			case "long":
				return { type, value: BigInt(v) };
			default:
				throw new Error(`${path}: number ${v} of an unknown type`);
		}
	}
	if (Array.isArray(v)) {
		if (known(path) === "intArray") return { type: "intArray", value: v as number[] };
		const items = v.map((x) => typed(`${path}[]`, x));
		const types = new Set(items.map((i) => i.type));
		if (types.size > 1) throw new Error(`${path}: a list of ${[...types].join(" and ")}`);
		return { type: "list", value: items };
	}
	if (v) return { type: "compound", value: Object.entries(v).map(([k, x]) => [k, typed(`${path}/${k}`, x)]) };
	throw new Error(`${path}: null`);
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

const registries = [...own.keys()];
for (const { contents } of others) {
	const names = [...contents.keys()];
	names.forEach((name, i) => {
		if (!registries.includes(name)) registries.splice(i === 0 ? 0 : registries.indexOf(names[i - 1]) + 1, 0, name);
	});
}

const failed: string[] = [];
const contents = registries.flatMap((registry): Contents[] => {
	const names = files(registry);
	if (!names) return [];
	const entries = names.flatMap((name): [string, Nbt][] => {
		const json = JSON.parse(Deno.readTextFileSync(`${datapack}/${registry}/${name}.json`)) as Record<string, Json>;
		for (const key of serverOnly.get(registry) ?? []) delete json[key];
		try {
			return [[name, typed(registry, json)]];
		} catch (e) {
			failed.push(`${registry} ${name}: ${e instanceof Error ? e.message : e}`);
			return [];
		}
	});
	return [{ registry, entries }];
});
if (failed.length) throw new Error(["these values were never captured, add their types by hand:", ...failed].join("\n\t"));

function canonical(nbt: Nbt): string {
	return JSON.stringify(nbt, (_, x) => typeof x === "bigint" ? String(x) : x?.type === "compound" ? { ...x, value: x.value.toSorted() } : x);
}

if (flags.includes("--check")) {
	let different = 0;
	const found = new Map(contents.map((c) => [c.registry, c.entries]));
	for (const registry of new Set([...own.keys(), ...found.keys()])) {
		const [a, b] = [own.get(registry) ?? [], found.get(registry) ?? []];
		if (a.map(([name]) => name).join() !== b.map(([name]) => name).join()) {
			different++;
			console.log(`${registry}: ${a.length} entries in ${dir}/${version}.pds, ${b.length} in the datapack`);
		}
		for (const [name, value] of b) {
			const other = a.find(([n]) => n === name);
			if (other && canonical(other[1]) !== canonical(value)) {
				different++;
				console.log(`${registry} ${name}: other values than in ${dir}/${version}.pds`);
			}
		}
	}
	console.log(`${version}: ${different} differences, ${contents.reduce((n, c) => n + c.entries.length, 0)} entries in ${contents.length} registries`);
	Deno.exit(different ? 1 : 0);
}

update(dir, version, (text) => withContents(text, contents));
console.log(`${version}: ${contents.map((c) => `${c.registry} ${c.entries.length}`).join(", ")}`);
