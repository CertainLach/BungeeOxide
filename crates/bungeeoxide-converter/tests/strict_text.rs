use bungeeoxide_converter::generated::convert::{Root, Version, convert, v1_8, v1_9, v1_9_4};
use bungeeoxide_converter::pds::{Input, Output};
use bungeeoxide_converter::{Session, step};
use bungeeoxide_nbt::Payload;

type C8 = v1_8::play_to_client_packet::Ty;
type C9 = v1_9::play_to_client_packet::Ty;
type C94 = v1_9_4::play_to_client_packet::Ty;

const LINES: [(&str, &str); 7] = [
	("\"\"", "{\"text\":\"\"}"),
	("\"say \\\"hi\\\"\"", "{\"text\":\"say \\\"hi\\\"\"}"),
	(
		"{\"text\":\"red\",\"color\":\"red\"}",
		"{\"text\":\"red\",\"color\":\"red\"}",
	),
	("[\"\",{\"text\":\"b\"}]", "[\"\",{\"text\":\"b\"}]"),
	("null", "{\"text\":\"\"}"),
	("", "{\"text\":\"\"}"),
	("plain \"text\"", "{\"text\":\"plain \\\"text\\\"\"}"),
];

fn encoded(p: C8) -> Vec<u8> {
	let mut o = Output::new();
	v1_8::play_to_client_packet::serialize(&p, &mut o).unwrap();
	o.into_inner()
}

fn up(p: C8) -> C9 {
	let out = step(
		Root::PlayToClient,
		Version::V1_8,
		Version::V1_9,
		&encoded(p),
		&mut Session::new(),
	)
	.unwrap();
	assert_eq!(out.len(), 1);
	v1_9::play_to_client_packet::deserialize(&mut Input::new(&out[0])).unwrap()
}

fn sign(lines: [&str; 4]) -> C8 {
	let [text1, text2, text3, text4] = lines.map(str::to_owned);
	C8::UpdateSign(v1_8::play_to_client_packet_update_sign::Ty {
		location: v1_8::position::Ty { x: 1, y: 2, z: 3 },
		text1,
		text2,
		text3,
		text4,
	})
}

#[test]
fn text_of_1_8_is_an_object_or_a_list_since_1_9() {
	use v1_8::play_to_client_packet_player_info_action::Ty as Action;
	use v1_8::play_to_client_packet_player_info_data_items_anon as anon;
	use v1_9::play_to_client_packet_player_info_data_items_anon::Ty as Anon9;
	let info = |action, anon| {
		C8::PlayerInfo(v1_8::play_to_client_packet_player_info::Ty {
			action,
			data: vec![v1_8::play_to_client_packet_player_info_data_items::Ty { uuid: 1, anon }],
		})
	};
	for (old, new) in LINES {
		let text = || old.to_owned();
		let C9::Chat(p) = up(C8::Chat(v1_8::play_to_client_packet_chat::Ty {
			message: text(),
			position: 0,
		})) else {
			panic!()
		};
		assert_eq!(p.message, new);
		assert_eq!(
			up(C8::KickDisconnect(text())),
			C9::KickDisconnect(new.into())
		);
		assert_eq!(
			up(C8::Title(v1_8::play_to_client_packet_title::Ty::V0(text()))),
			C9::Title(v1_9::play_to_client_packet_title::Ty::V0(new.into()))
		);
		assert_eq!(
			up(C8::Title(v1_8::play_to_client_packet_title::Ty::V1(text()))),
			C9::Title(v1_9::play_to_client_packet_title::Ty::V1(new.into()))
		);
		let C9::PlayerlistHeader(p) = up(C8::PlayerlistHeader(
			v1_8::play_to_client_packet_playerlist_header::Ty {
				header: text(),
				footer: text(),
			},
		)) else {
			panic!()
		};
		assert_eq!((p.header.as_str(), p.footer.as_str()), (new, new));
		let C9::OpenWindow(p) = up(C8::OpenWindow(
			v1_8::play_to_client_packet_open_window::Ty {
				window_id: 1,
				inventory_type: "minecraft:chest".into(),
				window_title: text(),
				slot_count: 27,
				entity_id: v1_8::play_to_client_packet_open_window_entity_id::Ty::Default(
					"minecraft:chest".into(),
				),
			},
		)) else {
			panic!()
		};
		assert_eq!(p.window_title, new);
		let C9::UpdateSign(p) = up(sign([old; 4])) else {
			panic!()
		};
		assert_eq!([p.text1, p.text2, p.text3, p.text4], [new; 4]);
		let C9::PlayerInfo(p) = up(info(
			Action::AddPlayer,
			anon::Ty::AddPlayer(Box::new(
				v1_8::play_to_client_packet_player_info_data_items_anon_add_player::Ty {
					name: "a".into(),
					properties: vec![],
					gamemode: 0,
					ping: 0,
					display_name: Some(text()),
				},
			)),
		)) else {
			panic!()
		};
		let Anon9::AddPlayer(added) = &p.data[0].anon else {
			panic!()
		};
		assert_eq!(added.display_name.as_deref(), Some(new));
		let C9::PlayerInfo(p) = up(info(
			Action::UpdateDisplayName,
			anon::Ty::UpdateDisplayName(Some(text())),
		)) else {
			panic!()
		};
		assert_eq!(p.data[0].anon, Anon9::UpdateDisplayName(Some(new.into())));
	}
}

