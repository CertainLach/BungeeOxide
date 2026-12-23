type Names = Record<string, string>;

export const RELEASES: Names = { "1.0.1": "1.0", "1.7": "1.7.10", "1.10": "1.10.2", "1.11": "1.11.2" };

export const ENTITIES: Names = {
	XPOrb: "experience_orb",
	MinecartChest: "chest_minecart",
	MinecartFurnace: "furnace_minecart",
	MinecartTNT: "tnt_minecart",
	MinecartHopper: "hopper_minecart",
	MinecartSpawner: "spawner_minecart",
	MinecartCommandBlock: "command_block_minecart",
	agable_mob: "ageable_mob",
	fishing_hook: "fishing_bobber",
};

export const UNLISTED: Names = {
	chest_minecart: "minecart",
	egg: "entity",
	falling_dragon_egg: "falling_block",
	fishing_bobber: "entity",
	furnace_minecart: "minecart",
	lightning_bolt: "entity",
	potion: "entity",
	tipped_arrow: "arrow",
};

export const COMMON: [name: string, a: string, b: string][] = [
	["mob", "pig", "ender_dragon"],
	["ageable_mob", "pig", "villager"],
	["ageable_mob", "pig", "cow"],
	["tamable_animal", "wolf", "ocelot"],
	["tamable_animal", "wolf", "cat"],
	["abstract_arrow", "arrow", "spectral_arrow"],
	["abstract_chested_horse", "donkey", "mule"],
	["abstract_fireball", "fireball", "small_fireball"],
	["abstract_fish", "cod", "pufferfish"],
	["abstract_horse", "horse", "donkey"],
	["abstract_illager", "evoker", "vindicator"],
	["abstract_minecart", "minecart", "chest_minecart"],
	["abstract_skeleton", "skeleton", "stray"],
	["abstract_villager", "villager", "wandering_trader"],
	["raider", "witch", "evoker"],
	["spellcaster_illager", "evoker", "illusioner"],
	["throwable_item_projectile", "snowball", "egg"],
];

export const SERIALIZERS = [
	"byte int float string component optional_component item_stack boolean rotations block_pos optional_block_pos",
	"direction optional_uuid optional_block_state compound_tag particle villager_data optional_unsigned_int pose",
].join(" ").split(" ");

export const BOXES: Names = {
	"java/lang/Byte": "byte",
	"java/lang/Short": "short",
	"java/lang/Integer": "int",
	"java/lang/Float": "float",
	"java/lang/String": "string",
};

export const TYPES: Names = { weathering_copper_state: "weathering_copper_golem_state" };

export const RENAMED: Names = {
	anger_time: "remaining_anger_time",
	moisntess_level: "moistness_level",
	villager_data_finalized: "villager_finalized",
	"cat type": "variant",
	"wolf health": "tail_health",
};

export const SHARED: Names = { potion: "item" };

export const KEYS: Record<string, Names> = {
	"1.13.2": {
		entity: "shared_flags air_supply custom_name custom_name_visible silent no_gravity",
		living_entity: "living_entity_flags health effect_color effect_ambience arrow_count",
		abstract_arrow: "flags owneruuid",
		abstract_illager: "flags",
		abstract_skeleton: "swinging_arms",
		firework_rocket: "fireworks_item attached_to_target",
		horse: "type_variant armor",
		ocelot: "type",
		villager: "profession",
		zombie: "baby special_type hands_up drowned_conversion",
		zombie_villager: "converting profession",
	},
	"1.13": { abstract_arrow: "flags" },
	"1.12.2": {
		entity: "shared_flags air_supply custom_name custom_name_visible silent no_gravity",
		area_effect_cloud: "radius color waiting particle particle_param_1 particle_param_2",
		boat: "hurt hurtdir damage type paddle_left paddle_right",
		wolf: "tail_health interested collar_dye",
		zombie: "baby special_type hands_up",
	},
	"1.11": {
		evoker: "spell_casting",
		player: "player_absorption score player_mode_customisation player_main_hand",
		vindicator: "flags",
	},
	"1.10": {
		firework_rocket: "fireworks_item",
		guardian: "flags attack_target",
		horse: "chest_flags type type_variant owner_uuid armor",
		pig: "saddle",
		shulker: "attach_face attach_pos peek",
		skeleton: "type swinging_arms",
		snow_golem: "no_pumpkin",
		zombie: "baby zombie_type converting hands_up",
	},
	"1.9.4": {
		entity: "shared_flags air_supply custom_name custom_name_visible silent",
		area_effect_cloud: "radius color waiting particle",
	},
	"1.8": {
		entity: "shared_flags air_supply custom_name custom_name_visible silent",
		living_entity: "health effect_color effect_ambience arrow_count",
		mob: "no_ai",
		ageable_mob: "age",
		tamable_animal: "flags owneruuid",
		abstract_minecart: "hurt hurtdir damage display_block display_offset custom_display",
		armor_stand: "client_flags head_pose body_pose left_arm_pose right_arm_pose left_leg_pose right_leg_pose",
		arrow: "flags",
		bat: "flags",
		blaze: "flags",
		boat: "hurt hurtdir damage",
		command_block_minecart: "command_name last_output",
		creeper: "swell_dir is_powered is_ignited",
		end_crystal: "health",
		enderman: "carry_state unused creepy",
		firework_rocket: "fireworks_item",
		furnace_minecart: "fuel",
		ghast: "is_charging",
		guardian: "flags attack_target",
		horse: "chest_flags type type_variant owner_uuid armor",
		iron_golem: "flags",
		item: "item",
		item_frame: "item rotation",
		ocelot: "type",
		pig: "saddle",
		player: "player_mode_customisation hide_cape player_absorption score",
		rabbit: "type",
		sheep: "wool",
		skeleton: "type",
		slime: "size",
		spider: "flags",
		villager: "profession",
		witch: "using_item",
		wither: "target_a target_b target_c inv",
		wither_skull: "dangerous",
		wolf: "tail_health interested collar_color",
		zombie: "baby villager converting",
	},
	"1.7": {
		entity: "shared_flags air_supply",
		mob: "custom_name custom_name_visible",
		abstract_minecart: "hurt hurtdir damage display_tile display_offset custom_display",
		enderman: "carried_block carried_metadata creepy",
		item_frame: "item quarter_rotation",
		player: "hide_cape player_absorption score",
	},
	"1.6.4": {
		tamable_animal: "flags owner",
		creeper: "swell_dir is_powered",
		horse: "chest_flags type type_variant owner armor",
	},
	"1.5.2": {
		mob: "custom_name custom_name_visible effect_color effect_ambience arrow_count",
		ender_dragon: "health",
		player: "hide_cape unused score",
		wither: "health target_a target_b target_c inv",
		wolf: "health interested collar_color",
	},
	"1.4.7": {
		mob: "effect_color effect_ambience arrow_count",
		minecart: "fuel hurt hurtdir damage",
	},
	"1.4.2": {
		mob: "effect_color effect_ambience",
		player: "hide_cape unused",
	},
	"1.3.2": {
		mob: "effect_color",
		wolf: "health interested",
	},
	"1.2.5": {
		enderman: "carried_block carried_metadata",
		wolf: "health",
	},
	"1.1": {
		wolf: "flags owner health",
	},
};
