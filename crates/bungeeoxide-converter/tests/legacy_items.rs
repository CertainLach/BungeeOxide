use bungeeoxide_converter::Session;
use bungeeoxide_converter::generated::convert::RegistryKey;
use bungeeoxide_converter::generated::convert::v1_0_1::legacy_block::LegacyBlock;
use bungeeoxide_converter::generated::convert::v1_0_1::legacy_item::LegacyItem;
use bungeeoxide_converter::generated::convert::{Root, Version, convert};
use bungeeoxide_converter::generated::convert::{
	v1_1, v1_2_5, v1_4_7, v1_5_1, v1_5_2, v1_6_4, v1_7, v1_8, v1_10, v1_11, v1_12_2, v1_13,
};
use bungeeoxide_converter::pds::{Input, Output};

macro_rules! step {
	($p:expr, $a:ident => $b:ident, $from:ident => $to:ident) => {{
		let mut o = Output::new();
		$a::play_to_client_packet::serialize(&$p, &mut o).unwrap();
		let out = convert(
			Root::PlayToClient,
			Version::$from,
			Version::$to,
			&o.into_inner(),
			&mut Session::new(),
		)
		.unwrap();
		let [bytes] = out.as_slice() else {
			panic!("{out:?}")
		};
		let mut input = Input::new(bytes);
		let p = $b::play_to_client_packet::deserialize(&mut input).unwrap();
		assert_eq!(input.remaining(), 0);
		p
	}};
}

fn item(id: i16, damage: i16) -> LegacyItem {
	LegacyItem { id, damage }
}

#[test]
fn cooldowns_of_substitutes_have_no_damage() {
	let p = v1_12_2::play_to_client_packet::Ty::SetCooldown(
		v1_12_2::play_to_client_packet_set_cooldown::Ty {
			item_id: v1_12_2::legacy_item_id::LegacyItemId(235),
			cooldown_ticks: 20,
		},
	);
	let v1_11::play_to_client_packet::Ty::SetCooldown(p) =
		step!(p, v1_12_2 => v1_11, V1_12_2 => V1_11)
	else {
		panic!()
	};
	assert_eq!((p.item_id.0, p.cooldown_ticks), (159, 20));
}

#[test]
fn held_substitutes_have_no_damage() {
	let spawn = |id| {
		v1_8::play_to_client_packet::Ty::NamedEntitySpawn(
			v1_8::play_to_client_packet_named_entity_spawn::Ty {
				entity_id: 1,
				player_uuid: Default::default(),
				x: 0,
				y: 0,
				z: 0,
				yaw: 0,
				pitch: 0,
				current_item: v1_8::legacy_item_id::LegacyItemId(id),
				metadata: vec![],
			},
		)
	};
	let v1_4_7::play_to_client_packet::Ty::NamedEntitySpawn(p) =
		step!(spawn(170), v1_8 => v1_4_7, V1_8 => V1_4_7)
	else {
		panic!()
	};
	assert_eq!(p.current_item.0, 35);
	let v1_2_5::play_to_client_packet::Ty::NamedEntitySpawn(p) =
		step!(spawn(126), v1_8 => v1_2_5, V1_8 => V1_2_5)
	else {
		panic!()
	};
	assert_eq!(p.current_item.0, 44);
	let v1_1::play_to_client_packet::Ty::NamedEntitySpawn(p) =
		step!(spawn(126), v1_8 => v1_1, V1_8 => V1_1)
	else {
		panic!()
	};
	assert_eq!(p.current_item.0, 44);
}

#[test]
fn slots_keep_the_damage_of_substitutes() {
	let p =
		v1_5_1::play_to_client_packet::Ty::SetSlot(v1_5_1::play_to_client_packet_set_slot::Ty {
			window_id: 0,
			slot: 36,
			item: v1_5_1::slot::Ty::Default(v1_5_1::slot_default::Ty {
				item_count: 2,
				item: item(126, 0),
				nbt_data: None,
			}),
		});
	let v1_2_5::play_to_client_packet::Ty::SetSlot(p) =
		step!(p, v1_5_1 => v1_2_5, V1_5_1 => V1_2_5)
	else {
		panic!()
	};
	let slot = p.item.unwrap();
	assert_eq!((slot.id, slot.itemDamage, slot.itemCount), (44, 2, 2));
}

fn block(id: u16, metadata: u8) -> LegacyBlock {
	LegacyBlock { id, metadata }
}

