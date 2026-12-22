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

fn direct(name: &str) -> Payload {
	Payload::Compound(vec![Entry::new("sound_id", name)])
}

#[test]
fn songs_with_new_sounds_reach_older_clients() {
	for (from, to, new, heard) in [
		(
			Version::V1_21_6,
			Version::V1_21_5,
			"tears",
			Some("precipice"),
		),
		(
			Version::V1_21_6,
			Version::V1_21_4,
			"tears",
			Some("precipice"),
		),
		(
			Version::V1_21_8,
			Version::V1_21_6,
			"lava_chicken",
			Some("pigstep"),
		),
		(Version::V26_2, Version::V26_1, "bounce", None),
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
				match heard {
					Some(name) => Payload::from(format!("minecraft:music_disc.{name}")),
					None => direct(&format!("minecraft:music_disc.{new}")),
				},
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
	let packet = |id: i32| {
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
	};
	let newest = Version::V26_4_1;
	for &to in Version::span(Version::V1_19_4..newest) {
		let out = convert(
			Root::PlayToClient,
			newest,
			to,
			&packet(id(newest)),
			&mut Session::new(),
		)
		.unwrap();
		let [data] = out.as_slice() else {
			panic!("{to}: {out:?}")
		};
		let wire = data[1..]
			.iter()
			.take(2)
			.enumerate()
			.fold(0i32, |v, (i, b)| v | i32::from(b & 0x7f) << (7 * i));
		assert_eq!(wire - 1, id(to), "{newest} -> {to}");
		let back = convert(Root::PlayToClient, to, newest, data, &mut Session::new()).unwrap();
		assert_eq!(back, vec![packet(id(newest))], "{to} -> {newest}");
	}
}
