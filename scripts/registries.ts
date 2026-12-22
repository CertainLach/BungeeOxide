import { Conversion, Entry } from "./registry-conversion.ts";
import { KINDS, Registry } from "./registry-data.ts";
import { writeRust } from "./registry-index.ts";
import { NONE, OPEN, Step, Suggestions, withoutMeta } from "./registry-suggest.ts";

const [data, out, list, cache, patches, pins, ...flags] = Deno.args;
const fill = flags.includes("fill");
const via = flags.find((f) => f.startsWith("via="))?.slice(4);
if (!pins || flags.some((f) => f !== "fill" && !f.startsWith("via="))) {
	throw new Error(
		"usage: registries.ts <registry data dir> <conversions dir> <conversion_files.rs> <minecraft-data cache> <patches dir> <pins file> [fill] [via=<dir with Via checkouts>]",
	);
}

const registry = new Registry(data);
const suggestions = await Suggestions.open(registry, registry, [cache, patches, pins], via);

function followsBlock(step: Step, name: string, conversion: Conversion, down: boolean): boolean {
	const target = step.kind === "items" ? conversion.target("blocks", down, name) : undefined;
	return target !== undefined && (target === NONE || target === OPEN || registry.accepted(step).has(withoutMeta(target)));
}

function problems(e: Entry, kind: string, older: string, newer: string): string[] {
	const [down, up] = [{ kind, from: newer, to: older }, { kind, from: older, to: newer }];
	const found: string[] = [];
	const [source, target] = e.sign === "+" ? [down, down] : [up, up];
	const [name, metas] = e.name.split(":");
	const numeric = registry.numeric(newer);
	const kinds = kind === "items" && numeric ? ["items", "blocks"] : [kind];
	if (!kinds.some((k) => registry.names(source.from, k).includes(name))) {
		found.push(`is not in ${source.from}`);
	} else if (!metas && !kinds.some((k) => registry.missing({ ...source, kind: k }).includes(name))) {
		found.push("exists in both versions");
	}
	if (!(numeric && e.sign === "+") && (e.name + e.target).includes(":")) found.push("has metadata, which is only for + entries before 1.13");
	const becomes = withoutMeta(e.target);
	if (becomes !== NONE && becomes !== OPEN && !kinds.some((k) => registry.accepted({ ...target, kind: k }).has(becomes))) {
		found.push(`becomes ${e.target}, which is not in ${target.to}`);
	}
	if (e.sign === "=" && !registry.missing(down).includes(e.target)) found.push(`${e.target} exists in both versions`);
	return found;
}

let [added, filled, open] = [0, 0, 0];
const files: string[] = [];
for (const { older, newer } of registry.pairs()) {
	const name = `${older}-${newer}.txt`;
	const path = `${out}/${name}`;
	let text = "";
	try {
		text = Deno.readTextFileSync(path);
	} catch (e) {
		if (!(e instanceof Deno.errors.NotFound)) throw e;
	}
	const conversion = new Conversion(text, path);
	const kinds = registry.kinds(older, newer);
	for (const kind of kinds) {
		for (const down of [true, false]) {
			const step = down ? { kind, from: newer, to: older } : { kind, from: older, to: newer };
			for (const n of registry.missing(step)) {
				if (conversion.target(kind, down, n) !== undefined || followsBlock(step, n, conversion, down)) continue;
				const note = (await suggestions.candidates(step, n, conversion, down)).join(", ");
				conversion.add(kind, { sign: down ? "+" : "-", name: n, target: OPEN, note });
				added++;
			}
		}
	}
	const seen = new Set<string>();
	for (const { kind, entry } of conversion.all()) {
		if (entry.target === OPEN && fill && entry.note) {
			conversion.fill(kind, entry, entry.note.split(/[, ]/)[0]);
			filled++;
		}
		if (entry.target === OPEN) open++;
		const key = `${kind} ${entry.sign === "+"} ${entry.name}`;
		const found = kinds.includes(kind) || entry.name.includes(":") ? problems(entry, kind, older, newer) : ["does not change between these versions"];
		if (seen.has(key)) found.push("is listed twice");
		seen.add(key);
		for (const p of found) console.log(`${name}: ${KINDS[kind]} ${entry.name} ${p}`);
	}
	if (!conversion.all().length) continue;
	files.push(name);
	if (conversion.toString() !== text) Deno.writeTextFileSync(path, conversion.toString());
}

const includes = files.map((f) => {
	const [older, newer] = f.slice(0, -".txt".length).split("-");
	return `\t(${JSON.stringify(older)}, ${JSON.stringify(newer)}, include_str!(${JSON.stringify(`../../registries/${f}`)})),`;
});
writeRust(list, ["pub const FILES: &[(&str, &str, &str)] = &[", ...includes, "];", ""].join("\n"));
console.log(`${added} new gaps, ${filled} filled, ${open} open`);
