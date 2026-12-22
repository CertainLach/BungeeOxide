use bungeeoxide_converter::Session;
use bungeeoxide_converter::generated::convert::{
	Root, Version, convert, packet_name, v1_8, v1_12_2,
};
use bungeeoxide_converter::pds::{Input, Output};
use bungeeoxide_converter::registry::{self, sounds};

fn encode<T, E: std::fmt::Debug>(
	v: &T,
	ser: fn(&T, &mut Output) -> bungeeoxide_converter::pds::Result<(), E>,
) -> Vec<u8> {
	let mut o = Output::new();
	ser(v, &mut o).unwrap();
	o.into_inner()
}

fn contains(haystack: &[u8], needle: &str) -> bool {
	haystack
		.windows(needle.len())
		.any(|w| w == needle.as_bytes())
}

#[test]
fn numeric_sounds_reach_1_8_by_name() {
	let id = registry::names(Version::V1_12_2, "sounds")
		.unwrap()
		.id("entity.zombie.ambient")
		.unwrap();
	let p = v1_12_2::play_to_client_packet::Ty::SoundEffect(
		v1_12_2::play_to_client_packet_sound_effect::Ty {
			sound_id: id as i32,
			sound_category: 5,
			x: 80,
			y: 512,
			z: -40,
			volume: 1.0,
			pitch: 1.0,
		},
	);
	let data = encode(&p, v1_12_2::play_to_client_packet::serialize);
	let out = convert(
		Root::PlayToClient,
		Version::V1_12_2,
		Version::V1_8,
		&data,
		&mut Session::new(),
	)
	.unwrap();
	assert_eq!(out.len(), 1);
	let v1_8::play_to_client_packet::Ty::NamedSoundEffect(s) =
		v1_8::play_to_client_packet::deserialize(&mut Input::new(&out[0])).unwrap()
	else {
		panic!("expected a named sound");
	};
	assert_eq!(s.sound_name, "mob.zombie.say");
	assert_eq!((s.x, s.y, s.z, s.pitch), (80, 512, -40, 63));
}

#[test]
fn elytra_wind_reaches_1_8_as_minecart_wind() {
	let id = registry::names(Version::V1_12_2, "sounds")
		.unwrap()
		.id("item.elytra.flying")
		.unwrap();
	let p = v1_12_2::play_to_client_packet::Ty::SoundEffect(
		v1_12_2::play_to_client_packet_sound_effect::Ty {
			sound_id: id as i32,
			sound_category: 7,
			x: 0,
			y: 0,
			z: 0,
			volume: 1.0,
			pitch: 1.0,
		},
	);
	let data = encode(&p, v1_12_2::play_to_client_packet::serialize);
	let out = convert(
		Root::PlayToClient,
		Version::V1_12_2,
		Version::V1_8,
		&data,
		&mut Session::new(),
	)
	.unwrap();
	assert_eq!(out.len(), 1);
	let v1_8::play_to_client_packet::Ty::NamedSoundEffect(s) =
		v1_8::play_to_client_packet::deserialize(&mut Input::new(&out[0])).unwrap()
	else {
		panic!("expected a named sound");
	};
	assert_eq!(s.sound_name, "minecart.inside");
}

#[test]
fn legacy_sound_names_reach_26_1() {
	let p = v1_8::play_to_client_packet::Ty::NamedSoundEffect(
		v1_8::play_to_client_packet_named_sound_effect::Ty {
			sound_name: "mob.zombie.say".to_owned(),
			x: 80,
			y: 512,
			z: -40,
			volume: 1.0,
			pitch: 63,
		},
	);
	let data = encode(&p, v1_8::play_to_client_packet::serialize);
	let to = Version::V26_1;
	let out = convert(
		Root::PlayToClient,
		Version::V1_8,
		to,
		&data,
		&mut Session::new(),
	)
	.unwrap();
	assert_eq!(out.len(), 1);
	assert_eq!(
		packet_name(Root::PlayToClient, to, &out[0]),
		Some("sound_effect")
	);
	assert!(!contains(&out[0], "mob.zombie.say"));
}

#[test]
fn every_sound_has_a_substitute_in_the_previous_version() {
	let silent: Vec<_> = sounds::SUBSTITUTES
		.iter()
		.filter(|s| s.substitute.is_none())
		.map(|s| (s.into, s.sound))
		.collect();
	assert_eq!(silent, [(Version::V1_19_3, "intentionally_empty")]);
	let mut missing = Vec::new();
	for pair in Version::ALL.windows(2) {
		let (into, from) = (pair[0], pair[1]);
		let (Some(_), Some(list)) = (
			registry::names(into, "sounds"),
			registry::names(from, "sounds"),
		) else {
			continue;
		};
		for (id, name) in &list.names {
			if registry::remap_name("sounds", from, into, *id).is_none()
				&& !silent.contains(&(into, name.as_str()))
			{
				missing.push(format!("{from} -> {into}: {name}"));
			}
		}
	}
	missing.sort();
	assert!(missing.is_empty(), "run just sounds: {missing:#?}");
}

#[test]
fn sound_substitutes_are_reviewed_and_known() {
	let mut seen = std::collections::HashSet::new();
	for s in sounds::SUBSTITUTES.iter() {
		let row = format!("{} {}", s.into, s.sound);
		assert!(matches!(s.origin, "via" | "own"), "{row} is {}", s.origin);
		assert!(seen.insert((s.into, s.sound)), "{row} is listed twice");
		let list = registry::names(s.into, "sounds").unwrap();
		assert!(
			s.substitute.is_none_or(|n| list.id(n).is_some()),
			"{row} has an unknown substitute {:?}",
			s.substitute
		);
	}
}
