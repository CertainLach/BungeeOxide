import { Registry } from "./registry-data.ts";
import { compareVersions, Entries, LISTS, parseLists, readIfExists } from "./registry-lists.ts";
import { DROP, given, Migration, Rule, UNKNOWN } from "./registry-migration.ts";
import { compareStates } from "./registry-states.ts";
import { NONE, Suggestions } from "./registry-suggest.ts";
import { parseState, quoted, showState } from "./registry-syntax.ts";

const [data, dir, migrations, schema, cache, patches, pins, ...flags] = Deno.args;
const fill = flags.includes("fill");
const via = flags.find((f) => f.startsWith("via="))?.slice(4);
if (!pins || flags.some((f) => f !== "fill" && !f.startsWith("via="))) {
	throw new Error(
		"usage: registry-rules.ts <registry data dir> <registry lists dir> <migrations dir> <minecraft.pds> <minecraft-data cache> <patches dir> <pins file> [fill] [via=<dir with Via checkouts>]",
	);
}

const nameOf = new Map(LISTS.map(({ name, kind }) => [kind, name]));
const lists = new Map(
	[...Deno.readDirSync(dir)].filter((f) => f.name.endsWith(".pds")).map((f) => f.name.slice(0, -".pds".length)).sort(compareVersions)
		.map((version) => [version, parseLists(Deno.readTextFileSync(`${dir}/${version}.pds`))]),
);

const packages = Deno.readTextFileSync(schema);
let included = packages;
for (const version of lists.keys()) {
	const include = `	include("${dir}/${version}.pds");\n`;
	if (included.includes(include)) continue;
	const types = `	include("pds/${version}.pds");\n`;
	if (included.includes(types)) included = included.replace(types, `${types}\n${include}`);
	console.log(`${schema}: ${included.includes(include) ? "added" : "no package for"} ${dir}/${version}.pds`);
}
if (included !== packages) Deno.writeTextFileSync(schema, included);

const registry = new Registry(data);
const known = {
	accepted: ({ kind, to }: { kind: string; to: string }) => new Set(lists.get(to)!.get(nameOf.get(kind)!)!.entries.keys()),
	extra: (version: string, kind: string, name: string) =>
		kind === "blocks" ? new Set(lists.get(version)!.get("block")!.entries.get(name)?.keys()) : registry.extra(version, kind, name),
};
const suggestions = await Suggestions.open(known, registry, [cache, patches, pins], via);

function problems(rule: Rule, older: string, newer: string, old: Entries, now: Entries, metadata: boolean): string[] {
	const [from, own, to, other] = rule.op === "added" ? [newer, now, older, old] : [older, old, newer, now];
	const target = given(rule);
	const substitute = target && parseState(target.text);
	if (!rule.entry || !substitute) return ["is not understood"];
	const { name } = rule.entry;
	const becomes = substitute.name;
	const found: string[] = [];
	if (!own.has(name)) found.push(`is not in ${from}`);
	else if (other.has(name) && !rule.entry.metadata && (rule.op !== "renamed" || own.has(becomes))) found.push("exists in both versions");
	if (target.text !== DROP && target.text !== UNKNOWN && !other.has(becomes)) found.push(`becomes ${becomes}, which is not in ${to}`);
	if (!metadata && (rule.entry.metadata || substitute.metadata)) found.push("has metadata, which these versions lack");
	return found;
}

let [added, filled, open] = [0, 0, 0];
const versions = [...lists.keys()];
for (const [i, newer] of versions.entries()) {
	const older = versions[i - 1];
	if (!older) continue;
	const path = `${migrations}/${older}-${newer}.pds`;
	const text = readIfExists(path);
	const migration = new Migration(text);
	const targets = {
		target(kind: string, down: boolean, name: string) {
			const target = migration.target(nameOf.get(kind)!, down ? "down" : "up", name);
			return target === DROP ? NONE : target?.name;
		},
	};
	for (const { name: list, kind } of LISTS) {
		const [before, after] = [older, newer].map((v) => lists.get(v)!.get(list));
		if (!before || !after || before.metadata !== after.metadata) {
			if (migration.rules(list).length) console.log(`${path}: registry(${list}) has no step between these versions`);
			continue;
		}
		const [old, now] = [before.entries, after.entries];
		const steps = [
			{ op: "added", side: "down", from: now, to: old },
			{ op: "removed", side: "up", from: old, to: now },
		] as const;
		for (const { op, side, from, to } of steps) {
			for (const name of from.keys()) {
				if (to.has(name) || migration.target(list, side, name) !== undefined) continue;
				migration.add(list, op, name);
				added++;
			}
		}
		const seen = new Set<string>();
		for (const { op, text, entry } of migration.rules(list)) {
			if (op === "converted" && entry) continue;
			const rule = migration.rules(list).find((r) => r.text === text)!;
			const label = `${path}: registry(${list})/${entry ? `${op}(${showState(entry)})` : text}`;
			for (const p of problems(rule, older, newer, old, now, before.metadata)) console.log(`${label} ${p}`);
			if (!entry) continue;
			const down = op === "added";
			if (seen.has(`${down} ${showState(entry)}`)) console.log(`${label} is listed twice`);
			seen.add(`${down} ${showState(entry)}`);
			if (given(rule)?.text !== UNKNOWN) continue;
			const step = down ? { kind, from: newer, to: older } : { kind, from: older, to: newer };
			const found = await suggestions.candidates(step, entry.name, targets, down);
			if (fill && found.length) {
				migration.fill(rule, found[0]);
				filled++;
			} else {
				console.log(`${label} is open: ${found.join(", ") || "no suggestion"}`);
				open++;
			}
		}
		for (const { side, from, to } of steps) {
			for (const { entry, property, value } of compareStates(migration, list, side, from, to).missing) {
				migration.convert(list, side, entry, property, value);
				added++;
			}
			const states = compareStates(migration, list, side, from, to);
			for (const p of states.problems) console.log(`${path}: registry(${list})/${p}`);
			for (const [label, { entry, known }] of states.open) {
				console.log(`${path}: registry(${list})/${label} is open: ${quoted(entry)} has ${known.join(", ") || "no such property"}`);
				open++;
			}
		}
	}
	if (migration.text !== text) Deno.writeTextFileSync(path, migration.text);
}
console.log(`${added} new gaps, ${filled} filled, ${open} open`);
