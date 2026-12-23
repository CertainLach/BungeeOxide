import { Doc, format, NAME, quoted, unquoted } from "./registry-syntax.ts";

export type Nbt =
	| { type: "string"; value: string }
	| { type: "byte" | "short" | "int" | "float" | "double"; value: number }
	| { type: "long"; value: bigint }
	| { type: "intArray"; value: number[] }
	| { type: "list"; value: Nbt[] }
	| { type: "compound"; value: [name: string, value: Nbt][] };
export type Contents = { registry: string; entries: [name: string, value: Nbt][]; ids?: number[] };
type Tagged = { type: string; value: unknown };

export const CONTENTS = new RegExp(String.raw`^registry\((${NAME})(, data: true)?\) => (\([\s\S]*?\));\n(?=\n|(?![\s\S]))`, "gm");
const TOKEN = /"(?:[^"\\]|\\.)*"|[\w.+-]+|[()[\],:]/g;
const WRAPPED: Record<string, "byte" | "short" | "double"> = { i8: "byte", i16: "short", f64: "double" };

export const bare = (name: string) => name.replace(/^minecraft:/, "");
const keyed = (name: string) => /^\w+$/.test(name) ? name : JSON.stringify(name);

function number(n: number): string {
	const size = Math.abs(n);
	if (size && (size < 1e-5 || size >= 1e16)) return n.toExponential().replace("+", "");
	return Number.isInteger(n) ? `${Object.is(n, -0) ? "-0" : n}.0` : String(n);
}

function shortest(n: number): number {
	for (let digits = 1; digits < 9; digits++) {
		const short = Number(n.toPrecision(digits));
		if (Math.fround(short) === Math.fround(n)) return short;
	}
	return Number(n.toPrecision(9));
}

function show(nbt: Nbt, prefix = ""): Doc {
	switch (nbt.type) {
		case "string":
			return prefix + JSON.stringify(nbt.value);
		case "byte":
			return prefix + (nbt.value === 0 || nbt.value === 1 ? String(nbt.value === 1) : `i8(${nbt.value})`);
		case "short":
			return `${prefix}i16(${nbt.value})`;
		case "int":
			return prefix + nbt.value;
		case "long":
			return `${prefix}i64(${nbt.value})`;
		case "float":
			return prefix + number(shortest(nbt.value));
		case "double":
			return `${prefix}f64(${number(nbt.value)})`;
		case "intArray":
			return { open: `${prefix}ints(`, items: nbt.value.map(String), close: ")" };
		case "list":
			return { open: `${prefix}[`, items: nbt.value.map((v) => show(v)), close: "]" };
		case "compound":
			return { open: `${prefix}(`, items: nbt.value.map(([k, v]) => show(v, `${keyed(k)}: `)), close: ")" };
	}
}

export function parseNbt(text: string): Nbt {
	const tokens = text.match(TOKEN) ?? [];
	let at = 0;
	const until = <T>(close: string, item: () => T): T[] => {
		const items: T[] = [];
		while (tokens[at] !== close) {
			if (at >= tokens.length) throw new Error(`expected ${close}`);
			items.push(item());
			if (tokens[at] === ",") at++;
		}
		at++;
		return items;
	};
	const value = (): Nbt => {
		const token = tokens[at++];
		if (token === "[") return { type: "list", value: until("]", value) };
		if (token === "(") {
			return {
				type: "compound",
				value: until(")", () => {
					const name = tokens[at];
					if (tokens[at + 1] !== ":") throw new Error(`expected a name, got ${name}`);
					at += 2;
					return [name.startsWith('"') ? JSON.parse(name) : name, value()];
				}),
			};
		}
		if (token?.startsWith('"')) return { type: "string", value: JSON.parse(token) };
		if (token === "true" || token === "false") return { type: "byte", value: Number(token === "true") };
		if (tokens[at] === "(") {
			at++;
			const args = until(")", () => tokens[at++]);
			if (token === "ints") return { type: "intArray", value: args.map(Number) };
			if (token === "i64") return { type: "long", value: BigInt(args[0]) };
			if (token in WRAPPED) return { type: WRAPPED[token], value: Number(args[0]) };
		}
		if (!token || Number.isNaN(Number(token))) throw new Error(`expected a value, got ${token}`);
		return /[.e]/.test(token) ? { type: "float", value: Math.fround(Number(token)) } : { type: "int", value: Number(token) };
	};
	return value();
}

