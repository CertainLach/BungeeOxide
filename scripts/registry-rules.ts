import { parseContents, stringsOf } from "./registry-contents.ts";
import { Flattening } from "./registry-flattening.ts";
import { compareVersions, Entries, LISTS, parseLists, readIfExists } from "./registry-lists.ts";
import { DROP, given, Migration, Rule, UNKNOWN } from "./registry-migration.ts";
import { compareStates } from "./registry-states.ts";
import { NONE, Suggestions } from "./registry-suggest.ts";
import { parseState, quoted, showState } from "./registry-syntax.ts";

const [dir, migrations, schema, commit, cache, patches, pins, ...flags] = Deno.args;
const fill = flags.includes("fill");
const via = flags.find((f) => f.startsWith("via="))?.slice(4);
if (!pins || flags.some((f) => f !== "fill" && !f.startsWith("via="))) {
	throw new Error(
		"usage: registry-rules.ts <registry lists dir> <migrations dir> <minecraft.pds> <minecraft-data.commit> <minecraft-data cache> <patches dir> <pins file> [fill] [via=<dir with Via checkouts>]",
	);
}

const nameOf = new Map(LISTS.map(({ name, kind }) => [kind, name]));
const files = new Map(
	[...Deno.readDirSync(dir)].filter((f) => f.name.endsWith(".pds")).map((f) => f.name.slice(0, -".pds".length)).sort(compareVersions)
		.map((version) => [version, Deno.readTextFileSync(`${dir}/${version}.pds`)]),
);
const lists = new Map([...files].map(([version, text]) => [version, parseLists(text)]));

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

const facts = new Map<string, Map<string, Set<string>>>();
function extra(version: string, kind: string, name: string): Set<string> {
	const list = nameOf.get(kind)!;
	if (kind === "blocks") return new Set(lists.get(version)!.get(list)!.entries.get(name)?.keys());
	if (!facts.has(version)) {
		const entities = parseContents(files.get(version)!, true).get("entity_type") ?? [];
		facts.set(version, new Map(entities.map(([entity, nbt]) => {
			const known = stringsOf(nbt);
			return [entity, new Set([...known.get("category") ?? [], ...known.get("metadata") ?? []])];
		})));
	}
	return kind === "entities" && facts.get(version)!.get(name) || new Set();
}

const names = (version: string, kind: string) => [...lists.get(version)!.get(nameOf.get(kind)!)?.entries.keys() ?? []];
const known = {
	order: [...lists.keys()],
	names,
	accepted: ({ kind, to }: { kind: string; to: string }) => new Set(names(to, kind)),
	extra,
};
const suggestions = await Suggestions.open(known, [commit, cache, patches, pins], via);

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
		if (!before || !after) {
			if (migration.rules(list).length) console.log(`${path}: registry(${list}) is not in both versions`);
			continue;
		}
		const [old, now] = [before.entries, after.entries];
		const steps = [
			{ op: "added", side: "down", from: now, to: old },
			{ op: "removed", side: "up", from: old, to: now },
		] as const;
		const flat = before.metadata !== after.metadata;
		const flattening = () => new Flattening(migration, list, old, now);
		for (const { op, entry } of flat ? flattening().missing() : []) {
			migration.add(list, op, entry);
			added++;
		}
		for (const { op, side, from, to } of flat ? [] : steps) {
			for (const name of from.keys()) {
				if (to.has(name) || migration.target(list, side, name) !== undefined) continue;
				migration.add(list, op, { name, values: [] });
				added++;
			}
		}
		const checked = flattening();
		const { reached } = checked;
		const seen = new Set<string>();
		for (const { op, text, entry } of migration.rules(list)) {
			if (op === "converted" && entry) continue;
			const rule = migration.rules(list).find((r) => r.text === text)!;
			const label = `${path}: registry(${list})/${entry ? `${op}(${showState(entry)})` : text}`;
			const found = flat ? checked.problems(rule) : problems(rule, older, newer, old, now, before.metadata);
			for (const p of found) console.log(`${label} ${p}`);
			if (!entry) continue;
			const down = op === "added";
			if (!flat && seen.has(`${down} ${showState(entry)}`)) console.log(`${label} is listed twice`);
			seen.add(`${down} ${showState(entry)}`);
			if (given(rule)?.text !== UNKNOWN) continue;
			const step = down ? { kind, from: newer, to: flat ? newer : older } : { kind, from: older, to: newer };
			const similar = await suggestions.candidates(step, entry.name, targets, down);
			const fitting = !flat ? similar : down ? similar.filter((n) => reached.has(n)) : [...new Set(now.has(entry.name) ? [entry.name, ...similar] : similar)];
			if (fill && fitting.length) {
				migration.fill(rule, fitting[0]);
				filled++;
			} else {
				console.log(`${label} is open: ${fitting.join(", ") || "no suggestion"}`);
				open++;
			}
		}
		for (const entry of flat ? checked.twice() : []) console.log(`${path}: registry(${list}): ${entry} is renamed twice`);
		for (const { side, from, to } of flat ? [] : steps) {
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
