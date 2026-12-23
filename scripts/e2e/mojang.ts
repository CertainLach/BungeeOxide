import { crypto } from "jsr:@std/crypto@1";
import { encodeHex } from "jsr:@std/encoding@1/hex";
import { dirname } from "jsr:@std/path@1";

type Artifact = { url: string; sha1: string; path?: string };
type Rule = { action: string; os?: { name?: string; arch?: string }; features?: Record<string, boolean> };
type Library = {
	name: string;
	rules?: Rule[];
	natives?: Record<string, string>;
	downloads: { artifact?: Artifact; classifiers?: Record<string, Artifact> };
};
type Argument = string | { rules: Rule[]; value: string | string[] };
export type Meta = {
	id: string;
	releaseTime: string;
	mainClass: string;
	assets: string;
	javaVersion?: { majorVersion: number };
	downloads: { client: Artifact; server?: Artifact; server_mappings?: Artifact };
	assetIndex: { id: string; url: string; sha1: string };
	libraries: Library[];
	minecraftArguments?: string;
	arguments?: { game: Argument[]; jvm: Argument[] };
};

const HOSTS = [
	"piston-meta.mojang.com",
	"piston-data.mojang.com",
	"launchermeta.mojang.com",
	"launcher.mojang.com",
	"libraries.minecraft.net",
	"resources.download.minecraft.net",
];

const sha1 = async (bytes: Uint8Array<ArrayBuffer>) => encodeHex(await crypto.subtle.digest("SHA-1", bytes));

async function exists(path: string) {
	try {
		await Deno.stat(path);
		return true;
	} catch {
		return false;
	}
}

async function get(url: string) {
	if (!HOSTS.includes(new URL(url).host)) throw new Error(`${url} is not a Mojang download`);
	for (let attempt = 0; ; attempt++) {
		try {
			const response = await fetch(url);
			if (!response.ok) throw new Error(`${url}: ${response.status}`);
			return new Uint8Array(await response.arrayBuffer());
		} catch (e) {
			if (attempt === 4) throw e;
		}
	}
}

export async function download({ url, sha1: expected }: Artifact, path: string) {
	if (await exists(path)) return path;
	const bytes = await get(url);
	if (await sha1(bytes) !== expected) throw new Error(`${url}: sha1 mismatch`);
	await Deno.mkdir(dirname(path), { recursive: true });
	const partial = `${path}.${crypto.randomUUID()}`;
	await Deno.writeFile(partial, bytes);
	await Deno.rename(partial, path);
	return path;
}

async function each<T>(items: T[], limit: number, run: (item: T) => Promise<unknown>) {
	const queue = [...items];
	await Promise.all(Array.from({ length: limit }, async () => {
		for (let item = queue.pop(); item !== undefined; item = queue.pop()) await run(item);
	}));
}

const applies = (rules?: Rule[]) =>
	!rules || rules.reduce((allowed, rule) => {
		const matches = !rule.features && (!rule.os?.name || rule.os.name === "linux") && (!rule.os?.arch || rule.os.arch === "x86_64");
		return matches ? rule.action === "allow" : allowed;
	}, false);

export async function meta(cache: string, version: string): Promise<Meta> {
	const manifest = JSON.parse(new TextDecoder().decode(await get("https://piston-meta.mojang.com/mc/game/version_manifest_v2.json")));
	const entry = manifest.versions.find((v: { id: string }) => v.id === version);
	if (!entry) throw new Error(`Mojang has no version ${version}`);
	return JSON.parse(await Deno.readTextFile(await download(entry, `${cache}/versions/${version}-${entry.sha1}.json`)));
}

export function serverJar(cache: string, meta: Meta) {
	if (!meta.downloads.server) throw new Error(`${meta.id} has no server download`);
	return download(meta.downloads.server, `${cache}/versions/${meta.id}-server.jar`);
}