#[test]
fn blocks_split_and_pack_between_versions() {
	let p = v1_12_2::play_to_client_packet::Ty::BlockChange(
		v1_12_2::play_to_client_packet_block_change::Ty {
			location: v1_12_2::position::Ty { x: 1, y: 2, z: 3 },
			block: block(251, 14),
		},
	);
	let v1_5_2::play_to_client_packet::Ty::BlockChange(b) =
		step!(p, v1_12_2 => v1_5_2, V1_12_2 => V1_5_2)
	else {
		panic!()
	};
	assert_eq!((b.location.y, b.block), (2, block(35, 14)));
	let v1_8::play_to_client_packet::Ty::BlockChange(b) = step!(
		v1_5_2::play_to_client_packet::Ty::BlockChange(b),
		v1_5_2 => v1_8,
		V1_5_2 => V1_8
	) else {
		panic!()
	};
	assert_eq!((b.location.y, b.block), (2, block(35, 14)));
}

#[test]
fn records_drop_blocks_1_6_4_lacks() {
	let record = |horizontal_pos, y, block| {
		v1_7::play_to_client_packet_multi_block_change_records_items::Ty {
			horizontal_pos,
			y,
			block,
		}
	};
	let p = v1_7::play_to_client_packet::Ty::MultiBlockChange(
		v1_7::play_to_client_packet_multi_block_change::Ty {
			chunk_x: 0,
			chunk_z: 0,
			data_length: 8,
			records: vec![record(0x5a, 70, block(95, 3)), record(0, 1, block(35, 4))],
		},
	);
	let v1_6_4::play_to_client_packet::Ty::MultiBlockChange(old) =
		step!(p, v1_7 => v1_6_4, V1_7 => V1_6_4)
	else {
		panic!()
	};
	assert_eq!(
		old.records,
		vec![record(0x5a, 70, block(20, 0)), record(0, 1, block(35, 4))]
	);
}

#[test]
fn actions_name_the_block_that_is_shown() {
	let action = |id| {
		v1_11::play_to_client_packet::Ty::BlockAction(
			v1_11::play_to_client_packet_block_action::Ty {
				location: v1_11::position::Ty { x: 1, y: 2, z: 3 },
				byte1: 1,
				byte2: 1,
				block_id: v1_11::legacy_block_id::LegacyBlockId(id),
			},
		)
	};
	let v1_10::play_to_client_packet::Ty::BlockAction(a) =
		step!(action(219), v1_11 => v1_10, V1_11 => V1_10)
	else {
		panic!()
	};
	assert_eq!(a.block_id.0, 130);
	let v1_4_7::play_to_client_packet::Ty::BlockAction(a) =
		step!(action(146), v1_11 => v1_4_7, V1_11 => V1_4_7)
	else {
		panic!()
	};
	assert_eq!(a.block_id.0, 54);
}

#[test]
fn block_ids_out_of_range_are_errors() {
	for bytes in [
		&[0x0b, 0, 0, 0, 0, 0, 0, 0, 0, 0xff, 0xff, 0xff, 0xff, 0x0f][..],
		&[0x0b, 0, 0, 0, 0, 0, 0, 0, 0, 0x80, 0x80, 0x80, 0x01],
	] {
		assert!(v1_12_2::play_to_client_packet::deserialize(&mut Input::new(bytes)).is_err());
	}
	let bytes = [0x0b, 0, 0, 0, 0, 0, 0, 0, 0, 0x11];
	let v1_12_2::play_to_client_packet::Ty::BlockChange(b) =
		v1_12_2::play_to_client_packet::deserialize(&mut Input::new(&bytes)).unwrap()
	else {
		panic!()
	};
	assert_eq!(b.block, block(1, 1));
}

#[test]
fn flat_slots_store_an_item_id() {
	let p =
		v1_12_2::play_to_client_packet::Ty::SetSlot(v1_12_2::play_to_client_packet_set_slot::Ty {
			window_id: 0,
			slot: 36,
			item: v1_12_2::slot::Ty::Default(Box::new(v1_12_2::slot_default::Ty {
				item_count: 5,
				item: item(35, 14),
				nbt_data: None,
			})),
		});
	let v1_13::play_to_client_packet::Ty::SetSlot(p) = step!(p, v1_12_2 => v1_13, V1_12_2 => V1_13)
	else {
		panic!()
	};
	let v1_13::slot::Ty::Default(s) = p.item else {
		panic!()
	};
	let name = RegistryKey::Item
		.list(Version::V1_13)
		.unwrap()
		.name(s.item_id.0 as u32);
	assert_eq!((name, s.item_count), (Some("red_wool"), 5));
}
