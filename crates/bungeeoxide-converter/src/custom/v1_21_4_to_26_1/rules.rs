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

pub(crate) use entities;
