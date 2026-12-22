use bungeeoxide_converter::generated::convert::{Root, convert, packet_name};
use bungeeoxide_converter::generated::convert::{v1_21_5, v26_4_1};
use bungeeoxide_converter::pds::{Input, Output};
use bungeeoxide_converter::registry;
use bungeeoxide_converter::{Session, Version};
use bungeeoxide_nbt::{Entry, Payload, Tag};

use v1_21_5::configuration_to_client_packet as config;
use v1_21_5::configuration_to_client_packet_registry_data as registry_data;
use v1_21_5::configuration_to_client_packet_registry_data_entries_items as entry;

fn encode(id: &str, entries: Vec<(String, Payload)>) -> Vec<u8> {
	let mut o = Output::new();
	config::serialize(
		&config::Ty::RegistryData(registry_data::Ty {
			id: id.to_owned(),
			entries: entries
				.into_iter()
				.map(|(key, value)| entry::Ty {
					key,
					value: Some(Tag::new(value)),
				})
				.collect(),
		}),
		&mut o,
	)
	.unwrap();
	o.into_inner()
}

fn down(from: Version, to: Version, data: &[u8]) -> Vec<(String, Payload)> {
	let out = convert(
		Root::ConfigurationToClient,
		from,
		to,
		data,
		&mut Session::new(),
	)
	.unwrap();
	let mut entries = Vec::new();
	for data in &out {
		if packet_name(Root::ConfigurationToClient, to, data) != Some("registry_data") {
			continue;
		}
		let config::Ty::RegistryData(r) = config::deserialize(&mut Input::new(data)).unwrap()
		else {
			panic!("{out:?}")
		};
		entries.extend(
			r.entries
				.into_iter()
				.filter_map(|e| Some((e.key, e.value?.value))),
		);
	}
	entries
}

fn song(sound: &str) -> Payload {
	Payload::Compound(vec![
		Entry::new("comparator_output", 10),
		Entry::new(
			"description",
			vec![Entry::new("translate", "jukebox_song.minecraft.tears")],
		),
		Entry::new("length_in_seconds", 175.0f32),
		Entry::new("sound_event", sound),
	])
}

fn sounds(entries: &[(String, Payload)]) -> Vec<Payload> {
	entries
		.iter()
		.map(|(_, e)| e.field("sound_event").unwrap().clone())
		.collect()
}

#[test]
fn songs_with_new_sounds_reach_older_clients() {
	for (from, to, new, heard) in [
		(Version::V1_21_6, Version::V1_21_5, "tears", "precipice"),
		(Version::V1_21_6, Version::V1_21_4, "tears", "precipice"),
		(
			Version::V1_21_8,
			Version::V1_21_6,
			"lava_chicken",
			"pigstep",
		),
		(Version::V26_2, Version::V26_1, "bounce", "13"),
	] {
		let data = encode(
			"minecraft:jukebox_song",
			vec![
				("minecraft:13".into(), song("minecraft:music_disc.13")),
				(
					"minecraft:new".into(),
					song(&format!("minecraft:music_disc.{new}")),
				),
				("example:own".into(), song("example:own")),
			],
		);
		let out = down(from, to, &data);
		assert_eq!(
			out.iter().map(|(k, _)| k.as_str()).collect::<Vec<_>>(),
			["minecraft:13", "minecraft:new", "example:own"]
		);
		assert_eq!(
			sounds(&out),
			[
				Payload::from("minecraft:music_disc.13"),
				Payload::from(format!("minecraft:music_disc.{heard}")),
				Payload::from("example:own"),
			],
			"{from} -> {to}"
		);
	}
}

fn unknown(version: Version, field: &str, value: &Payload, all: &[Version], out: &mut Vec<String>) {
	match value {
		Payload::String(s) if field != "sound_id" => {
			let name = s.strip_prefix("minecraft:").unwrap_or(s);
			let known = |v: Version| registry::names(v, "sounds").unwrap().id(name).is_some();
			if name.contains('.') && !known(version) && all.iter().any(|v| known(*v)) {
				out.push(format!("{field}: {s}"));
			}
		}
		Payload::Compound(entries) => {
			for e in entries {
				unknown(version, &e.name, &e.value, all, out);
			}
		}
		Payload::List(l) => {
			for v in l.values() {
				unknown(version, field, &v, all, out);
			}
		}
		_ => {}
	}
}

