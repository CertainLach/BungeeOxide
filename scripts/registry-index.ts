const lines = (path: string) => {
	try {
		return Deno.readTextFileSync(path).split("\n").filter(Boolean).map((l) => l.split("\t"));
	} catch (e) {
		if (e instanceof Deno.errors.NotFound) return [];
		throw e;
	}
};

const byVersion = (a: string[], b: string[]) => a[0].localeCompare(b[0], "en", { numeric: true });

export function writeRust(path: string, text: string) {
	const tokens = (t: string) => t.replace(/[\s,]/g, "");
	const old = lines(path).map((l) => l.join("\t")).join("\n");
	if (tokens(old) !== tokens(text)) Deno.writeTextFileSync(path, text);
}

export function writeIndex(data: string, versions: string[][], dataVersions: string[][]) {
	const merge = (path: string, rows: string[][]) => {
		const written = new Set(versions.map(([v]) => v));
		const kept = lines(path).filter(([v]) => !written.has(v));
		const merged = [...rows, ...kept].sort(byVersion);
		Deno.writeTextFileSync(path, merged.map((r) => r.join("\t")).join("\n") + "\n");
		return merged;
	};
	merge(`${data}/data-versions.tsv`, dataVersions);
	const rows = merge(`${data}/versions.tsv`, versions);
	const json = new Set(["loginPacket", "tags"]);
	const files = rows.map(([, kind, folder]) => `${folder}/${kind}.${json.has(kind) ? "json" : "txt"}`);
	const rust = [
		"pub const FILES: &[(&str, &str)] = &[",
		...[...new Set([...files, "data-versions.tsv", "legacy.txt", "versions.tsv"])]
			.sort()
			.map((f) => `\t(${JSON.stringify(f)}, include_str!(${JSON.stringify(`../../data/${f}`)})),`),
		"];",
		"",
	].join("\n");
	writeRust(`${data}/../src/registry/files.rs`, rust);
}
