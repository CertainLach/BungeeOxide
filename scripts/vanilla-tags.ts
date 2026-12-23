import { BlobReader, BlobWriter, type FileEntry, TextWriter, ZipReader } from "jsr:@zip-js/zip-js@2";
import { meta, serverJar } from "./e2e/mojang.ts";
import { compareVersions, readIfExists, update } from "./registry-lists.ts";
import { difference, parseTags, registriesOf, type Tags, withTags } from "./registry-tags.ts";

const [cache, lists, ...given] = Deno.args;
if (!cache || !lists) throw new Error("usage: vanilla-tags.ts <cache of just e2e> <registry lists dir> [version...]");

const FIRST = "1.13";
const FOLDERS = new Map(Object.entries({ blocks: "block", items: "item", fluids: "fluid", entity_types: "entity_type", game_events: "game_event" }));
type File = { values: (string | { id: string })[] };

const versions = [...Deno.readDirSync(lists)].map((f) => f.name.replace(/\.pds$/, "")).filter((v) => compareVersions(v, FIRST) >= 0).sort(compareVersions);
const unknown = given.filter((v) => !versions.includes(v));
if (unknown.length) throw new Error(`${lists} has no ${unknown.join(", ")}`);

async function files(jar: Blob): Promise<FileEntry[]> {
	const entries = (await new ZipReader(new BlobReader(jar)).getEntries()).filter((e) => !e.directory);
	const bundled = entries.find((e) => /^META-INF\/versions\/.*\.jar$/.test(e.filename));
	return bundled ? files(await bundled.getData(new BlobWriter())) : entries;
}

async function extract(version: string): Promise<Tags> {
	const known = registriesOf(readIfExists(`${lists}/${version}.pds`));
	const jar = await serverJar(cache, await meta(cache, version));
	const out: Tags = new Map(known.map((registry) => [registry, new Map()]));
	for (const file of await files(new Blob([await Deno.readFile(jar)]))) {
		const path = file.filename.match(/^data\/minecraft\/tags\/(.*)\.json$/)?.[1].replace(/^\w+(?=\/)/, (folder) => FOLDERS.get(folder) ?? folder);
		const registry = known.find((r) => path?.startsWith(`${r}/`));
		if (!path || !registry) continue;
		const { values } = JSON.parse(await file.getData(new TextWriter())) as File;
		const names = values.map((v) => (typeof v === "string" ? v : v.id).replace("minecraft:", ""));
		out.get(registry)!.set(path.slice(registry.length + 1), [...new Set(names)]);
	}
	return out;
}

const all: Tags[] = [];
for (const version of versions) {
	const stated = parseTags(readIfExists(`${lists}/${version}.pds`), all.at(-1));
	all.push(!given.length || given.includes(version) ? await extract(version) : stated);
}
versions.forEach((version, i) => {
	const changes = difference(all[i - 1] ?? new Map(), all[i]);
	update(lists, version, (text) => withTags(text, changes));
	console.log(`${version}: ${[...changes].map(([registry, tags]) => `${tags.size} ${registry}`).join(", ") || "no changes"}`);
});
