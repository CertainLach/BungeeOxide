import { Conversion } from "./registry-conversion.ts";

function equal(a: unknown, b: unknown) {
	const [x, y] = [JSON.stringify(a), JSON.stringify(b)];
	if (x !== y) throw new Error(`${x}\nis not\n${y}`);
}

const TEXT = `# checked by hand

item
	= grass -> short_grass
	# no better match
	+ ice_ball   ->  snowball # thrown

sound_event
	- intentionally_empty -> none
`;

Deno.test("conversions keep comments and hand edits", () => {
	const c = new Conversion(TEXT);
	equal(c.toString(), TEXT);
	c.add("items", { sign: "+", name: "blue_shelf", target: "?", note: "oak_shelf, blue_wool" });
	c.add("items", { sign: "+", name: "ice", target: "?" });
	c.add("blocks", { sign: "+", name: "icicle", target: "?" });
	equal(
		c.toString(),
		TEXT.replace("item\n", "block\n	+ icicle -> ?\n\nitem\n	+ blue_shelf -> ? # oak_shelf, blue_wool\n")
			.replace("	# no better match", "	+ ice -> ?\n	# no better match"),
	);
	const open = c.entries("items").find((e) => e.name === "blue_shelf")!;
	c.fill("items", open, "oak_shelf");
	equal(c.toString().includes("	+ blue_shelf -> oak_shelf\n"), true);
	equal(c.target("items", true, "short_grass"), "grass");
	equal(c.target("items", false, "grass"), "short_grass");
	equal(c.target("items", false, "ice_ball"), undefined);
});

Deno.test("server reports become registry data", async () => {
	const dir = await Deno.makeTempDir();
	const [reports, data] = [`${dir}/reports`, `${dir}/data`];
	for (const d of [reports, `${data}/1`, `${dir}/src/registry`]) await Deno.mkdir(d, { recursive: true });
	const write = (path: string, text: string) => Deno.writeTextFile(`${dir}/${path}`, text);
	const kinds = ["blocks", "items", "entities", "particles", "biomes", "effects", "enchantments", "sounds", "loginPacket"];
	await write("data/versions.tsv", kinds.map((k) => `1\t${k}\t1\n`).join(""));
	await write("data/data-versions.tsv", "1\t100\n");
	for (const f of ["aliases.tsv", "fixed-until.tsv", "legacy.txt"]) await write(`data/${f}`, "");
	await write("data/1/blocks.txt", "0 air 0 0\n");
	await write("data/1/items.txt", "0 air\n");
	await write("data/1/entities.txt", "0 pig animal shared_flags baby\n");
	await write("data/1/particles.txt", "0 flame\n");
	await write("data/1/effects.txt", "0 Speed\n");
	await write("data/1/sounds.txt", "0 entity.pig.ambient\n");
	const entries = (...names: string[]) => ({
		entries: Object.fromEntries(names.map((n, protocol_id) => [`minecraft:${n}`, { protocol_id }])),
	});
	await write("reports/registries.json", JSON.stringify({
		"minecraft:block": entries("air", "lamp"),
		"minecraft:item": entries("air", "lamp"),
		"minecraft:entity_type": entries("cushion", "pig"),
		"minecraft:particle_type": entries("flame"),
		"minecraft:mob_effect": entries("speed", "night_vision"),
		"minecraft:sound_event": entries("entity.pig.ambient"),
	}));
	const states = ["true", "false"].flatMap((lit) => ["1", "2"].map((level) => ({ lit, level })));
	await write("reports/blocks.json", JSON.stringify({
		"minecraft:air": { states: [{ id: 0, default: true }] },
		"minecraft:lamp": {
			properties: { lit: ["true", "false"], level: ["1", "2"] },
			states: states.map((properties, i) => ({ id: i + 1, properties, ...(i === 2 ? { default: true } : {}) })),
		},
	}));
	const script = new URL("./server-reports.ts", import.meta.url).pathname;
	const { success, stdout, stderr } = await new Deno.Command(Deno.execPath(), {
		args: ["run", `--allow-read=${dir}`, `--allow-write=${dir}`, script, reports, "2", data, "200"],
	}).output();
	const [out, err] = [stdout, stderr].map((b) => new TextDecoder().decode(b));
	if (!success) throw new Error(err);
	equal(out.includes("metadata keys of cushion"), true);
	equal(out.includes("loginPacket: 2 uses the file of 1"), true);
	const read = (path: string) => Deno.readTextFile(`${data}/${path}`);
	equal(await read("2/blocks.txt"), "0 air 0 0\n1 lamp 1 3 lit=true,false level=1,2\n");
	equal(await read("2/entities.txt"), "0 cushion -\n1 pig animal shared_flags baby\n");
	equal(await read("2/effects.txt"), "0 Speed\n1 NightVision\n");
	equal(await read("data-versions.tsv"), "1\t100\n2\t200\n");
	const folders = (await read("versions.tsv")).trim().split("\n").filter((l) => l.startsWith("2\t"));
	equal(folders.map((l) => l.split("\t")[2]), ["2", "2", "2", "1", "1", "2", "1", "1", "1"]);
	await Deno.remove(dir, { recursive: true });
});
