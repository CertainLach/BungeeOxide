use super::strip;
use crate::generated::convert::{EntryStates, Nbt, RegistryKey, Version};

impl RegistryKey {
	pub fn exact(self, from: Version, to: Version, id: u32) -> Option<u32> {
		self.remap(from, to, id)
			.filter(|new| self.remap(to, from, *new) == Some(id))
	}

	pub fn translate(self, from: Version, to: Version, name: &str) -> Option<&'static str> {
		let id = self.list(from)?.id(strip(name))?;
		self.list(to)?.name(self.remap(from, to, id)?)
	}

	pub fn remap_id(self, from: Version, to: Version, id: i32) -> Option<i32> {
		self.remap(from, to, id as u32).map(|id| id as i32)
	}

	pub fn name_of(self, version: Version, id: i32) -> Option<&'static str> {
		self.list(version)?.name(id as u32)
	}

	pub fn id_of(self, version: Version, name: &str) -> Option<i32> {
		self.list(version)?.id(strip(name)).map(|id| id as i32)
	}

	fn fact(self, version: Version, id: u32, field: &str) -> Option<&'static Nbt> {
		let data = self.data(version)?;
		let at = data
			.binary_search_by_key(&id, |(id, _)| (*id).into())
			.ok()?;
		let Nbt::Compound(fields) = data[at].1 else {
			return None;
		};
		fields.iter().find(|(k, _)| *k == field).map(|(_, v)| v)
	}

	pub fn wire_name(self, version: Version, id: u32) -> Option<&'static str> {
		match self.fact(version, id, "name") {
			Some(Nbt::String(name)) => Some(name),
			_ => self.list(version)?.name(id),
		}
	}

	pub fn wire_id(self, version: Version, name: &str) -> Option<u32> {
		let (list, name) = (self.list(version)?, strip(name));
		list.iter()
			.map(|(id, _)| id)
			.find(|id| self.wire_name(version, *id) == Some(name))
	}

	pub fn category(self, version: Version, id: u32) -> Option<&'static str> {
		match self.fact(version, id, "category")? {
			Nbt::String(category) => Some(category),
			_ => None,
		}
	}

	pub fn metadata_keys(self, version: Version, name: &str) -> Option<Vec<&'static str>> {
		let id = self.list(version)?.id(name)?;
		self.category(version, id)?;
		let Some(Nbt::List(keys)) = self.fact(version, id, "metadata") else {
			return Some(vec![]);
		};
		let text = |key: &Nbt| match *key {
			Nbt::String(key) => key,
			_ => "",
		};
		Some(keys.iter().map(text).collect())
	}

	pub fn entry(self, version: Version, name: &str) -> Option<&'static EntryStates> {
		self.states(version)?
			.entry(self.list(version)?.id(strip(name))?)
	}

	pub fn default_state(self, version: Version, name: &str) -> Option<u32> {
		self.entry(version, name).map(|e| e.default.into())
	}

	pub fn owner(
		self,
		version: Version,
		state: u32,
	) -> Option<(&'static str, &'static EntryStates)> {
		let states = self.states(version)?;
		let id = states.owner(state)?;
		Some((self.list(version)?.name(id)?, states.entry(id)?))
	}

	pub fn describe(self, version: Version, state: u32) -> Option<String> {
		let (name, entry) = self.owner(version, state)?;
		let values: Vec<String> = entry
			.values(state)
			.map(|(k, v)| format!("{k}={v}"))
			.collect();
		Some(match values.is_empty() {
			true => format!("minecraft:{name}"),
			false => format!("minecraft:{name}[{}]", values.join(",")),
		})
	}

	pub fn parse_state(self, version: Version, text: &str) -> Option<u32> {
		let (name, values) = text.split_once('[').unwrap_or((text, ""));
		let values: Vec<(&str, &str)> = values
			.trim_end_matches(']')
			.split(',')
			.filter_map(|p| p.split_once('='))
			.collect();
		Some(self.entry(version, name)?.state(&values))
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::registry::remap_state;

	const BLOCK: RegistryKey = RegistryKey::Block;

	#[test]
	fn block_states_round_trip() {
		let version = Version::V1_21_4;
		let stairs = BLOCK.default_state(version, "oak_stairs").unwrap();
		assert_eq!(BLOCK.parse_state(version, "oak_stairs"), Some(stairs));
		assert_eq!(
			BLOCK.describe(version, stairs).unwrap(),
			"minecraft:oak_stairs[facing=north,half=bottom,shape=straight,waterlogged=false]"
		);
		assert_eq!(
			BLOCK.parse_state(version, "minecraft:oak_stairs[half=bottom,facing=north]"),
			Some(stairs)
		);
	}

	#[test]
	fn entries_have_old_spellings_and_metadata_keys() {
		let entity = RegistryKey::EntityType;
		let slime = entity.wire_id(Version::V1_8, "LavaSlime").unwrap();
		assert_eq!(
			entity.list(Version::V1_8).unwrap().name(slime),
			Some("magma_cube")
		);
		assert_eq!(entity.wire_name(Version::V1_8, slime), Some("LavaSlime"));
		let pig = entity.id_of(Version::V1_21_5, "pig").unwrap() as u32;
		assert_eq!(entity.wire_name(Version::V1_21_5, pig), Some("pig"));
		assert_eq!(entity.category(Version::V1_21_5, pig), Some("animal"));
		let keys = entity.metadata_keys(Version::V1_21_5, "pig").unwrap();
		assert_eq!((keys[0], keys.last()), ("shared_flags", Some(&"variant")));
	}

	#[test]
	fn states_survive_newer_versions() {
		let (old, new) = (Version::V1_13, Version::V26_1);
		let state = BLOCK.parse_state(old, "minecraft:oak_log[axis=x]").unwrap();
		let moved = remap_state(old, new, state);
		assert_eq!(
			BLOCK.describe(new, moved).unwrap(),
			"minecraft:oak_log[axis=x]"
		);
	}

	#[test]
	fn blocks_pick_variants_and_carry_metadata() {
		for (from, id, meta, to, shown) in [
			(Version::V1_8, 168, 0, Version::V1_7, (1, 0)),
			(Version::V1_8, 168, 1, Version::V1_7, (98, 0)),
			(Version::V1_8, 168, 2, Version::V1_7, (98, 1)),
			(Version::V1_8, 1, 0, Version::V1_7, (1, 0)),
			(Version::V1_12, 251, 3, Version::V1_11, (159, 3)),
			(Version::V1_12_2, 251, 3, Version::V1_8, (159, 3)),
			(Version::V1_12_2, 251, 3, Version::V1_12, (251, 3)),
			(Version::V1_12_2, 201, 0, Version::V1_9_4, (201, 0)),
			(Version::V1_12_2, 137, 3, Version::V1_8, (137, 0)),
			(Version::V1_12_2, 137, 3, Version::V1_9, (137, 3)),
			(Version::V1_7, 5, 4, Version::V1_6_4, (5, 0)),
			(Version::V1_7, 5, 2, Version::V1_2_5, (5, 2)),
			(Version::V1_7, 5, 2, Version::V1_2_3, (5, 0)),
			(Version::V1_7, 6, 13, Version::V1_6_4, (6, 8)),
			(Version::V1_7, 12, 1, Version::V1_6_4, (12, 0)),
			(Version::V1_7, 17, 5, Version::V1_3_2, (17, 5)),
			(Version::V1_7, 17, 5, Version::V1_2_5, (17, 1)),
			(Version::V1_7, 17, 7, Version::V1_1, (17, 0)),
			(Version::V1_7, 18, 11, Version::V1_1, (18, 8)),
			(Version::V1_7, 44, 14, Version::V1_4_5, (44, 8)),
			(Version::V1_7, 44, 15, Version::V1_4_7, (44, 8)),
			(Version::V1_7, 126, 13, Version::V1_6_4, (126, 8)),
			(Version::V1_7, 126, 13, Version::V1_2_5, (44, 10)),
			(Version::V1_7, 161, 9, Version::V1_6_4, (18, 8)),
			(Version::V1_7, 162, 5, Version::V1_6_4, (17, 4)),
			(Version::V1_7, 171, 3, Version::V1_5_2, (0, 0)),
			(Version::V1_7, 171, 3, Version::V1_6_4, (171, 3)),
		] {
			let found = BLOCK.remap_metadata(from, to, id, meta);
			assert_eq!(found, Some(shown), "{id}:{meta} of {from} on {to}");
		}
		assert_eq!(
			BLOCK.remap_metadata(Version::V1_8, Version::V1_7, 3000, 0),
			None
		);
	}

	#[test]
	fn items_pick_variants_and_substitutes() {
		for (from, id, damage, to, shown) in [
			(Version::V1_8, 430, 2, Version::V1_7, (324, 2)),
			(Version::V1_12_2, 229, 0, Version::V1_10, (158, 0)),
			(Version::V1_12_2, 243, 0, Version::V1_11, (159, 8)),
			(Version::V1_12_2, 355, 14, Version::V1_11, (355, 0)),
			(Version::V1_12_2, 355, 14, Version::V1_12, (355, 14)),
			(Version::V1_12_2, 397, 5, Version::V1_8, (397, 0)),
			(Version::V1_12_2, 427, 0, Version::V1_8, (427, 0)),
			(Version::V1_12_2, 450, 0, Version::V1_8, (393, 0)),
			(Version::V1_9, 200, 0, Version::V1_8, (35, 2)),
			(Version::V1_9, 198, 0, Version::V1_8, (50, 0)),
			(Version::V1_3_2, 127, 0, Version::V1_2_5, (351, 3)),
			(Version::V1_8, 276, 1500, Version::V1_0_1, (276, 1500)),
			(Version::V1_7, 383, 100, Version::V1_6_4, (383, 100)),
			(Version::V1_7, 383, 100, Version::V1_5_2, (383, 90)),
			(Version::V1_7, 383, 100, Version::V1_0_1, (344, 0)),
			(Version::V1_7, 156, 2, Version::V1_4_7, (128, 0)),
			(Version::V1_7, 156, 2, Version::V1_2_5, (67, 0)),
		] {
			let found = RegistryKey::Item.remap_metadata(from, to, id, damage);
			assert_eq!(found, Some(shown), "{id}:{damage} of {from} on {to}");
		}
	}
}
