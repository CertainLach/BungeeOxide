use std::borrow::Cow;
use std::collections::HashMap;
use std::sync::{LazyLock, OnceLock};

mod conversion_files;
pub mod conversions;
mod files;
pub(crate) mod numeric;
pub mod session;
mod states;

use crate::generated::convert::Version;

pub fn file(path: &str) -> Option<&'static str> {
	files::FILES
		.iter()
		.find(|(p, _)| *p == path)
		.map(|(_, t)| *t)
}

static DATA_VERSIONS: LazyLock<Vec<(i32, Version)>> = LazyLock::new(|| {
	let mut out: Vec<(i32, Version)> = file("data-versions.tsv")
		.unwrap_or_default()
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

const KINDS: &[&str] = &[
	"blocks",
	"items",
	"entities",
	"objects",
	"particles",
	"biomes",
	"effects",
	"enchantments",
	"sounds",
	"loginPacket",
];

struct Slot {
	folder: &'static str,
	blocks: OnceLock<Option<Blocks>>,
	names: OnceLock<Option<Names>>,
}

type Tables = OnceLock<Box<[OnceLock<Option<Box<[u32]>>>]>>;

struct Registry {
	slots: Vec<Slot>,
	at: Vec<[Option<usize>; KINDS.len()]>,
	tables: Vec<Tables>,
}

static REGISTRY: LazyLock<Registry> = LazyLock::new(|| {
	let mut slots: Vec<Slot> = Vec::new();
	let mut owned: HashMap<(&str, &str), usize> = HashMap::new();
	let mut at: Vec<[Option<usize>; KINDS.len()]> = vec![[None; KINDS.len()]; Version::ALL.len()];
	let mut add = |version: &str, kind: &str, folder: &'static str| {
		let Some(v) = Version::of(version).map(Version::index) else {
			return;
		};
		let Some(k) = KINDS.iter().position(|x| *x == kind) else {
			return;
		};
		let slot = *owned.entry((folder, KINDS[k])).or_insert_with(|| {
			slots.push(Slot {
				folder,
				blocks: OnceLock::new(),
				names: OnceLock::new(),
			});
			slots.len() - 1
		});
		at[v][k] = Some(slot);
	};
	for line in file("versions.tsv").unwrap_or_default().lines() {
		let mut parts = line.split('\t');
		if let (Some(v), Some(k), Some(f)) = (parts.next(), parts.next(), parts.next()) {
			add(v, k, f);
			if k == "entities" {
				add(v, "objects", f);
			}
		}
	}
	Registry {
		slots,
		at,
		tables: (0..KINDS.len() + 2).map(|_| OnceLock::new()).collect(),
	}
});

fn kind_index(kind: &str) -> Option<usize> {
	KINDS.iter().position(|k| *k == kind)
}

fn slot(version: Version, kind: &str) -> Option<&'static Slot> {
	let r = &*REGISTRY;
	Some(&r.slots[r.at[version.index()][kind_index(kind)?]?])
}

pub fn folder(version: Version, kind: &str) -> Option<&'static str> {
	Some(slot(version, kind)?.folder)
}

fn data(version: Version, kind: &str, ext: &str) -> Option<&'static str> {
	file(&format!("{}/{kind}.{ext}", folder(version, kind)?))
}

fn strip(name: &str) -> &str {
	name.strip_prefix("minecraft:").unwrap_or(name)
}

static FIXED_UNTIL: LazyLock<HashMap<&str, Version>> = LazyLock::new(|| {
	include_str!("../../data/fixed-until.tsv")
		.lines()
		.filter_map(|l| {
			let (kind, version) = l.split_once('\t')?;
			Some((kind, Version::of(version)?))
		})
		.collect()
});

pub fn fixed(kind: &str, version: Version) -> bool {
	FIXED_UNTIL.get(kind).is_none_or(|last| version <= *last)
}

static ALIASES: LazyLock<HashMap<(&str, &str), &str>> = LazyLock::new(|| {
	include_str!("../../data/aliases.tsv")
		.lines()
		.filter_map(|l| {
			let mut parts = l.split('\t');
			Some(((parts.next()?, parts.next()?), parts.next()?))
		})
		.collect()
});

