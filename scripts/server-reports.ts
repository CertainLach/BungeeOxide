import { parseContents } from "./registry-contents.ts";
import { writeIndex } from "./registry-index.ts";
import { Registry } from "./registry-data.ts";
import { blockEntries, BlockStates, readIfExists, writeLists } from "./registry-lists.ts";

const [reports, version, data, lists, dataVersion] = Deno.args;
if (!reports || !version || !data || !lists) {
	throw new Error("usage: server-reports.ts <reports dir with registries.json and blocks.json> <version> <registry data dir> <registry lists dir> [data version]");
}

type Entries = { entries: Record<string, { protocol_id: number }> };
type State = { id: number; default?: boolean; properties?: Record<string, string> };
type Block = { properties?: Record<string, string[]>; states: State[] };

const read = (name: string) => JSON.parse(Deno.readTextFileSync(`${reports}/${name}`));
const bare = (name: string) => name.replace(/^minecraft:/, "");
const registries = read("registries.json") as Record<string, Entries>;
const reported = read("blocks.json") as Record<string, Block>;

const registry = new Registry(data);
const at = registry.order.indexOf(version);
const previous = at < 0 ? registry.order.at(-1)! : registry.order[at - 1];
const left: string[] = [];

function known(kind: string): Map<string, string[]> {
	const rows = new Map<string, string[]>();
	for (const v of [previous, ...(at < 0 ? [] : [version])]) {
		for (const row of registry.rows(v, kind)) rows.set(registry.canonical(kind, row[1]), row);
	}
	return rows;
}

function entries(name: string): [number, string][] {
	const list = registries[`minecraft:${name}`]?.entries;
	if (!list) throw new Error(`${reports}/registries.json has no minecraft:${name}`);
	return Object.entries(list)
		.map(([n, { protocol_id }]): [number, string] => [protocol_id, bare(n)])
		.sort(([a], [b]) => a - b);
}

function block(id: number, name: string): BlockStates {
	const { properties = {}, states } = reported[`minecraft:${name}`] ?? {};
	if (!states) throw new Error(`${reports}/blocks.json has no minecraft:${name}`);
	const min = Math.min(...states.map((s) => s.id));
	const props = Object.entries(properties);
	for (const s of states) {
		const index = props.reduce((i, [p, values]) => i * values.length + values.indexOf(s.properties![p]), 0);
		if (s.id !== min + index) throw new Error(`state ${s.id} of ${name} does not follow the order of its properties`);
	}
	const fallback = states.find((s) => s.default) ?? states[0];
	return { id, name, first: min, last: Math.max(...states.map((s) => s.id)), fallback: fallback.id, properties: props };
}

function entity(id: number, name: string, old: Map<string, string[]>): string {
	const row = old.get(name);
	if (!row) left.push(`entities.txt: type and metadata keys of ${name}`);
	return [id, name, ...(row?.slice(2) ?? ["-"])].join(" ");
}

function effect(id: number, name: string, old: Map<string, string[]>): string {
	const pascal = name.split("_").map((w) => w[0].toUpperCase() + w.slice(1)).join("");
	return `${id} ${old.get(name)?.[1] ?? pascal}`;
}

const blocks = entries("block").map(([id, n]) => block(id, n));
const [entities, effects] = [known("entities"), known("effects")];
const written: Record<string, string[]> = {
	blocks: blocks.map((b) => [b.id, b.name, b.first, b.fallback, ...b.properties.map(([p, values]) => `${p}=${values.join(",")}`)].join(" ")),
	items: entries("item").map(([id, n]) => `${id} ${n}`),
	entities: entries("entity_type").map(([id, n]) => entity(id, n, entities)),
	particles: entries("particle_type").map(([id, n]) => `${id} ${n}`),
	effects: entries("mob_effect").map(([id, n]) => effect(id, n, effects)),
	sounds: entries("sound_event").map(([id, n]) => `${id} ${n}`),
};
const folders: Record<string, string> = {};
for (const [kind, rows] of Object.entries(written)) {
	const text = rows.join("\n") + "\n";
	const old = registry.folder(previous, kind);
	folders[kind] = old && old !== version && Deno.readTextFileSync(`${data}/${old}/${kind}.txt`) === text ? old : version;
	if (folders[kind] !== version) continue;
	Deno.mkdirSync(`${data}/${version}`, { recursive: true });
	Deno.writeTextFileSync(`${data}/${version}/${kind}.txt`, text);
}

const kinds = ["blocks", "items", "entities", "particles", "biomes", "effects", "enchantments", "sounds"];
const rows = kinds.map((kind) => {
	if (kind in folders) return [version, kind, folders[kind]];
	const source = registry.folder(version, kind) ?? registry.folder(previous, kind)!;
	if (source !== version) left.push(`${kind}: ${version} uses the file of ${source}, add ${data}/${version}/${kind} if it changed`);
	return [version, kind, source];
});
if (!dataVersion && !Deno.readTextFileSync(`${data}/data-versions.tsv`).includes(`${version}\t`)) {
	left.push(`data-versions.tsv: data version of ${version}`);
}
const kept = Deno.readTextFileSync(`${data}/data-versions.tsv`).split("\n").filter((l) => l.startsWith(`${version}\t`));
writeIndex(data, rows, dataVersion ? [[version, dataVersion]] : kept.map((l) => l.split("\t")));
writeLists(lists, version, ({ name, kind }) =>
	name === "block" ? blockEntries(version, blocks) : registries[`minecraft:${name}`] && entries(name).map(([id, n]) => [id, registry.canonical(kind, n)]));
if (!parseContents(readIfExists(`${lists}/${version}.pds`)).size) {
	left.push(`${lists}/${version}.pds: contents of the registries the server sends, from just synced-registries`);
}
console.log(`wrote ${Object.entries(written).map(([k, r]) => `${r.length} ${k}`).join(", ")} of ${version}`);
if (left.length) console.log(["left to do by hand:", ...left].join("\n\t"));
