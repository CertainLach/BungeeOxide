import { readPins, Source } from "./mcdata.ts";
import type { Registry } from "./registry-data.ts";
import { Facts, likeness, overlap } from "./registry-facts.ts";
import { viaTargets } from "./registry-via.ts";

export const NONE = "none";
export const OPEN = "?";

export const withoutMeta = (name: string) => name.split(":")[0];

export type Step = { kind: string; from: string; to: string };
type Known = {
	accepted(step: Step): Set<string>;
	extra(version: string, kind: string, name: string): Set<string>;
};
type Targets = { target(kind: string, down: boolean, name: string): string | undefined };

const MATERIALS: [RegExp, string][] = [
	[/glass|ice(_|$)/, "glass"],
	[/leaves|grass|fern|flower|bush|shrub|mushroom|roots|sapling|vine|crop/, "grass"],
	[/plank|wood|log|bamboo|shelf|sign|chest|door/, "wood"],
	[/wool|carpet|bed$|cushion/, "wool"],
	[/copper|iron|gold|chain|bars/, "metal"],
	[/stone|brick|granite|diorite|andesite|calcite|slate|shale|ore$/, "stone"],
];
const CLASSES = [/loop|riding|flying|inside/, /mood|cave/, /ambient|idle|additions|imitate/, /hurt/, /death/, /step/];

const words = (name: string) => name.split(/[._]/);
const unique = (names: string[]) => [...new Set(names)];
const groupOf = (name: string) => name.startsWith("music_disc.") ? "music" : name.split(".")[0];
const classOf = (name: string) => CLASSES.findIndex((c) => c.test(name.slice(name.indexOf("."))));

function shortened(name: string): string[] {
	const w = name.split("_");
	const names: string[] = [];
	for (let n = w.length; n > 0; n--) {
		for (let i = 0; i + n <= w.length; i++) names.push(w.slice(i, i + n).join("_"));
	}
	return names;
}

export class Suggestions {
	constructor(private known: Known, private facts: Facts, private seeds: Map<string, string>) {}

	static async open(known: Known, registry: Registry, [cache, patches, pins]: string[], via?: string): Promise<Suggestions> {
		const commit = Deno.readTextFileSync(`${registry.data}/../minecraft-data.commit`).trim();
		const facts = new Facts(await Source.open(cache, commit, patches, await readPins(pins)));
		return new Suggestions(known, facts, via ? viaTargets(via, registry) : new Map());
	}

	#alike(step: Step, name: string, known: Set<string>): string[] {
		const parts = (n: string) => [n.split(".")[1] ?? "", n.split(".").slice(2).join(".")];
		const [subject, action] = parts(name);
		const own = this.known.extra(step.from, step.kind, name);
		const score = (n: string) => {
			if (step.kind !== "sounds") return 2 * likeness(name, n) + 2 * overlap(own, this.known.extra(step.to, step.kind, n));
			const [s, a] = parts(n);
			return likeness(subject, s) + 2 * likeness(action, a);
		};
		return [...known]
			.filter((n) => step.kind !== "sounds" || groupOf(n) === groupOf(name) && classOf(n) === classOf(name))
			.map((n): [string, number] => [n, score(n)])
			.sort((a, b) => b[1] - a[1])
			.slice(0, 2)
			.map(([n]) => n);
	}

	async candidates(step: Step, name: string, conversion: Targets, down: boolean): Promise<string[]> {
		const known = this.known.accepted(step);
		const seed = this.seeds.get([step.kind, step.from, step.to, name].join(" "));
		const block = step.kind === "items" ? conversion.target("blocks", down, name) : undefined;
		return unique([
			...(block ? [withoutMeta(block)] : []),
			...await this.facts.similar(step.kind, name, step.from, step.to),
			...(step.kind === "sounds" ? related(name, conversion, down, known) : []),
			...(seed ? [seed] : []),
			...this.#alike(step, name, known),
		].filter((n) => known.has(n))).slice(0, 4);
	}
}

function related(name: string, conversion: Targets, down: boolean, known: Set<string>): string[] {
	const lookup = (kind: string, n: string) => {
		const target = conversion.target(kind, down, n);
		return target === undefined || target === NONE || target === OPEN ? undefined : withoutMeta(target);
	};
	const [group, subject = "", ...rest] = name.split(".");
	const action = rest.join(".");
	if (group === "music_disc") {
		return [lookup("items", `music_disc_${subject}`)?.replace(/^music_disc_/, "music_disc.") ?? ""];
	}
	if (name.startsWith("entity.parrot.imitate.")) {
		return [rest[1], lookup("entities", rest[1]) ?? ""].flatMap((m) => [`entity.parrot.imitate.${m}`, `entity.${m}.ambient`]);
	}
	const actions = unique([action, action.split("_")[0]]);
	const kind = { entity: "entities", block: "blocks" }[group] ?? "items";
	const to = [subject, subject.replace(/^(small|baby)_/, "")].flatMap((s) => lookup(kind, s) ?? []);
	const materials = group === "block"
		? [...to, subject].flatMap((s) => MATERIALS.filter(([p]) => p.test(s)).map(([, m]) => m))
		: [];
	const named = [...to.flatMap(shortened), ...materials].flatMap((s) => actions.map((a) => `${group}.${s}.${a}`));
	const w = words(name);
	const within = (n: string) => {
		let at = 0;
		return words(n).every((x) => (at = w.indexOf(x, at) + 1));
	};
	const family = [...known]
		.filter((n) => classOf(n) === classOf(name) && words(n).length > 2 && within(n))
		.sort((a, b) => words(b).length - words(a).length);
	return [...named, ...family];
}
