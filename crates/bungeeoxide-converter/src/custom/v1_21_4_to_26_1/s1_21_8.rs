use super::rules::tags;
use super::shared;
use super::slots::{self, untrusted_step};
use crate::Session;
use crate::generated::convert::{Version, v1_21_6 as a, v1_21_8 as b};
use crate::pds::convert::Result;

tags!(a => b, Version::V1_21_6 => Version::V1_21_8, &[], { config: late_config_tags_up_1_21_8, play: late_play_tags_up_1_21_8 });
tags!(b => a, Version::V1_21_8 => Version::V1_21_6, &[], { config: late_config_tags_down_1_21_6, play: late_play_tags_down_1_21_6 });

untrusted_step!(late_untrusted_up_1_21_8: a => b, Version::V1_21_6 => Version::V1_21_8, slots::late_to_slot_1_21_6, slots::late_to_untrusted_1_21_8);
untrusted_step!(late_untrusted_down_1_21_6: b => a, Version::V1_21_8 => Version::V1_21_6, slots::late_to_slot_1_21_8, slots::late_to_untrusted_1_21_6);

pub fn late_registry_data_down_1_21_6(
	mut p: b::configuration_to_client_packet_registry_data::Ty,
	cx: &mut Session,
) -> Result<Vec<a::configuration_to_client_packet::Ty>> {
	shared::learn(Version::V1_21_8, &p, cx);
	shared::registry_sounds(Version::V1_21_8, Version::V1_21_6, &mut p);
	Ok(vec![a::configuration_to_client_packet::Ty::RegistryData(p)])
}
