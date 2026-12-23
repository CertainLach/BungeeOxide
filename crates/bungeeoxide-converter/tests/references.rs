use bungeeoxide_converter::generated::convert::RegistryKey;
use bungeeoxide_converter::generated::convert::v1_18::block_entity_type::BlockEntityType;
use bungeeoxide_converter::generated::convert::{v1_20_3, v1_21_4, v1_21_8, v1_21_9, v26_3, v26_4};
use bungeeoxide_converter::pds::{Input, Output};
use bungeeoxide_converter::{Root, Session, Version, convert};
use bungeeoxide_nbt::{Tag, snbt};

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

macro_rules! chat {
	($from:ident $old:ident => $to:ident $new:ident, $text:expr) => {{
		let out = converted!($from $old => $to $new, $old::play_to_client_packet::Ty::SystemChat(
			$old::play_to_client_packet_system_chat::Ty {
				content: tag($text),
				is_action_bar: false,
			},
		));
		let [$new::play_to_client_packet::Ty::SystemChat(m)] = out.as_slice() else {
			panic!("{out:?}")
		};
		m.content.clone()
	}};
}

fn tag(text: &str) -> Tag {
	Tag::new(snbt::parse(text).unwrap())
}

#[test]
fn hovered_entities_and_items_exist_on_the_client() {
	assert_eq!(
		chat!(V26_4 v26_4 => V26_3 v26_3, r#"{text:"a",extra:[{text:"b",hover_event:{action:"show_entity",id:"minecraft:frostbite",uuid:"u"}}]}"#),
		tag(
			r#"{text:"a",extra:[{text:"b",hover_event:{action:"show_entity",id:"minecraft:zombie",uuid:"u"}}]}"#
		)
	);
	assert_eq!(
		chat!(V26_4 v26_4 => V26_3 v26_3, r#"{text:"a",hover_event:{action:"show_item",id:"minecraft:ice_ball",components:{"minecraft:dispense_behavior":{},"minecraft:damage":3}}}"#),
		tag(
			r#"{text:"a",hover_event:{action:"show_item",id:"minecraft:snowball",components:{"minecraft:damage":3}}}"#
		)
	);
}

#[test]
fn hovers_follow_the_format_and_the_names_of_every_step() {
	assert_eq!(
		chat!(V26_4 v26_4 => V1_21_4 v1_21_4, r#"{text:"a",hover_event:{action:"show_entity",id:"minecraft:frostbite",uuid:"u"}}"#),
		tag(
			r#"{text:"a",hoverEvent:{action:"show_entity",contents:{type:"minecraft:zombie",id:"u"}}}"#
		)
	);
	assert_eq!(
		chat!(V1_21_8 v1_21_8 => V1_21_9 v1_21_9, r#"{text:"a",hover_event:{action:"show_item",id:"minecraft:chain"}}"#),
		tag(r#"{text:"a",hover_event:{action:"show_item",id:"minecraft:iron_chain"}}"#)
	);
	assert_eq!(
		chat!(V26_4 v26_4 => V1_20_3 v1_20_3, r#"{text:"a",hover_event:{action:"show_item",id:"minecraft:ice_ball"}}"#),
		tag(r#"{text:"a",hoverEvent:{action:"show_item",contents:{id:"minecraft:snowball"}}}"#)
	);
}

#[test]
fn text_and_unknown_names_stay() {
	for text in [
		r#"{text:"minecraft:frostbite",hover_event:{action:"show_text",value:"minecraft:ice_ball"}}"#,
		r#"{text:"a",hover_event:{action:"show_item",id:"example:thing",components:{"example:data":1}}}"#,
	] {
		assert_eq!(chat!(V26_4 v26_4 => V26_3 v26_3, text), tag(text));
	}
}

#[test]
fn block_entities_name_what_the_client_has() {
	let block_entity = |kind: &str, nbt: &str| {
		let out = converted!(V26_4 v26_4 => V26_3 v26_3, v26_4::play_to_client_packet::Ty::TileEntityData(
			v26_4::play_to_client_packet_tile_entity_data::Ty {
				location: v26_4::position::Ty { x: 1, y: 64, z: 2 },
				action: BlockEntityType(
					RegistryKey::BlockEntityType.id_of(Version::V26_4, kind).unwrap(),
				),
				nbt_data: Some(tag(nbt)),
			},
		));
		let [v26_3::play_to_client_packet::Ty::TileEntityData(t)] = out.as_slice() else {
			panic!("{out:?}")
		};
		t.nbt_data.clone().unwrap()
	};
	assert_eq!(
		block_entity(
			"mob_spawner",
			r#"{SpawnData:{entity:{id:"minecraft:frostbite",equipment:{mainhand:{id:"minecraft:ice_ball",count:1}}}},SpawnPotentials:[{weight:1,data:{entity:{id:"minecraft:falling_block",BlockState:{Name:"minecraft:snow_bricks"}}}}]}"#
		),
		tag(
			r#"{SpawnData:{entity:{id:"minecraft:zombie",equipment:{mainhand:{id:"minecraft:snowball",count:1}}}},SpawnPotentials:[{weight:1,data:{entity:{id:"minecraft:falling_block",BlockState:{Name:"minecraft:snow_block"}}}}]}"#
		)
	);
	assert_eq!(
		block_entity("brushable_block", r#"{item:{id:"minecraft:ice_ball"}}"#),
		tag(r#"{item:{id:"minecraft:snowball"}}"#)
	);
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
