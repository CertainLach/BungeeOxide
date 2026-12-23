import { readPins, Source } from "./mcdata.ts";
import { importLists, updateDataVersions } from "./registry-lists.ts";

const [mcdata, out, lists, patches, pinFile] = Deno.args;
if (!mcdata || !out || !lists) throw new Error("usage: minecraft-registries.ts <minecraft-data cache> <out dir> <registry lists dir> [patches dir] [pins file]");

const commit = (await Deno.readTextFile(`${mcdata}/commit`)).trim();
const source = await Source.open(mcdata, commit, patches, await readPins(pinFile));
const dataPaths = ((await source.json("dataPaths.json")) as { pc: Record<string, Record<string, string>> }).pc;
const releases = (await Deno.readTextFile(`${mcdata}/releases.tsv`)).trim().split("\n").map((l) => l.split("\t")[0]);

for (const folder of new Set(releases.flatMap((version) => dataPaths[version]?.tags ?? []))) {
	const target = `${out}/${folder.replace(/^pc\//, "")}`;
	await Deno.mkdir(target, { recursive: true });
	await Deno.writeTextFile(`${target}/tags.json`, JSON.stringify(await source.json(`${folder}/tags.json`)) + "\n");
}

type Protocol = { minecraftVersion: string; dataVersion?: number };
const protocols = (await source.json("pc/common/protocolVersions.json")) as Protocol[];
const dataVersions = releases.flatMap((version) => {
	const found = protocols.find((p) => p.minecraftVersion === version && p.dataVersion !== undefined);
	return found ? [[version, String(found.dataVersion)]] : [];
});
updateDataVersions(`${out}/data-versions.tsv`, releases, dataVersions);
await importLists(source, dataPaths, releases, `${out}/aliases.tsv`, lists);
