use std::collections::HashMap;
use std::ops::RangeInclusive;
use std::sync::LazyLock;

use super::conversions::{Change, ENTRIES};
use super::{KINDS, names, table};
use crate::generated::convert::Version;

struct Rule {
	metas: Vec<RangeInclusive<u16>>,
	id: u16,
	keep: u16,
	set: u16,
}

type Rules = HashMap<(&'static str, Version), HashMap<u16, Vec<Rule>>>;

static RULES: LazyLock<Rules> = LazyLock::new(|| {
	let mut out = Rules::new();
	for e in ENTRIES
		.iter()
		.filter(|e| e.change == Change::Added && e.newer < Version::V1_13)
		.filter(|e| matches!(e.kind, "blocks" | "items"))
	{
		let (Some(from), Some(to)) = (id(e.kind, e.newer, e.name), id(e.kind, e.older, e.target))
		else {
			continue;
		};
		let rules = out.entry((e.kind, e.newer)).or_default();
		rules.entry(from).or_default().push(Rule {
			metas: e.metas.clone(),
			id: to,
			keep: e.keep,
			set: e.set,
		});
	}
	for rules in out.values_mut().flat_map(HashMap::values_mut) {
		rules.sort_by_key(|r| r.metas.is_empty());
	}
	out
});

fn id(kind: &str, version: Version, name: &str) -> Option<u16> {
	let find = |kind| names(version, kind)?.canonical_id(name);
	let id = find(kind).or_else(|| (kind == "items").then(|| find("blocks"))?)?;
	u16::try_from(id).ok()
}

pub fn changes(kind: &'static str, from: Version) -> bool {
	RULES.contains_key(&(kind, from))
}

pub fn substitute(kind: &'static str, from: Version, id: u16, meta: u16) -> Option<(u16, u16)> {
	let rules = RULES.get(&(kind, from))?.get(&id)?;
	let rule = rules
		.iter()
		.find(|r| r.metas.is_empty() || r.metas.iter().any(|m| m.contains(&meta)))?;
	Some((rule.id, meta & rule.keep | rule.set))
}

pub fn older(kind: &'static str, from: Version, to: Version, (id, meta): (u16, u16)) -> (u16, u16) {
	Version::span(to..=from)
		.iter()
		.skip(1)
		.rev()
		.fold((id, meta), |(id, meta), version| {
			substitute(kind, *version, id, meta).unwrap_or((id, meta))
		})
}

pub fn older_block(from: Version, to: Version, id: u16, meta: u8) -> (u16, u8) {
	let packed = |id: u16, meta: u16| u32::from(id) << 4 | u32::from(meta);
	if id >= 1 << 12 || meta >= 1 << 4 {
		let (id, meta) = older("blocks", from, to, (id, meta.into()));
		return (id, meta as u8);
	}
	let states = table(KINDS.len() + 1, from, to, || {
		let states = (0..=u16::MAX).map(|s| older("blocks", from, to, (s >> 4, s & 15)));
		Some(states.map(|(id, meta)| packed(id, meta)).collect())
	});
	let state = states.map_or(0, |t| t[packed(id, meta.into()) as usize]);
	((state >> 4) as u16, (state & 15) as u8)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn rules_pick_variants_and_pass_metadata() {
		let block = |from, id, meta| substitute("blocks", from, id, meta);
		assert_eq!(block(Version::V1_8, 168, 0), Some((1, 0)));
		assert_eq!(block(Version::V1_8, 168, 1), Some((98, 0)));
		assert_eq!(block(Version::V1_8, 168, 2), Some((98, 1)));
		assert_eq!(block(Version::V1_8, 1, 0), None);
		assert_eq!(block(Version::V1_7, 162, 5), Some((17, 4)));
		assert_eq!(block(Version::V1_3_2, 126, 9), Some((44, 10)));
		assert_eq!(block(Version::V1_12, 251, 3), Some((159, 3)));
	}

	#[test]
	fn items_follow_blocks_unless_they_have_an_entry() {
		let item = |from, id, meta| substitute("items", from, id, meta);
		assert_eq!(item(Version::V1_8, 430, 2), Some((324, 2)));
		assert_eq!(item(Version::V1_9, 200, 0), Some((35, 2)));
		assert_eq!(item(Version::V1_9, 198, 0), Some((50, 0)));
		assert_eq!(item(Version::V1_3_2, 127, 0), Some((351, 3)));
	}

	#[test]
	fn variants_reach_versions_before_1_7() {
		let block = |to, id, meta| older_block(Version::V1_7, to, id, meta);
		for (id, meta, to, shown) in [
			(5, 4, Version::V1_6_4, (5, 0)),
			(5, 2, Version::V1_2_5, (5, 2)),
			(5, 2, Version::V1_2_3, (5, 0)),
			(6, 13, Version::V1_6_4, (6, 8)),
			(12, 1, Version::V1_6_4, (12, 0)),
			(17, 5, Version::V1_3_2, (17, 5)),
			(17, 5, Version::V1_2_5, (17, 1)),
			(17, 7, Version::V1_1, (17, 0)),
			(18, 11, Version::V1_1, (18, 8)),
			(44, 14, Version::V1_4_5, (44, 8)),
			(44, 15, Version::V1_4_7, (44, 8)),
			(126, 13, Version::V1_6_4, (126, 8)),
			(126, 13, Version::V1_2_5, (44, 10)),
			(161, 9, Version::V1_6_4, (18, 8)),
		] {
			assert_eq!(block(to, id, meta), shown, "{id}:{meta} on {to}");
		}
	}
}