#[test]
fn vanilla_registries_name_only_known_sounds() {
	let versions = Version::span(Version::V1_21_1..);
	let mut checked = 0;
	for &from in versions {
		let login: serde_json::Value =
			serde_json::from_str(registry::login_packet(from).unwrap()).unwrap();
		for (id, r) in login["dimensionCodec"].as_object().unwrap() {
			let Some(list) = r["entries"].as_array() else {
				continue;
			};
			let entries: Vec<(String, Payload)> = list
				.iter()
				.filter_map(|e| {
					let value = bungeeoxide_nbt::json::typed::read(e.get("value")?)?;
					Some((e["key"].as_str()?.to_owned(), value))
				})
				.collect();
			if entries.is_empty() {
				continue;
			}
			let data = encode(id, entries);
			for &to in versions.iter().filter(|v| **v < from) {
				let mut bad = Vec::new();
				for (key, value) in down(from, to, &data) {
					unknown(to, &key, &value, versions, &mut bad);
					checked += 1;
				}
				assert!(bad.is_empty(), "{from} -> {to} {id}: {bad:?}");
			}
		}
	}
	assert!(checked > 1000);
}

fn sound_effect(id: i32) -> Vec<u8> {
	let mut o = Output::new();
	v26_4_1::play_to_client_packet::serialize(
		&v26_4_1::play_to_client_packet::Ty::SoundEffect(
			v26_4_1::play_to_client_packet_sound_effect::Ty {
				sound: v26_4_1::item_sound_holder::Ty::Id(id),
				sound_category: v26_4_1::sound_source::Ty::Master,
				x: 0,
				y: 512,
				z: 0,
				volume: 1.0,
				pitch: 1.0,
				seed: 0,
			},
		),
		&mut o,
	)
	.unwrap();
	o.into_inner()
}

fn sound_id(data: &[u8]) -> i32 {
	data[1..]
		.iter()
		.take(2)
		.enumerate()
		.fold(0i32, |v, (i, b)| v | i32::from(b & 0x7f) << (7 * i))
		- 1
}

#[test]
fn new_sounds_reach_older_clients_as_their_substitute() {
	let newest = Version::V26_4_1;
	for (to, sound, heard) in [
		(
			Version::V26_3,
			"entity.frostbite.hurt",
			"entity.zombie.hurt",
		),
		(
			Version::V1_21_1,
			"entity.creaking.activate",
			"block.nether_wood_door.open",
		),
		(
			Version::V1_20_2,
			"block.trial_spawner.eject_item",
			"block.dispenser.dispense",
		),
		(Version::V1_19_4, "block.sponge.break", "block.grass.break"),
	] {
		let id = registry::names(newest, "sounds")
			.unwrap()
			.id(sound)
			.unwrap() as i32;
		let out = convert(
			Root::PlayToClient,
			newest,
			to,
			&sound_effect(id),
			&mut Session::new(),
		)
		.unwrap();
		let [data] = out.as_slice() else {
			panic!("{to}: {out:?}")
		};
		assert_eq!(
			registry::names(to, "sounds")
				.unwrap()
				.name(sound_id(data) as u32),
			Some(heard),
			"{newest} -> {to} {sound}"
		);
	}
}

#[test]
fn sound_ids_keep_their_sound_between_every_version() {
	let name = "entity.player.levelup";
	let id = |v: Version| registry::names(v, "sounds").unwrap().id(name).unwrap() as i32;
	for &v in Version::span(Version::V1_19_3..) {
		assert_eq!(
			registry::names(v, "sounds").unwrap().name(0),
			Some("entity.allay.ambient_with_item"),
			"{v}"
		);
	}
	let newest = Version::V26_4_1;
	for &to in Version::span(Version::V1_19_4..newest) {
		let out = convert(
			Root::PlayToClient,
			newest,
			to,
			&sound_effect(id(newest)),
			&mut Session::new(),
		)
		.unwrap();
		let [data] = out.as_slice() else {
			panic!("{to}: {out:?}")
		};
		assert_eq!(sound_id(data), id(to), "{newest} -> {to}");
		let back = convert(Root::PlayToClient, to, newest, data, &mut Session::new()).unwrap();
		assert_eq!(back, vec![sound_effect(id(newest))], "{to} -> {newest}");
	}
}
