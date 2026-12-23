use std::sync::LazyLock;

use super::{Tables, table, tables};
use crate::generated::convert::{RegistryKey, Version};

pub fn older_item(from: Version, to: Version, id: i16, damage: i16) -> Option<(i16, i16)> {
	let (id, damage) =
		RegistryKey::Item.remap_metadata(from, to, u32::from(id as u16), damage as u16)?;
	Some((id as i16, damage as i16))
}

pub fn older_block(from: Version, to: Version, id: u16, meta: u8) -> Option<(u16, u8)> {
	let older = |id: u16, meta: u16| {
		let (id, meta) = RegistryKey::Block.remap_metadata(from, to, id.into(), meta)?;
		Some(id << 4 | meta as u32)
	};
	static TABLES: LazyLock<Tables> = tables();
	let states = table(&TABLES, from, to, || {
		let states = (0..=u16::MAX).map(|s| older(s >> 4, s & 15).unwrap_or(u32::MAX));
		Some(states.collect())
	})?;
	let state = *states.get(usize::from(id) << 4 | usize::from(meta & 15))?;
	(state != u32::MAX).then_some(((state >> 4) as u16, (state & 15) as u8))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn blocks_pick_variants_and_carry_metadata() {
		for (from, id, meta, to, shown) in [
			(Version::V1_8, 168, 0, Version::V1_7, (1, 0)),
			(Version::V1_8, 168, 1, Version::V1_7, (98, 0)),
			(Version::V1_8, 168, 2, Version::V1_7, (98, 1)),
			(Version::V1_8, 1, 0, Version::V1_7, (1, 0)),
			(Version::V1_12, 251, 3, Version::V1_11, (159, 3)),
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
		] {
			let found = older_block(from, to, id, meta);
			assert_eq!(found, Some(shown), "{id}:{meta} of {from} on {to}");
		}
		assert_eq!(older_block(Version::V1_8, Version::V1_7, 3000, 0), None);
	}

	#[test]
	fn items_pick_variants_and_substitutes() {
		for (from, id, damage, to, shown) in [
			(Version::V1_8, 430, 2, Version::V1_7, (324, 2)),
			(Version::V1_9, 200, 0, Version::V1_8, (35, 2)),
			(Version::V1_9, 198, 0, Version::V1_8, (50, 0)),
			(Version::V1_3_2, 127, 0, Version::V1_2_5, (351, 3)),
			(Version::V1_8, 276, 1500, Version::V1_0_1, (276, 1500)),
		] {
			let found = older_item(from, to, id, damage);
			assert_eq!(found, Some(shown), "{id}:{damage} of {from} on {to}");
		}
	}
}
