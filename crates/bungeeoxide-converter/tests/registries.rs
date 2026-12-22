use bungeeoxide_converter::generated::convert::packet_name;
use bungeeoxide_converter::generated::convert::v1_21_5::{
	configuration_to_client_packet_registry_data as registry_data,
	configuration_to_client_packet_registry_data_entries_items as entry,
};
use bungeeoxide_converter::generated::convert::{v1_21_9, v1_21_11, v26_4};
use bungeeoxide_converter::pds::{Input, Output};
use bungeeoxide_converter::registry::session::vanilla;
use bungeeoxide_converter::{Root, Session, Version, convert};
use bungeeoxide_nbt::{Entry, Payload, Tag};
use std::collections::BTreeSet;

const CAPTURED: &[Version] = &[
	Version::V1_20_5,
	Version::V1_21_1,
	Version::V1_21_3,
	Version::V1_21_11,
	Version::V26_1,
	Version::V26_2,
	Version::V26_3,
	Version::V26_4,
];

const REGISTRY_DATA: u8 = 7;
const ROOT: Root = Root::ConfigurationToClient;

type Entries = Vec<(String, Tag)>;

fn send(
	from: Version,
	to: Version,
	id: &str,
	entries: &Entries,
	cx: &mut Session,
) -> Option<Entries> {
	let packet = registry_data::Ty {
		id: id.to_owned(),
		entries: entries
			.iter()
			.map(|(key, value)| entry::Ty {
				key: key.clone(),
				value: Some(value.clone()),
			})
			.collect(),
	};
	let mut out = Output::new();
	registry_data::serialize(&packet, &mut out).unwrap();
	let mut data = vec![REGISTRY_DATA];
	data.extend(out.into_inner());
	assert_eq!(packet_name(ROOT, from, &data), Some("registry_data"));
	let packets = convert(ROOT, from, to, &data, cx).unwrap();
	assert!(packets.len() <= 1);
	let packet = packets.first()?;
	assert_eq!(packet_name(ROOT, to, packet), Some("registry_data"));
	let got = registry_data::deserialize(&mut Input::new(&packet[1..])).unwrap();
	assert_eq!(got.id, id);
	Some(
		got.entries
			.into_iter()
			.map(|e| (e.key, e.value.unwrap()))
			.collect(),
	)
}

fn entries(version: Version, id: &str) -> Option<&'static Entries> {
	vanilla(version)
		.iter()
		.find(|r| r.id == id)
		.map(|r| &r.entries)
}

fn vanilla_entry(from: Version, to: Version, id: &str, key: &str) -> Payload {
	let got = send(
		from,
		to,
		id,
		entries(from, id).unwrap(),
		&mut Session::new(),
	);
	let (_, tag) = got.unwrap().into_iter().find(|(k, _)| k == key).unwrap();
	tag.value
}

fn names(p: &Payload) -> BTreeSet<String> {
	p.as_compound()
		.into_iter()
		.flatten()
		.map(|e| e.name.to_string())
		.collect()
}

fn fields(id: &str, value: &Payload) -> BTreeSet<String> {
	let mut out = names(value);
	if id == "minecraft:worldgen/biome" {
		let effects = value.field("effects").map(names).unwrap_or_default();
		out.extend(effects.into_iter().map(|f| format!("effects.{f}")));
	}
	out
}

fn differences(from: Version, to: Version) -> Vec<String> {
	let mut cx = Session::new();
	let mut out = Vec::new();
	for sent in vanilla(from) {
		let id = &sent.id;
		let Some(got) = send(from, to, id, &sent.entries, &mut cx) else {
			continue;
		};
		let Some(expected) = entries(to, id) else {
			out.push(format!("{from} -> {to}: {id} is unknown"));
			continue;
		};
		let sets: Vec<_> = expected.iter().map(|(_, v)| fields(id, &v.value)).collect();
		let known: BTreeSet<_> = sets.iter().flatten().cloned().collect();
		let mut required = sets
			.into_iter()
			.reduce(|a, b| a.intersection(&b).cloned().collect())
			.unwrap_or_default();
		required.remove("attributes");
		for (key, value) in &got {
			let got = fields(id, &value.value);
			for f in got.difference(&known) {
				out.push(format!("{from} -> {to}: {id} {key} has {f}"));
			}
			for f in required.difference(&got) {
				out.push(format!("{from} -> {to}: {id} {key} lacks {f}"));
			}
		}
	}
	out
}

#[test]
fn converted_entries_have_the_fields_of_vanilla() {
	let mut out = Vec::new();
	for &from in CAPTURED {
		for &to in CAPTURED {
			if from != to {
				out.extend(differences(from, to));
			}
		}
	}
	assert!(out.is_empty(), "{}", out.join("\n"));
}

