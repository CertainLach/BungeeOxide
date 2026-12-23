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
