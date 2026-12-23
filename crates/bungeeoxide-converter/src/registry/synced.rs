use bungeeoxide_nbt::{Entry, List, ListItems, Payload, Tag};
use std::sync::{LazyLock, OnceLock};

use crate::generated::convert::{Nbt, RegistryKey, Version};

pub struct Vanilla {
	pub id: String,
	pub entries: Vec<(String, Tag)>,
}

static VANILLA: LazyLock<Vec<OnceLock<Vec<Vanilla>>>> =
	LazyLock::new(|| Version::ALL.iter().map(|_| OnceLock::new()).collect());

pub fn vanilla(version: Version) -> &'static [Vanilla] {
	VANILLA[version.index()].get_or_init(|| {
		RegistryKey::ALL
			.iter()
			.filter_map(|key| {
				Some(Vanilla {
					id: full(key.name()),
					entries: contents(*key, version)?
						.map(|(_, name, value)| (full(name), Tag::new(value)))
						.collect(),
				})
			})
			.collect()
	})
}

pub fn registry(version: Version, key: RegistryKey) -> Option<Payload> {
	let entries = contents(key, version)?.map(|(id, name, value)| {
		vec![
			Entry::new("name", full(name)),
			Entry::new("id", id),
			Entry::new("element", value),
		]
	});
	let entries: Vec<Vec<Entry>> = entries.collect();
	let entries = match entries.is_empty() {
		true => ListItems::End(0),
		false => ListItems::Compound(entries),
	};
	Some(Payload::Compound(vec![
		Entry::new("type", full(key.name())),
		Entry::new("value", entries),
	]))
}

pub fn codec(version: Version) -> Option<Payload> {
	if version < Version::V1_16_2 {
		let dimensions = contents(RegistryKey::DimensionType, version)?.map(|(_, name, value)| {
			let mut fields = value.into_compound().unwrap_or_default();
			fields.insert(0, Entry::new("name", full(name)));
			fields
		});
		let dimensions = ListItems::Compound(dimensions.collect());
		return Some(Payload::Compound(vec![Entry::new("dimension", dimensions)]));
	}
	let registries: Vec<Entry> = RegistryKey::ALL
		.iter()
		.filter_map(|key| Some(Entry::new(full(key.name()), registry(version, *key)?)))
		.collect();
	(!registries.is_empty()).then_some(Payload::Compound(registries))
}

fn contents(
	key: RegistryKey,
	version: Version,
) -> Option<impl Iterator<Item = (i32, &'static str, Payload)>> {
	let (list, contents) = (key.list(version)?, key.contents(version)?);
	Some(
		contents
			.iter()
			.filter_map(|(id, value)| Some(((*id).into(), list.name((*id).into())?, nbt(value)))),
	)
}

fn full(name: &str) -> String {
	format!("minecraft:{name}")
}

fn compound(fields: &[(&str, Nbt)]) -> Vec<Entry> {
	fields.iter().map(|(k, v)| Entry::new(*k, nbt(v))).collect()
}

fn nbt(value: &Nbt) -> Payload {
	match *value {
		Nbt::Byte(n) => Payload::Byte(n),
		Nbt::Short(n) => Payload::Short(n),
		Nbt::Int(n) => Payload::Int(n),
		Nbt::Long(n) => Payload::Long(n),
		Nbt::Float(n) => Payload::Float(n),
		Nbt::Double(n) => Payload::Double(n),
		Nbt::String(s) => Payload::String(s.to_owned()),
		Nbt::Ints(items) => Payload::IntArray(items.to_vec()),
		Nbt::List(items) => Payload::List(list(items)),
		Nbt::Compound(fields) => Payload::Compound(compound(fields)),
	}
}

fn list(items: &[Nbt]) -> List {
	macro_rules! all {
		($kind:ident, $value:ident => $map:expr) => {
			ListItems::$kind(
				items
					.iter()
					.filter_map(|v| match *v {
						Nbt::$kind($value) => Some($map),
						_ => None,
					})
					.collect(),
			)
		};
	}
	List::new(match items.first() {
		None => ListItems::End(0),
		Some(Nbt::Byte(_)) => all!(Byte, n => n),
		Some(Nbt::Short(_)) => all!(Short, n => n),
		Some(Nbt::Int(_)) => all!(Int, n => n),
		Some(Nbt::Long(_)) => all!(Long, n => n),
		Some(Nbt::Float(_)) => all!(Float, n => n),
		Some(Nbt::Double(_)) => all!(Double, n => n),
		Some(Nbt::String(_)) => all!(String, s => s.to_owned()),
		Some(Nbt::List(_)) => all!(List, items => list(items)),
		Some(Nbt::Compound(_)) => all!(Compound, fields => compound(fields)),
		Some(Nbt::Ints(_)) => ListItems::IntArray(
			items
				.iter()
				.filter_map(|v| match v {
					Nbt::Ints(items) => Some(items.to_vec()),
					_ => None,
				})
				.collect(),
		),
	})
}
