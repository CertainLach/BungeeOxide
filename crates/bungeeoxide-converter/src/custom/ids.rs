use crate::Session;
use crate::generated::convert::Version;
pub(crate) use crate::generated::convert::v1_0_1::legacy_block::LegacyBlock;
pub(crate) use crate::generated::convert::v1_0_1::legacy_item::LegacyItem;
pub(crate) use crate::generated::convert::v1_9::sound_id::SoundId;
pub(crate) use crate::generated::convert::v1_13::block_id::BlockId;
pub(crate) use crate::generated::convert::v1_13::block_state::BlockState;
pub(crate) use crate::generated::convert::v1_13_2::item_id::ItemId;
pub(crate) use crate::generated::convert::v1_14::entity_type::EntityType;
pub(crate) use crate::generated::convert::v1_18_2::effect_id::EffectId;
pub(crate) use crate::generated::convert::v1_20_5::potion_id::PotionId;
use crate::pds::convert::{Error, Result};

pub fn item_id(id: i32, from: Version, to: Version, cx: &mut Session) -> Result<i32> {
	Ok(cx.registries.remap("item", from, to, id).unwrap_or(0))
}

pub(super) fn replaced_item(item: LegacyItem, to: Version) -> Option<LegacyItem> {
	let LegacyItem { id, damage } = item;
	let (id, damage) = if to < Version::V1_7 {
		super::prenetty::older_item(id, damage, to)
	} else if to == Version::V1_7 {
		super::v1_7_to_1_8::older_item(id, damage)?
	} else {
		super::rewind::older_item(to, id, damage)?
	};
	Some(LegacyItem { id, damage })
}

pub(super) fn older_item(item: LegacyItem, to: Version) -> LegacyItem {
	replaced_item(item, to).unwrap_or(item)
}

pub fn legacy_item(
	item: LegacyItem,
	from: Version,
	to: Version,
	_cx: &mut Session,
) -> Result<LegacyItem> {
	Ok(if to < from {
		older_item(item, to)
	} else {
		item
	})
}

pub fn undamaged_item(
	item: LegacyItem,
	from: Version,
	to: Version,
	cx: &mut Session,
) -> Result<LegacyItem> {
	Ok(LegacyItem {
		damage: 0,
		..legacy_item(item, from, to, cx)?
	})
}

pub(super) fn older_block(block: LegacyBlock, to: Version) -> LegacyBlock {
	let older = if to < Version::V1_7 {
		super::prenetty::older_block
	} else if to == Version::V1_7 {
		super::v1_7_to_1_8::older_block
	} else {
		super::rewind::older_block
	};
	let (id, metadata) = older(block.id, block.metadata, to);
	LegacyBlock { id, metadata }
}

pub(super) fn packed_block(block: LegacyBlock) -> u32 {
	u32::from(block.id) << 4 | u32::from(block.metadata & 15)
}

pub(super) fn split_block(packed: u32) -> LegacyBlock {
	LegacyBlock {
		id: (packed >> 4) as u16,
		metadata: (packed & 15) as u8,
	}
}

pub fn legacy_block(
	mut block: LegacyBlock,
	from: Version,
	to: Version,
	_cx: &mut Session,
) -> Result<LegacyBlock> {
	block.metadata &= 15;
	Ok(if to < from {
		older_block(block, to)
	} else {
		block
	})
}

pub fn plain_block(
	block: LegacyBlock,
	from: Version,
	to: Version,
	cx: &mut Session,
) -> Result<LegacyBlock> {
	Ok(LegacyBlock {
		metadata: 0,
		..legacy_block(block, from, to, cx)?
	})
}

pub fn block_id(id: i32, from: Version, to: Version, cx: &mut Session) -> Result<i32> {
	cx.registries
		.remap("block", from, to, id)
		.ok_or(Error::Dropped)
}

pub fn entity_type(id: i32, from: Version, to: Version, cx: &mut Session) -> Result<i32> {
	cx.registries
		.remap("entity_type", from, to, id)
		.ok_or(Error::Dropped)
}

pub fn sound_id(id: i32, from: Version, to: Version, cx: &mut Session) -> Result<i32> {
	cx.registries
		.remap("sound_event", from, to, id)
		.ok_or(Error::Dropped)
}

pub fn effect_id(id: i32, from: Version, to: Version, cx: &mut Session) -> Result<i32> {
	if from.min(to) < Version::V1_7 {
		return Ok(id);
	}
	cx.registries
		.remap("mob_effect", from, to, id)
		.ok_or(Error::Dropped)
}

pub fn potion_id(id: i32, from: Version, to: Version, cx: &mut Session) -> Result<i32> {
	cx.registries
		.remap("potion", from, to, id)
		.ok_or(Error::Dropped)
}

pub fn block_state(id: i32, from: Version, to: Version, cx: &mut Session) -> Result<i32> {
	Ok(cx.registries.remap_state(from, to, id))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn effects_follow_the_registry() {
		let mut cx = Session::new();
		let mut effect = |id, from, to| effect_id(id, from, to, &mut cx).ok();
		assert_eq!(effect(21, Version::V1_7, Version::V1_6_4), Some(21));
		assert_eq!(effect(24, Version::V1_9, Version::V1_8), None);
		assert_eq!(effect(33, Version::V1_19, Version::V1_18_2), Some(15));
		assert_eq!(effect(1, Version::V1_20, Version::V1_20_2), Some(0));
	}
}
