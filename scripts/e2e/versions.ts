const REGISTRIES = new URL("../../crates/bungeeoxide-converter/registries/", import.meta.url);

export const key = (version: string) => version.split(".").map(Number).reduce((sum, part, i) => sum + part * 1000 ** (2 - i), 0);
export const since = (version: string, than: string) => key(version) >= key(than);

export function known(version: string) {
	const names = [...Deno.readDirSync(REGISTRIES)].map((f) => f.name.replace(/\.pds$/, "")).sort((a, b) => key(a) - key(b));
	return names.findLast((name) => since(version, name)) ?? names[0];
}

export function registry(version: string, name: string): string[] {
	const text = Deno.readTextFileSync(new URL(`${known(version)}.pds`, REGISTRIES));
	const list = text.match(new RegExp(`^registry\\(${name}(?:, metadata: true)?\\) => \\[\\n([\\s\\S]*?)^\\];`, "m"))?.[1];
	if (!list) return [];
	return [...list.matchAll(/^\t"?([a-z_][a-z0-9_:/]*)"?/gm)].map((m) => m[1].replace(/^minecraft:/, ""));
}

export function summoned(version: string, name: string): string {
	const text = Deno.readTextFileSync(new URL(`${known(version)}.pds`, REGISTRIES));
	const data = [...text.matchAll(/^registry\((?:entity_type|object), data: true\) => \(\n([\s\S]*?)^\);/gm)].map((m) => m[1]).join("");
	return data.match(new RegExp(`^\\t${name}: \\(\\s*name: "([^"]+)"`, "m"))?.[1] ?? name;
}
