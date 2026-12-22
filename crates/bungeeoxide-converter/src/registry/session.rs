use super::{fixed, login_packet, names, remap_name, remap_state, strip, translate};
use crate::generated::convert::Version;
use bungeeoxide_nbt::Tag;
use serde_json::Value;
use std::collections::HashMap;
use std::sync::{LazyLock, OnceLock};

pub struct Vanilla {
	pub id: String,
	pub entries: Vec<(String, Tag)>,
}

static VANILLA: LazyLock<Vec<OnceLock<Vec<Vanilla>>>> =
	LazyLock::new(|| Version::ALL.iter().map(|_| OnceLock::new()).collect());

pub fn vanilla(version: Version) -> &'static [Vanilla] {
	VANILLA[version.index()].get_or_init(|| {
		let parsed = login_packet(version).and_then(|t| serde_json::from_str::<Value>(t).ok());
		let codec = parsed
			.as_ref()
			.and_then(|j| j.get("dimensionCodec")?.as_object().cloned())
			.unwrap_or_default();
		codec
			.iter()
			.filter_map(|(id, reg)| {
				let entries = reg
					.get("entries")?
					.as_array()?
					.iter()
					.filter_map(|e| {
						let value = bungeeoxide_nbt::json::typed::read(e.get("value")?)?;
						Some((e.get("key")?.as_str()?.to_owned(), Tag::new(value)))
					})
					.collect();
				Some(Vanilla {
					id: id.clone(),
					entries,
				})
			})
			.collect()
	})
}

fn builtin(version: Version, registry: &str) -> Option<&'static str> {
	let kind = match registry {
		"block" => "blocks",
		"item" => "items",
		"entity_type" => "entities",
		"particle_type" => "particles",
		"mob_effect" => "effects",
		"sound_event" => "sounds",
		"enchantment" => "enchantments",
		"worldgen/biome" => "biomes",
		_ => return None,
	};
	fixed(kind, version).then_some(kind)
}

#[derive(Default)]
struct List {
	entries: Vec<(String, Option<Tag>)>,
	ids: HashMap<String, i32>,
}

#[derive(Default)]
pub struct Registries {
	learned: HashMap<Version, HashMap<String, List>>,
}

impl Registries {
	pub fn learn(
		&mut self,
		version: Version,
		registry: &str,
		entries: impl IntoIterator<Item = (String, Option<Tag>)>,
	) {
		let mut list = List::default();
		for (name, value) in entries {
			let name = strip(&name).to_owned();
			list.ids
				.entry(name.clone())
				.or_insert(list.entries.len() as i32);
			list.entries.push((name, value));
		}
		self.learned
			.entry(version)
			.or_default()
			.insert(strip(registry).to_owned(), list);
	}

	fn list(&self, version: Version, registry: &str) -> Option<&List> {
		self.learned.get(&version)?.get(strip(registry))
	}

	pub fn learned(&self, version: Version, registry: &str) -> bool {
		self.list(version, registry).is_some()
	}

	pub fn len(&self, version: Version, registry: &str) -> Option<usize> {
		if let Some(list) = self.list(version, registry) {
			return Some(list.entries.len());
		}
		match builtin(version, strip(registry)) {
			Some(kind) => Some(names(version, kind)?.names.len()),
			None => Some(synced(version, registry)?.entries.len()),
		}
	}

	pub fn name(&self, version: Version, registry: &str, id: i32) -> Option<&str> {
		let index = usize::try_from(id).ok()?;
		if let Some(list) = self.list(version, registry) {
			return list.entries.get(index).map(|(name, _)| name.as_str());
		}
		match builtin(version, strip(registry)) {
			Some(kind) => names(version, kind)?.name(id as u32),
			None => synced(version, registry)?
				.entries
				.get(index)
				.map(|(name, _)| strip(name)),
		}
	}

	pub fn id(&self, version: Version, registry: &str, name: &str) -> Option<i32> {
		let name = strip(name);
		if let Some(list) = self.list(version, registry) {
			return list.ids.get(name).copied();
		}
		match builtin(version, strip(registry)) {
			Some(kind) => names(version, kind)?.id(name).map(|id| id as i32),
			None => synced(version, registry)?
				.entries
				.iter()
				.position(|(n, _)| strip(n) == name)
				.map(|i| i as i32),
		}
	}

	pub fn value(&self, version: Version, registry: &str, id: i32) -> Option<&Tag> {
		let index = usize::try_from(id).ok()?;
		let name = match self.list(version, registry) {
			Some(list) => match list.entries.get(index)? {
				(_, Some(value)) => return Some(value),
				(name, None) => Some(name.as_str()),
			},
			None => None,
		};
		let list = synced(version, registry)?;
		match name {
			Some(name) => list.entries.iter().find(|(n, _)| strip(n) == name),
			None => list.entries.get(index),
		}
		.map(|(_, value)| value)
	}

