import { parseContents, stringsOf } from "./registry-contents.ts";
import {
	blockEntries,
	BlockStates,
	canonicalNames,
	compareVersions,
	Named,
	readIfExists,
	updateDataVersions,
	writeData,
	writeLists,
} from "./registry-lists.ts";

const [reports, version, data, lists, dataVersion] = Deno.args;
if (!reports || !version || !data || !lists) {
	throw new Error("usage: server-reports.ts <reports dir with registries.json and blocks.json> <version> <data dir> <registry lists dir> [data version]");
}

type Entries = { entries: Record<string, { protocol_id: number }> };
type State = { id: number; default?: boolean; properties?: Record<string, string> };
type Block = { properties?: Record<string, string[]>; states: State[] };

const read = (name: string) => JSON.parse(Deno.readTextFileSync(`${reports}/${name}`));
const bare = (name: string) => name.replace(/^minecraft:/, "");
const registries = read("registries.json") as Record<string, Entries>;
const reported = read("blocks.json") as Record<string, Block>;
const canonical = canonicalNames(`${data}/aliases.tsv`);
const left: string[] = [];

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

const blocks = entries("block").map(([id, n]) => block(id, n));
const versions = [...Deno.readDirSync(lists)].map((f) => f.name.replace(/\.pds$/, "")).filter((v) => compareVersions(v, version) < 0);
const previous = versions.sort(compareVersions).at(-1);
const known = new Map([previous, version].flatMap((v) => parseContents(readIfExists(`${lists}/${v}.pds`), true).get("entity_type") ?? []));

function entity(id: number, name: string): Named {
	const old = known.get(name);
	if (!old) {
		left.push(`${lists}/${version}.pds: category and metadata of ${name} in registry(entity_type, data: true)`);
		return { id, name };
	}
	const facts = stringsOf(old);
	return { id, name, type: facts.get("category")?.[0], metadataKeys: facts.get("metadata") };
}

const written: string[] = [];
writeLists(lists, version, ({ name, kind }) => {
	if (!registries[`minecraft:${name}`]) return undefined;
	const found = name === "block" ? blockEntries(version, blocks) : entries(name).map(([id, n]): [number, string] => [id, canonical(kind, n)]);
	written.push(`${found.length} ${name}`);
	return found;
});
writeData(lists, version, ({ name }) => {
	if (!registries[`minecraft:${name}`]) return undefined;
	return entries(name).map(([id, n]) => name === "entity_type" ? entity(id, n) : { id, name: n });
}, canonical);
if (dataVersion) updateDataVersions(`${data}/data-versions.tsv`, [version], [[version, dataVersion]]);
else if (!Deno.readTextFileSync(`${data}/data-versions.tsv`).split("\n").some((l) => l.startsWith(`${version}\t`))) {
	left.push(`${data}/data-versions.tsv: data version of ${version}`);
}
if (!parseContents(readIfExists(`${lists}/${version}.pds`)).size) {
	left.push(`${lists}/${version}.pds: contents of the registries the server sends, from just synced-registries`);
}
console.log(`wrote ${written.join(", ")} of ${version}`);
if (left.length) console.log(["left to do by hand:", ...left].join("\n\t"));
