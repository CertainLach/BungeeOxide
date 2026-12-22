export type Row = { into: string; sound: string; substitute: string; origin: string; note?: string };

export const NONE = "-";

const lines = (path: string) => Deno.readTextFileSync(path).split("\n").filter(Boolean);

export class Registry {
	folders = new Map<string, string>();
	order: string[];

	constructor(public data: string) {
		const rows = lines(`${data}/versions.tsv`).map((l) => l.split("\t"));
		this.order = [...new Set(rows.map(([v]) => v))];
		for (const [v, kind, folder] of rows) if (kind === "sounds") this.folders.set(v, folder);
	}

	names(version: string): string[] | undefined {
		const folder = this.folders.get(version);
		if (!folder) return undefined;
		return lines(`${this.data}/${folder}/sounds.txt`)
			.map((l) => l.split(" "))
			.sort((a, b) => Number(a[0]) - Number(b[0]))
			.map(([, name]) => name);
	}

	steps(): { into: string; from: string }[] {
		const listed = this.order.filter((v) => this.folders.has(v));
		return listed.slice(1)
			.map((from, i) => ({ into: listed[i], from }))
			.filter(({ into, from }) => this.folders.get(into) !== this.folders.get(from));
	}
}

export function readTable(path: string): Row[] {
	return lines(path).map((l) => {
		const [into, sound, substitute, origin, note] = l.split("\t");
		return { into, sound, substitute, origin, note };
	});
}

export function writeTable(path: string, rows: Row[], order: string[]) {
	const sorted = rows.toSorted((a, b) =>
		order.indexOf(a.into) - order.indexOf(b.into) || (a.sound < b.sound ? -1 : a.sound > b.sound ? 1 : 0)
	);
	const text = sorted.map((r) => [r.into, r.sound, r.substitute, r.origin, ...(r.note ? [r.note] : [])].join("\t"));
	Deno.writeTextFileSync(path, text.join("\n") + "\n");
}
