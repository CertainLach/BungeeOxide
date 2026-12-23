import { Display } from "./display.ts";
import { Process } from "./process.ts";
import { COMPONENTS, TAGS } from "./components.ts";
import { mobs } from "./mobs.ts";
import { registry, since, summoned } from "./versions.ts";

export type Stage = "basic" | "blocks" | "items" | "components" | "entities" | "mobs" | "effects" | "play" | "death" | "worlds";
export const OLD_STAGES: Stage[] = ["basic"];
export const STAGES: Stage[] = ["blocks", "items", "components", "entities", "mobs", "effects", "play", "worlds", "death"];

const CAMEL = [
	"Creeper", "Skeleton", "Spider", "Giant", "Zombie", "Slime", "Ghast", "PigZombie", "Enderman", "CaveSpider", "Silverfish", "Blaze", "LavaSlime",
	"EnderDragon", "WitherBoss", "Bat", "Witch", "Pig", "Sheep", "Cow", "Chicken", "Squid", "Wolf", "MushroomCow", "SnowMan", "Ozelot", "VillagerGolem",
	"EntityHorse", "Villager", "Boat", "MinecartRideable", "MinecartChest", "MinecartFurnace", "MinecartTNT", "MinecartHopper", "MinecartSpawner",
	"MinecartCommandBlock", "EnderCrystal", "XPOrb", "Arrow", "Snowball", "ThrownEnderpearl", "ThrownExpBottle", "LeashKnot", "PrimedTnt", "FallingSand",
	"FireworksRocketEntity", "EyeOfEnderSignal",
];
const CAMEL_1_8 = ["Endermite", "Guardian", "Rabbit", "ArmorStand"];
const CAMEL_1_9 = ["Shulker", "AreaEffectCloud", "ShulkerBullet", "SpectralArrow"];

const OLD_ITEMS: Record<number, string> = { 1: "stone", 5: "planks", 17: "log", 35: "wool", 50: "torch", 54: "chest", 276: "diamond_sword", 383: "spawn_egg" };

const NOT_PLACED = /^(air|tnt|void_air|cave_air|(flowing_)?(water|lava)|kelp|kelp_plant|(tall_)?seagrass|(soul_)?fire|bubble_column|end_gateway|moving_piston|piston_extension)$/;
const NOT_SUMMONED = /^(player|fishing_bobber|lightning_bolt|marker|mob|monster|tnt|wither_skull|fireball|small_fireball|dragon_fireball|breeze_wind_charge|wind_charge)$/;

const RULES = [
	"doDaylightCycle", "doMobSpawning", "doWeatherCycle", "sendCommandFeedback", "announceAdvancements",
	"advance_time", "spawn_mobs", "advance_weather", "send_command_feedback", "show_advancement_messages",
];

const BLOCKS = { x: 200, y: 100, z: 200 };
const ENTITIES = { x: 200, y: 100, z: 320 };

export class Scenario {
	#syncs = 0;
	readonly problems: string[] = [];

	constructor(
		readonly version: string,
		readonly clientVersion: string,
		readonly player: string,
		readonly server: Process,
		readonly client: Process,
		readonly display: Display,
	) {}

