macro_rules! entities {
	($a:ident => $b:ident, $from:path => $to:path {
		object: $object:ident,
	}) => {
		pub fn $object(
			v: &$a::play_to_client_packet_spawn_entity::Ty,
			cx: &mut crate::Session,
		) -> crate::pds::convert::Result<i32> {
			super::shared::object_data($from, $to, v.entity_id, v.r#type, v.object_data, cx)
		}
	};
}

macro_rules! tags {
	($a:ident => $b:ident, $from:path => $to:path, $renames:expr_2021, { config: $config:ident, play: $play:ident }) => {
		pub fn $config(
			v: Vec<$a::configuration_to_client_packet_tags_items::Ty>,
			_cx: &mut crate::Session,
		) -> crate::pds::convert::Result<Vec<$b::configuration_to_client_packet::Ty>> {
			Ok(vec![$b::configuration_to_client_packet::Ty::Tags(
				super::tags::config($from, $to, $renames, v),
			)])
		}

		pub fn $play(
			v: Vec<$a::play_to_client_packet_tags_items::Ty>,
			_cx: &mut crate::Session,
		) -> crate::pds::convert::Result<Vec<$b::play_to_client_packet::Ty>> {
			Ok(vec![$b::play_to_client_packet::Ty::Tags(
				super::tags::play($from, $to, $renames, v),
			)])
		}
	};
}

pub(crate) use {entities, tags};