	pub fn remap(&self, registry: &str, from: Version, to: Version, id: i32) -> Option<i32> {
		let kinds = (builtin(from, strip(registry)), builtin(to, strip(registry)));
		if let (Some(a), Some(b)) = kinds
			&& a == b && !self.learned(from, registry)
			&& !self.learned(to, registry)
		{
			return remap_name(a, from, to, u32::try_from(id).ok()?).map(|id| id as i32);
		}
		let name = self.name(from, registry, id)?;
		if let Some(id) = self.id(to, registry, name) {
			return Some(id);
		}
		let (Some(kind), Some(_)) = kinds else {
			return None;
		};
		self.id(to, registry, translate(kind, from, to, name)?)
	}

	pub fn remap_state(&self, from: Version, to: Version, id: i32) -> i32 {
		remap_state(from, to, id.max(0) as u32) as i32
	}
}

fn synced(version: Version, registry: &str) -> Option<&'static Vanilla> {
	vanilla(version)
		.iter()
		.find(|r| strip(&r.id) == strip(registry))
}

#[cfg(test)]
mod tests {
	use super::*;

	const OLD: Version = Version::V1_21_11;
	const NEW: Version = Version::V26_1;

	fn list(names: &[&str]) -> Vec<(String, Option<Tag>)> {
		names.iter().map(|n| ((*n).to_owned(), None)).collect()
	}

	#[test]
	fn vanilla_lists_answer_until_the_server_sends_its_own() {
		let mut r = Registries::default();
		let sharpness = r.id(NEW, "enchantment", "minecraft:sharpness").unwrap();
		assert_eq!(r.name(NEW, "enchantment", sharpness), Some("sharpness"));
		r.learn(
			NEW,
			"minecraft:enchantment",
			list(&["example:glow", "minecraft:sharpness"]),
		);
		assert_eq!(r.id(NEW, "enchantment", "sharpness"), Some(1));
		assert_eq!(r.name(NEW, "enchantment", 0), Some("example:glow"));
		assert_eq!(r.id(NEW, "enchantment", "unbreaking"), None);
		assert_eq!(r.len(NEW, "enchantment"), Some(2));
		assert_eq!(r.id(OLD, "enchantment", "sharpness"), Some(sharpness));
	}

	#[test]
	fn vanilla_lists_are_those_of_their_version() {
		let r = Registries::default();
		for (version, registry, len) in [
			(Version::V1_21_3, "worldgen/biome", Some(64)),
			(Version::V1_21_4, "worldgen/biome", Some(65)),
			(Version::V1_21_4, "pig_variant", None),
			(Version::V1_21_5, "pig_variant", Some(3)),
			(Version::V1_21_5, "dialog", None),
			(Version::V1_21_6, "dialog", Some(3)),
			(Version::V1_21_6, "jukebox_song", Some(20)),
			(Version::V1_21_8, "jukebox_song", Some(21)),
			(Version::V1_21_9, "damage_type", Some(49)),
			(Version::V1_21_9, "wolf_sound_variant", Some(7)),
		] {
			assert_eq!(r.len(version, registry), len, "{registry} of {version}");
		}
	}

	#[test]
	fn synced_ids_follow_names_between_lists() {
		let mut r = Registries::default();
		r.learn(NEW, "jukebox_song", list(&["a:one", "b:two", "13"]));
		r.learn(OLD, "jukebox_song", list(&["13", "a:one"]));
		assert_eq!(r.remap("jukebox_song", NEW, OLD, 0), Some(1));
		assert_eq!(r.remap("jukebox_song", NEW, OLD, 2), Some(0));
		assert_eq!(r.remap("jukebox_song", NEW, OLD, 1), None);
		assert_eq!(r.remap("jukebox_song", NEW, OLD, 9), None);
	}

	#[test]
	fn builtin_ids_use_the_tables() {
		let r = Registries::default();
		for (registry, kind) in [("item", "items"), ("entity_type", "entities")] {
			for id in 0..names(NEW, kind).unwrap().names.len() as u32 {
				assert_eq!(
					r.remap(registry, NEW, OLD, id as i32),
					remap_name(kind, NEW, OLD, id).map(|id| id as i32)
				);
			}
		}
	}

	#[test]
	fn an_extended_builtin_registry_keeps_names_and_substitutes() {
		let mut r = Registries::default();
		let vanilla = |v: Version| {
			let n = names(v, "items").unwrap();
			(0..n.names.len() as u32).map(move |id| n.name(id).unwrap().to_owned())
		};
		let extended = |v: Version| {
			["example:gear".to_owned()]
				.into_iter()
				.chain(vanilla(v))
				.map(|n| (n, None))
				.collect::<Vec<_>>()
		};
		r.learn(NEW, "item", extended(NEW));
		r.learn(OLD, "item", extended(OLD));
		assert_eq!(r.remap("item", NEW, OLD, 0), Some(0));
		let plain = Registries::default();
		for id in 0..vanilla(NEW).count() as i32 {
			assert_eq!(
				r.remap("item", NEW, OLD, id + 1),
				plain.remap("item", NEW, OLD, id).map(|id| id + 1)
			);
		}
	}
}
