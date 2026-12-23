use bungeeoxide_converter::generated::convert::{RegistryKey, Root, Version, packet_name};
use bungeeoxide_converter::{Session, convert};

fn number(version: Version, name: &str) -> u8 {
	let named = |n: &u8| packet_name(Root::PlayToClient, version, &[*n]) == Some(name);
	(0..=127).find(named).unwrap()
}

fn spawn(version: Version, id: u8, entity: &str) -> Vec<u8> {
	let ty = RegistryKey::EntityType.id_of(version, entity).unwrap() as u32;
	let mut out = vec![number(version, "spawn_entity"), id];
	out.extend([7; 16]);
	match ty {
		0..128 => out.push(ty as u8),
		_ => out.extend([ty as u8 | 128, (ty >> 7) as u8]),
	}
	out.extend([0; 29]);
	out
}

fn send(cx: &mut Session, from: Version, to: Version, packet: &[u8]) -> Vec<Vec<u8>> {
	convert(Root::PlayToClient, from, to, packet, cx).unwrap()
}

#[test]
fn an_entity_has_the_type_of_each_version() {
	let (new, old) = (Version::V26_4_1, Version::V1_8);
	let mut cx = Session::new();
	for (id, entity, types) in [
		(1, "cow", ["cow", "cow", "cow", "cow"]),
		(2, "bee", ["bee", "bee", "pufferfish", "squid"]),
		(
			3,
			"zombified_piglin",
			[
				"zombified_piglin",
				"zombified_piglin",
				"zombie_pigman",
				"zombie_pigman",
			],
		),
		(4, "husk", ["husk", "husk", "husk", "zombie"]),
	] {
		send(&mut cx, new, old, &spawn(new, id, entity));
		let at = [new, Version::V1_20, Version::V1_13, old];
		assert_eq!(at.map(|v| cx.entity(v, id.into())), types);
	}
	assert_eq!(cx.entity(new, 5), "");
	let few = cx.known.entities.len();
	assert!(few <= 12, "{few}");
	send(
		&mut cx,
		new,
		old,
		&[number(new, "entity_destroy"), 3, 2, 3, 4],
	);
	assert_eq!((cx.entity(old, 1), cx.entity(old, 2)), ("cow", ""));
	assert_eq!(cx.known.entities.len(), 1);
}

#[test]
fn packets_that_only_record_stay_bytes() {
	let (from, to) = (Version::V26_4, Version::V26_4_1);
	let mut cx = Session::new();
	let mut packet = spawn(from, 9, "cow");
	packet.push(42);
	assert_eq!(send(&mut cx, from, to, &packet), [packet]);
	assert_eq!(cx.entity(to, 9), "cow");
	let destroy = [number(from, "entity_destroy"), 1, 9];
	assert_eq!(send(&mut cx, from, to, &destroy), [destroy]);
	assert!(cx.known.entities.is_empty());
}

#[test]
fn a_new_world_leaves_only_the_player() {
	let (from, to) = (Version::V1_8, Version::V1_9);
	let mut cx = Session::new();
	let mut login = vec![1, 0, 0, 0, 42, 0, 0, 0, 20, 4];
	login.extend(b"flat\0");
	send(&mut cx, from, to, &login);
	let mut boat = vec![14, 7, 1];
	boat.resize(21, 0);
	send(&mut cx, from, to, &boat);
	assert_eq!((cx.entity(to, 42), cx.entity(to, 7)), ("player", "boat"));
	let mut respawn = vec![7, 0, 0, 0, 1, 0, 0, 4];
	respawn.extend(b"flat");
	send(&mut cx, from, to, &respawn);
	assert_eq!((cx.entity(to, 42), cx.entity(to, 7)), ("player", ""));
}