pub fn canonical<'a>(kind: &str, name: &'a str) -> Cow<'a, str> {
	let name = strip(name);
	let kind = if kind == "objects" { "entities" } else { kind };
	if kind == "sounds" {
		return name.into();
	}
	if let Some(alias) = ALIASES.get(&(kind, name)) {
		return (*alias).into();
	}
	if !name.contains(|c: char| c.is_ascii_uppercase()) {
		return name.into();
	}
	let mut out = String::with_capacity(name.len() + 2);
	for c in name.chars() {
		if c.is_ascii_uppercase() && !out.is_empty() {
			out.push('_');
		}
		out.push(c.to_ascii_lowercase());
	}
	out.into()
}

#[derive(Debug)]
pub struct Prop {
	pub name: String,
	pub values: Vec<String>,
}

#[derive(Debug)]
pub struct Block {
	pub id: u32,
	pub name: String,
	pub min: u32,
	pub default: u32,
	pub props: Vec<Prop>,
}

impl Block {
	pub fn states(&self) -> u32 {
		self.props.iter().map(|p| p.values.len() as u32).product()
	}

	pub fn values(&self, state: u32) -> Vec<(&str, &str)> {
		let mut index = state - self.min;
		let mut out = Vec::with_capacity(self.props.len());
		for p in self.props.iter().rev() {
			let n = p.values.len() as u32;
			out.push((p.name.as_str(), p.values[(index % n) as usize].as_str()));
			index /= n;
		}
		out.reverse();
		out
	}

	pub fn state(&self, values: &[(&str, &str)]) -> u32 {
		let defaults = self.values(self.default);
		let mut index = 0;
		for (p, (_, default)) in self.props.iter().zip(defaults) {
			let wanted = values
				.iter()
				.find(|(k, _)| *k == p.name)
				.map_or(default, |(_, v)| v);
			let at = p
				.values
				.iter()
				.position(|v| v == wanted)
				.unwrap_or_else(|| {
					p.values
						.iter()
						.position(|v| v == default)
						.expect("default value of the block")
				});
			index = index * p.values.len() as u32 + at as u32;
		}
		self.min + index
	}
}

#[derive(Debug)]
pub struct Blocks {
	pub list: Vec<Block>,
	pub flattened: bool,
	by_name: HashMap<String, usize>,
	by_state: Vec<u32>,
}

impl Blocks {
	fn parse(text: &str) -> Self {
		let mut list = Vec::new();
		let mut flattened = false;
		for line in text.lines().filter(|l| !l.is_empty()) {
			let mut parts = line.split(' ');
			let id: u32 = parts.next().and_then(|s| s.parse().ok()).expect("block id");
			let name = parts.next().expect("block name").to_owned();
			let (min, default) = match (parts.next(), parts.next()) {
				(Some(min), Some(default)) => {
					flattened = true;
					(
						min.parse().expect("min state"),
						default.parse().expect("default state"),
					)
				}
				_ => (id << 4, id << 4),
			};
			let props = parts
				.map(|p| {
					let (name, values) = p.split_once('=').expect("property");
					Prop {
						name: name.to_owned(),
						values: values.split(',').map(str::to_owned).collect(),
					}
				})
				.collect();
			list.push(Block {
				id,
				name,
				min,
				default,
				props,
			});
		}
		let by_name = list
			.iter()
			.enumerate()
			.map(|(i, b)| (b.name.clone(), i))
			.collect();
		let mut by_state = Vec::new();
		if flattened {
			for (i, b) in list.iter().enumerate() {
				let end = (b.min + b.states()) as usize;
				if by_state.len() < end {
					by_state.resize(end, u32::MAX);
				}
				for s in b.min..b.min + b.states() {
					by_state[s as usize] = i as u32;
				}
			}
		}
		Self {
			list,
			flattened,
			by_name,
			by_state,
		}
	}

	pub fn states(&self) -> u32 {
		self.by_state.len() as u32
	}

