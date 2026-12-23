pub(crate) use crate::generated::convert::v1_0_1::legacy_block::LegacyBlock;
pub(crate) use crate::generated::convert::v1_0_1::legacy_item::LegacyItem;
pub(crate) use crate::generated::convert::v1_0_1::legacy_item_id::LegacyItemId;
pub(crate) use crate::generated::convert::v1_9::sound_id::SoundId;
pub(crate) use crate::generated::convert::v1_13::block_id::BlockId;
pub(crate) use crate::generated::convert::v1_13::block_state::BlockState;
pub(crate) use crate::generated::convert::v1_13_2::item_id::ItemId;
pub(crate) use crate::generated::convert::v1_14::entity_type::EntityType;
pub(crate) use crate::generated::convert::v1_18::block_entity_type::BlockEntityType;
pub(crate) use crate::generated::convert::v1_18_2::effect_id::EffectId;
pub(crate) use crate::generated::convert::v1_20_5::attribute_id::AttributeId;
pub(crate) use crate::generated::convert::v1_20_5::potion_id::PotionId;

pub(crate) const DYES: &[&str] = &[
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

pub(super) fn packed_block(block: LegacyBlock) -> u32 {
	u32::from(block.id) << 4 | u32::from(block.metadata & 15)
}

pub(super) fn split_block(packed: u32) -> LegacyBlock {
	LegacyBlock {
		id: (packed >> 4) as u16,
		metadata: (packed & 15) as u8,
	}
}
