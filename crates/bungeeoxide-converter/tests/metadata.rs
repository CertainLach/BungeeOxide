use bungeeoxide_converter::generated::convert::{RegistryKey, Root, Version, packet_name};
use bungeeoxide_converter::{Session, convert};

const BYTE: u8 = 0;
const INT: u8 = 1;
const YES: &[u8] = &[8, 1];

fn number(version: Version, name: &str) -> u8 {
	let named = |n: &u8| packet_name(Root::PlayToClient, version, &[*n]) == Some(name);
	(0..=127).find(named).unwrap()
}

fn spawn(version: Version, entity: &str) -> Vec<u8> {
	let ty = RegistryKey::EntityType.id_of(version, entity).unwrap() as u32;
	let mut out = vec![number(version, "spawn_entity"), 7];
	out.extend([7; 16]);
	match ty {
		0..128 => out.push(ty as u8),
		_ => out.extend([ty as u8 | 128, (ty >> 7) as u8]),
	}
	out.extend([0; 29]);
	out
}

fn metadata(version: Version, entries: &[(u8, &[u8])]) -> Vec<u8> {
	let mut out = vec![number(version, "entity_metadata"), 7];
	for (key, value) in entries {
		out.push(*key);
		out.extend(*value);
	}
	out.push(255);
	out
}

fn shown(from: Version, to: Version, entity: &str, entries: &[(u8, &[u8])]) -> Vec<Vec<u8>> {
	let mut cx = Session::new();
	let mut send = |packet: &[u8]| convert(Root::PlayToClient, from, to, packet, &mut cx).unwrap();
	if !entity.is_empty() {
		send(&spawn(from, entity));
	}
	send(&metadata(from, entries))
}

#[test]
fn keys_of_26_1_move_to_their_place_in_1_21_11() {
	let (new, old) = (Version::V26_1, Version::V1_21_11);
	for (entity, given, wanted) in [
		(
			"cow",
			&[(16, YES), (17, YES), (18, &[23, 1]), (19, &[24, 0])][..],
			&[(16, YES), (17, &[22, 1])][..],
		),
		("tadpole", &[(16, YES), (17, YES)], &[(16, YES)]),
		(
			"villager",
			&[(17, YES), (18, &[INT, 40]), (19, &[18, 2, 5, 3]), (20, YES)],
			&[(17, &[INT, 40]), (18, &[18, 2, 5, 3])],
		),
		(
			"zombie_villager",
			&[(19, YES), (20, &[18, 2, 5, 3]), (21, YES)],
			&[(19, YES), (20, &[18, 2, 5, 3])],
		),
	] {
		let shown = shown(new, old, entity, given);
		assert_eq!(shown, [metadata(old, wanted)], "{entity}");
	}
	let given: &[(u8, &[u8])] = &[(16, YES), (17, &[22, 1])];
	let wanted: &[(u8, &[u8])] = &[(16, YES), (18, &[23, 1])];
	assert_eq!(shown(old, new, "cow", given), [metadata(new, wanted)]);
}

#[test]
fn only_keys_every_entity_has_pass_for_one_without_a_type() {
	let (new, old) = (Version::V26_1, Version::V1_21_11);
	let given: &[(u8, &[u8])] = &[(0, &[BYTE, 2]), (4, YES), (9, &[3, 0, 0, 0, 0]), (17, YES)];
	let wanted: &[(u8, &[u8])] = &[(0, &[BYTE, 2]), (4, YES)];
	assert_eq!(shown(new, old, "", given), [metadata(old, wanted)]);
	assert_eq!(shown(old, new, "", given), [metadata(new, wanted)]);
}

#[test]
fn wrong_keys_and_types_stay_away_from_the_client() {
	let (new, old) = (Version::V26_1, Version::V1_21_11);
	let given: &[(u8, &[u8])] = &[
		(4, &[INT, 1]),
		(5, &[10, 0, 0, 0, 0, 0, 0, 0, 0]),
		(16, YES),
		(16, &[8, 0]),
		(99, YES),
	];
	let wanted: &[(u8, &[u8])] = &[(4, YES), (16, YES), (16, &[8, 0])];
	assert_eq!(shown(new, old, "cow", given), [metadata(old, wanted)]);
}

