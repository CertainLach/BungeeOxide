use crate::generated::convert::{RegistryKey, Version};
use crate::registry::numeric;

pub fn item(id: i16, meta: i16, to: Version) -> (i16, i16) {
	numeric::older_item(Version::V1_7, to, id, meta).unwrap_or((id, meta))
}

pub fn block(id: u16, meta: u8, to: Version) -> (u16, u8) {
	numeric::older_block(Version::V1_7, to, id, meta).unwrap_or((id, meta))
}

pub fn block_changes(to: Version) -> bool {
	let lists = |v| RegistryKey::Block.list(v);
	to < Version::V1_7 && to.next().is_some_and(|v| lists(v) != lists(to))
}

pub fn mob_exists(kind: u8, to: Version) -> bool {
	let since = match kind {
		50..=63 | 90..=97 | 120 => Version::V1_0_1,
		98 | 99 => Version::V1_2_3,
		64..=66 => Version::V1_4_2,
		100 => Version::V1_6_1,
		_ => return false,
	};
	since <= to
}

pub fn object_exists(kind: i8, to: Version) -> bool {
	let since = match kind {
		75 => Version::V1_2_3,
		66 | 71 => Version::V1_4_2,
		76 => Version::V1_4_7,
		77 => Version::V1_6_1,
		_ => Version::V1_0_1,
	};
	since <= to
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn items_fall_back_through_every_older_release() {
		assert_eq!(item(383, 100, Version::V1_6_4), (383, 100));
		assert_eq!(item(383, 100, Version::V1_5_2), (383, 90));
		assert_eq!(item(383, 100, Version::V1_0_1), (344, 0));
		assert_eq!(item(156, 2, Version::V1_4_7), (128, 0));
		assert_eq!(item(156, 2, Version::V1_2_5), (67, 0));
		assert_eq!(item(1, 0, Version::V1_0_1), (1, 0));
	}

	#[test]
	fn blocks_keep_meta_where_it_still_means_something() {
		assert_eq!(block(126, 9, Version::V1_2_5), (44, 10));
		assert_eq!(block(162, 5, Version::V1_6_4), (17, 4));
		assert_eq!(block(171, 3, Version::V1_5_2), (0, 0));
		assert_eq!(block(171, 3, Version::V1_6_4), (171, 3));
	}
}
