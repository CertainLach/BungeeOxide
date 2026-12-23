use bungeeoxide_converter::generated::convert::RegistryKey;
use bungeeoxide_converter::generated::convert::{v1_20_5, v1_21_5, v1_21_6, v1_21_9, v26_3, v26_4};
use bungeeoxide_converter::pds::{Input, Output};
use bungeeoxide_converter::{Root, Session, Version, convert};

const SET_CURSOR_ITEM_26_3: u8 = 98;
const SET_CURSOR_ITEM_26_4: u8 = 99;

macro_rules! read {
	($module:ident :: $ty:ident, $bytes:expr) => {{
		let bytes: Vec<u8> = $bytes;
		let mut input = Input::new(&bytes);
		let value = $module::$ty::deserialize(&mut input).unwrap();
		assert_eq!(input.remaining(), 0, "left over bytes");
		let mut out = Output::new();
		$module::$ty::serialize(&value, &mut out).unwrap();
		assert_eq!(out.into_inner(), bytes);
		value
	}};
}

fn nbt_text(s: &str) -> Vec<u8> {
	[&[8, 0, s.len() as u8], s.as_bytes()].concat()
}

#[test]
fn filtered_texts_are_optional() {
	let page = |filtered: &[u8]| [&nbt_text("raw")[..], filtered].concat();
	let filtered = [&[1], &nbt_text("clean")[..]].concat();
	assert!(
		read!(v1_20_5::item_written_book_page, page(&[0]))
			.filtered_content
			.is_none()
	);
	assert!(
		read!(v1_20_5::item_written_book_page, page(&filtered))
			.filtered_content
			.is_some()
	);
	let lines: Vec<u8> = ["a", "b", "c", "d"].map(nbt_text).concat();
	let sign = |id: u8, filtered: &[u8]| [&[id], &lines[..], filtered, &[15, 1]].concat();
	let filtered = [&[1], &lines[..]].concat();
	for filtered in [&[0][..], &filtered] {
		read!(v26_3::slot_component, sign(118, filtered));
		read!(v26_4::slot_component, sign(119, filtered));
		read!(v26_4::slot_component, sign(120, filtered));
	}
}

#[test]
fn block_predicates_have_optional_nbt() {
	let compound = [10, 1, 0, 1, b'a', 5, 0];
	let predicate = [&[0, 0, 1][..], &compound].concat();
	assert!(
		read!(v1_20_5::item_block_predicate, predicate.clone())
			.nbt
			.is_some()
	);
	read!(v1_20_5::item_block_predicate, vec![0, 0, 0]);
	let with_components = [&predicate[..], &[0, 0]].concat();
	assert!(
		read!(v1_21_5::item_block_predicate, with_components.clone())
			.nbt
			.is_some()
	);
	read!(v26_4::item_block_predicate, with_components);
}

#[test]
fn clicked_payloads_have_a_length() {
	let nbt = nbt_text(&"x".repeat(200));
	let len = [nbt.len() as u8 | 128, (nbt.len() >> 7) as u8];
	for payload in [
		vec![1, 0],
		[&[4][..], &nbt_text("a")].concat(),
		[&len[..], &nbt].concat(),
	] {
		let click = [&[3, b'a', b':', b'b'][..], &payload].concat();
		read!(v1_21_6::packet_common_custom_click_action, click.clone());
		read!(v26_4::packet_common_custom_click_action, click);
	}
}

#[test]
fn fuel_and_compost_values_are_numbers_or_keys() {
	let int = [1, 0, 0, 0, 7];
	let float = [&[1][..], &1.5f32.to_be_bytes()].concat();
	let key = [&[0, 3][..], b"a:b"].concat();
	for (compostable, cooking, brewing) in [(84, 85, 86), (85, 86, 87)] {
		for component in [
			[&[compostable][..], &int].concat(),
			[&[compostable][..], &key].concat(),
			[&[cooking][..], &int, &float].concat(),
			[&[cooking][..], &key, &key].concat(),
			[&[brewing][..], &int, &float].concat(),
		] {
			match compostable {
				84 => drop(read!(v26_3::slot_component, component)),
				_ => drop(read!(v26_4::slot_component, component)),
			}
		}
	}
}

#[test]
fn shown_tooltips_stay_shown_on_26_4() {
	let cursor = |version: Version, display: &[u8]| {
		let packet = match version {
			Version::V26_3 => SET_CURSOR_ITEM_26_3,
			_ => SET_CURSOR_ITEM_26_4,
		};
		let item = RegistryKey::Item.id_of(version, "stick").unwrap();
		let item = [item as u8 | 128, (item >> 7) as u8];
		[&[packet, 1][..], &item, &[1, 0, 18], display].concat()
	};
	let (old, new) = (Version::V26_3, Version::V26_4);
	for (hidden, before, after) in [(0, [0, 1, 3], [1, 0, 1, 3]), (1, [1, 1, 3], [1, 1, 1, 3])] {
		let (old_bytes, new_bytes) = (cursor(old, &before), cursor(new, &after));
		let step = |from, to, data: &[u8]| {
			convert(Root::PlayToClient, from, to, data, &mut Session::new()).unwrap()
		};
		assert_eq!(step(old, new, &old_bytes), [new_bytes.clone()], "{hidden}");
		assert_eq!(step(new, old, &new_bytes), [old_bytes], "{hidden}");
	}
}

#[test]
fn equipment_slots_and_animations_have_the_names_of_the_game() {
	use v1_21_5::slot_component_equippable_slot as slot;
	let names: Vec<&str> = (0..8)
		.map(|id| slot::name(&read!(v1_21_5::slot_component_equippable_slot, vec![id])))
		.collect();
	assert_eq!(
		names,
		[
			"main_hand",
			"feet",
			"legs",
			"chest",
			"head",
			"off_hand",
			"body",
			"saddle"
		]
	);
	use v26_4::slot_component_consumable_animation as animation;
	let name = |id| animation::name(&read!(v26_4::slot_component_consumable_animation, vec![id]));
	assert_eq!(
		[name(5), name(10), name(11)],
		["trident", "bundle", "spear"]
	);
}

#[test]
fn painting_sizes_are_varints() {
	let painting = [&[4, 2, 3][..], b"a:b", &[0, 0]].concat();
	let old = read!(v1_21_5::entity_metadata_painting_variant, painting.clone());
	let new = read!(v26_4::entity_metadata_painting_variant, painting);
	assert_eq!((old.width, old.height), (4, 2));
	assert_eq!((new.width, new.height), (4, 2));
}

#[test]
fn goal_events_hold_a_list() {
	let goals = [4, 2, 1, 1, 1, b'a', 2, 0, 1, b'b'];
	read!(v1_21_9::debug_subscription_event, goals.to_vec());
	read!(v26_4::debug_subscription_event, goals.to_vec());
}
