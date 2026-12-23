import { registry, since, summoned } from "./versions.ts";

const RENAMED: Record<string, string> = { zombie_pigman: "zombified_piglin", boat: "oak_boat" };
const OWNER = "069a79f4-44e9-4726-a5be-fca90e38aaf5";
const OWNER_INTS = "[I;110787060,1156138790,-1514210135,238594805]";

const FAMILIES: [name: string, states: string[]][] = [
	["sheep", ["Color:0b", "Color:5b,Age:-24000", "Color:14b,Sheared:1b", "Color:15b"]],
	["pig", ["Saddle:1b", "Age:-24000"]],
	["cow", ["Age:-24000"]],
	["mooshroom", ["Type:\"brown\"", "Age:-24000"]],
	["chicken", ["Age:-24000"]],
	["wolf", ["OWNER,CollarColor:3b", "OWNER,CollarColor:14b,Sitting:1b", "Angry:1b,AngerTime:600", "Age:-24000"]],
	["ocelot", ["CatType:1", "CatType:3,OWNER", "Age:-24000"]],
	["cat", ["CatType:4,variant:\"minecraft:siamese\"", "OWNER,CollarColor:11b,Sitting:1b", "Age:-24000"]],
	["parrot", ["Variant:2", "Variant:4,OWNER"]],
	["rabbit", ["RabbitType:3", "RabbitType:99", "Age:-24000"]],
	["horse", ["Tame:1b,Variant:257,SaddleItem:SADDLE", "Tame:1b,Variant:6,ArmorItem:ARMOR", "Variant:770,Age:-24000", "Type:1,ChestedHorse:1b,Tame:1b", "Type:3", "EatingHaystack:1b"]],
	["donkey", ["ChestedHorse:1b,Tame:1b", "Age:-24000"]],
	["mule", ["ChestedHorse:1b,Tame:1b,SaddleItem:SADDLE"]],
	["zombie_horse", ["Tame:1b"]],
	["skeleton_horse", ["Tame:1b,SaddleItem:SADDLE"]],
	["llama", ["Variant:1,Strength:5,Tame:1b,DecorItem:CARPET", "Variant:3,ChestedHorse:1b,Tame:1b", "Age:-24000"]],
	["trader_llama", ["Variant:2"]],
	["camel", ["Tame:1b,SaddleItem:SADDLE", "Age:-24000", "LastPoseTick:-50L"]],
	["villager", ["Profession:0", "Profession:1", "Profession:3", "Profession:4,Age:-24000", "VillagerData:{profession:\"minecraft:librarian\",level:3,type:\"minecraft:desert\"}", "VillagerData:{profession:\"minecraft:mason\",level:5,type:\"minecraft:snow\"},Age:-24000"]],
	["wandering_trader", [""]],
	["zombie_villager", ["Profession:2", "Profession:3,IsBaby:1b", "ConversionTime:2000", "VillagerData:{profession:\"minecraft:farmer\",level:1,type:\"minecraft:taiga\"},IsBaby:1b"]],
	["zombie", ["IsBaby:1b", "IsVillager:1b", "IsVillager:1b,VillagerProfession:2,IsBaby:1b", "ZombieType:6", "CanBreakDoors:1b", "DrownedConversionTime:200"]],
	["husk", ["IsBaby:1b"]],
	["drowned", ["IsBaby:1b"]],
	["zombie_pigman", ["IsBaby:1b", "Anger:400s,AngerTime:400"]],
	["piglin", ["IsBaby:1b", "IsImmuneToZombification:1b"]],
	["piglin_brute", ["IsImmuneToZombification:1b"]],
	["hoglin", ["Age:-24000", "IsImmuneToZombification:1b"]],
	["zoglin", ["IsBaby:1b"]],
	["strider", ["Saddle:1b", "Age:-24000"]],
	["skeleton", ["SkeletonType:1", "SkeletonType:2", "StrayConversionTime:300"]],
	["bogged", ["sheared:1b"]],
	["creeper", ["powered:1b", "Fuse:200s,ignited:1b"]],
	["slime", ["Size:0", "Size:3"]],
	["magma_cube", ["Size:0", "Size:3"]],
	["phantom", ["Size:4", "size:4"]],
	["enderman", ["carried:1s,carriedData:3s", "carriedBlockState:{Name:\"minecraft:tnt\"}"]],
	["guardian", ["Elder:1b"]],
	["snow_golem", ["Pumpkin:0b", "Pumpkin:1b"]],
	["shulker", ["Color:5b,Peek:30b", "Color:16b", "AttachFace:3b"]],
	["evoker", ["SpellTicks:40"]],
	["vex", ["life_ticks:4000"]],
	["polar_bear", ["Age:-24000"]],
	["pufferfish", ["PuffState:2"]],
	["tropical_fish", ["Variant:67108865", "Variant:117506305"]],
	["salmon", ["type:\"large\"", "type:\"small\""]],
	["turtle", ["HasEgg:1b,has_egg:1b", "Age:-24000"]],
	["fox", ["Type:\"snow\"", "Sitting:1b,Crouching:1b", "Sleeping:1b,Age:-24000"]],
	["panda", ["MainGene:\"playful\",HiddenGene:\"lazy\"", "MainGene:\"brown\",HiddenGene:\"brown\",Age:-24000"]],
	["bee", ["HasNectar:1b", "HasStung:1b,AngerTime:500", "Age:-24000"]],
	["axolotl", ["Variant:4", "Variant:1,Age:-24000"]],
	["goat", ["IsScreamingGoat:1b", "HasLeftHorn:0b,HasRightHorn:0b"]],
	["frog", ["variant:\"minecraft:cold\""]],
	["tadpole", ["AgeLocked:1b"]],
	["sniffer", ["Age:-24000"]],
	["armadillo", ["state:\"scared\"", "Age:-24000"]],
	["pillager", ["CustomName:NAME"]],
	["wither", ["Invul:100"]],
	["copper_golem", ["weather_state:\"oxidized\""]],
	["nautilus", ["Age:-24000"]],
	["zombie_nautilus", [""]],
	["happy_ghast", ["Age:-24000"]],
	["creaking", [""]],
	["mannequin", ["immovable:1b"]],
	["sulfur_cube", ["Size:2"]],
	["armor_stand", ["Small:1b,ShowArms:1b,NoBasePlate:1b", "Marker:1b", "Pose:{Head:[10f,20f,30f],LeftArm:[40f,0f,0f],Body:[0f,45f,0f]}"]],
	["item", ["Item:STONE"]],
	["arrow", ["crit:1b", "Color:255", "PierceLevel:2b"]],
	["trident", [""]],
	["boat", ["Type:\"birch\"", "Type:\"dark_oak\""]],
	["cherry_chest_boat", [""]],
	["bamboo_raft", [""]],
	["minecart", ["CustomDisplayTile:1,DisplayTile:\"minecraft:tnt\",DisplayData:0,DisplayOffset:8", "CustomDisplayTile:1b,DisplayState:{Name:\"minecraft:tnt\"},DisplayOffset:8"]],
	["command_block_minecart", ["Command:\"say hi\""]],
	["falling_block", ["Time:-30000,NoGravity:1b,Block:\"minecraft:gravel\"", "Time:1,NoGravity:1b,BlockState:{Name:\"minecraft:gravel\"}"]],
	["firework_rocket", ["LifeTime:200"]],
	["area_effect_cloud", ["Duration:2000,Radius:2f,Color:16711680", "Duration:2000,Radius:1f,Particle:\"flame\""]],
	["end_crystal", ["ShowBottom:0b,BeamTarget:{X:200,Y:100,Z:320}"]],
	["block_display", ["block_state:{Name:\"minecraft:stone\"}"]],
	["item_display", ["item:STONE,billboard:\"center\""]],
	["text_display", ["text:TEXT,background:-16711936"]],
	["interaction", ["width:2f,height:2f"]],
	["cushion", [""]],
];

