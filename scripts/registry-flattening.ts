import type { Entries } from "./registry-lists.ts";
import { DROP, given, Migration, Rule, UNKNOWN } from "./registry-migration.ts";
import { parseState, showState, State } from "./registry-syntax.ts";

function numbers(metadata: string): number[] {
	return [...metadata.matchAll(/(\d+)(?:\.\.(\d+))?/g)].flatMap(([, from, to = from]) =>
		Array.from({ length: Number(to) - Number(from) + 1 }, (_, i) => Number(from) + i)
	);
}

export class Flattening {
	reached = new Set<string>();
	#left = new Set<string>();
	#rules: Rule[];

	constructor(migration: Migration, registry: string, private old: Entries, private now: Entries) {
		this.#rules = migration.rules(registry);
		for (const rule of this.#rules) {
			if (rule.op !== "renamed" || !rule.entry) continue;
			this.#left.add(rule.entry.name);
			this.reached.add(parseState(given(rule)?.text ?? "")?.name ?? "");
		}
	}

	missing(): { op: "added" | "renamed"; entry: State }[] {
		const given = (op: string) => new Set(this.#rules.filter((r) => r.op === op).map((r) => r.entry?.name));
		const [added, removed] = [given("added"), given("removed")];
		return [
			...[...this.old.keys()].filter((n) => !this.#left.has(n) && !removed.has(n))
				.map((name) => ({ op: "renamed" as const, entry: { name, values: [], metadata: "0" } })),
			...[...this.now.keys()].filter((n) => !this.reached.has(n) && !added.has(n))
				.map((name) => ({ op: "added" as const, entry: { name, values: [] } })),
		];
	}

	problems(rule: Rule): string[] {
		const { op, entry } = rule;
		const target = given(rule);
		const to = target && parseState(target.text);
		if (!entry || !to || op === "converted" || (op === "renamed") !== !!entry.metadata) return ["is not understood"];
		const found: string[] = [];
		if (!(op === "added" ? this.now : this.old).has(entry.name)) found.push("is not in this version");
		else if (op === "added" && this.reached.has(entry.name)) found.push("is not needed, an older entry becomes it");
		else if (op === "removed" && this.#left.has(entry.name)) found.push("is renamed too");
		if (target.text === DROP || target.text === UNKNOWN) return found;
		const properties = this.now.get(to.name);
		if (!properties) return [...found, `becomes ${to.name}, which is not in the newer version`];
		const wrong = to.values.filter(([property, value]) => !properties.get(property)?.includes(value));
		return [...found, ...wrong.map(([property, value]) => `becomes ${to.name}, which has no ${property}: ${value}`)];
	}

	twice(): string[] {
		const seen = new Set<string>();
		return this.#rules.filter((r) => r.op === "renamed" && r.entry?.metadata).flatMap(({ entry }) =>
			numbers(entry!.metadata!).map((metadata) => showState({ name: entry!.name, values: [], metadata: String(metadata) })).filter((key) =>
				seen.has(key) || !seen.add(key)
			)
		);
	}
}
