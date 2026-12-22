import { KINDS } from "./registry-data.ts";

export const NONE = "none";
export const OPEN = "?";

export const withoutMeta = (name: string) => name.split(":")[0];

export type Entry = { sign: "+" | "-" | "="; name: string; target: string; note?: string };
type Line = { text: string; entry?: Entry };
type Section = { kind: string; header: string; lines: Line[] };

const kindOf = Object.fromEntries(Object.entries(KINDS).map(([kind, registry]) => [registry, kind]));
const order = Object.keys(KINDS);
const format = (e: Entry) => `\t${e.sign} ${e.name} -> ${e.target}${e.note ? ` # ${e.note}` : ""}`;

export class Conversion {
	#head: string[] = [];
	#sections: Section[] = [];

	constructor(text = "", path = "") {
		for (const [i, line] of text.replace(/\n$/, "").split("\n").entries()) {
			const where = `${path}:${i + 1}`;
			const section = this.#sections.at(-1);
			const [, before, note] = line.match(/^([^#]*)(?:#\s*(.*))?$/)!;
			const code = before.trimEnd();
			if (!code) {
				if (section) section.lines.push({ text: line });
				else if (line) this.#head.push(line);
				continue;
			}
			const entry = code.match(/^\s+([+\-=])\s+(\S+)\s+->\s+(\S+)$/);
			if (entry) {
				if (!section) throw new Error(`${where}: an entry before the first registry`);
				const [, sign, name, target] = entry;
				section.lines.push({ text: line, entry: { sign: sign as Entry["sign"], name, target, note } });
				continue;
			}
			if (!(code in kindOf)) throw new Error(`${where}: ${JSON.stringify(line)} is neither a registry nor an entry`);
			this.#sections.push({ kind: kindOf[code], header: line, lines: [] });
		}
	}

	entries(kind: string): Entry[] {
		return this.#sections.filter((s) => s.kind === kind).flatMap((s) => s.lines.flatMap((l) => l.entry ?? []));
	}

	all(): { kind: string; entry: Entry }[] {
		return this.#sections.flatMap((s) => s.lines.flatMap((l) => l.entry ? [{ kind: s.kind, entry: l.entry }] : []));
	}

	target(kind: string, down: boolean, name: string): string | undefined {
		for (const e of this.entries(kind)) {
			if (e.sign === (down ? "+" : "-") && e.name === name) return e.target;
			if (e.sign === "=" && (down ? e.target : e.name) === name) return down ? e.name : e.target;
		}
	}

	add(kind: string, entry: Entry) {
		let section = this.#sections.find((s) => s.kind === kind);
		if (!section) {
			section = { kind, header: KINDS[kind], lines: [] };
			const at = this.#sections.findIndex((s) => order.indexOf(s.kind) > order.indexOf(kind));
			this.#sections.splice(at < 0 ? this.#sections.length : at, 0, section);
		}
		const { lines } = section;
		let at = lines.findIndex((l) => l.entry && l.entry.name > entry.name);
		if (at < 0) at = lines.findLastIndex((l) => l.text) + 1;
		else while (at > 0 && !lines[at - 1].entry && lines[at - 1].text) at--;
		lines.splice(at, 0, { text: format(entry), entry });
	}

	fill(kind: string, entry: Entry, target: string) {
		for (const s of this.#sections) {
			for (const l of s.kind === kind ? s.lines : []) {
				if (l.entry !== entry) continue;
				entry.target = target;
				l.text = format({ ...entry, note: undefined });
			}
		}
	}

	toString(): string {
		const trimmed = (lines: string[]) => lines.join("\n").trimEnd();
		return [
			...(this.#head.length ? [trimmed(this.#head)] : []),
			...this.#sections.map((s) => trimmed([s.header, ...s.lines.map((l) => l.text)])),
		].join("\n\n") + "\n";
	}
}
