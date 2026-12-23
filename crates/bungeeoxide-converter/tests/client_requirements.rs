use bungeeoxide_converter::Session;
use bungeeoxide_converter::generated::convert::{Root, Version, convert, v1_12_2, v1_16_2};
use bungeeoxide_converter::pds::{Input, Output};

fn encode<T, E: std::fmt::Debug>(
	v: &T,
	ser: fn(&T, &mut Output) -> bungeeoxide_converter::pds::Result<(), E>,
) -> Vec<u8> {
	let mut o = Output::new();
	ser(v, &mut o).unwrap();
	o.into_inner()
}

macro_rules! run {
	($root:ident, $from:ident $fv:ident => $to:ident $tv:ident, $module:ident, $packet:expr, $cx:expr) => {
		convert(
			Root::$root,
			Version::$fv,
			Version::$tv,
			&encode(&$packet, $from::$module::serialize),
			$cx,
		)
		.unwrap()
		.iter()
		.map(|b| $to::$module::deserialize(&mut Input::new(b)).unwrap())
		.collect::<Vec<_>>()
	};
}

#[test]
fn clients_of_1_16_get_every_tag_from_servers_without_tags() {
	let login =
		v1_12_2::play_to_client_packet::Ty::Login(v1_12_2::play_to_client_packet_login::Ty {
			entity_id: 1,
			game_mode: 0,
			dimension: 0,
			difficulty: 1,
			max_players: 20,
			level_type: "flat".to_owned(),
			reduced_debug_info: false,
		});
	let out = run!(PlayToClient, v1_12_2 V1_12_2 => v1_16_2 V1_16_2, play_to_client_packet, login, &mut Session::new());
	let tags = out
		.iter()
		.find_map(|p| match p {
			v1_16_2::play_to_client_packet::Ty::Tags(t) => Some(t),
			_ => None,
		})
		.unwrap();
	for (list, names) in [
		(
			&tags.block_tags,
			&[
				"impermeable",
				"fences",
				"wither_immune",
				"crops",
				"soul_speed_blocks",
			][..],
		),
		(&tags.item_tags, &["music_discs", "arrows", "flowers"]),
		(
			&tags.entity_tags,
			&["skeletons", "raiders", "beehive_inhabitors"],
		),
	] {
		for name in names {
			assert!(
				list.iter()
					.any(|t| t.tag_name == format!("minecraft:{name}")),
				"{name}"
			);
		}
	}
}
