use crate::generated::convert::Version;
use crate::registry;
use bungeeoxide_nbt::{Entry, List, ListItems, Payload};

fn sound_field(name: &str) -> bool {
	name == "sound_event" || name.ends_with("sound")
}

const SOUND_GROUPS: &[(&str, &[&str])] = &[
	("crossbow_charging_sounds", &["start", "mid", "end"]),
	("audio/ambient_sounds", &["loop"]),
];

fn direct_sound(name: &str) -> Vec<Entry> {
	vec![Entry::new(
		"sound_id",
		Payload::String(format!("minecraft:{name}")),
	)]
}

enum Known {
	Same,
	Renamed(String),
	Missing(String),
}

fn known_sound(from: Version, to: Version, value: &str) -> Known {
	let name = value.strip_prefix("minecraft:").unwrap_or(value);
	let (Some(old), Some(new)) = (
		registry::names(from, "sounds"),
		registry::names(to, "sounds"),
	) else {
		return Known::Same;
	};
	if new.id(name).is_some() {
		return Known::Same;
	}
	let Some(id) = old.id(name) else {
		return Known::Same;
	};
	match registry::remap_name("sounds", from, to, id).and_then(|id| new.name(id)) {
		Some(renamed) => Known::Renamed(format!("minecraft:{renamed}")),
		None => Known::Missing(name.to_owned()),
	}
}

fn sound_value(from: Version, to: Version, value: &mut Payload) {
	match value {
		Payload::String(s) => match known_sound(from, to, s) {
			Known::Same => {}
			Known::Renamed(name) => *s = name,
			Known::Missing(name) => *value = Payload::Compound(direct_sound(&name)),
		},
		Payload::List(List {
			items: ListItems::String(names),
			..
		}) => {
			let known: Vec<Known> = names.iter().map(|n| known_sound(from, to, n)).collect();
			if known.iter().any(|k| matches!(k, Known::Missing(_))) {
				let direct = names.iter().zip(known).map(|(old, k)| {
					let name = match &k {
						Known::Same => old,
						Known::Renamed(name) | Known::Missing(name) => name,
					};
					direct_sound(name.strip_prefix("minecraft:").unwrap_or(name))
				});
				*value = List::new(ListItems::Compound(direct.collect())).into();
				return;
			}
			for (name, k) in names.iter_mut().zip(known) {
				if let Known::Renamed(new) = k {
					*name = new;
				}
			}
		}
		_ => nested_sounds(from, to, value, &[]),
	}
}

fn nested_sounds(from: Version, to: Version, value: &mut Payload, fields: &[&str]) {
	match value {
		Payload::Compound(entries) => compound_sounds(from, to, entries, fields),
		Payload::List(_) => {
			for entries in value.compounds_mut().into_iter().flatten() {
				compound_sounds(from, to, entries, fields);
			}
		}
		_ => {}
	}
}

fn compound_sounds(from: Version, to: Version, entries: &mut [Entry], fields: &[&str]) {
	for e in entries {
		if sound_field(&e.name) || fields.contains(&e.name.as_str()) {
			sound_value(from, to, &mut e.value_mut());
			continue;
		}
		let name = e.name.strip_prefix("minecraft:").unwrap_or(&e.name);
		let group = SOUND_GROUPS
			.iter()
			.find(|(group, _)| *group == name)
			.map_or(&[][..], |(_, fields)| *fields);
		nested_sounds(from, to, &mut e.value_mut(), group);
	}
}

pub fn registry_sounds(from: Version, to: Version, value: &mut Payload) {
	nested_sounds(from, to, value, &[]);
}