	pub fn block(&self, name: &str) -> Option<&Block> {
		self.by_name.get(strip(name)).map(|i| &self.list[*i])
	}

	pub fn owner(&self, state: u32) -> Option<&Block> {
		let i = *self.by_state.get(state as usize)?;
		self.list.get(i as usize)
	}

	pub fn describe(&self, state: u32) -> Option<String> {
		let b = self.owner(state)?;
		let values = b.values(state);
		if values.is_empty() {
			return Some(format!("minecraft:{}", b.name));
		}
		let props: Vec<String> = values.iter().map(|(k, v)| format!("{k}={v}")).collect();
		Some(format!("minecraft:{}[{}]", b.name, props.join(",")))
	}

	pub fn parse_state(&self, text: &str) -> Option<u32> {
		let (name, props) = match text.split_once('[') {
			Some((name, rest)) => (name, rest.trim_end_matches(']')),
			None => (text, ""),
		};
		let block = self.block(name)?;
		let values: Vec<(&str, &str)> =
			props.split(',').filter_map(|p| p.split_once('=')).collect();
		Some(block.state(&values))
	}
}

pub fn blocks(version: Version) -> Option<&'static Blocks> {
	let slot = slot(version, "blocks")?;
	slot.blocks
		.get_or_init(|| Some(Blocks::parse(file(&format!("{}/blocks.txt", slot.folder))?)))
		.as_ref()
}

#[derive(Debug)]
pub struct Names {
	pub names: HashMap<u32, String>,
	pub extra: HashMap<u32, Vec<String>>,
	by_name: HashMap<String, u32>,
	by_canonical: HashMap<String, u32>,
}

impl Names {
	fn parse(kind: &str, text: &str, keep: impl Fn(Option<&str>) -> bool) -> Self {
		let mut names = HashMap::new();
		let mut extra = HashMap::new();
		let mut by_name = HashMap::new();
		let mut by_canonical = HashMap::new();
		let air = (kind == "items" && !text.starts_with("0 ")).then_some("0 air");
		for line in air
			.into_iter()
			.chain(text.lines())
			.filter(|l| !l.is_empty() && keep(l.split(' ').nth(2)))
		{
			let mut parts = line.split(' ');
			let id: u32 = parts
				.next()
				.and_then(|s| s.parse().ok())
				.expect("registry id");
			let name = strip(parts.next().expect("registry name")).to_owned();
			by_canonical
				.entry(canonical(kind, &name).into_owned())
				.or_insert(id);
			by_name.entry(name.clone()).or_insert(id);
			names.insert(id, name);
			let rest: Vec<String> = parts.map(str::to_owned).collect();
			if !rest.is_empty() {
				extra.insert(id, rest);
			}
		}
		Self {
			names,
			extra,
			by_name,
			by_canonical,
		}
	}

	fn zero_based(mut self) -> Self {
		let first = self.names.keys().copied().min().unwrap_or(0);
		self.names = self
			.names
			.into_iter()
			.map(|(k, v)| (k - first, v))
			.collect();
		self.extra = self
			.extra
			.into_iter()
			.map(|(k, v)| (k - first, v))
			.collect();
		self.by_name.values_mut().for_each(|v| *v -= first);
		self.by_canonical.values_mut().for_each(|v| *v -= first);
		self
	}

	pub fn name(&self, id: u32) -> Option<&str> {
		self.names.get(&id).map(String::as_str)
	}

	pub fn canonical_id(&self, canonical: &str) -> Option<u32> {
		self.by_canonical.get(canonical).copied()
	}

	pub fn id(&self, name: &str) -> Option<u32> {
		self.by_name.get(strip(name)).copied()
	}
}

pub fn names(version: Version, kind: &str) -> Option<&'static Names> {
	let slot = slot(version, kind)?;
	let source = if kind == "objects" { "entities" } else { kind };
	slot.names
		.get_or_init(|| {
			let text = file(&format!("{}/{source}.txt", slot.folder))?;
			Some(match kind {
				"entities" => Names::parse(kind, text, |t| t != Some("object")),
				"objects" => Names::parse(kind, text, |t| t == Some("object")),
				"sounds" => Names::parse(kind, text, |_| true).zero_based(),
				_ => Names::parse(kind, text, |_| true),
			})
		})
		.as_ref()
}

