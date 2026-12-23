use crate::Session;
use crate::generated::convert::{RegistryKey, Version, v26_4 as a, v26_4_1 as b};
use crate::pds::convert::Result;

pub fn late_game_rule_up_26_4_1(v: &a::game_rule::Ty, _cx: &mut Session) -> Result<i32> {
	match RegistryKey::GameRule.id_of(Version::V26_4_1, &v.name) {
		Some(id) => Ok(id),
		None => crate::pds::convert::unconvertible(format!("unknown game rule {}", v.name)),
	}
}

pub fn late_game_rule_down_26_4(
	v: &b::play_to_server_packet_set_game_rule_items::Ty,
	_cx: &mut Session,
) -> Result<String> {
	match RegistryKey::GameRule.name_of(Version::V26_4_1, v.name) {
		Some(name) => Ok(format!("minecraft:{name}")),
		None => crate::pds::convert::unconvertible(format!("unknown game rule id {}", v.name)),
	}
}