	get #chatty() {
		return since(this.clientVersion, "1.7.2");
	}

	at = (version: string) => since(this.version, version);

	async run(...commands: string[]) {
		for (const command of commands) await this.server.write(command);
	}

	async ask(command: string, answer: RegExp) {
		const from = this.server.lines.length;
		await this.run(command);
		return await this.server.wait(answer, 20, from);
	}

	async sync(seconds = 60) {
		const word = `sync-${++this.#syncs}-end`;
		const from = this.client.lines.length;
		if (this.#chatty) {
			await this.run(`say ${word}`);
			await this.client.wait(new RegExp(word), seconds, from);
		} else {
			await this.ask(`say ${word}`, new RegExp(word));
			await this.display.settle();
		}
		if (this.client.over) throw new Error("the client exited");
	}

	async expect(what: string, command: string, answer: RegExp) {
		try {
			return await this.ask(command, answer);
		} catch {
			this.problems.push(`${what}: the server does not answer ${command} with ${answer}`);
		}
	}

	async block(what: string, x: number, y: number, z: number, name: string) {
		const legacy = !this.at("1.13");
		await this.expect(
			what,
			legacy ? `testforblock ${x} ${y} ${z} minecraft:${name}` : `execute if block ${x} ${y} ${z} minecraft:${name}`,
			legacy ? /Successfully found the block/ : /Test passed/,
		);
	}

	async position() {
		const m = await this.ask(`${this.at("1.13") ? `execute at ${this.player} run ` : ""}tp ${this.player} ~ ~ ~`, /[Tt]eleported .*?(-?[\d.]+),? (-?[\d.]+),? (-?[\d.]+)/);
		return m.slice(1, 4).map(Number);
	}

	async look(name: string) {
		await this.display.settle();
		return await this.display.shot(name);
	}

	fill(x: number, y: number, z: number, width: number, height: number, depth: number, block: string) {
		const out: string[] = [];
		for (let dx = 0; dx < width; dx += 32) {
			for (let dz = 0; dz < depth; dz += 32) {
				const [x1, z1] = [x + Math.min(dx + 32, width) - 1, z + Math.min(dz + 32, depth) - 1];
				out.push(`fill ${x + dx} ${y} ${z + dz} ${x1} ${y + height - 1} ${z1} minecraft:${block}`);
			}
		}
		return this.run(...out);
	}

	async platform({ x, y, z }: typeof BLOCKS, width: number, depth: number) {
		await this.fill(x, y, z, width, 24, depth, "air");
		await this.fill(x, y - 1, z, width, 1, depth, "stone");
	}

	async basic() {
		const p = this.player;
		await this.run(...this.at("1.3") ? [`gamemode 1 ${p}`] : [`gamemode ${p} 1`], ...[1, 5, 17, 35, 50, 54, 276, 383].map((id) => `give ${p} ${this.at("1.7") ? `minecraft:${OLD_ITEMS[id]}` : id} 5`));
		await this.sync();
		await this.look("items");
		const said = this.server.lines.length;
		await this.display.type(`hello from ${this.clientVersion}`);
		await this.server.wait(new RegExp(`${p}> hello from ${this.clientVersion}`), 15, said).catch((e) => this.problems.push(`chat: ${e.message}`));
		await this.display.click(3);
		await this.display.hold("w", 2000);
		await this.sync();
		await this.look("walked");
		await this.display.input("key", "e", "sleep", "0.5");
		await this.look("inventory");
		await this.display.input("key", "e");
		await this.run(this.at("1.3") ? `gamemode 0 ${p}` : `gamemode ${p} 0`, "time set 14000");
		await this.sync();
		await this.look("night");
	}

	async setup() {
		const p = this.player;
		if (!this.at("1.8")) {
			await this.run(`op ${p}`, "time set 6000");
			await this.sync();
			await this.look("joined");
			return;
		}
		await this.run(`op ${p}`, `gamemode ${this.at("1.13") ? "creative" : "1"} ${p}`);
		for (const rule of RULES) await this.run(`gamerule ${rule} false`);
		await this.run("time set 6000", "weather clear");
		await this.run(`tp ${p} 216.5 101 216.5 0 45`);
		await this.sync();
		await this.platform(BLOCKS, 64, 96);
		await this.sync();
		await this.look("joined");
	}

	async blocks() {
		const p = this.player;
		const names = registry(this.version, "block").filter((n) => !NOT_PLACED.test(n));
		names.forEach((name, i) => this.run(`setblock ${BLOCKS.x + (i % 32) * 2} ${BLOCKS.y} ${BLOCKS.z + 8 + Math.floor(i / 32) * 2} minecraft:${name}${/coral|sea_pickle|conduit/.test(name) && !name.endsWith("_block") ? "[waterlogged=false]" : ""}`));
		for (const [name, x, y, z, yaw, pitch] of [["far", 232, 125, 196, 0, 50], ["near", 210, 104, 206, -35, 35], ["mid", 245, 106, 220, 20, 35]] as const) {
			await this.run(`setblock ${x} ${y - 1} ${z} minecraft:glass`, `tp ${p} ${x}.5 ${y} ${z}.5 ${yaw} ${pitch}`);
			await this.sync();
			await this.look(`blocks-${name}`);
		}
	}

	async items() {
		const names = registry(this.version, "item").filter((n) => n !== "air");
		const pages = Math.ceil(names.length / 36);
		for (let page = 0; page < pages; page++) {
			await this.run(`clear ${this.player}`, ...names.slice(page * 36, page * 36 + 36).map((name) => `give ${this.player} minecraft:${name} 1`));
			await this.sync();
			if (page % Math.ceil(pages / 4) === 0) await this.inventory(`items-${page}`);
		}
		await this.run(`clear ${this.player}`);
	}

	async components() {
		const items = this.at("1.21.5") ? COMPONENTS : this.at("1.13") && !this.at("1.20.5") ? TAGS : [];
		for (let i = 0; i < items.length; i += 36) {
			await this.run(`clear ${this.player}`, ...items.slice(i, i + 36).map((item) => `give ${this.player} minecraft:${item}`));
			await this.sync();
			await this.inventory(`components-${i}`);
		}
		await this.run(`clear ${this.player}`);
		await this.sync();
	}

	async inventory(name: string) {
		await this.run(`gamemode ${this.at("1.13") ? "survival" : "0"} ${this.player}`);
		await this.sync();
		await this.display.input("key", "e", "sleep", "0.3", "mousemove", "285", "260", "sleep", "0.3");
		await this.look(name);
		await this.display.input("key", "e");
		await this.run(`gamemode ${this.at("1.13") ? "creative" : "1"} ${this.player}`);
	}

	async entities() {
		const p = this.player;
		const names = this.at("1.11")
			? registry(this.version, "entity_type").filter((n) => !NOT_SUMMONED.test(n))
			: [...CAMEL, ...this.at("1.8") ? CAMEL_1_8 : [], ...this.at("1.9") ? CAMEL_1_9 : []];
		await this.run(`setblock 226 108 312 minecraft:glass`, `tp ${p} 226.5 109 312.5 0 35`);
		await this.sync();
		await this.platform(ENTITIES, 56, 56);
		for (let i = 0; i < names.length; i++) {
			const [x, z] = [ENTITIES.x + 2 + (i % 13) * 4, ENTITIES.z + 2 + Math.floor(i / 13) * 4];
			await this.run(`summon ${this.at("1.11") ? `minecraft:${summoned(this.version, names[i])}` : names[i]} ${x} ${ENTITIES.y + 0.5} ${z} {NoAI:1b,Silent:1b,PersistenceRequired:1b,Fuse:30000}`);
		}
		await this.sync();
		await this.look("entities");
		await this.run("setblock 214 101 316 minecraft:glass", `tp ${p} 214.5 102 316.5 0 20`);
		await this.sync();
		await this.look("entities-near");
		const all = this.at("1.13") ? "@e[type=!minecraft:player]" : this.at("1.11") ? "@e[type=!player]" : "@e[type=!Player]";
		await this.run(this.at("1.13") ? `effect give ${all} minecraft:glowing 5` : `effect ${all} minecraft:invisibility 1`, `tp ${all} ~ ~0.2 ~ 90 0`);
		if (this.at("1.13")) await this.run(`execute as ${all} at @s run tp @s ~ ~ ~1 90 0`);
		await this.sync();
		await this.run(`kill ${all}`);
		await this.sync();
		await this.run(`kill ${all}`);
		await this.sync();
	}

	async mobs() {
		const p = this.player;
		const states = mobs(this.version);
		await this.run("time set 6000", "setblock 226 108 312 minecraft:glass", `tp ${p} 226.5 109 312.5 0 35`);
		await this.sync();
		await this.platform(ENTITIES, 56, 56);
		for (const [i, [name, nbt]] of states.entries()) {
			const [x, z] = [ENTITIES.x + 2 + (i % 18) * 3, ENTITIES.z + 2 + Math.floor(i / 18) * 3];
			await this.run(`summon ${this.at("1.11") ? "minecraft:" : ""}${name} ${x} ${ENTITIES.y + 0.5} ${z} {NoAI:1b,Silent:1b,PersistenceRequired:1b${nbt && `,${nbt}`}}`);
		}
		await this.sync();
		await this.look("mobs");
		const all = this.at("1.13") ? "@e[type=!minecraft:player]" : this.at("1.11") ? "@e[type=!player]" : "@e[type=!Player]";
		if (this.at("1.13")) {
			for (const nbt of ["Fire:200s,Glowing:1b", "Age:-24000,IsBaby:1b", "Age:0,IsBaby:0b", "NoAI:0b", "NoAI:1b,CustomNameVisible:0b,Invisible:1b"]) {
				await this.run(`execute as ${all} run data merge entity @s {${nbt}}`);
				await this.sync();
			}
		} else {
			for (const nbt of ["Fire:200s", "Age:-24000,IsBaby:1b", "Age:0,IsBaby:0b", "NoAI:0b", "NoAI:1b,CustomNameVisible:0b"]) {
				await this.run(`entitydata ${all} {${nbt}}`);
				await this.sync();
			}
		}
		await this.look("mobs-changed");
		await this.run(`kill ${all}`);
		await this.sync();
		await this.run(`kill ${all}`);
		await this.sync();
	}

	async effects() {
		const p = this.player;
		const flat = this.at("1.13");
		const effects = registry(this.version, "mob_effect");
		await this.run(...effects.map((e) => flat ? `effect give ${p} minecraft:${e} 30 1` : `effect ${p} minecraft:${e} 30 1`));
		await this.sync();
		await this.look("effects");
		await this.run(flat ? `effect clear ${p}` : `effect ${p} clear`);
		const text = this.at("1.21.5") ? `{text:"title",color:"gold"}` : `{"text":"title","color":"gold"}`;
		await this.run(`title ${p} times 5 400 5`, `title ${p} subtitle ${text}`, `title ${p} title ${text}`, `title ${p} actionbar ${text}`);
		await this.run(this.at("1.21.5")
			? `tellraw ${p} [{text:"hover ",hover_event:{action:"show_text",value:"h"},click_event:{action:"run_command",command:"/help"}},{translate:"block.minecraft.stone"},{keybind:"key.jump"}]`
			: `tellraw ${p} ["",{"text":"hover ","hoverEvent":{"action":"show_text","value":"h"},"clickEvent":{"action":"run_command","value":"/help"}},{"translate":"death.attack.generic","with":["x"]}]`);
		await this.run(flat ? "scoreboard objectives add points dummy" : "scoreboard objectives add points dummy Points");
		await this.run("scoreboard objectives setdisplay sidebar points", `scoreboard players set ${p} points 5`, "scoreboard players set other points 7");
		await this.run(...flat
			? ["team add reds", "team modify reds color red", `team join reds ${p}`, "bossbar add e2e:bar \"Bar\"", `bossbar set e2e:bar players ${p}`, "bossbar set e2e:bar value 40"]
			: ["scoreboard teams add reds", "scoreboard teams option reds color red", `scoreboard teams join reds ${p}`]);
		await this.run(flat ? `experience add ${p} 50 levels` : `xp 50L ${p}`, `playsound ${this.at("1.9") ? "minecraft:entity.pig.ambient master" : "mob.pig.say"} ${p}`);
		await this.run("weather thunder", "worldborder set 2000", "worldborder set 1900 10", "difficulty hard", `spawnpoint ${p} 216 100 216`);
		const particles = registry(this.version, "particle_type");
		if (flat) await this.run(...particles.map((name) => `particle minecraft:${name} 216 102 330 1 1 1 0 3 force`));
		await this.sync();
		await this.look("titles");
		await this.run("weather clear", "difficulty easy", "worldborder set 59999968", `title ${p} clear`);
		await this.run(flat ? "bossbar remove e2e:bar" : `title ${p} reset`, "scoreboard objectives remove points", flat ? "team remove reds" : "scoreboard teams remove reds");
		await this.sync();
	}

	async play() {
		const p = this.player;
		const creative = `gamemode ${this.at("1.13") ? "creative" : "1"} ${p}`;
		await this.run(creative, `clear ${p}`);
		await this.fill(210, 100, 290, 16, 6, 16, "air");
		await this.fill(210, 99, 290, 16, 1, 16, "stone");
		await this.run(`tp ${p} 216.5 100 296.5 0 60`, `give ${p} minecraft:dirt 64`);
		await this.sync();
		await this.display.settle();
		const said = this.server.lines.length;
		await this.display.type(`hello from ${this.clientVersion}`);
		await this.server.wait(new RegExp(`${p}> hello from ${this.clientVersion}`), 15, said).catch((e) => this.problems.push(`chat: ${e.message}`));
		await this.display.click(3);
		await this.sync();
		await this.look("placed");
		const placed = await this.expect("place", this.at("1.13") ? "execute if blocks 215 100 296 218 100 299 215 101 296 all" : "testforblock 216 100 297 minecraft:dirt", /Test failed|Successfully found|No blocks|Test passed/);
		await this.block("place", 216, 100, 297, "dirt");
		if (placed) {
			await this.display.click(1);
			await this.sync();
			await this.block("break", 216, 100, 297, "air");
		}
		const typed = this.server.lines.length;
		await this.display.input("key", "t", "sleep", "0.4", "type", "--delay", "40", "/gamemo");
		await this.display.input("key", "Tab", "sleep", "0.8");
		await this.display.shot("completion");
		await this.display.input("key", "--repeat", "20", "--delay", "30", "BackSpace", "type", "--delay", "40", "/me waves");
		await this.display.input("sleep", "0.2", "key", "Return");
		await this.server.wait(new RegExp(`\\* ${p} waves`), 15, typed).catch((e) => this.problems.push(`command: ${e.message}`));
		await this.run(creative, `setblock 216 100 298 minecraft:chest`, `tp ${p} 216.5 100 296.5 0 40`);
		await this.run(this.at("1.17") ? "item replace block 216 100 298 container.0 with minecraft:diamond 5" : `replaceitem block 216 100 298 ${this.at("1.13") ? "" : "slot."}container.0 minecraft:diamond 5`);
		await this.sync();
		await this.display.settle();
		await this.display.click(3);
		await this.sync();
		await this.look("chest");
		await this.display.input("key", "Escape");
		await this.run(`tp ${p} 216.5 100 292.5 0 0`, "setblock 216 100 298 minecraft:air");
		await this.sync();
		const before = await this.position();
		await this.sync();
		await this.display.hold("w", 1500);
		const after = await this.position();
		if (after[2] - before[2] < 2) this.problems.push(`walk: ${before} -> ${after}`);
		await this.display.hold("space", 400);
		await this.sync();
	}

	async respawn() {
		await this.display.settle();
		for (let i = 0; i < 3; i++) await this.display.click(1, [427, 284]);
		await this.sync();
	}

	async worlds() {
		const p = this.player;
		const legacy: Record<string, string[]> = {
			the_nether: [`tp ${p} 216.5 100 296.5 0 0`, "setblock 216 100 296 minecraft:portal"],
			the_end: [`tp ${p} 216.5 100 296.5 0 0`, "setblock 216 100 296 minecraft:end_portal"],
			overworld: [`kill ${p}`],
		};
		for (const world of ["the_nether", "overworld", "the_end", "overworld"]) {
			if (this.at("1.13")) {
				const there = `execute in ${this.at("1.13.1") ? "minecraft:" : ""}${world} run`;
				await this.run(`${there} tp ${p} 100.5 90 100.5 0 0`);
				await this.sync();
				await this.run(`${there} fill 98 90 98 103 93 110 minecraft:air`, `${there} fill 98 89 98 103 89 103 minecraft:glass`, `${there} tp ${p} 100.5 90 100.5 0 0`);
			} else {
				await this.run(...legacy[world]);
				await this.sync();
				if (world === "overworld") await this.respawn();
				else await this.client.wait(/$/, 1).catch(() => {});
			}
			await this.sync();
			await this.look(`world-${world}`);
			if (!this.at("1.13")) await this.run("setblock 216 100 296 minecraft:air");
			await this.sync();
		}
	}

	async death() {
		const p = this.player;
		await this.run("difficulty peaceful", `gamemode ${this.at("1.13") ? "survival" : "0"} ${p}`, `give ${p} minecraft:stone 3`, `tp ${p} 216.5 100 216.5 0 0`);
		await this.sync();
		await this.run(`kill ${p}`);
		await this.sync();
		await this.display.settle();
		await this.display.shot("death");
		await this.respawn();
		await this.run(`tp ${p} 216.5 120 292.5 0 0`);
		await this.sync();
		await this.run("fill 214 100 291 218 100 300 minecraft:stone", "fill 214 101 291 218 103 300 minecraft:air");
		await this.run(`gamemode ${this.at("1.13") ? "creative" : "1"} ${p}`, `tp ${p} 216.5 101 292.5 0 0`);
		await this.sync();
		await this.look("respawned");
		const before = await this.position();
		await this.sync();
		let after = before;
		for (let tries = 0; tries < 3 && after[2] - before[2] < 1; tries++) {
			await this.display.hold("w", 1000);
			after = await this.position();
		}
		if (after[2] - before[2] < 1) this.problems.push(`walk after death: ${before} -> ${after}`);
	}
}