export function mobs(version: string): [name: string, nbt: string][] {
	const at = (v: string) => since(version, v);
	const known = new Set([...registry(version, "entity_type"), ...registry(version, "object")]);
	const item = (name: string) => at("1.20.5") ? `{id:"minecraft:${name}",count:1}` : `{id:"minecraft:${name}",Count:1b}`;
	const text = (word: string) => at("1.21.5") ? `{text:"${word}"}` : at("1.13") ? `'{"text":"${word}"}'` : `"${word}"`;
	const armor = at("1.13") ? "diamond_horse_armor" : "golden_horse_armor";
	const owner = at("1.16") ? `Owner:${OWNER_INTS}` : `OwnerUUID:"${OWNER}"`;
	const out: [string, string][] = [];
	for (const [family, states] of FAMILIES) {
		const name = [family, RENAMED[family]].find((n) => known.has(n));
		if (!name) continue;
		for (const [i, state] of states.entries()) {
			const nbt = state
				.replaceAll("OWNER", owner).replaceAll("SADDLE", item("saddle")).replaceAll("ARMOR", item(armor))
				.replaceAll("CARPET", item(at("1.13") ? "red_carpet" : "carpet")).replaceAll("STONE", item("stone")).replaceAll("TEXT", text("text")).replaceAll("NAME", text("pillager"));
			const named = i === 0 && !nbt.includes("CustomName") ? `CustomName:${text(family)},CustomNameVisible:1b` : "";
			out.push([summoned(version, name), [nbt, named].filter((s) => s).join(",")]);
		}
	}
	return out;
}
