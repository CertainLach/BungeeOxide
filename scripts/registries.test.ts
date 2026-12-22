import { Conversion } from "./registry-conversion.ts";
import { blockEntries, parseLists, withList } from "./registry-lists.ts";
import { Migration } from "./registry-migration.ts";
import { compareStates } from "./registry-states.ts";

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

const LISTS = `registry(item) => [
	air,
	stone,
	256,
	"record.13",
];

registry(block) => [
	air,
];

registry(block_entity, metadata: true) => [
	stone(metadata: [0, 1]),
];
`;

Deno.test("registry lists are replaced one by one", () => {
	const names = parseLists(LISTS);
	equal([...names].map(([k, v]) => [k, v && [...v.keys()]]), [["item", ["air", "stone", "record.13"]], ["block", ["air"]], ["block_entity", undefined]]);
	equal(withList(LISTS, "item", [[256, "record.13"], [0, "air"], [1, "stone"]]), LISTS);
	const effects = withList(LISTS, "mob_effect", [[1, "speed"]]);
	equal(effects, LISTS + "\nregistry(mob_effect) => [\n	1,\n	speed,\n];\n");
	equal(
		withList(effects.replace(LISTS + "\n", ""), "item", [[0, "air"]]),
		"registry(item) => [\n	air,\n];\n\nregistry(mob_effect) => [\n	1,\n	speed,\n];\n",
	);
});

const RULES = `updated(packet) {
	added(field, down: drop);
};

registry(item) {
	// no better match
	added(ice_ball,   down: snowball); // thrown
	renamed(grass, to: short_grass);
	converted(lamp, up: (a: b));
};

// checked by hand
registry(sound_event) {
	removed(intentionally_empty, up: drop);
};
`;

Deno.test("registry rules keep comments and hand edits", () => {
	const m = new Migration(RULES);
	equal(m.rules("item").map((r) => r.entry?.name), ["ice_ball", "grass", "lamp"]);
	m.add("item", "added", "ice");
	m.add("item", "added", "blue_shelf");
	m.add("item", "removed", "zinc");
	m.add("sound_event", "added", "music.ice");
	m.add("entity_type", "added", "cushion");
	m.add("enchantment", "added", "mending");
	equal(
		m.text,
		RULES
			.replace("	// no better", '	added(blue_shelf, down: "?");\n	added(ice, down: "?");\n	// no better')
			.replace("	renamed(", '	removed(zinc, up: "?");\n	renamed(')
			.replace("// checked", 'registry(entity_type) {\n	added(cushion, down: "?");\n};\n\n// checked')
			.replace("	removed(int", '	added("music.ice", down: "?");\n	removed(int') +
			'\nregistry(enchantment) {\n	added(mending, down: "?");\n};\n',
	);
	const before = m.text;
	m.fill(m.rules("sound_event")[0], "music.snow");
	equal(m.text, before.replace('"music.ice", down: "?"', '"music.ice", down: "music.snow"'));
	equal(m.target("item", "down", "short_grass"), { name: "grass", values: [] });
	equal(m.target("item", "up", "grass"), { name: "short_grass", values: [] });
	equal(m.target("item", "up", "ice_ball"), undefined);
});

Deno.test("block lists carry properties and refuse gaps in the states", () => {
	const air = { id: 0, name: "air", first: 0, last: 0, fallback: 0, properties: [] };
	const lamp = { id: 1, name: "lamp", first: 1, last: 4, fallback: 3, properties: [["lit", ["true", "false"]], ["level", ["1", "2"]]] as [string, string[]][] };
	equal(
		withList("", "block", blockEntries("1", [air, lamp])),
		"registry(block) => [\n	air,\n	lamp(lit: [true, false], level: [1, 2], default: (lit: false)),\n];\n",
	);
	for (const wrong of [{ ...lamp, first: 2, last: 5 }, { ...lamp, last: 5 }, { ...lamp, id: 2 }, { ...lamp, fallback: 5 }]) {
		let error = "";
		try {
			blockEntries("1", [air, wrong]);
		} catch (e) {
			error = String(e);
		}
		equal(error.includes("lamp"), true);
	}
});

const BLOCKS = `registry(block) {
	added(tub, down: cauldron(level: 1));
	added(stone(metadata: 1..6), down: leaves(metadata: ./metadata / 4 * 4));
	converted(cauldron(level: 2), up: tub);
	converted(cauldron(level: 9), up: tub);
	converted(east, up: (true: low), down: (low: true, up: "?", gone: true));
};
`;

Deno.test("lost property values need a rule", () => {
	const list = (text: string) => parseLists(`registry(block) => [\n${text}\n];\n`).get("block")!;
	const old = list("wall(east: [true, false], north: [true, false]), cauldron(level: [0, 1, 2, 3])");
	const now = list("wall(east: [none, low, up], north: [none, low]), cauldron(level: [0, 1]), tub");
	const m = new Migration(BLOCKS);
	const add = (side: "up" | "down") => {
		const { missing, problems } = side === "up" ? compareStates(m, "block", side, old, now) : compareStates(m, "block", side, now, old);
		for (const { entry, property, value } of missing) m.convert("block", side, entry, property, value);
		return [...problems];
	};
	equal(add("up"), ["converted(cauldron(level: 9), up) matches no state"]);
	equal(add("down"), ["converted(east, down): gone is not needed"]);
	equal(
		m.text,
		BLOCKS
			.replace("(true: low)", '(true: low, false: "?")')
			.replace("gone: true)", 'gone: true, none: "?")')
			.replace("	converted(cauldron(level: 9)", '	converted(cauldron(level: 3), up: "?");\n	converted(cauldron(level: 9)')
			.replace(/};\n$/, '	converted(north, up: (true: "?", false: "?"), down: (none: "?", low: "?"));\n};\n'),
	);
});

Deno.test("server reports become registry data", async () => {
	const dir = await Deno.makeTempDir();
	const [reports, data, lists] = [`${dir}/reports`, `${dir}/data`, `${dir}/registries`];
	for (const d of [reports, lists, `${data}/1`, `${dir}/src/registry`]) await Deno.mkdir(d, { recursive: true });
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
		args: ["run", `--allow-read=${dir}`, `--allow-write=${dir}`, script, reports, "2", data, lists, "200"],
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
	const list = parseLists(await Deno.readTextFile(`${lists}/2.pds`));
	equal([...list.keys()], ["block", "item", "mob_effect", "entity_type", "particle_type", "sound_event"]);
	equal([...list.get("entity_type")!.keys()], ["cushion", "pig"]);
	equal([...list.get("mob_effect")!.keys()], ["speed", "night_vision"]);
	equal([...list.get("block")!.get("lamp")!], [["lit", ["true", "false"]], ["level", ["1", "2"]]]);
	const folders = (await read("versions.tsv")).trim().split("\n").filter((l) => l.startsWith("2\t"));
	equal(folders.map((l) => l.split("\t")[2]), ["2", "2", "2", "1", "1", "2", "1", "1", "1"]);
	await Deno.remove(dir, { recursive: true });
});
