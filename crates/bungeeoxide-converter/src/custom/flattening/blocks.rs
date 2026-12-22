use std::collections::HashMap;
use std::sync::OnceLock;

use crate::generated::convert::{Registry, RegistryKey, States, Version};
use crate::registry;

pub(super) const OLD: Version = Version::V1_12_2;
pub(super) const FLAT: Version = Version::V1_13;
pub(super) const LATER: Version = Version::V1_13_1;

pub(super) fn new_states() -> &'static States {
	RegistryKey::Block.states(FLAT).expect("1.13 blocks")
}

pub(super) fn new_blocks() -> &'static Registry {
	RegistryKey::Block.list(FLAT).expect("1.13 blocks")
}

pub(super) fn new_items() -> &'static Registry {
	RegistryKey::Item.list(FLAT).expect("1.13 items")
}

pub(super) fn base(state: &str) -> &str {
	let s = state.strip_prefix("minecraft:").unwrap_or(state);
	s.split_once('[').map_or(s, |(n, _)| n)
}

struct Legacy {
	up: Vec<u32>,
	down: Vec<u32>,
}

const RAW: usize = 8192;

const IDENTITY: [&str; 4] = ["half", "part", "type", "face"];

fn axis(facing: &str) -> u8 {
	match facing {
		"north" | "south" => 1,
		"east" | "west" => 2,
		_ => 0,
	}
}

fn legacy() -> &'static Legacy {
	static TABLE: OnceLock<Legacy> = OnceLock::new();
	TABLE.get_or_init(|| {
		let b = new_states();
		let exact = |raw: usize| {
			registry::legacy_block((raw >> 4) as u16, (raw & 15) as u8)
				.and_then(|s| RegistryKey::Block.parse_state(FLAT, s))
		};
		let mut up = vec![0; RAW];
		let mut down = vec![u32::MAX; b.len() as usize];
		let mut by_block: HashMap<u32, Vec<(u32, u32)>> = HashMap::new();
		let mut by_legacy: HashMap<u32, Vec<(u32, u32)>> = HashMap::new();
		for raw in (0..RAW).rev() {
			let Some(state) = exact(raw) else { continue };
			up[raw] = state;
			if down[state as usize] == u32::MAX {
				down[state as usize] = raw as u32;
				if let Some(owner) = b.owner(state) {
					by_block.entry(owner).or_default().push((state, raw as u32));
				}
				by_legacy
					.entry(raw as u32 >> 4)
					.or_default()
					.push((state, raw as u32));
			}
		}
		for raw in 0..RAW {
			if exact(raw).is_none() {
				up[raw] = up[raw & !15];
			}
		}
		for (state, raw) in down.iter_mut().enumerate() {
			if *raw != u32::MAX {
				continue;
			}
			let owner = |s: u32| RegistryKey::Block.owner(FLAT, s);
			let Some((name, block)) = owner(state as u32) else {
				*raw = 0;
				continue;
			};
			let own = |name: &str| by_block.get(&new_blocks().id(name)?);
			let target = own(name)
				.or_else(|| own(registry::conversions::target("blocks", FLAT, OLD, name)?));
			let values: Vec<_> = block.values(state as u32).collect();
			let identity = values.iter().filter(|v| IDENTITY.contains(&v.0)).count();
			let score = |s: u32| {
				let theirs: Vec<_> = owner(s)
					.into_iter()
					.flat_map(|(_, o)| o.values(s))
					.collect();
				let mut ident = 0;
				let mut total = 0;
				for (k, v) in &values {
					let Some((_, t)) = theirs.iter().find(|(n, _)| n == k) else {
						continue;
					};
					let points = if t == v {
						2
					} else {
						usize::from(*k == "facing" && axis(t) == axis(v))
					};
					total += points;
					if IDENTITY.contains(k) && points == 2 {
						ident += 1;
					}
				}
				(ident, total)
			};
			let best = |pool: &[(u32, u32)]| pool.iter().map(|(s, r)| (score(*s), *r)).max();
			let mut found = target.and_then(|t| best(t));
			if found.is_some_and(|((ident, _), _)| ident < identity) {
				let wider: Vec<(u32, u32)> = target
					.into_iter()
					.flatten()
					.flat_map(|(_, r)| by_legacy.get(&(r >> 4)).into_iter().flatten().copied())
					.collect();
				found = best(&wider).max(found);
			}
			*raw = found.map_or(0, |(_, r)| r);
		}
		Legacy { up, down }
	})
}

