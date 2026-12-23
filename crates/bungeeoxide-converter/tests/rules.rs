use bungeeoxide_converter::generated::convert::{Packet, v1_2_5, v1_3_2};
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