export function parseContents(text: string, data = false): Map<string, [name: string, value: Nbt][]> {
	return new Map([...text.matchAll(CONTENTS)].filter(([, , flag]) => !!flag === data).map(([, name, , body]) => {
		const nbt = parseNbt(body);
		return [unquoted(name), nbt.type === "compound" ? nbt.value : []];
	}));
}

export function stringsOf(nbt: Nbt): Map<string, string[]> {
	const text = (v: Nbt) => v.type === "string" ? [v.value] : [];
	return new Map(nbt.type === "compound" ? nbt.value.map(([k, v]) => [k, v.type === "list" ? v.value.flatMap(text) : text(v)]) : []);
}

const section = (head: string, value: Contents["entries"]) => `${format(show({ type: "compound", value }, head), 0)};\n`;
const sections = (text: string) => text.split(/\n{2,}/).map((s) => s.trim()).filter(Boolean).map((s) => `${s}\n`);

export function withContents(text: string, contents: Contents[]): string {
	const heads = contents.map((c) => `registry(${quoted(c.registry)}) => `);
	const kept = sections(text).filter((s) =>
		!/^registry\([^,)]*\) => \(/.test(s) && !heads.some((head) => s.startsWith(`${head}[`))
	);
	const lists = kept.filter((s) => !/^registry\(.*, data: true\)/.test(s));
	const sent = contents.flatMap(({ entries, ids }, i) => [
		...(ids ? [`${heads[i]}[\n${numbered(entries.map(([name], n) => [ids[n], keyed(name)]))}];\n`] : []),
		section(heads[i], entries),
	]);
	return [...lists, ...sent, ...kept.filter((s) => !lists.includes(s))].join("\n");
}

export function withData(text: string, data: Contents[]): string {
	const kept = sections(text).filter((s) => !/^registry\(.*, data: true\)/.test(s));
	const facts = data.filter((d) => d.entries.length).map((d) => section(`registry(${quoted(d.registry)}, data: true) => `, d.entries));
	return [...kept, ...facts].join("\n");
}

function numbered(entries: [id: number, text: string][]): string {
	return entries.map(([id, text], i) => id === (i ? entries[i - 1][0] + 1 : 0) ? `\t${text},\n` : `\t${id},\n\t${text},\n`).join("");
}

function nbt({ type, value }: Tagged): Nbt {
	switch (type) {
		case "string":
			return { type, value: value as string };
		case "byte":
		case "short":
		case "int":
		case "float":
		case "double":
			return { type, value: value as number };
		case "long": {
			const [high, low] = value as [number, number];
			return { type, value: BigInt(high) << 32n | BigInt.asUintN(32, BigInt(low)) };
		}
		case "intArray":
			return { type, value: value as number[] };
		case "list": {
			const list = value as { type: string; value: unknown[] };
			return { type, value: list.value.map((v) => nbt({ type: list.type, value: v })) };
		}
		case "compound":
			return { type, value: Object.entries(value as Record<string, Tagged>).map(([k, v]) => [k, nbt(v)]) };
		default:
			throw new Error(`${type} is not supported in the contents of a registry`);
	}
}

type Sent = { name: Tagged; id: Tagged; element: Tagged };
type Blob = {
	type: "compound";
	value: { dimension?: { value: { value: Record<string, Tagged>[] } } } & Record<string, { value: unknown }>;
};

type Listed = Record<string, { entries: { key: string; value: Tagged }[] }>;

export function loginContents(codec: Blob | Listed): Contents[] {
	if (codec.type !== "compound") {
		return Object.entries(codec as Listed).map(([registry, { entries }]) => ({
			registry: bare(registry),
			entries: entries.map(({ key, value }) => [bare(key), nbt(value)]),
		}));
	}
	const sent = (codec as Blob).value;
	if (sent.dimension) {
		const entries = sent.dimension.value.value.map(({ name, ...value }): [string, Nbt] => [
			bare(name.value as string),
			nbt({ type: "compound", value }),
		]);
		return [{ registry: "dimension_type", entries }];
	}
	return Object.entries(sent).map(([registry, { value }]) => {
		const list = (value as { value: { value: { value: Sent[] } } }).value.value.value
			.toSorted((a, b) => Number(a.id.value) - Number(b.id.value));
		const ids = list.map((e) => Number(e.id.value));
		return {
			registry: bare(registry),
			entries: list.map((e) => [bare(e.name.value as string), nbt(e.element)]),
			...(ids.some((id, i) => id !== i) ? { ids } : {}),
		};
	});
}