pub(super) fn flat_block(id: u32) -> Option<u32> {
	let id = u16::try_from(id).ok()?;
	let state = (0..16).find_map(|meta| registry::legacy_block(id, meta))?;
	new_blocks().id(base(state))
}

pub(super) fn legacy_block(id: u32) -> Option<u32> {
	let name = new_blocks().name(id)?;
	let old = raw_of_state(new_states().entry(id)?.default.into()) >> 4;
	(old != 0 || name.ends_with("air") || name == "structure_void").then_some(old)
}

pub(super) fn state_of_raw(raw: u32) -> u32 {
	legacy().up.get(raw as usize).copied().unwrap_or(0)
}

pub(super) fn raw_of_state(state: u32) -> u32 {
	legacy().down.get(state as usize).copied().unwrap_or(0)
}

pub(super) fn state_of_packed(packed: i32) -> u32 {
	let packed = packed.max(0) as u32;
	state_of_raw(((packed & 4095) << 4) | (packed >> 12 & 15))
}

pub(super) fn packed_of_state(state: u32) -> i32 {
	let raw = raw_of_state(state);
	((raw >> 4) | ((raw & 15) << 12)) as i32
}

pub(super) fn block_of_legacy(id: i32) -> i32 {
	let state = state_of_raw((id.max(0) as u32) << 4);
	new_states().owner(state).map_or(0, |id| id as i32)
}

pub(super) fn legacy_of_block(id: i32) -> i32 {
	new_states()
		.entry(id.max(0) as u32)
		.map_or(0, |b| (raw_of_state(b.default.into()) >> 4) as i32)
}

pub(super) fn later_states() -> &'static [u32] {
	registry::state_table(FLAT, LATER).expect("1.13 to 1.13.1 states")
}

pub(super) fn earlier_states() -> &'static [u32] {
	registry::state_table(LATER, FLAT).expect("1.13.1 to 1.13 states")
}

pub(super) fn state_later(state: u32) -> u32 {
	later_states().get(state as usize).copied().unwrap_or(0)
}

pub(super) fn state_earlier(state: u32) -> u32 {
	earlier_states().get(state as usize).copied().unwrap_or(0)
}

fn block_remap(id: i32, from: Version, to: Version) -> i32 {
	RegistryKey::Block
		.name_of(from, id.max(0))
		.and_then(|name| RegistryKey::Block.id_of(to, name))
		.unwrap_or(0)
}

pub(super) fn block_later(id: i32) -> i32 {
	block_remap(id, FLAT, LATER)
}

pub(super) fn block_earlier(id: i32) -> i32 {
	block_remap(id, LATER, FLAT)
}

pub(super) fn item_later(id: i32) -> Option<i32> {
	RegistryKey::Item.remap_id(FLAT, LATER, id.max(0))
}

pub(super) fn item_earlier(id: i32) -> Option<i32> {
	RegistryKey::Item.remap_id(LATER, FLAT, id.max(0))
}

pub(super) fn biome_valid(id: u8) -> bool {
	RegistryKey::WorldgenBiome
		.name_of(FLAT, id.into())
		.is_some()
}

pub(super) const DYES: [&str; 16] = [
	"white",
	"orange",
	"magenta",
	"light_blue",
	"yellow",
	"lime",
	"pink",
	"gray",
	"light_gray",
	"cyan",
	"purple",
	"blue",
	"brown",
	"green",
	"red",
	"black",
];
