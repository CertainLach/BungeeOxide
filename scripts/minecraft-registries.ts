import { readPins, Source } from "./mcdata.ts";
import { writeIndex } from "./registry-index.ts";
import { importLists, stateValues } from "./registry-lists.ts";

const [mcdata, out, lists, patches, pinFile] = Deno.args;
if (!mcdata || !out || !lists) throw new Error("usage: minecraft-registries.ts <minecraft-data cache> <out dir> <registry lists dir> [patches dir] [pins file]");

const kinds = ["blocks", "items", "entities", "particles", "biomes", "effects", "enchantments", "sounds", "loginPacket", "tags"];
const json = new Set(["loginPacket", "tags"]);
const commit = (await Deno.readTextFile(`${mcdata}/commit`)).trim();
const source = await Source.open(mcdata, commit, patches, await readPins(pinFile));
const dataPaths = ((await source.json("dataPaths.json")) as { pc: Record<string, Record<string, string>> }).pc;
const releases = (await Deno.readTextFile(`${mcdata}/releases.tsv`)).trim().split("\n").map((l) => l.split("\t")[0]);

async function fetchJson(path: string): Promise<unknown> {
	return await source.json(path);
}

type State = { name: string; type: string; num_values: number; values?: string[] };
type Block = { id: number; name: string; minStateId?: number; maxStateId?: number; defaultState?: number; states?: State[] };

function blocks(list: Block[]): string {
	return list
		.map((b) => {
			if (b.minStateId === undefined) return `${b.id} ${b.name}`;
			const props = (b.states ?? []).map((s) => `${s.name}=${stateValues(s).join(",")}`);
			return [b.id, b.name, b.minStateId, b.defaultState, ...props].join(" ");
		})
		.join("\n");
}

type Named = { id: number; name: string; type?: string; metadataKeys?: string[] };
const named = (list: Named[]) => list.map((x) => `${x.id} ${x.name}`).join("\n");
const entities = (list: Named[]) =>
	list.map((x) => [x.id, x.name, x.type ?? "-", ...(x.metadataKeys ?? [])].join(" ")).join("\n");

const own = new Map(
	(await Deno.readTextFile(`${out}/versions.tsv`)).trim().split("\n").map((l) => l.split("\t")).map(([v, kind, folder]) => [`${v} ${kind}`, folder]),
);
const versions: string[][] = [];
const written = new Set<string>();
for (const version of releases) {
	for (const kind of kinds) {
		const folder = dataPaths[version]?.[kind];
		const kept = own.get(`${version} ${kind}`);
		if (!folder && kept) versions.push([version, kind, kept]);
		if (!folder) continue;
		versions.push([version, kind, folder.replace(/^pc\//, "")]);
		const target = `${out}/${folder.replace(/^pc\//, "")}/${kind}.${json.has(kind) ? "json" : "txt"}`;
		if (written.has(target)) continue;
		written.add(target);
		const data = await fetchJson(`${folder}/${kind}.json`);
		await Deno.mkdir(target.slice(0, target.lastIndexOf("/")), { recursive: true });
		const text =
			kind === "blocks"
				? blocks(data as Block[])
				: kind === "entities"
				? entities(data as Named[])
				: json.has(kind)
				? JSON.stringify(data)
				: named(data as Named[]);
		await Deno.writeTextFile(target, text + "\n");
	}
}

type Protocol = { minecraftVersion: string; dataVersion?: number };
const protocols = (await fetchJson("pc/common/protocolVersions.json")) as Protocol[];
const dataVersions = releases.flatMap((version) => {
	const found = protocols.find((p) => p.minecraftVersion === version && p.dataVersion !== undefined);
	return found ? [[version, String(found.dataVersion)]] : [];
});

const legacy = (await fetchJson("pc/common/legacy.json")) as { blocks: Record<string, string>; items: Record<string, string> };
const legacyLines = [
	...Object.entries(legacy.blocks).map(([k, v]) => `block ${k} ${v}`),
	...Object.entries(legacy.items).map(([k, v]) => `item ${k} ${v}`),
];
await Deno.writeTextFile(`${out}/legacy.txt`, legacyLines.join("\n") + "\n");

writeIndex(out, versions, dataVersions);
await importLists(source, dataPaths, releases, `${out}/aliases.tsv`, lists);
