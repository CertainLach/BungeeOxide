use bungeeoxide_converter::generated::convert::RegistryKey;
use bungeeoxide_converter::generated::convert::{v26_3, v26_4};
use bungeeoxide_converter::pds::{Input, Output};
use bungeeoxide_converter::{Root, Session, Version, convert};

macro_rules! converted {
	($from:ident $old:ident => $to:ident $new:ident, $packet:expr) => {{
		let mut out = Output::new();
		$old::play_to_client_packet::serialize(&$packet, &mut out).unwrap();
		convert(
			Root::PlayToClient,
			Version::$from,
			Version::$to,
			&out.into_inner(),
			&mut Session::new(),
		)
		.unwrap()
		.iter()
		.map(|p| $new::play_to_client_packet::deserialize(&mut Input::new(p)).unwrap())
		.collect::<Vec<_>>()
	}};
}

#[test]
fn statistics_of_substituted_entries_are_left_out() {
	let entry =
		|category_id, statistic_id, value| v26_4::play_to_client_packet_statistics_items::Ty {
			category_id,
			statistic_id,
			value,
		};
	let id = |version, name| RegistryKey::EntityType.id_of(version, name).unwrap();
	let out = converted!(V26_4 v26_4 => V26_3 v26_3, v26_4::play_to_client_packet::Ty::Statistics(vec![
		entry(6, id(Version::V26_4, "zombie"), 7),
		entry(6, id(Version::V26_4, "frostbite"), 2),
		entry(8, 0, 5),
	]));
	let [v26_3::play_to_client_packet::Ty::Statistics(s)] = out.as_slice() else {
		panic!("{out:?}")
	};
	assert_eq!(
		s.iter()
			.map(|s| (s.category_id, s.statistic_id, s.value))
			.collect::<Vec<_>>(),
		[(6, id(Version::V26_3, "zombie"), 7), (8, 0, 5)]
	);
}

#[test]
fn shelf_mushrooms_have_a_shape_on_the_same_wall() {
	let block = RegistryKey::Block;
	let state = block
		.parse_state(Version::V26_3, "shelf_mushroom[age=1,facing=north]")
		.unwrap();
	let old = block.remap_state(Version::V26_3, Version::V26_2, state);
	assert_eq!(
		old.and_then(|s| block.describe(Version::V26_2, s))
			.as_deref(),
		Some("minecraft:cocoa[age=2,facing=south]")
	);
}
