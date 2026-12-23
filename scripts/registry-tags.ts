import { type Doc, format, NAME, quoted, split, unquoted } from "./registry-syntax.ts";

type Entries = Map<string, string[]>;
type Change = string[] | { added: string[]; removed: string[] } | undefined;
export type Tags = Map<string, Entries>;
export type Changes = Map<string, Map<string, Change>>;

const TAGS = new RegExp(String.raw`^tags\((${NAME})\) => \(([\s\S]*?)\);\n(?=\n|(?![\s\S]))`, "gm");
const LISTS = new RegExp(String.raw`^registry\((${NAME})\) => `, "gm");
const KEY = new RegExp(String.raw`^(${NAME}): `);

const ORDERED = "tooltip_order";

export const registriesOf = (text: string) => [...new Set([...text.matchAll(LISTS)].map(([, name]) => unquoted(name)))];

const items = (text: string): [name: string, value: string][] =>
	split(text, 1, text.length - 1, ",").map(({ text }) => {
		const [head, name] = text.match(KEY)!;
		return [unquoted(name), text.slice(head.length)];
	});
const names = (list = "[]") => split(list, 1, list.length - 1, ",").map((e) => unquoted(e.text));

function applied(value: string, before: string[] = []): string[] {
	if (value.startsWith("[")) return names(value);
	const { added, removed } = Object.fromEntries(items(value));
	return [...before.filter((n) => !names(removed).includes(n)), ...names(added)];
}

export function parseTags(text: string, before: Tags = new Map()): Tags {
	const known = registriesOf(text);
	const out: Tags = new Map([...before].filter(([registry]) => known.includes(registry)).map(([registry, tags]) => [registry, new Map(tags)]));
	for (const [, name, body] of text.matchAll(TAGS)) {
		const registry = unquoted(name);
		const tags = out.get(registry) ?? new Map<string, string[]>();
		out.set(registry, tags);
		for (const [tag, value] of items(`(${body})`)) {
			if (value === "drop") tags.delete(tag);
			else tags.set(tag, applied(value, tags.get(tag)));
		}
	}
	return out;
}

const listed = (tag: string, entries?: string[]) => (tag === ORDERED ? entries : entries?.toSorted())?.join();

function change(tag: string, old?: string[], now?: string[]): Change {
	if (!old || !now) return now;
	const [added, removed] = [now.filter((n) => !old.includes(n)), old.filter((n) => !now.includes(n)).sort()];
	const after = [...old.filter((n) => now.includes(n)), ...added];
	return listed(tag, after) === listed(tag, now) && added.length + removed.length < now.length ? { added, removed } : now;
}

export function difference(old: Tags, tags: Tags): Changes {
	return new Map([...tags].map(([registry, now]): [string, Map<string, Change>] => {
		const before: Entries = old.get(registry) ?? new Map();
		const all = [...new Set([...before.keys(), ...now.keys()])].sort();
		const changed = all.filter((n) => listed(n, before.get(n)) !== listed(n, now.get(n)));
		return [registry, new Map(changed.map((n) => [n, change(n, before.get(n), now.get(n))]))];
	}).filter(([, changed]) => changed.size));
}

const list = (head: string, entries: string[]): Doc => ({ open: `${head}: [`, items: entries.map(quoted), close: "]" });

function show(name: string, value: Change): Doc {
	if (!value) return `${name}: drop`;
	if (Array.isArray(value)) return list(name, value);
	const parts = Object.entries(value).filter(([, entries]) => entries.length);
	return { open: `${name}: (`, items: parts.map(([key, entries]) => list(key, entries)), close: ")" };
}

export function withTags(text: string, changes: Changes): string {
	const sections = text.split(/\n{2,}/).map((s) => `${s.trim()}\n`).filter((s) => !s.startsWith("tags("));
	const own = registriesOf(text).filter((r) => changes.has(r)).map((registry) =>
		`${format({ open: `tags(${quoted(registry)}) => (`, items: [...changes.get(registry)!].map(([name, value]) => show(quoted(name), value)), close: ")" }, 0)};\n`
	);
	const records = sections.findIndex((s) => /^registry\(.*\) => \(/.test(s));
	return sections.toSpliced(records < 0 ? sections.length : records, 0, ...own).join("\n");
}
