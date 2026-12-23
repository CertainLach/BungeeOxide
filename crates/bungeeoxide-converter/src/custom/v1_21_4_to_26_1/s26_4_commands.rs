use crate::Session;
use crate::generated::convert::{v26_3 as a, v26_4 as b};
use crate::pds::convert::{Error, Result};

type Old = a::command_node_extra_node_data_v2_properties::Ty;
type New = b::command_node_extra_node_data_v2_properties::Ty;
type Mode = a::command_node_extra_node_data_v2_properties_brigadier_string::Ty;
const CHEST: i32 = 2;
const COMMAND_PREDICATE: i32 = 3;
const COMMAND_MODIFIER: i32 = 4;
const COMMAND_SLOT_SOURCE: i32 = 5;
const COMMAND_COMPUTE_DEFAULT: i32 = 6;

pub fn late_parser_string_up_26_4(v: Mode, _cx: &mut Session) -> Result<New> {
	match v {
		Mode::SingleWord => Ok(New::MinecraftWord),
		Mode::QuotablePhrase => Ok(New::MinecraftQuotedString),
		Mode::GreedyPhrase => Ok(New::MinecraftGreedyString),
		Mode::Default(mode) => Err(Error::Unconvertible(format!(
			"brigadier:string mode {mode}"
		))),
	}
}

macro_rules! context_sets {
	($($up:ident, $down:ident, $arm:ident, $set:expr_2021;)*) => {
		$(
			pub fn $up(_v: (), _cx: &mut Session) -> Result<New> {
				Ok(New::$arm($set))
			}

			pub fn $down(_set: i32, _cx: &mut Session) -> Result<Old> {
				Ok(Old::$arm)
			}
		)*
	};
}

context_sets! {
	late_parser_float_provider_up_26_4, late_parser_float_provider_down_26_3, MinecraftContextFloatProvider, COMMAND_COMPUTE_DEFAULT;
	late_parser_int_provider_up_26_4, late_parser_int_provider_down_26_3, MinecraftContextIntProvider, COMMAND_COMPUTE_DEFAULT;
	late_parser_loot_modifier_up_26_4, late_parser_loot_modifier_down_26_3, MinecraftLootModifier, COMMAND_MODIFIER;
	late_parser_loot_predicate_up_26_4, late_parser_loot_predicate_down_26_3, MinecraftLootPredicate, COMMAND_PREDICATE;
	late_parser_loot_table_up_26_4, late_parser_loot_table_down_26_3, MinecraftLootTable, CHEST;
	late_parser_slot_source_up_26_4, late_parser_slot_source_down_26_3, MinecraftSlotSource, COMMAND_SLOT_SOURCE;
}
