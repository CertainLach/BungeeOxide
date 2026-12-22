use super::strip;
use crate::generated::convert::{EntryStates, RegistryKey, Version};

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
	use crate::registry::{legacy_block, remap_state};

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
	fn flattening_uses_legacy_names() {
		let log = legacy_block(17, 0).unwrap();
		let state = BLOCK.parse_state(Version::V1_13, log).unwrap();
		assert_eq!(BLOCK.describe(Version::V1_13, state).unwrap(), log);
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
}