pub fn entity_metadata_keys(version: Version, entity: u32) -> Option<&'static [String]> {
	let extra = names(version, "entities")?.extra.get(&entity)?;
	Some(&extra[1.min(extra.len())..])
}

pub fn entity_category(version: Version, entity: u32) -> Option<&'static str> {
	names(version, "entities")?
		.extra
		.get(&entity)?
		.first()
		.map(String::as_str)
}

pub fn login_packet(version: Version) -> Option<&'static str> {
	data(version, "loginPacket", "json")
}

fn table(
	slot: usize,
	from: Version,
	to: Version,
	make: impl FnOnce() -> Option<Vec<u32>>,
) -> Option<&'static [u32]> {
	let r = &*REGISTRY;
	let n = Version::ALL.len();
	let pairs = r.tables[slot].get_or_init(|| (0..n * n).map(|_| OnceLock::new()).collect());
	pairs[from.index() * n + to.index()]
		.get_or_init(|| make().map(Vec::into_boxed_slice))
		.as_deref()
}

pub fn name_table(kind: &str, from: Version, to: Version) -> Option<&'static [u32]> {
	table(kind_index(kind)?, from, to, || {
		let (a, b) = (names(from, kind)?, names(to, kind)?);
		let len = a.names.keys().max().map_or(0, |m| m + 1);
		let flattening = matches!(kind, "blocks" | "items")
			&& matches!(
				(from, to),
				(Version::V1_12_2, Version::V1_13) | (Version::V1_13, Version::V1_12_2)
			);
		Some(
			(0..len)
				.map(|id| {
					let Some(name) = a.name(id) else {
						return u32::MAX;
					};
					if flattening {
						return crate::custom::flattened(kind, to, id).unwrap_or(u32::MAX);
					}
					target(kind, from, to, name)
						.map(|t| {
							let same = |n| {
								b.name(t)
									.is_some_and(|t| canonical(kind, t) == canonical(kind, n))
							};
							if b.name(id).is_some_and(same) { id } else { t }
						})
						.unwrap_or(u32::MAX)
				})
				.collect(),
		)
	})
}

fn target(kind: &str, from: Version, to: Version, name: &str) -> Option<u32> {
	let mut name = canonical(kind, name);
	let mut at = from;
	while at != to {
		let next = if at < to { at.next()? } else { at.prev()? };
		if let Some(t) = conversions::target(kind, at, next, &name) {
			name = t.into();
		}
		at = next;
	}
	names(to, kind)?.canonical_id(&name)
}

pub fn translate(kind: &str, from: Version, to: Version, name: &str) -> Option<&'static str> {
	names(to, kind)?.name(target(kind, from, to, name)?)
}

pub fn remap_name(kind: &str, from: Version, to: Version, id: u32) -> Option<u32> {
	name_table(kind, from, to)?
		.get(id as usize)
		.copied()
		.filter(|v| *v != u32::MAX)
}

pub fn remap_exact(kind: &str, from: Version, to: Version, id: u32) -> Option<u32> {
	let found = remap_name(kind, from, to, id)?;
	let name = canonical(kind, names(from, kind)?.name(id)?);
	let same = canonical(kind, names(to, kind)?.name(found)?) == name;
	(same || conversions::renamed(kind, from, to, &name)).then_some(found)
}

