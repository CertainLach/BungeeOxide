import { mapping, read } from "./via-data.ts";

const SERVED: Record<string, string> = { "1.21": "1.21.1", "1.21.2": "1.21.3", "1.21.7": "1.21.8" };

export type Listed = { order: string[]; names(version: string, kind: string): string[] };

export function viaTargets(refs: string, registry: Listed): Map<string, string> {
	const targets = new Map<string, string>();
	const add = (kind: string, from: string, to: string, tag: unknown) => {
		const [a, b] = [registry.names(from, kind), registry.names(to, kind)];
		const { size, mappedSize } = tag as { size: number; mappedSize: number };
		if (a.length !== size || b.length !== mappedSize) return;
		mapping(tag as never).forEach((target, id) => {
			if (target >= 0) targets.set([kind, from, to, a[id]].join(" "), b[target]);
		});
	};
	const backwards = `${refs}/ViaBackwards/common/src/main/resources/assets/viabackwards/data`;
	for (const { name } of Deno.readDirSync(backwards)) {
		const newer = name.match(/^mappings-(.+)to(.+)\.nbt$/)?.[1];
		const at = newer ? registry.order.indexOf(SERVED[newer] ?? newer) : -1;
		if (at < 1) continue;
		const data = read(`${backwards}/${name}`);
		for (const kind of ["items", "entities", "particles", "sounds"]) {
			if (data[kind]) add(kind, registry.order[at], registry.order[at - 1], data[kind]);
		}
	}
	const rewind = read(`${refs}/ViaRewind/common/src/main/resources/assets/viarewind/data/mappings-1.9to1.8.nbt`);
	add("sounds", "1.9", "1.8", rewind.sounds);
	const java = Deno.readTextFileSync(
		`${refs}/ViaVersion/common/src/main/java/com/viaversion/viaversion/protocols/v1_8to1_9/data/SoundEffectMappings1_9.java`,
	);
	for (const [, older, newer] of java.matchAll(/^\s+[A-Z0-9_]+\("([^"]+)", "([^"]+)"/gm)) {
		const key = ["sounds", "1.8", "1.9", older].join(" ");
		if (!targets.has(key)) targets.set(key, newer);
	}
	return targets;
}
