use crate::Session;
use crate::generated::convert::{v26_4 as a, v26_4_1 as b};
use crate::pds::convert::Result;

const GAME_RULES: &[&str] = &[
	"advance_time",
	"advance_weather",
	"allow_entering_nether_using_portals",
	"block_drops",
	"block_explosion_drop_decay",
	"command_blocks_work",
	"command_block_output",
	"drowning_damage",
	"elytra_movement_check",
	"ender_pearls_vanish_on_death",
	"entity_drops",
	"fall_damage",
	"fire_damage",
	"fire_spread_radius_around_player",
	"forgive_dead_players",
	"freeze_damage",
	"global_sound_events",
	"immediate_respawn",
	"keep_inventory",
	"lava_source_conversion",
	"limited_crafting",
	"locator_bar",
	"log_admin_commands",
	"max_block_modifications",
	"max_command_forks",
	"max_command_sequence_length",
	"max_entity_cramming",
	"max_minecart_speed",
	"max_snow_accumulation_height",
	"mob_drops",
	"mob_explosion_drop_decay",
	"mob_griefing",
	"natural_health_regeneration",
	"player_movement_check",
	"players_nether_portal_creative_delay",
	"players_nether_portal_default_delay",
	"players_sleeping_percentage",
	"projectiles_can_break_blocks",
	"pvp",
	"raids",
	"random_tick_speed",
	"reduced_debug_info",
	"respawn_radius",
	"send_command_feedback",
	"show_advancement_messages",
	"show_death_messages",
	"spawner_blocks_work",
	"spawn_mobs",
	"spawn_monsters",
	"spawn_patrols",
	"spawn_phantoms",
	"spawn_wandering_traders",
	"spawn_wardens",
	"spectators_generate_chunks",
	"spread_vines",
	"tnt_explodes",
	"tnt_explosion_drop_decay",
	"universal_anger",
	"water_source_conversion",
];

pub fn late_game_rule_up_26_4_1(v: &a::game_rule::Ty, _cx: &mut Session) -> Result<i32> {
	let name = v.name.strip_prefix("minecraft:").unwrap_or(&v.name);
	match GAME_RULES.iter().position(|r| *r == name) {
		Some(id) => Ok(id as i32),
		None => crate::pds::convert::unconvertible(format!("unknown game rule {name}")),
	}
}

pub fn late_game_rule_down_26_4(
	v: &b::play_to_server_packet_set_game_rule_items::Ty,
	_cx: &mut Session,
) -> Result<String> {
	match usize::try_from(v.name)
		.ok()
		.and_then(|id| GAME_RULES.get(id))
	{
		Some(name) => Ok(format!("minecraft:{name}")),
		None => crate::pds::convert::unconvertible(format!("unknown game rule id {}", v.name)),
	}
}
