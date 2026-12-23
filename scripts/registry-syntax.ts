export const NAME = String.raw`"[^"]*"|\w+`;
export const quoted = (name: string) => /^[a-z_]\w*$/i.test(name) ? name : JSON.stringify(name);
export const unquoted = (name: string) => name.replace(/^"(.*)"$/, "$1");

export type Values = [property: string, value: string][];
export type State = { name: string; values: Values; metadata?: string };
export type Span = { at: number; end: number; text: string };

const VALUES = String.raw`(?:\s*\w+\s*:\s*(?:${NAME})\s*(?:,|(?=\))))*\s*`;
const STATE = new RegExp(String.raw`^(${NAME})(?:\((${VALUES})\))?$`);
const METADATA = new RegExp(String.raw`^(${NAME})\(\s*metadata\s*:\s*([\s\S]*?),?\s*\)$`);
const MAP = new RegExp(String.raw`^\((${VALUES})\)$`);
const VALUE = new RegExp(String.raw`(\w+)\s*:\s*(${NAME})`, "g");

const values = (text: string): Values => [...text.matchAll(VALUE)].map(([, k, v]) => [k, unquoted(v)]);

export function parseState(text: string): State | undefined {
	const metadata = text.match(METADATA);
	if (metadata) return { name: unquoted(metadata[1]), values: [], metadata: metadata[2] };
	const found = text.match(STATE);
	return found ? { name: unquoted(found[1]), values: values(found[2] ?? "") } : undefined;
}

export function parseMap(text: string): Values | undefined {
	const found = text.match(MAP);
	return found ? values(found[1]) : undefined;
}

export const showValues = (given: Values) => given.map(([k, v]) => `${k}: ${v === "?" ? JSON.stringify(v) : v}`).join(", ");
export const showState = ({ name, values, metadata }: State) =>
	quoted(name) + (metadata ? `(metadata: ${metadata})` : values.length ? `(${showValues(values)})` : "");

export function split(text: string, at: number, end: number, separator: string): Span[] {
	const spans: Span[] = [];
	const base = at;
	let depth = 0;
	const push = (to: number) => {
		const start = at + text.slice(at, to).match(/^(?:\s|\/\/.*(?:\n|$))*/)![0].length;
		if (start < to) spans.push({ at: start, end: start + text.slice(start, to).trimEnd().length, text: text.slice(start, to).trimEnd() });
		at = to + 1;
	};
	for (const m of text.slice(at, end).matchAll(/\/\/.*|"[^"]*"|[()[\]{},;]/g)) {
		const index = base + m.index;
		if (m[0] === separator && !depth) push(index);
		else if ("([{".includes(m[0])) depth++;
		else if (")]}".includes(m[0])) depth--;
	}
	push(end);
	return spans;
}

export type Doc = string | { open: string; items: Doc[]; close: string };

const flat = (doc: Doc): string => typeof doc === "string" ? doc : doc.open + doc.items.map(flat).join(", ") + doc.close;

export function format(doc: Doc, depth: number): string {
	const line = flat(doc);
	if (typeof doc === "string" || 3 * depth + line.length < 100) return line;
	const tabs = "\t".repeat(depth);
	return `${doc.open}\n${doc.items.map((d) => `${tabs}\t${format(d, depth + 1)},\n`).join("")}${tabs}${doc.close}`;
}