type Entries<'a> = &'a [(u8, &'a [u8])];

fn list(version: Version, entries: Entries) -> Vec<u8> {
	let mut out = Vec::new();
	for (key, value) in entries {
		match version < Version::V1_9 {
			true => out.push(value[0] << 5 | key),
			false => out.extend([*key, value[0]]),
		}
		out.extend(&value[1..]);
	}
	out.push(if version < Version::V1_9 { 127 } else { 255 });
	out
}

fn mob(version: Version, entity: &str, entries: Entries) -> Vec<u8> {
	let ty = RegistryKey::EntityType.id_of(version, entity).unwrap();
	let mut out = vec![number(version, "spawn_entity_living")];
	match version {
		_ if version < Version::V1_7 => out.extend([0, 0, 0, 7]),
		_ => out.push(7),
	}
	if version >= Version::V1_9 {
		out.extend([7; 16]);
	}
	out.push(ty as u8);
	out.extend(vec![0; if version < Version::V1_9 { 21 } else { 33 }]);
	out.extend(list(version, entries));
	out
}

fn object(version: Version, ty: u8) -> Vec<u8> {
	let mut out = vec![number(version, "spawn_entity"), 7];
	match version < Version::V1_9 {
		true => {
			out.push(ty);
			out.extend([0; 18]);
		}
		false => {
			out.extend([7; 16]);
			out.push(ty);
			out.extend([0; 36]);
		}
	}
	out
}

fn update(version: Version, entries: Entries) -> Vec<u8> {
	let mut out = vec![number(version, "entity_metadata")];
	match version < Version::V1_8 {
		true => out.extend([0, 0, 0, 7]),
		false => out.push(7),
	}
	out.extend(list(version, entries));
	out
}

fn check(from: Version, to: Version, spawn: &[u8], given: Entries, wanted: Entries) {
	let mut cx = Session::new();
	let mut send = |packet: &[u8]| convert(Root::PlayToClient, from, to, packet, &mut cx).unwrap();
	assert_eq!(send(spawn).len(), 1);
	assert_eq!(
		send(&update(from, given)),
		[update(to, wanted)],
		"{from:?} -> {to:?}: {given:?}"
	);
}

const V8: Version = Version::V1_8;
const V9: Version = Version::V1_9;

#[test]
fn mobs_of_1_8_keep_what_they_look_like_in_1_9() {
	let state = 2 | 1 << 12;
	for (entity, given, wanted) in [
		("sheep", &[(16, &[0, 5][..])][..], &[(12, &[0, 5][..])][..]),
		("slime", &[(16, &[0, 3])], &[(11, &[1, 3])]),
		("villager", &[(16, &[2, 0, 0, 0, 4])], &[(12, &[1, 4])]),
		("pig", &[(16, &[0, 1])], &[(12, &[6, 1])]),
		(
			"horse",
			&[
				(16, &[2, 0, 0, 0, 136]),
				(19, &[0, 1]),
				(20, &[2, 0, 0, 1, 2]),
			],
			&[(12, &[0, 136]), (13, &[1, 1]), (14, &[1, 130, 2])],
		),
		(
			"creeper",
			&[(16, &[0, 1]), (17, &[0, 1])],
			&[(11, &[1, 1]), (12, &[6, 1])],
		),
		(
			"enderman",
			&[(16, &[1, (state >> 8) as u8, state as u8]), (18, &[0, 1])],
			&[(11, &[12, 130, 32]), (12, &[6, 1])],
		),
		(
			"cow",
			&[(12, &[0, 255]), (15, &[0, 1])],
			&[(11, &[6, 1]), (10, &[0, 1])],
		),
	] {
		check(V8, V9, &mob(V8, entity, &[]), given, wanted);
	}
	let tame: &[u8] = &[4, 36];
	let owner = "069a79f4-44e9-4726-a5be-fca90e38aaf5";
	let uuid = 0x069a79f4_44e9_4726_a5be_fca90e38aaf5_u128.to_be_bytes();
	let given = [tame, owner.as_bytes()].concat();
	let wanted = [&[11, 1][..], &uuid].concat();
	check(
		V8,
		V9,
		&mob(V8, "wolf", &[]),
		&[(16, &[0, 4]), (17, &given)],
		&[(12, &[0, 4]), (13, &wanted)],
	);
}

#[test]
fn objects_of_1_8_keep_what_they_look_like_in_1_9() {
	for (ty, given, wanted) in [
		(
			10,
			&[
				(17, &[2, 0, 0, 0, 9][..]),
				(20, &[2, 0, 0, 16, 2]),
				(22, &[0, 1]),
			][..],
			&[(5, &[1, 9][..]), (8, &[1, 130, 32]), (10, &[6, 1])][..],
		),
		(1, &[(19, &[3, 64, 128, 0, 0])], &[(7, &[2, 64, 128, 0, 0])]),
		(60, &[(16, &[0, 1])], &[(5, &[0, 1])]),
		(66, &[(10, &[0, 1])], &[(5, &[6, 1])]),
	] {
		check(V8, V9, &object(V8, ty), given, wanted);
	}
}

#[test]
fn baby_zombies_of_1_8_stay_babies() {
	for entity in ["zombie", "zombie_pigman"] {
		let spawn = mob(V8, entity, &[]);
		check(V8, V9, &spawn, &[(12, &[0, 1])], &[(11, &[6, 1])]);
		check(V8, V9, &spawn, &[(12, &[0, 0])], &[(11, &[6, 0])]);
	}
}

#[test]
fn wolf_collars_have_the_color_of_their_dye() {
	let (old, new) = (&[(20, &[0, 14][..])][..], &[(16, &[1, 1][..])][..]);
	check(V8, V9, &mob(V8, "wolf", &[]), old, new);
	check(V9, V8, &mob(V9, "wolf", &[]), new, old);
}

#[test]
fn horse_flags_move_where_the_chest_was() {
	let (old, new) = (Version::V1_10, Version::V1_11);
	let horse = |v| mob(v, "horse", &[]);
	for (before, after) in [
		(0x02, 0x02),
		(0x10, 0x08),
		(0x24, 0x14),
		(0x40, 0x20),
		(0x80, 0x40),
	] {
		check(
			old,
			new,
			&horse(old),
			&[(13, &[0, before])],
			&[(13, &[0, after])],
		);
		check(
			new,
			old,
			&horse(new),
			&[(13, &[0, after])],
			&[(13, &[0, before])],
		);
	}
	let donkey = mob(old, "horse", &[(14, &[1, 1])]);
	check(
		old,
		new,
		&donkey,
		&[(13, &[0, 0x0a])],
		&[(13, &[0, 0x02]), (15, &[6, 1])],
	);
	let given: Entries = &[(13, &[0, 0x02]), (15, &[6, 1])];
	check(
		new,
		old,
		&mob(new, "donkey", &[]),
		given,
		&[(13, &[0, 0x0a])],
	);
}

#[test]
fn snow_golems_keep_their_pumpkin() {
	let (old, new) = (Version::V1_10, Version::V1_11);
	for (without, with) in [(0, 16), (16, 0)] {
		let (no_pumpkin, pumpkin): (&[u8], &[u8]) = (&[0, without], &[0, with]);
		check(
			old,
			new,
			&mob(old, "snow_golem", &[]),
			&[(12, no_pumpkin)],
			&[(12, pumpkin)],
		);
		check(
			new,
			old,
			&mob(new, "snow_golem", &[]),
			&[(12, pumpkin)],
			&[(12, no_pumpkin)],
		);
	}
}

#[test]
fn keys_that_meant_something_else_stay_away() {
	use Version::{V1_7, V1_10, V1_11, V1_13_2, V1_14, V1_16_2, V1_17};
	check(
		V1_7,
		V8,
		&mob(V1_7, "enderman", &[]),
		&[(16, &[0, 2]), (17, &[0, 2])],
		&[(16, &[1, 0x20, 2])],
	);
	check(
		V8,
		V1_7,
		&mob(V8, "enderman", &[]),
		&[(16, &[1, 0x20, 2])],
		&[(16, &[0, 2]), (17, &[0, 2])],
	);
	check(
		V9,
		V8,
		&mob(V9, "cow", &[]),
		&[(10, &[0, 2])],
		&[(15, &[0, 0])],
	);
	check(
		V1_11,
		V1_10,
		&mob(V1_11, "evoker", &[]),
		&[(12, &[0, 1])],
		&[],
	);
	check(
		V1_14,
		V1_13_2,
		&mob(V1_14, "mooshroom", &[]),
		&[(15, &[3, 3, 114, 101, 100])],
		&[],
	);
	check(
		V1_17,
		V1_16_2,
		&mob(V1_17, "skeleton", &[]),
		&[(16, &[7, 1])],
		&[],
	);
}

#[test]
fn command_minecarts_without_output_have_an_empty_text() {
	let mut minecart = object(V8, 10);
	minecart[20] = 6;
	minecart.extend([0; 6]);
	let given: Entries = &[(24, b"\x04\x04null")];
	let wanted: Entries = &[(12, b"\x04\x0b{\"text\":\"\"}")];
	check(V8, V9, &minecart, given, wanted);
}
