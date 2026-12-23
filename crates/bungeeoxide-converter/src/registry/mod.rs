use std::sync::{LazyLock, OnceLock};

mod keys;
pub mod session;
pub mod synced;

use crate::generated::convert::{RegistryKey, States, Version};

static DATA_VERSIONS: LazyLock<Vec<(i32, Version)>> = LazyLock::new(|| {
	let mut out: Vec<(i32, Version)> = include_str!("../../data/data-versions.tsv")
		.lines()
		.filter_map(|l| {
			let (version, data) = l.split_once('\t')?;
			Some((data.parse().ok()?, Version::of(version)?))
		})
		.collect();
	out.sort();
	out
});

pub fn data_version(version: Version) -> Option<i32> {
	DATA_VERSIONS
		.iter()
		.find(|(_, v)| *v == version)
		.map(|(d, _)| *d)
}

pub fn version_at_data(data_version: i32) -> Option<Version> {
	DATA_VERSIONS
		.iter()
		.rev()
		.find(|(d, _)| *d <= data_version)
		.map(|(_, v)| *v)
}

type Tables = Vec<OnceLock<Option<Box<[u32]>>>>;

fn strip(name: &str) -> &str {
	name.strip_prefix("minecraft:").unwrap_or(name)
}

const BUILT_IN: &[&str] = &["attribute", "point_of_interest_type"];

pub fn client_has(version: Version, registry: &str) -> bool {
	let name = strip(registry);
	BUILT_IN.contains(&name)
		|| RegistryKey::of(name)
			.is_some_and(|k| k.list(version).is_some() || k.contents(version).is_some())
}

fn table(
	tables: &'static LazyLock<Tables>,
	from: Version,
	to: Version,
	make: impl FnOnce() -> Option<Vec<u32>>,
) -> Option<&'static [u32]> {
	tables[from.index() * Version::ALL.len() + to.index()]
		.get_or_init(|| make().map(Vec::into_boxed_slice))
		.as_deref()
}

const fn tables() -> LazyLock<Tables> {
	LazyLock::new(|| {
		let pairs = Version::ALL.len() * Version::ALL.len();
		(0..pairs).map(|_| OnceLock::new()).collect()
	})
}

pub fn state_table(from: Version, to: Version) -> Option<&'static [u32]> {
	static TABLES: LazyLock<Tables> = tables();
	table(&TABLES, from, to, || {
		let domain = RegistryKey::Block.states(from).map_or(1 << 16, States::len);
		if from.min(to) < Version::V1_13 {
			return (0..domain)
				.map(|s| crate::custom::legacy_state(from, to, s))
				.collect();
		}
		let map = |s| RegistryKey::Block.remap_state(from, to, s).unwrap_or(0);
		Some((0..domain).map(map).collect())
	})
}

pub fn states_through(from: Version, to: Version) -> &'static [u32] {
	static TABLES: LazyLock<Tables> = tables();
	table(&TABLES, from, to, || {
		let domain = RegistryKey::Block.states(from).map_or(1 << 16, States::len);
		let mut states: Vec<u32> = (0..domain).collect();
		let mut at = from;
		while let Some(next) = at.next().filter(|_| at < to) {
			if let Some(step) = state_table(at, next) {
				for s in &mut states {
					*s = step.get(*s as usize).copied().unwrap_or(0);
				}
			}
			at = next;
		}
		Some(states)
	})
	.unwrap_or_default()
}

pub fn changed_states(from: Version, to: Version) -> Option<&'static [u32]> {
	let states = |v| RegistryKey::Block.states(v).map(std::ptr::from_ref);
	match states(from) == states(to) {
		true => None,
		false => state_table(from, to),
	}
}

pub fn remap_state(from: Version, to: Version, state: u32) -> u32 {
	state_table(from, to)
		.and_then(|t| t.get(state as usize).copied())
		.unwrap_or(0)
}

pub fn older_block(to: Version, id: u16, metadata: u8) -> (u16, u8) {
	let from = to.next().expect("a newer version");
	let state = remap_state(from, to, u32::from(id) << 4 | u32::from(metadata & 15));
	((state >> 4) as u16, (state & 15) as u8)
}

pub fn older_item(to: Version, id: i16, damage: i16) -> (i16, i16) {
	let from = to.next().expect("a newer version");
	match RegistryKey::Item.remap_metadata(from, to, u32::from(id as u16), damage as u16) {
		Some((id, damage)) => (id as i16, damage as i16),
		None if to == Version::V1_7 => (1, 0),
		None => (id, damage),
	}
}