#[test]
fn death_messages_of_1_8_are_plain_text() {
	use v1_8::play_to_client_packet_combat_event as old;
	use v1_9::play_to_client_packet_combat_event as new;
	for (text, json) in [
		("Steve died", "{\"text\":\"Steve died\"}"),
		(
			"[Admin] \"Steve\" died",
			"{\"text\":\"[Admin] \\\"Steve\\\" died\"}",
		),
		("\"Steve\" died", "{\"text\":\"\\\"Steve\\\" died\"}"),
	] {
		let packet = C8::CombatEvent(old::Ty::V2(
			v1_8::play_to_client_packet_combat_event_v2::Ty {
				player_id: 1,
				entity_id: 2,
				message: text.into(),
			},
		));
		let there = up(packet.clone());
		let C9::CombatEvent(new::Ty::V2(p)) = &there else {
			panic!()
		};
		assert_eq!(p.message, json);
		let mut o = Output::new();
		v1_9::play_to_client_packet::serialize(&there, &mut o).unwrap();
		let back = step(
			Root::PlayToClient,
			Version::V1_9,
			Version::V1_8,
			&o.into_inner(),
			&mut Session::new(),
		)
		.unwrap();
		assert_eq!(back, [encoded(packet)]);
	}
}

#[test]
fn empty_signs_of_1_8_are_readable_block_entities() {
	let out = convert(
		Root::PlayToClient,
		Version::V1_8,
		Version::V1_9_4,
		&encoded(sign(["\"\"", "\"a\"", "null", "{\"text\":\"b\"}"])),
		&mut Session::new(),
	)
	.unwrap();
	assert_eq!(out.len(), 1);
	let C94::TileEntityData(p) =
		v1_9_4::play_to_client_packet::deserialize(&mut Input::new(&out[0])).unwrap()
	else {
		panic!()
	};
	let nbt = p.nbt_data.unwrap();
	let Payload::Compound(tag) = &nbt.value else {
		panic!()
	};
	for (key, text) in [
		("Text1", "{\"text\":\"\"}"),
		("Text2", "{\"text\":\"a\"}"),
		("Text3", "{\"text\":\"\"}"),
		("Text4", "{\"text\":\"b\"}"),
	] {
		let line = tag.iter().find(|e| e.name == key).unwrap();
		assert_eq!(line.value, Payload::String(text.into()));
	}
}
