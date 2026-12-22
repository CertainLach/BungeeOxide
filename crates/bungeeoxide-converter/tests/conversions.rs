use std::collections::HashSet;

use bungeeoxide_converter::Version;
use bungeeoxide_converter::registry;
use bungeeoxide_converter::registry::conversions::{Change, ENTRIES};

const KINDS: [&str; 9] = [
	"blocks",
	"items",
	"entities",
	"objects",
	"particles",
	"effects",
	"enchantments",
	"biomes",
	"sounds",
];

const FLATTENING: (Version, Version) = (Version::V1_12_2, Version::V1_13);

fn known(kind: &str, from: Version, to: Version, name: &str) -> bool {
	if matches!(kind, "blocks" | "items") && (to, from) == FLATTENING {
		let id = registry::names(from, kind).unwrap().canonical_id(name);
		return id.is_some_and(|id| registry::remap_name(kind, from, to, id).is_some());
	}
	listed(kind, to, name)
}

fn listed(kind: &str, version: Version, name: &str) -> bool {
	let has = |kind| registry::names(version, kind).is_some_and(|n| n.canonical_id(name).is_some());
	has(kind) || kind == "items" && version < Version::V1_13 && has("blocks")
}

#[test]
fn conversions_are_resolved_and_name_known_entries() {
	let mut bad = Vec::new();
	let mut seen = HashSet::new();
	for e in ENTRIES.iter() {
		let row = format!(
			"{}-{}.txt: {} {} {:?}",
			e.older, e.newer, e.kind, e.name, e.metas
		);
		let (from, to) = e.step();
		if e.target == "?" {
			bad.push(format!("{row} is open"));
		} else if e.target != "none" && !known(e.kind, from, to, e.target) {
			bad.push(format!("{row} becomes unknown {}", e.target));
		}
		if !listed(e.kind, from, e.name) {
			bad.push(format!("{row} is not in {from}"));
		}
		if !e.metas.is_empty() && (e.change != Change::Added || from >= Version::V1_13) {
			bad.push(format!("{row} has metadata"));
		}
		if !seen.insert((e.older, e.kind, from, e.name, &e.metas)) {
			bad.push(format!("{row} is listed twice"));
		}
		if !registry::fixed(e.kind, e.newer) {
			bad.push(format!("{row}: the server sends this registry"));
		}
	}
	assert!(bad.is_empty(), "{bad:#?}");
}

#[test]
fn every_id_has_a_counterpart_in_the_neighbouring_versions() {
	let dropped: HashSet<_> = ENTRIES
		.iter()
		.filter(|e| e.target == "none")
		.map(|e| {
			let (from, to) = e.step();
			(e.kind, from, to, e.name)
		})
		.collect();
	let mut missing = Vec::new();
	let mut checked = 0;
	for pair in Version::ALL.windows(2) {
		for kind in KINDS.iter().filter(|k| registry::fixed(k, pair[1])) {
			for (from, to) in [(pair[0], pair[1]), (pair[1], pair[0])] {
				let lists = (registry::names(from, kind), registry::names(to, kind));
				let (Some(list), Some(other)) = lists else {
					continue;
				};
				if other.names.is_empty() {
					continue;
				}
				for (id, name) in &list.names {
					let name = registry::canonical(kind, name);
					let mapped = registry::remap_name(kind, from, to, *id).is_some();
					if mapped == dropped.contains(&(*kind, from, to, name.as_ref())) {
						missing.push(format!("{from} -> {to}: {kind} {name}"));
					}
					checked += 1;
				}
			}
		}
	}
	missing.sort();
	assert!(missing.is_empty(), "run just registries: {missing:#?}");
	assert!(checked > 100_000);
}

#[test]
fn states_become_a_state_of_the_block_that_replaces_theirs() {
	for pair in Version::span(Version::V1_13..).windows(2) {
		for (from, to) in [(pair[0], pair[1]), (pair[1], pair[0])] {
			let (a, b) = (
				registry::blocks(from).unwrap(),
				registry::blocks(to).unwrap(),
			);
			for state in 0..a.states() {
				let block = a.owner(state).unwrap();
				let found = b.owner(registry::remap_state(from, to, state)).unwrap();
				let expected = registry::translate("blocks", from, to, &block.name).unwrap();
				assert!(
					found.name == expected
						|| found.name.ends_with("cauldron")
						|| (block.name.as_str(), found.name.as_str())
							== ("torchflower_crop", "torchflower"),
					"{from} -> {to}: {} became {}",
					block.name,
					found.name
				);
			}
		}
	}
}

#[test]
fn every_conversion_file_is_included() {
	let dir = concat!(env!("CARGO_MANIFEST_DIR"), "/registries");
	let files: HashSet<String> = std::fs::read_dir(dir)
		.unwrap()
		.map(|f| f.unwrap().file_name().into_string().unwrap())
		.filter(|f| f.ends_with(".txt"))
		.collect();
	let included: HashSet<String> = ENTRIES
		.iter()
		.map(|e| format!("{}-{}.txt", e.older, e.newer))
		.collect();
	assert_eq!(files, included, "run just registries");
}
