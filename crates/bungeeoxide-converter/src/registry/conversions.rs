use std::collections::{HashMap, HashSet};
use std::ops::RangeInclusive;
use std::sync::LazyLock;

use super::{conversion_files, names};
use crate::generated::convert::Version;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Change {
	Added,
	Removed,
	Renamed,
}

#[derive(Debug, Clone)]
pub struct Entry {
	pub older: Version,
	pub newer: Version,
	pub kind: &'static str,
	pub change: Change,
	pub name: &'static str,
	pub metas: Vec<RangeInclusive<u16>>,
	pub target: &'static str,
	pub keep: u16,
	pub set: u16,
}

impl Entry {
	pub fn step(&self) -> (Version, Version) {
		match self.change {
			Change::Added => (self.newer, self.older),
			Change::Removed | Change::Renamed => (self.older, self.newer),
		}
	}
}

fn metas(text: &str) -> Option<Vec<RangeInclusive<u16>>> {
	text.split(',')
		.map(|part| {
			let (first, last) = part.split_once("..").unwrap_or((part, part));
			let last = if last.is_empty() {
				u16::MAX
			} else {
				last.parse().ok()?
			};
			Some(first.parse().ok()?..=last)
		})
		.collect()
}

fn target_meta(text: &str) -> Option<(u16, u16)> {
	let Some(text) = text.strip_prefix('*') else {
		return Some((0, text.parse().ok()?));
	};
	let (keep, set) = text.split_once('|').unwrap_or((text, "0"));
	let keep = match keep.strip_prefix('&') {
		Some(mask) => mask.parse().ok()?,
		None if keep.is_empty() => u16::MAX,
		None => return None,
	};
	Some((keep, set.parse().ok()?))
}

fn kind(registry: &str) -> Option<&'static str> {
	Some(match registry {
		"block" => "blocks",
		"item" => "items",
		"entity_type" => "entities",
		"object" => "objects",
		"particle_type" => "particles",
		"mob_effect" => "effects",
		"enchantment" => "enchantments",
		"worldgen/biome" => "biomes",
		"sound_event" => "sounds",
		_ => return None,
	})
}

fn parse(older: Version, newer: Version, text: &'static str) -> impl Iterator<Item = Entry> {
	let mut section = None;
	text.lines().enumerate().filter_map(move |(i, line)| {
		let code = line.split('#').next().unwrap_or_default();
		if code.trim().is_empty() {
			return None;
		}
		if !code.starts_with(char::is_whitespace) {
			section = kind(code.trim_end());
			assert!(section.is_some(), "{older}-{newer}.txt:{}: {line}", i + 1);
			return None;
		}
		let parts: Vec<&str> = code.split_whitespace().collect();
		let ([sign, name, "->", target], Some(kind)) = (parts.as_slice(), section) else {
			panic!("{older}-{newer}.txt:{}: {line}", i + 1);
		};
		let variants = name.split_once(':');
		let (target, target_metas) = target.split_once(':').unwrap_or((target, "0"));
		let metas = variants.map_or(Some(Vec::new()), |(_, m)| metas(m));
		let (Some(metas), Some((keep, set))) = (metas, target_meta(target_metas)) else {
			panic!("{older}-{newer}.txt:{}: {line}", i + 1);
		};
		let change = match *sign {
			"+" => Change::Added,
			"-" => Change::Removed,
			"=" => Change::Renamed,
			_ => panic!("{older}-{newer}.txt:{}: {line}", i + 1),
		};
		Some(Entry {
			older,
			newer,
			kind,
			change,
			name: variants.map_or(name, |(name, _)| name),
			metas,
			target,
			keep,
			set,
		})
	})
}

pub static ENTRIES: LazyLock<Vec<Entry>> = LazyLock::new(|| {
	let version = |v: &str| Version::of(v).expect("version of a registry conversion");
	let mut entries: Vec<Entry> = conversion_files::FILES
		.iter()
		.flat_map(|(older, newer, text)| parse(version(older), version(newer), text))
		.collect();
	let items: HashSet<_> = entries
		.iter()
		.filter(|e| e.kind == "items")
		.map(|e| (e.step(), e.name))
		.collect();
	let is_item =
		|version, name| names(version, "items").is_some_and(|n| n.canonical_id(name).is_some());
	let followed: Vec<Entry> = entries
		.iter()
		.filter(|e| {
			let (from, to) = e.step();
			e.kind == "blocks"
				&& !items.contains(&(e.step(), e.name))
				&& is_item(from, e.name)
				&& !is_item(to, e.name)
		})
		.map(|e| Entry {
			kind: "items",
			..e.clone()
		})
		.collect();
	entries.extend(followed);
	entries
});

type Key = (&'static str, Version, Version, &'static str);
type Targets = HashMap<Key, (Option<&'static str>, bool)>;

static TARGETS: LazyLock<Targets> = LazyLock::new(|| {
	let mut out = HashMap::new();
	for e in ENTRIES.iter().filter(|e| e.metas.is_empty()) {
		let target = Some(e.target).filter(|t| !matches!(*t, "none" | "?"));
		match e.change {
			Change::Added => {
				out.insert((e.kind, e.newer, e.older, e.name), (target, false));
			}
			Change::Removed => {
				out.insert((e.kind, e.older, e.newer, e.name), (target, false));
			}
			Change::Renamed => {
				out.insert((e.kind, e.older, e.newer, e.name), (target, true));
				out.insert((e.kind, e.newer, e.older, e.target), (Some(e.name), true));
			}
		}
	}
	out
});

pub fn target(kind: &str, from: Version, to: Version, name: &str) -> Option<&'static str> {
	TARGETS.get(&(kind, from, to, name))?.0
}

pub fn renamed(kind: &str, from: Version, to: Version, name: &str) -> bool {
	TARGETS
		.get(&(kind, from, to, name))
		.is_some_and(|(_, renamed)| *renamed)
}
