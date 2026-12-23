use crate::generated::convert::{RegistryKey, Version};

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