export async function installClient(cache: string, meta: Meta) {
	const classpath: string[] = [];
	const natives: string[] = [];
	await each(meta.libraries.filter((l) => applies(l.rules)), 8, async (library) => {
		const { artifact, classifiers } = library.downloads;
		if (artifact) classpath.push(await download(artifact, `${cache}/libraries/${artifact.path}`));
		const native = library.natives?.linux;
		if (native && classifiers?.[native]) natives.push(await download(classifiers[native], `${cache}/libraries/${classifiers[native].path}`));
	});
	classpath.push(await download(meta.downloads.client, `${cache}/versions/${meta.id}-client.jar`));
	const nativesDir = `${cache}/natives/${meta.id}`;
	await Deno.mkdir(nativesDir, { recursive: true });
	for (const jar of natives) {
		const { success, stderr } = await new Deno.Command("unzip", { args: ["-qno", jar, "-d", nativesDir, "-x", "META-INF/*"] }).output();
		if (!success) throw new Error(`${jar}: ${new TextDecoder().decode(stderr)}`);
	}
	const index = await download(meta.assetIndex, `${cache}/assets/indexes/${meta.assetIndex.id}.json`);
	const { objects, virtual, map_to_resources: resources } = JSON.parse(await Deno.readTextFile(index));
	const wanted = Object.entries(objects as Record<string, { hash: string }>).filter(([name]) => !name.endsWith(".ogg"));
	await each(wanted, 32, async ([name, { hash }]) => {
		const path = `${hash.slice(0, 2)}/${hash}`;
		const object = await download({ url: `https://resources.download.minecraft.net/${path}`, sha1: hash }, `${cache}/assets/objects/${path}`);
		const copy = `${cache}/assets/virtual/${meta.assetIndex.id}/${name}`;
		if ((virtual || resources) && !await exists(copy)) {
			await Deno.mkdir(dirname(copy), { recursive: true });
			await Deno.copyFile(object, copy);
		}
	});
	return { classpath, nativesDir };
}

export type Client = Awaited<ReturnType<typeof installClient>>;

async function offline(name: string) {
	const id = new Uint8Array(await crypto.subtle.digest("MD5", new TextEncoder().encode(`OfflinePlayer:${name}`)));
	id[6] = (id[6] & 0x0f) | 0x30;
	id[8] = (id[8] & 0x3f) | 0x80;
	return encodeHex(id);
}

export async function clientArguments(cache: string, meta: Meta, client: Client, game: string, name: string, server: string) {
	const values: Record<string, string> = {
		auth_player_name: name,
		auth_session: "-",
		auth_uuid: await offline(name),
		auth_access_token: "0",
		auth_xuid: "0",
		clientid: "0",
		user_properties: "{}",
		user_type: "legacy",
		version_name: meta.id,
		version_type: "release",
		game_directory: game,
		game_assets: `${cache}/assets/virtual/${meta.assetIndex.id}`,
		assets_root: `${cache}/assets`,
		assets_index_name: meta.assetIndex.id,
		natives_directory: client.nativesDir,
		launcher_name: "e2e",
		launcher_version: "1",
		classpath: client.classpath.join(":"),
	};
	const fill = (list: Argument[]) =>
		list.flatMap((a) => typeof a === "string" ? [a] : applies(a.rules) ? a.value : [])
			.map((a) => a.replace(/\$\{(\w+)\}/g, (_, key) => values[key] ?? ""));
	const jvm = fill(meta.arguments?.jvm ?? ["-Djava.library.path=${natives_directory}", "-cp", "${classpath}"]);
	const options = fill(meta.arguments?.game ?? meta.minecraftArguments!.split(" "));
	const [host, port] = server.split(":");
	if (meta.mainClass.includes("launchwrapper")) return [...jvm, meta.mainClass, ...options];
	const join = JSON.stringify(meta.arguments ?? "").includes("quickPlayMultiplayer")
		? ["--quickPlayMultiplayer", server]
		: ["--server", host, "--port", port];
	return [...jvm, meta.mainClass, ...options, ...join, "--width", "854", "--height", "480"];
}
