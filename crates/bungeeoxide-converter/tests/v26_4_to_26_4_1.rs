use bungeeoxide_converter::generated::convert::{Root, convert, v26_4 as a, v26_4_1 as b};
use bungeeoxide_converter::pds::{Input, Output};
use bungeeoxide_converter::registry;
use bungeeoxide_converter::{Session, Version, version_of};

const OLD: Version = Version::V26_4;
const NEW: Version = Version::V26_4_1;

fn old(name: &str, value: &str) -> Vec<u8> {
	let mut o = Output::new();
	a::play_to_server_packet::serialize(
		&a::play_to_server_packet::Ty::SetGameRule(vec![a::game_rule::Ty {
			name: name.into(),
			value: value.into(),
		}]),
		&mut o,
	)
	.unwrap();
	o.into_inner()
}

fn new(name: i32, value: &str) -> Vec<u8> {
	let mut o = Output::new();
	b::play_to_server_packet::serialize(
		&b::play_to_server_packet::Ty::SetGameRule(vec![
			b::play_to_server_packet_set_game_rule_items::Ty {
				name,
				value: value.into(),
			},
		]),
		&mut o,
	)
	.unwrap();
	o.into_inner()
}

#[test]
fn releases_have_their_protocols() {
	assert_eq!(version_of(778), Some(OLD));
	assert_eq!(version_of(779), Some(NEW));
	assert_eq!(registry::data_version(OLD), Some(5136));
	assert_eq!(registry::data_version(NEW), Some(5141));
}

#[test]
fn game_rules_are_sent_by_id() {
	let up = |data: &[u8]| convert(Root::PlayToServer, OLD, NEW, data, &mut Session::new());
	let down = |data: &[u8]| convert(Root::PlayToServer, NEW, OLD, data, &mut Session::new());
	for (name, id) in [
		("advance_time", 0),
		("pvp", 38),
		("water_source_conversion", 58),
	] {
		let key = format!("minecraft:{name}");
		assert_eq!(up(&old(&key, "1")).unwrap(), vec![new(id, "1")]);
		assert_eq!(down(&new(id, "1")).unwrap(), vec![old(&key, "1")]);
	}
	assert!(up(&old("example:custom", "1")).is_err());
	assert!(down(&new(59, "1")).is_err());
	assert!(down(&new(-1, "1")).is_err());
}

#[test]
fn everything_else_is_unchanged() {
	let mut o = Output::new();
	b::play_to_client_packet::serialize(
		&b::play_to_client_packet::Ty::WorldEvent(b::play_to_client_packet_world_event::Ty {
			effect_id: 1055,
			location: b::position::Ty { x: 1, y: 2, z: 3 },
			data: 0,
			global: false,
		}),
		&mut o,
	)
	.unwrap();
	let data = o.into_inner();
	let out = convert(Root::PlayToClient, NEW, OLD, &data, &mut Session::new()).unwrap();
	assert_eq!(out, vec![data.clone()]);
	a::play_to_client_packet::deserialize(&mut Input::new(&data)).unwrap();
}
