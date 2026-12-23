use super::strip;
use super::synced::vanilla;
use crate::generated::convert::{Registry as Generated, RegistryKey, Version};
use bungeeoxide_nbt::Tag;
use std::collections::HashMap;

fn generated(version: Version, registry: &str) -> Option<&'static Generated> {
	RegistryKey::of(strip(registry))?.list(version)
}

#[derive(Default)]
struct List {
	entries: Vec<(String, Option<Tag>)>,
	ids: HashMap<String, i32>,
}

impl List {
	fn names(&self) -> impl Iterator<Item = &str> {
		self.entries.iter().map(|(name, _)| name.as_str())
	}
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
		let registry = strip(registry);
		let mut list = List::default();
		for (name, value) in entries {
			let name = strip(&name).to_owned();
			list.ids
				.entry(name.clone())
				.or_insert(list.entries.len() as i32);
			list.entries.push((name, value));
		}
		if self
			.list(version, registry)
			.is_some_and(|old| !old.names().eq(list.names()))
		{
			for lists in self.learned.values_mut() {
				lists.remove(registry);
			}
		}
		self.learned
			.entry(version)
			.or_default()
			.insert(registry.to_owned(), list);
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
		Some(generated(version, registry)?.len())
	}

	pub fn synced_len(&self, version: Version, registry: &str) -> Option<usize> {
		let nearest = Version::ALL
			.iter()
			.filter(|v| self.learned(**v, registry))
			.min_by_key(|v| v.index().abs_diff(version.index()));
		self.len(*nearest?, registry)
	}

	pub fn name(&self, version: Version, registry: &str, id: i32) -> Option<&str> {
		let index = usize::try_from(id).ok()?;
		if let Some(list) = self.list(version, registry) {
			return list.entries.get(index).map(|(name, _)| name.as_str());
		}
		generated(version, registry)?.name(id as u32)
	}

	pub fn id(&self, version: Version, registry: &str, name: &str) -> Option<i32> {
		let name = strip(name);
		if let Some(list) = self.list(version, registry) {
			return list.ids.get(name).copied();
		}
		generated(version, registry)?.id(name).map(|id| id as i32)
	}

	pub fn value(&self, version: Version, registry: &str, id: i32) -> Option<&Tag> {
		if let Some(list) = self.list(version, registry)
			&& let (_, Some(value)) = list.entries.get(usize::try_from(id).ok()?)?
		{
			return Some(value);
		}
		let name = self.name(version, registry, id)?;
		let entries = &vanilla(version)
			.iter()
			.find(|r| strip(&r.id) == strip(registry))?
			.entries;
		let (_, value) = entries.iter().find(|(n, _)| strip(n) == name)?;
		Some(value)
	}

	pub fn remap(&self, key: RegistryKey, from: Version, to: Version, id: i32) -> Option<i32> {
		let registry = key.name();
		if let (Some(old), Some(new)) = (key.list(from), key.list(to)) {
			if !self.learned(from, registry) && !self.learned(to, registry) {
				let found = key.remap(from, to, u32::try_from(id).ok()?);
				if let Some(id) = found {
					return Some(id as i32);
				}
			}
			let name = self.name(from, registry, id)?;
			return self.id(to, registry, name).or_else(|| {
				let id = key.remap(from, to, old.id(name)?)?;
				self.id(to, registry, new.name(id)?)
			});
		}
		self.id(to, registry, self.name(from, registry, id)?)
	}

	pub fn remap_state(
		&self,
		key: RegistryKey,
		from: Version,
		to: Version,
		state: i32,
	) -> Option<i32> {
		if from.max(to) < Version::V1_13 {
			let (id, metadata) = self.remap_metadata(key, from, to, state >> 4, state & 15)?;
			return Some(id << 4 | metadata);
		}
		key.remap_state(from, to, u32::try_from(state).ok()?)
			.map(|state| state as i32)
	}

	pub fn remap_metadata(
		&self,
		key: RegistryKey,
		from: Version,
		to: Version,
		id: i32,
		metadata: i32,
	) -> Option<(i32, i32)> {
		let metadata = match key {
			RegistryKey::Block => metadata & 15,
			_ => metadata,
		};
		key.remap_metadata(from, to, u32::try_from(id).ok()?, metadata as u16)
			.map(|(id, metadata)| (id as i32, metadata.into()))
	}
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
	fn vanilla_lists_the_server_sends_match_by_name() {
		let r = Registries::default();
		let id = |v, name| r.id(v, "enchantment", name).unwrap();
		let (old, new) = (Version::V1_21_9, Version::V1_21_11);
		assert_ne!(id(old, "mending"), id(new, "mending"));
		assert_eq!(
			r.remap(RegistryKey::Enchantment, new, old, id(new, "mending")),
			Some(id(old, "mending"))
		);
		assert_eq!(
			r.remap(RegistryKey::Enchantment, new, old, id(new, "lunge")),
			None
		);
	}

	#[test]
	fn synced_ids_follow_names_between_lists() {
		let mut r = Registries::default();
		r.learn(NEW, "jukebox_song", list(&["a:one", "b:two", "13"]));
		r.learn(OLD, "jukebox_song", list(&["13", "a:one"]));
		assert_eq!(r.remap(RegistryKey::JukeboxSong, NEW, OLD, 0), Some(1));
		assert_eq!(r.remap(RegistryKey::JukeboxSong, NEW, OLD, 2), Some(0));
		assert_eq!(r.remap(RegistryKey::JukeboxSong, NEW, OLD, 1), None);
		assert_eq!(r.remap(RegistryKey::JukeboxSong, NEW, OLD, 9), None);
	}

	#[test]
	fn effects_follow_the_registry() {
		let r = Registries::default();
		for (from, id, to, shown) in [
			(Version::V1_9, 24, Version::V1_8, None),
			(Version::V1_19, 33, Version::V1_18_2, Some(15)),
			(Version::V1_20, 1, Version::V1_20_2, Some(0)),
		] {
			assert_eq!(r.remap(RegistryKey::MobEffect, from, to, id), shown);
		}
	}

	#[test]
	fn a_registry_sent_again_replaces_what_other_versions_learned() {
		let mut r = Registries::default();
		r.learn(OLD, "timeline", list(&["day", "moon"]));
		r.learn(NEW, "timeline", list(&["moon"]));
		r.learn(OLD, "timeline", list(&["day", "moon"]));
		assert!(r.learned(NEW, "timeline"));
		r.learn(OLD, "timeline", list(&["moon"]));
		assert!(!r.learned(NEW, "timeline"));
	}

	#[test]
	fn builtin_ids_use_the_tables() {
		let r = Registries::default();
		for key in [RegistryKey::Item, RegistryKey::EntityType] {
			for id in 0..key.list(NEW).unwrap().len() as i32 {
				assert_eq!(r.remap(key, NEW, OLD, id), key.remap_id(NEW, OLD, id));
			}
		}
	}

	#[test]
	fn an_extended_builtin_registry_keeps_names_and_substitutes() {
		let mut r = Registries::default();
		let vanilla = |v: Version| {
			let items = RegistryKey::Item.list(v).unwrap();
			items.iter().map(|(_, name)| name.to_owned())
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
		assert_eq!(r.remap(RegistryKey::Item, NEW, OLD, 0), Some(0));
		let plain = Registries::default();
		for id in 0..vanilla(NEW).count() as i32 {
			assert_eq!(
				r.remap(RegistryKey::Item, NEW, OLD, id + 1),
				plain
					.remap(RegistryKey::Item, NEW, OLD, id)
					.map(|id| id + 1)
			);
		}
	}
}