#[test]
fn trims_follow_every_version() {
	const MATERIAL: &str = "minecraft:trim_material";
	const PATTERN: &str = "minecraft:trim_pattern";
	const IRON: &str = "minecraft:iron";
	let old = vanilla_entry(Version::V1_21_3, Version::V1_21_4, MATERIAL, IRON);
	assert_eq!(
		names(&old),
		BTreeSet::from(
			[
				"asset_name",
				"description",
				"ingredient",
				"override_armor_assets"
			]
			.map(str::to_owned)
		)
	);
	let new = vanilla_entry(Version::V1_21_3, Version::V1_21_5, MATERIAL, IRON);
	assert_eq!(
		names(&new),
		BTreeSet::from(["asset_name", "description", "override_armor_assets"].map(str::to_owned))
	);
	assert_eq!(
		new.field("override_armor_assets")
			.unwrap()
			.field("minecraft:iron"),
		Some(&Payload::from("iron_darker"))
	);
	let pattern = vanilla_entry(
		Version::V1_21_3,
		Version::V1_21_5,
		PATTERN,
		"minecraft:bolt",
	);
	assert_eq!(pattern.field("template_item"), None);

	for from in [Version::V1_21_11, Version::V26_4] {
		for (id, fields) in [
			(
				MATERIAL,
				&["ingredient", "item_model_index", "override_armor_materials"][..],
			),
			(PATTERN, &["template_item"]),
		] {
			for (key, native) in entries(Version::V1_21_3, id).unwrap() {
				let got = vanilla_entry(from, Version::V1_21_3, id, key);
				for field in fields {
					assert_eq!(
						got.field(field),
						native.value.field(field),
						"{from} {key} {field}"
					);
				}
			}
		}
	}
	let copper = vanilla_entry(
		Version::V1_21_11,
		Version::V1_21_3,
		MATERIAL,
		"minecraft:copper",
	);
	assert_eq!(copper.field("override_armor_materials"), None);
}

#[test]
fn dimension_types_are_rebuilt_for_old_clients() {
	const ID: &str = "minecraft:dimension_type";
	let native = entries(Version::V1_21_9, ID).unwrap();
	let there = send(
		Version::V1_21_9,
		Version::V1_21_11,
		ID,
		native,
		&mut Session::new(),
	)
	.unwrap();
	let captured = entries(Version::V1_21_11, ID).unwrap();
	for from in [&there, captured] {
		let back = send(
			Version::V1_21_11,
			Version::V1_21_9,
			ID,
			from,
			&mut Session::new(),
		)
		.unwrap();
		for (key, value) in native {
			let (_, got) = back.iter().find(|(k, _)| k == key).unwrap();
			for field in [
				"bed_works",
				"effects",
				"fixed_time",
				"has_raids",
				"natural",
				"piglin_safe",
				"respawn_anchor_works",
				"ultrawarm",
			] {
				assert_eq!(
					got.value.field(field),
					value.value.field(field),
					"{key} {field}"
				);
			}
		}
	}
	let cloud = |to| {
		vanilla_entry(Version::V1_21_11, to, ID, "minecraft:overworld")
			.field("cloud_height")
			.cloned()
	};
	assert_eq!(cloud(Version::V1_21_6), Some(Payload::Int(192)));
	assert_eq!(cloud(Version::V1_21_5), None);
}

#[test]
fn dimension_types_match_vanilla_timelines() {
	const ID: &str = "minecraft:dimension_type";
	for (key, value) in entries(Version::V1_21_11, ID).unwrap() {
		let got = vanilla_entry(Version::V1_21_9, Version::V1_21_11, ID, key);
		assert_eq!(names(&got), names(&value.value), "{key}");
		for field in ["timelines", "skybox", "cardinal_light"] {
			assert_eq!(got.field(field), value.value.field(field), "{key} {field}");
		}
	}
}

