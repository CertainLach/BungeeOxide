import { readPins, Source } from "./mcdata.ts";
import { Conversion, Entry, NONE, OPEN, withoutMeta } from "./registry-conversion.ts";
import { KINDS, Registry, Step } from "./registry-data.ts";
import { Facts, likeness, overlap } from "./registry-facts.ts";
import { writeRust } from "./registry-index.ts";
import { viaTargets } from "./registry-via.ts";

const [data, out, list, cache, patches, pins, ...flags] = Deno.args;
const fill = flags.includes("fill");
const via = flags.find((f) => f.startsWith("via="))?.slice(4);
if (!pins || flags.some((f) => f !== "fill" && !f.startsWith("via="))) {
	throw new Error(
		"usage: registries.ts <registry data dir> <conversions dir> <conversion_files.rs> <minecraft-data cache> <patches dir> <pins file> [fill] [via=<dir with Via checkouts>]",
	);
}

const registry = new Registry(data);
const commit = Deno.readTextFileSync(`${data}/../minecraft-data.commit`).trim();
const facts = new Facts(await Source.open(cache, commit, patches, await readPins(pins)));
const seeds = via ? viaTargets(via, registry) : new Map<string, string>();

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

function related(name: string, conversion: Conversion, down: boolean, known: Set<string>): string[] {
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

function alike(step: Step, name: string, known: Set<string>): string[] {
	const parts = (n: string) => [n.split(".")[1] ?? "", n.split(".").slice(2).join(".")];
	const [subject, action] = parts(name);
	const own = registry.extra(step.from, step.kind, name);
	const score = (n: string) => {
		if (step.kind !== "sounds") return 2 * likeness(name, n) + 2 * overlap(own, registry.extra(step.to, step.kind, n));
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

async function candidates(step: Step, name: string, conversion: Conversion, down: boolean): Promise<string[]> {
	const known = registry.accepted(step);
	const seed = seeds.get([step.kind, step.from, step.to, name].join(" "));
	const block = step.kind === "items" ? conversion.target("blocks", down, name) : undefined;
	return unique([
		...(block ? [withoutMeta(block)] : []),
		...await facts.similar(step.kind, name, step.from, step.to),
		...(step.kind === "sounds" ? related(name, conversion, down, known) : []),
		...(seed ? [seed] : []),
		...alike(step, name, known),
	].filter((n) => known.has(n))).slice(0, 4);
}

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
				const note = (await candidates(step, n, conversion, down)).join(", ");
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