pub fn state_table(from: Version, to: Version) -> Option<&'static [u32]> {
	table(KINDS.len(), from, to, || {
		let (a, b) = (blocks(from)?, blocks(to)?);
		if !(a.flattened && b.flattened) {
			let domain = if a.flattened { a.states() } else { 1 << 16 };
			return (0..domain)
				.map(|s| crate::custom::legacy_state(from, to, s))
				.collect();
		}
		let air = b.block("air").map_or(0, |x| x.default);
		if folder(from, "blocks") == folder(to, "blocks") {
			return Some((0..a.states()).collect());
		}
		let targets: Vec<Option<&Block>> = a
			.list
			.iter()
			.map(|x| b.block(translate("blocks", from, to, &x.name)?))
			.collect();
		Some(
			(0..a.states())
				.map(|s| {
					let Some(i) = a.by_state.get(s as usize).map(|i| *i as usize) else {
						return air;
					};
					let Some(block) = a.list.get(i) else {
						return air;
					};
					let values = block.values(s);
					let Some((name, values)) = states::adjusted(from, to, &block.name, &values)
					else {
						return targets[i].map_or(air, |t| t.state(&values));
					};
					let values: Vec<(&str, &str)> = values
						.iter()
						.map(|(k, v)| (k.as_str(), v.as_str()))
						.collect();
					translate("blocks", from, to, &name)
						.and_then(|n| b.block(n))
						.map_or(air, |t| t.state(&values))
				})
				.collect(),
		)
	})
}

pub fn remap_state(from: Version, to: Version, state: u32) -> u32 {
	state_table(from, to)
		.and_then(|t| t.get(state as usize).copied())
		.unwrap_or(0)
}

static LEGACY: OnceLock<(
	HashMap<(u16, u8), &'static str>,
	HashMap<(u16, u8), &'static str>,
)> = OnceLock::new();

fn legacy() -> &'static (
	HashMap<(u16, u8), &'static str>,
	HashMap<(u16, u8), &'static str>,
) {
	LEGACY.get_or_init(|| {
		let mut blocks = HashMap::new();
		let mut items = HashMap::new();
		for line in file("legacy.txt").unwrap_or_default().lines() {
			let mut parts = line.splitn(3, ' ');
			let (Some(kind), Some(key), Some(value)) = (parts.next(), parts.next(), parts.next())
			else {
				continue;
			};
			let Some((id, meta)) = key.split_once(':') else {
				continue;
			};
			let (Ok(id), Ok(meta)) = (id.parse(), meta.parse()) else {
				continue;
			};
			match kind {
				"block" => blocks.insert((id, meta), value),
				_ => items.insert((id, meta), value),
			};
		}
		(blocks, items)
	})
}

pub fn legacy_block(id: u16, meta: u8) -> Option<&'static str> {
	legacy().0.get(&(id, meta)).copied()
}

pub fn legacy_item(id: u16, meta: u8) -> Option<&'static str> {
	legacy().1.get(&(id, meta)).copied()
}

pub fn legacy_block_of(state: &str) -> Option<(u16, u8)> {
	legacy()
		.0
		.iter()
		.filter(|(_, v)| **v == state)
		.map(|(k, _)| *k)
		.min()
}

pub fn legacy_item_of(name: &str) -> Option<(u16, u8)> {
	legacy()
		.1
		.iter()
		.filter(|(_, v)| **v == name)
		.map(|(k, _)| *k)
		.min()
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn block_states_round_trip() {
		let b = blocks(Version::V1_21_4).unwrap();
		let stairs = b.block("oak_stairs").unwrap();
		assert_eq!(stairs.state(&[]), stairs.default);
		assert_eq!(
			b.describe(stairs.default).unwrap(),
			"minecraft:oak_stairs[facing=north,half=bottom,shape=straight,waterlogged=false]"
		);
		assert_eq!(
			b.parse_state("minecraft:oak_stairs[half=bottom,facing=north]"),
			Some(stairs.default)
		);
	}

	#[test]
	fn flattening_uses_legacy_names() {
		let log = legacy_block(17, 0).unwrap();
		let b = blocks(Version::V1_13).unwrap();
		let state = b.parse_state(log).unwrap();
		assert_eq!(b.describe(state).unwrap(), log);
	}

	#[test]
	fn states_survive_newer_versions() {
		let (old, new) = (
			blocks(Version::V1_13).unwrap(),
			blocks(Version::V26_1).unwrap(),
		);
		let state = old.parse_state("minecraft:oak_log[axis=x]").unwrap();
		let moved = remap_state(Version::V1_13, Version::V26_1, state);
		assert_eq!(new.describe(moved).unwrap(), "minecraft:oak_log[axis=x]");
	}
}