#[test]
fn biome_sounds_survive_the_way_down() {
	const ID: &str = "minecraft:worldgen/biome";
	let biome =
		|to, key: &str| vanilla_entry(Version::V1_21_11, to, ID, &format!("minecraft:{key}"));
	let mood = |key| {
		let biome = biome(Version::V1_21_9, key);
		let mood = biome.field("effects").unwrap().field("mood_sound").unwrap();
		mood.field("sound").cloned()
	};
	assert_eq!(mood("plains"), Some(Payload::from("ambient.cave")));
	assert_eq!(
		mood("basalt_deltas"),
		Some(Payload::from("minecraft:ambient.basalt_deltas.mood"))
	);
	let volume = |to| {
		biome(to, "pale_garden")
			.field("effects")
			.unwrap()
			.field("music_volume")
			.cloned()
	};
	assert_eq!(volume(Version::V1_21_4), Some(Payload::Float(0.0)));
	assert_eq!(volume(Version::V1_21_3), None);

	let quiet = Tag::new(Payload::Compound(vec![Entry::new(
		"effects",
		Payload::Compound(vec![Entry::new("music_volume", Payload::Float(0.0))]),
	)]));
	let up = send(
		Version::V1_21_9,
		Version::V1_21_11,
		ID,
		&vec![("minecraft:quiet".to_owned(), quiet)],
		&mut Session::new(),
	)
	.unwrap();
	let value = &up[0].1.value;
	assert_eq!(
		value
			.field("attributes")
			.unwrap()
			.field("audio/music_volume"),
		Some(&Payload::Float(0.0))
	);
	assert_eq!(value.field("effects").unwrap().field("music_volume"), None);
}

fn configured(
	to: Version,
	timelines: Option<&[&str]>,
	tags: bool,
	cx: &mut Session,
) -> Vec<Vec<u8>> {
	use v1_21_9::configuration_to_client_packet as packet;
	let mut packets = Vec::new();
	if let Some(keys) = timelines {
		packets.push(packet::Ty::RegistryData(registry_data::Ty {
			id: "minecraft:timeline".to_owned(),
			entries: keys
				.iter()
				.map(|key| entry::Ty {
					key: format!("minecraft:{key}"),
					value: Some(Tag::new(Payload::Compound(vec![]))),
				})
				.collect(),
		}));
	}
	if tags {
		packets.push(packet::Ty::Tags(vec![]));
	}
	packets.push(packet::Ty::FinishConfiguration(
		v1_21_9::configuration_to_client_packet_finish_configuration::Ty {},
	));
	packets
		.iter()
		.flat_map(|p| {
			let mut out = Output::new();
			packet::serialize(p, &mut out).unwrap();
			convert(ROOT, Version::V1_21_9, to, &out.into_inner(), cx).unwrap()
		})
		.collect()
}

fn check_timelines(to: Version, packets: &[Vec<u8>]) {
	let mut sent = Vec::new();
	let mut tags = Vec::new();
	for data in packets {
		match packet_name(ROOT, to, data) {
			Some("registry_data") => {
				let r = registry_data::deserialize(&mut Input::new(&data[1..])).unwrap();
				if r.id == "minecraft:timeline" {
					assert!(tags.is_empty());
					sent.push(r.entries);
				}
			}
			Some("tags") => {
				let mut input = Input::new(data);
				let groups = match to {
					Version::V1_21_11 => {
						match v1_21_11::configuration_to_client_packet::deserialize(&mut input) {
							Ok(v1_21_11::configuration_to_client_packet::Ty::Tags(t)) => t,
							other => panic!("{other:?}"),
						}
					}
					_ => match v26_4::configuration_to_client_packet::deserialize(&mut input) {
						Ok(v26_4::configuration_to_client_packet::Ty::Tags(t)) => t,
						other => panic!("{other:?}"),
					},
				};
				tags.extend(
					groups
						.into_iter()
						.filter(|g| g.tag_type == "minecraft:timeline"),
				);
			}
			_ => {}
		}
	}
	let [entries] = sent.as_slice() else {
		panic!("{to}: {} timeline registries", sent.len())
	};
	let [group] = tags.as_slice() else {
		panic!("{to}: {} timeline tag groups", tags.len())
	};
	let named: Vec<(&str, Vec<&str>)> = group
		.tags
		.iter()
		.map(|t| {
			let names = t
				.entries
				.iter()
				.map(|id| entries[*id as usize].key.as_str());
			(t.tag_name.as_str(), names.collect())
		})
		.collect();
	let villagers = "minecraft:villager_schedule";
	assert_eq!(
		named,
		[
			("minecraft:universal", vec![villagers]),
			(
				"minecraft:in_overworld",
				vec![
					villagers,
					"minecraft:day",
					"minecraft:moon",
					"minecraft:early_game"
				]
			),
			("minecraft:in_nether", vec![villagers]),
			("minecraft:in_end", vec![villagers]),
		]
	);
}

#[test]
fn timeline_tags_name_the_sent_timelines() {
	let own = ["moon", "villager_schedule", "early_game", "extra", "day"];
	for to in [Version::V1_21_11, Version::V26_4] {
		for tags in [true, false] {
			let mut cx = Session::new();
			for timelines in [None, Some(&own[..]), None] {
				check_timelines(to, &configured(to, timelines, tags, &mut cx));
			}
		}
	}
}
