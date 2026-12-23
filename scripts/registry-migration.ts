import { place } from "./registry-lists.ts";
import { NAME, parseState, quoted, showState, showValues, Span, split, State, unquoted } from "./registry-syntax.ts";

export const DROP = "drop";
export const UNKNOWN = JSON.stringify("?");

export type Side = "up" | "down";
type Op = "added" | "removed" | "renamed";
export type Rule = Span & { op: Op | "converted"; entry?: State; args: Map<string, Span> };
type Block = { registry: string; at: number; end: number; rules: Rule[] };

const KEYS: Record<Op, string> = { added: "down", removed: "up", renamed: "to" };
const OPS = [...Object.keys(KEYS), "converted"];
const BLOCK = new RegExp(String.raw`^registry\((${NAME})\)\s*\{\n([\s\S]*?)^\};`, "gm");

const order = (registry: string) => registry === "block" ? Infinity : place(registry);
function parseRule(source: string, span: Span): Rule[] {
	const op = span.text.match(/^(\w+)\s*\(/);
	if (!op || !OPS.includes(op[1])) return [];
	const [entry, ...args] = split(source, span.at + op[0].length, span.at + span.text.lastIndexOf(")"), ",");
	return [{
		...span,
		op: op[1] as Rule["op"],
		entry: entry && parseState(entry.text),
		args: new Map(args.map((arg) => {
			const [, key, value] = arg.text.match(/^(\w+\s*:\s*)([\s\S]*)$/) ?? [, "", arg.text];
			return [key!.replace(/\s*:\s*$/, ""), { at: arg.at + key!.length, end: arg.end, text: value! }];
		})),
	}];
}

export function given(rule: Rule): Span | undefined {
	return rule.op === "converted" ? undefined : rule.args.get(KEYS[rule.op]);
}

export class Migration {
	#blocks?: Block[];

	constructor(public text: string) {}

	blocks(): Block[] {
		return this.#blocks ??= [...this.text.matchAll(BLOCK)].map((b) => {
			const end = b.index + b[0].length - "};".length;
			const rules = split(this.text, end - b[2].length, end, ";").flatMap((s) => parseRule(this.text, s));
			return { registry: unquoted(b[1]), at: b.index, end, rules };
		});
	}

	rules(registry: string): Rule[] {
		return this.blocks().filter((b) => b.registry === registry).flatMap((b) => b.rules);
	}

	target(registry: string, side: Side, name: string): State | typeof DROP | undefined {
		for (const rule of this.rules(registry)) {
			const to = given(rule);
			if (!to || !rule.entry || rule.entry.metadata && rule.op !== "renamed") continue;
			if (rule.op === "renamed" && side === "down") {
				if (parseState(to.text)?.name === name) return rule.entry;
			} else if (rule.entry.name === name && (rule.op === "renamed" || KEYS[rule.op as Op] === side)) {
				return to.text === DROP ? DROP : parseState(to.text);
			}
		}
	}

	#splice(at: number, end: number, text: string) {
		this.text = this.text.slice(0, at) + text + this.text.slice(end);
		this.#blocks = undefined;
	}

	#insert(at: number, text: string) {
		const line = this.text.lastIndexOf("\n", at - 1) + 1;
		const comments = this.text.slice(0, line).match(/(?:(?<=^|\n)[ \t]*\/\/.*\n)*$/)![0];
		this.#splice(line - comments.length, line - comments.length, text);
	}

	#rule(registry: string, op: Rule["op"], entry: string, key: string, value: string): void {
		const block = this.blocks().find((b) => b.registry === registry);
		if (!block) {
			const next = this.blocks().find((b) => order(b.registry) > order(registry));
			const empty = `registry(${quoted(registry)}) {\n};\n`;
			if (next) this.#insert(next.at, `${empty}\n`);
			else this.#splice(this.text.length, this.text.length, /(^|\n\n)$/.test(this.text) ? empty : `\n${empty}`);
			return this.#rule(registry, op, entry, key, value);
		}
		const text = `${op}(${entry}, ${key}: ${value})`;
		const same = block.rules.filter((r) => r.op === op);
		const sorted = same.every((r, i) => !i || same[i - 1].text <= r.text);
		const next = same.length
			? sorted ? same.find((r) => r.text > text) : undefined
			: block.rules.find((r) => OPS.indexOf(r.op) > OPS.indexOf(op));
		const last = same.at(-1);
		const end = last && !next ? this.text.indexOf("\n", last.end) + 1 : block.end;
		if (next) this.#insert(next.at, `\t${text};\n`);
		else this.#splice(end, end, `\t${text};\n`);
	}

	add(registry: string, op: Op, entry: State) {
		this.#rule(registry, op, showState(entry), KEYS[op], UNKNOWN);
	}

	convert(registry: string, side: Side, entry: string, property: string, value: string) {
		if (/^\d+$/.test(value)) {
			return this.#rule(registry, "converted", showState({ name: entry, values: [[property, value]] }), side, UNKNOWN);
		}
		const pair = showValues([[value, "?"]]);
		const rule = this.rules(registry).find((r) => r.op === "converted" && r.entry?.name === property && !r.entry.values.length);
		const map = rule?.args.get(side);
		if (map) {
			const last = this.text.slice(map.at, map.end - 1).trimEnd();
			const at = map.at + last.length;
			this.#splice(at, at, `${/[(,]$/.test(last) ? "" : ","}${last.endsWith("(") ? "" : " "}${pair}`);
		} else if (rule) {
			const other = [...rule.args.values()][0];
			const key = this.text.slice(rule.at, other.at).match(/\w+\s*:\s*$/)![0];
			if (side === "up") this.#splice(other.at - key.length, other.at - key.length, `up: (${pair}), `);
			else this.#splice(other.end, other.end, `, down: (${pair})`);
		} else this.#rule(registry, "converted", property, side, `(${pair})`);
	}

	fill(rule: Rule, target: string) {
		const { at, end } = given(rule)!;
		this.#splice(at, end, quoted(target));
	}
}
