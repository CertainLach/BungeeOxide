use crate::Session;
use crate::generated::convert::{Version, v1_19_3, v1_21_9, v1_21_11, v26_3};
use crate::pds::convert::Result;
use crate::registry::client_has;

macro_rules! known_registries {
	($($name:ident: $m:ident $version:ident, $known:ident or $unknown:ident;)*) => {
		$(
			pub fn $name(
				registry: String,
				_cx: &mut Session,
			) -> Result<$m::command_node_extra_node_data_v2_properties::Ty> {
				use $m::command_node_extra_node_data_v2_properties::Ty;
				Ok(match client_has(Version::$version, &registry) {
					true => Ty::$known(registry),
					false => Ty::$unknown(registry),
				})
			}
		)*
	};
}

known_registries! {
	resource_parser_1_19_3: v1_19_3 V1_19_3, MinecraftResource or MinecraftResourceKey;
	resource_or_tag_parser_1_19_3: v1_19_3 V1_19_3, MinecraftResourceOrTag or MinecraftResourceOrTagKey;
	resource_parser_1_21_9: v1_21_9 V1_21_9, MinecraftResource or MinecraftResourceKey;
	resource_parser_1_21_11: v1_21_11 V1_21_11, MinecraftResource or MinecraftResourceKey;
	resource_parser_26_3: v26_3 V26_3, MinecraftResource or MinecraftResourceKey;
	resource_or_tag_parser_26_3: v26_3 V26_3, MinecraftResourceOrTag or MinecraftResourceOrTagKey;
}
