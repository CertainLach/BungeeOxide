import type { Entries } from "./registry-lists.ts";
import { DROP, Migration, Side } from "./registry-migration.ts";
import { parseMap, parseState, showState, State, Values } from "./registry-syntax.ts";

export type Lacking = { entry: string; property: string; value: string; known: string[] };
type Special = { from: State; to: State; used: boolean };

function* states(properties: Map<string, string[]>): Generator<Values> {
	const all = [...properties];
	const at = all.map(() => 0);
	while (true) {
		yield all.map(([name, values], i) => [name, values[at[i]]]);
		let i = all.length - 1;
		while (i >= 0 && ++at[i] === all[i][1].length) at[i--] = 0;
		if (i < 0) return;
	}
}

export function compareStates(migration: Migration, registry: string, side: Side, from: Entries, to: Entries) {
	const missing = new Map<string, Lacking>();
	const open = new Map<string, Lacking>();
	const problems = new Set<string>();
	const specials: Special[] = [];
	const maps = new Map<string, Map<string, { to: string; used: boolean }>>();
	for (const rule of migration.rules(registry)) {
		const arg = rule.args.get(side);
		if (rule.op !== "converted" || !rule.entry || !arg) continue;
		const label = `converted(${showState(rule.entry)}, ${side})`;
		if (rule.entry.values.length) {
			const target = parseState(arg.text);
			if (target) specials.push({ from: rule.entry, to: target, used: false });
			else problems.add(`${label}: ${arg.text} is not understood`);
		} else {
			if (maps.has(rule.entry.name)) problems.add(`${label} is given twice`);
			const map = parseMap(arg.text);
			if (map) maps.set(rule.entry.name, new Map(map.map(([value, to]) => [value, { to, used: false }])));
			else problems.add(`${label}: ${arg.text} is not understood`);
		}
	}
	const check = ({ name, values }: State) => {
		const target = to.get(name);
		if (!target) return problems.add(`${side}: there is no ${name}`);
		for (const [property, value] of values) {
			if (!target.get(property)?.includes(value)) problems.add(`${side}: ${name} has no ${property}: ${value}`);
		}
	};
	const renamed = new Set(
		migration.rules(registry).filter((r) => r.op === "renamed").map((r) => side === "up" ? r.entry?.name : r.args.get("to")?.text),
	);
	for (const [name, properties] of from) {
		const target = migration.target(registry, side, name) ?? (to.has(name) ? { name, values: [] } : undefined);
		if (!target || (target !== DROP && target.name === "?")) continue;
		if (target !== DROP && to.has(target.name)) check(target);
		const same = target !== DROP && (target.name === name || renamed.has(name));
		const own = specials.filter((s) => s.from.name === name);
		const lacks = (shape: Map<string, string[]> | undefined, [property, value]: Values[number]) =>
			shape?.has(property) && !shape.get(property)!.includes(value);
		const shape = target === DROP ? undefined : to.get(target.name);
		if (!own.length && ![...properties].some(([p, values]) => values.some((v) => lacks(shape, [p, v])))) continue;
		for (const state of states(properties)) {
			const special = own.find((s) => s.from.values.every(([p, v]) => state.some(([q, w]) => p === q && v === w)));
			if (special) special.used = true;
			const shape = special ? to.get(special.to.name) : target === DROP ? undefined : to.get(target.name);
			for (const [property, value] of state) {
				if (!lacks(shape, [property, value])) continue;
				const known = shape!.get(property)!;
				const mapped = maps.get(property)?.get(value);
				const lacking = { entry: name, property, value, known };
				const key = /^\d+$/.test(value) ? `${name} ${property} ${value}` : `${property} ${value}`;
				if (mapped?.to === "?") open.set(`converted(${property}, ${side}: ${value})`, lacking);
				else if (mapped && !known.includes(mapped.to) && same && !special) {
					problems.add(`converted(${property}, ${side}): ${value} becomes ${mapped.to}, which ${name} does not have`);
				} else if (!mapped && same && !special && !missing.has(key)) missing.set(key, lacking);
				if (mapped) mapped.used = true;
			}
		}
	}
	for (const special of specials) {
		const label = `converted(${showState(special.from)}, ${side})`;
		if (!special.used) problems.add(`${label} matches no state`);
		if (special.to.name !== "?") check(special.to);
		else {
			const [[property, value]] = special.from.values;
			const entry = special.from.name;
			open.set(label, { entry, property, value, known: to.get(entry)?.get(property) ?? [] });
		}
	}
	for (const [property, map] of maps) {
		for (const [value, { used }] of map) {
			if (!used) problems.add(`converted(${property}, ${side}): ${value} is not needed`);
		}
	}
	return { missing: [...missing.values()], open, problems };
}
