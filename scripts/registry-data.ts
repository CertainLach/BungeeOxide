export const KINDS: Record<string, string> = {
	blocks: "block",
	items: "item",
	entities: "entity_type",
	objects: "object",
	particles: "particle_type",
	effects: "mob_effect",
	enchantments: "enchantment",
	biomes: "worldgen/biome",
	sounds: "sound_event",
};

const FLAT = "1.13";

const lines = (path: string) => Deno.readTextFileSync(path).split("\n").filter(Boolean);
const bare = (name: string) => name.replace(/^minecraft:/, "").replace(/\[.*/, "");
const snake = (name: string) => name.replace(/(?<=.)[A-Z]/g, "_$&").toLowerCase();

export type Step = { kind: string; from: string; to: string };

export class Registry {
	order: string[];
	#folders = new Map<string, string>();
	#aliases = new Map<string, string>();
	#legacy: Record<string, Map<string, string[]>> = { blocks: new Map(), items: new Map() };
	#flat: Record<string, Set<string>> = { blocks: new Set(), items: new Set() };
	#rows = new Map<string, string[][]>();
	#extra = new Map<string, Map<string, Set<string>>>();
	#names = new Map<string, string[]>();
	#sets = new Map<string, Set<string>>();
	#fixedUntil: Map<string, number>;

	constructor(public data: string) {
		const rows = lines(`${data}/versions.tsv`).map((l) => l.split("\t"));
		this.order = [...new Set(rows.map(([v]) => v))];
		for (const [v, kind, folder] of rows) this.#folders.set(`${v} ${kind}`, folder);
		this.#fixedUntil = new Map(
			lines(`${data}/fixed-until.tsv`).map((l) => l.split("\t")).map(([kind, v]) => [kind, this.order.indexOf(v)]),
		);
		for (const l of lines(`${data}/aliases.tsv`)) {
			const [kind, name, canonical] = l.split("\t");
			this.#aliases.set(`${kind} ${name}`, canonical);
		}
		for (const l of lines(`${data}/legacy.txt`)) {
			const [, kind, id, name] = l.match(/^(\w+) (\d+):\d+ (.+)$/)!;
			const known = this.#legacy[`${kind}s`];
			known.set(id, [...(known.get(id) ?? []), bare(name)]);
			this.#flat[`${kind}s`].add(bare(name));
		}
	}

	folder(version: string, kind: string): string | undefined {
		return this.#folders.get(`${version} ${kind === "objects" ? "entities" : kind}`);
	}

	rows(version: string, kind: string): string[][] {
		const folder = this.folder(version, kind);
		if (!folder) return [];
		const key = `${folder} ${kind}`;
		const cached = this.#rows.get(key);
		if (cached) return cached;
		const rows = lines(`${this.data}/${folder}/${kind === "objects" ? "entities" : kind}.txt`)
			.map((l) => l.split(" "))
			.filter(([, , type]) => kind === "objects" ? type === "object" : kind !== "entities" || type !== "object");
		if (kind === "items" && !rows.some(([id]) => id === "0")) rows.unshift(["0", "air"]);
		this.#rows.set(key, rows);
		return rows;
	}

	canonical(kind: string, name: string): string {
		if (kind === "sounds") return name;
		return this.#aliases.get(`${kind === "objects" ? "entities" : kind} ${name}`) ?? snake(name);
	}

	names(version: string, kind: string): string[] {
		const key = `${version} ${kind}`;
		let names = this.#names.get(key);
		if (!names) {
			names = this.rows(version, kind)
				.toSorted((a, b) => Number(a[0]) - Number(b[0]))
				.map(([, name]) => this.canonical(kind, name));
			this.#names.set(key, names);
		}
		return names;
	}

	extra(version: string, kind: string, name: string): Set<string> {
		const key = `${this.folder(version, kind)} ${kind}`;
		let extra = this.#extra.get(key);
		if (!extra) {
			extra = new Map(this.rows(version, kind).map((r) => [
				this.canonical(kind, r[1]),
				new Set(r.slice(kind === "blocks" ? 4 : 2).map((p) => p.split("=")[0])),
			]));
			this.#extra.set(key, extra);
		}
		return extra.get(name) ?? new Set();
	}

	flattening({ kind, from, to }: Step): boolean {
		const flat = this.order.indexOf(FLAT);
		return kind in this.#legacy && this.order.indexOf(from) + this.order.indexOf(to) === 2 * flat - 1;
	}

	numeric(version: string): boolean {
		return this.order.indexOf(version) < this.order.indexOf(FLAT);
	}

	accepted(step: Step): Set<string> {
		if (this.flattening(step) && step.from === FLAT) return this.#flat[step.kind];
		const key = `${step.to} ${step.kind}`;
		const known = this.#sets.get(key) ?? new Set(this.names(step.to, step.kind));
		this.#sets.set(key, known);
		return known;
	}

	missing(step: Step): string[] {
		const known = this.accepted(step);
		if (this.flattening(step) && step.to === FLAT) {
			return this.rows(step.from, step.kind)
				.filter(([id]) => !this.#legacy[step.kind].get(id)?.some((n) => known.has(n)))
				.map(([, name]) => this.canonical(step.kind, name));
		}
		return [...new Set(this.names(step.from, step.kind))].filter((n) => !known.has(n));
	}

	pairs(): { older: string; newer: string }[] {
		return this.order.slice(1).map((newer, i) => ({ older: this.order[i], newer }));
	}

	kinds(older: string, newer: string): string[] {
		return Object.keys(KINDS).filter((kind) =>
			this.order.indexOf(newer) <= (this.#fixedUntil.get(kind) ?? Infinity) &&
			this.folder(newer, kind) !== this.folder(older, kind) &&
			this.names(older, kind).length > 0 && this.names(newer, kind).length > 0
		);
	}
}
