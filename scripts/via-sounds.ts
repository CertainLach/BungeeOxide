import { mapping, read } from "./via-data.ts";
import { Source } from "./mcdata.ts";

const [refs, cache, patches, commitFile] = Deno.args;
if (!refs || !cache || !patches || !commitFile) {
	throw new Error("usage: via-sounds.ts <dir with Via checkouts> <minecraft-data cache> <patches dir> <minecraft-data.commit>");
}

const viaData = `${refs}/ViaVersion/common/src/main/resources/assets/viaversion/data`;
const identifiers = read(`${viaData}/identifier-table.nbt`) as unknown as { sounds: string[] };
const strip = (n: string) => n.replace(/^minecraft:/, "");
const via = (v: string) => mapping(read(`${viaData}/identifiers-${v}.nbt`).sounds as never).map((g) => strip(identifiers.sounds[g]));

const commit = (await Deno.readTextFile(commitFile)).trim();
const source = await Source.open(cache, commit);
const vanilla = async (v: string) => ((await source.json(`pc/${v}/sounds.json`)) as { id: number; name: string }[]).map((s) => s.name);

const [via12, vanilla1122] = [via("1.12"), await vanilla("1.12.2")];
if (via12.length !== vanilla1122.length) throw new Error("ViaVersion 1.12 and minecraft-data 1.12.2 sound lists differ in length");
const era = new Map(via12.map((n, i) => [n, vanilla1122[i]]));
const normalize = (names: string[]) => names.map((n) => era.get(n) ?? n);

const [via11, vanilla112] = [normalize(via("1.11")), await vanilla("1.11.2")];
const mismatch = via11.findIndex((n, i) => n !== vanilla112[i]);
if (mismatch >= 0 || via11.length !== vanilla112.length) {
	throw new Error(`normalized ViaVersion 1.11 differs from minecraft-data 1.11.2 at ${mismatch}: ${via11[mismatch]} / ${vanilla112[mismatch]}`);
}
const via94 = via("1.9.4");
const vanilla194 = await vanilla("1.9.4");
if (JSON.stringify(via94) !== JSON.stringify(vanilla194)) throw new Error("ViaVersion 1.9.4 differs from minecraft-data 1.9.4");

const write = async (path: string, ops: unknown[]) => {
	await Deno.mkdir(path.slice(0, path.lastIndexOf("/")), { recursive: true });
	await Deno.writeTextFile(path, JSON.stringify(ops, null, "\t") + "\n");
};
const lists: [string, string[]][] = [["1.8", via("1.8")], ["1.9", via("1.9")], ["1.10", normalize(via("1.10"))]];
for (const [v, names] of lists) {
	await write(`${patches}/pc/${v}/sounds.json/rewind.json`, [{ op: "add", path: "", value: names.map((name, id) => ({ id, name })) }]);
}
const paths: [string, string][] = [
	["1.8", "pc/1.8"], ["1.9", "pc/1.9"], ["1.9.2", "pc/1.9"], ["1.10", "pc/1.10"],
	["1.11", "pc/1.11.2"], ["1.12", "pc/1.12.2"], ["1.12.1", "pc/1.12.2"],
];
await write(`${patches}/dataPaths.json/rewind.json`, paths.map(([v, p]) => ({ op: "add", path: `/pc/${v}/sounds`, value: p })));
console.log(`sound lists ${lists.map(([v, n]) => `${v}:${n.length}`).join(" ")}`);
