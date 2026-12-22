import type { Source } from "./mcdata.ts";

type Fact = Record<string, unknown> & { name: string };
type Shapes = { blocks: Record<string, number | number[]>; shapes: Record<string, unknown> };

const near = (a: unknown, b: unknown) => {
	const [x, y] = [Number(a), Number(b)];
	if (!Number.isFinite(x) || !Number.isFinite(y) || x < 0 || y < 0) return x === y ? 1 : 0;
	return x === y ? 1 : Math.min(x, y) / Math.max(x, y);
};
const same = (a: unknown, b: unknown) => Number(a === b);

export function overlap(a: Set<string>, b: Set<string>): number {
	return a.size + b.size ? 2 * a.intersection(b).size / (a.size + b.size) : 1;
}

const known = new Map<string, Set<string>>();

function pairs(text: string): Set<string> {
	let found = known.get(text);
	if (!found) known.set(text, found = new Set([...` ${text}`].map((c, i) => c + (text[i] ?? " "))));
	return found;
}

export function likeness(a: string, b: string): number {
	return overlap(pairs(a), pairs(b)) + Number(a.split("_").at(-1) === b.split("_").at(-1)) / 2;
}

const WEIGHTS: Record<string, (a: Fact, b: Fact) => number> = {
	blocks: (a, b) =>
		3 * same(a.shape, b.shape) + 2 * same(a.boundingBox, b.boundingBox) + 1.5 * same(a.material, b.material) +
		near(a.hardness, b.hardness) + same(a.transparent, b.transparent) / 2 + near(a.emitLight, b.emitLight) / 2,
	items: (a, b) =>
		same(a.stackSize, b.stackSize) + same(a.enchantCategories, b.enchantCategories) +
		near(a.maxDurability ?? 0, b.maxDurability ?? 0) + 2 * near(a.foodPoints ?? 0, b.foodPoints ?? 0),
	entities: (a, b) =>
		same(a.type, b.type) + same(a.category, b.category) + 3 * near(a.width, b.width) * near(a.height, b.height),
	effects: (a, b) => same(a.type, b.type),
};

export class Facts {
	#paths?: Promise<Record<string, Record<string, string>>>;
	#loaded = new Map<string, Promise<Map<string, Fact> | undefined>>();

	constructor(public source: Source) {}

	async #json(version: string, kind: string): Promise<unknown> {
		this.#paths ??= this.source.json("dataPaths.json").then((d) => (d as { pc: Record<string, Record<string, string>> }).pc);
		const folder = (await this.#paths)[version]?.[kind];
		return folder && await this.source.json(`${folder}/${kind}.json`);
	}

	async #load(version: string, kind: string): Promise<Map<string, Fact> | undefined> {
		const list = await this.#json(version, kind) as Fact[] | undefined;
		if (!list) return undefined;
		const facts = new Map(list.map((f) => [f.name, { ...f }]));
		if (kind === "blocks") {
			const shapes = await this.#json(version, "blockCollisionShapes") as Shapes | undefined;
			for (const f of facts.values()) {
				const id = shapes?.blocks[f.name];
				f.shape = JSON.stringify(shapes?.shapes[String(Array.isArray(id) ? id[0] : id)]);
			}
		}
		if (kind === "items") {
			for (const f of facts.values()) f.enchantCategories = String(f.enchantCategories);
			for (const food of (await this.#json(version, "foods") ?? []) as Fact[]) {
				const item = facts.get(food.name);
				if (item) item.foodPoints = food.foodPoints;
			}
		}
		return facts;
	}

	async similar(kind: string, name: string, from: string, to: string): Promise<string[]> {
		const weigh = WEIGHTS[kind];
		if (!weigh) return [];
		const get = (version: string) => {
			const key = `${version} ${kind}`;
			if (!this.#loaded.has(key)) this.#loaded.set(key, this.#load(version, kind));
			return this.#loaded.get(key)!;
		};
		const [a, b] = [(await get(from))?.get(name), await get(to)];
		if (!a || !b) return [];
		return [...b.values()]
			.map((f): [string, number] => [f.name, weigh(a, f) + 2 * likeness(name, f.name)])
			.sort((x, y) => y[1] - x[1])
			.slice(0, 3)
			.map(([n]) => n);
	}
}
