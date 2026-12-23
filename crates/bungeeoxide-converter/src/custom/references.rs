use crate::Session;
use crate::generated::convert::{RegistryKey, Version, v1_13_2};
use crate::pds::convert::{Error, Result};

type Statistic = v1_13_2::play_to_client_packet_statistics_items::Ty;

pub fn own_statistic_value(
	s: &Statistic,
	from: Version,
	to: Version,
	_cx: &mut Session,
) -> Result<i32> {
	let registry = match s.category_id {
		0 => RegistryKey::Block,
		1..=5 => RegistryKey::Item,
		6 | 7 => RegistryKey::EntityType,
		_ => return Ok(s.value),
	};
	registry
		.exact(from, to, s.statistic_id as u32)
		.map(|_| s.value)
		.ok_or(Error::Dropped)
}
