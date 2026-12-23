use bungeeoxide_converter::generated::convert::{Packet, RegistryKey, v1_2_5, v1_3_2};
use bungeeoxide_converter::{Root, Session, Version, convert};

fn converted(root: Root, from: Version, to: Version, packet: impl Into<Packet>) -> Vec<Packet> {
	let bytes = packet.into().encode().unwrap();
	let out = convert(root, from, to, &bytes, &mut Session::new()).unwrap();
	out.iter()
		.map(|b| Packet::decode(root, to, b).unwrap())
		.collect()
}

#[test]
fn handshakes_join_name_and_address() {
	use v1_2_5::play_to_server_packet as old;
	use v1_3_2::play_to_server_packet as new;
	let packet = new::Ty::SetProtocol(v1_3_2::play_to_server_packet_set_protocol::Ty {
		protocol_version: 39,
		username: "Notch".into(),
		server_host: "example.com".into(),
		server_port: 25566,
	});
	let out = converted(Root::PlayToServer, Version::V1_3_2, Version::V1_2_5, packet);
	let expected = old::Ty::SetProtocol(v1_2_5::play_to_server_packet_set_protocol::Ty {
		username_and_host: "Notch;example.com:25566".into(),
	});
	let out: Vec<_> = out.iter().map(|p| p.encode().unwrap()).collect();
	assert_eq!(out, [Packet::from(expected).encode().unwrap()]);
}

#[test]
fn a_brewing_stand_gets_its_totals() {
	let open = |inventory_type: u8| {
		let bytes = [0x3b, 5, inventory_type, 8, 0, 1, b'a'];
		Packet::decode(Root::PlayToClient, Version::V26_2, &bytes).unwrap()
	};
	let kinds = |inventory_type: u8| {
		let out = converted(
			Root::PlayToClient,
			Version::V26_2,
			Version::V26_3,
			open(inventory_type),
		);
		out.iter().map(|p| p.name().to_owned()).collect::<Vec<_>>()
	};
	assert_eq!(
		kinds(11),
		["open_window", "craft_progress_bar", "craft_progress_bar"]
	);
	assert_eq!(kinds(12), ["open_window"]);
}

#[test]
fn statistics_follow_their_registries_through_every_version() {
	let id =
		|version: Version, key: RegistryKey, name: &str| key.id_of(version, name).unwrap() as u8;
	let (old, new) = (Version::V1_14_4, Version::V1_21_5);
	let bytes = |version: Version, number: u8| {
		let item = id(version, RegistryKey::Item, "grass_block");
		let block = id(version, RegistryKey::Block, "grass_block");
		let pig = id(version, RegistryKey::EntityType, "pig");
		vec![number, 4, 0, block, 1, 2, item, 2, 6, pig, 3, 8, 1, 4]
	};
	let (up, down) = (bytes(old, 0x07), bytes(new, 0x03));
	assert_ne!(up[1..], down[1..]);
	let mut cx = Session::new();
	let root = Root::PlayToClient;
	assert_eq!(
		convert(root, old, new, &up, &mut cx).unwrap(),
		[down.clone()]
	);
	assert_eq!(convert(root, new, old, &down, &mut cx).unwrap(), [up]);
}
