use crate::custom::ids::{BlockId, EntityType, ItemId};
use crate::generated::convert::v1_21_5::{
	block_set, entity_set, item_set, item_sound_event, item_sound_holder,
};
use crate::generated::convert::{RegistryKey, Version};
use crate::pds::convert::{Error, Result};
use crate::registry;

pub fn item(from: Version, to: Version, v: i32) -> Result<i32> {
	Ok(RegistryKey::Item.remap_id(from, to, v).unwrap_or(0))
}

pub fn state(from: Version, to: Version, v: i32) -> Result<i32> {
	Ok(registry::remap_state(from, to, v.max(0) as u32) as i32)
}

pub fn entity(from: Version, to: Version, v: i32) -> Result<i32> {
	RegistryKey::EntityType
		.remap_id(from, to, v)
		.ok_or(Error::Dropped)
}

pub fn sound(
	from: Version,
	to: Version,
	v: item_sound_holder::Ty,
) -> Result<item_sound_holder::Ty> {
	let item_sound_holder::Ty::Id(id) = v else {
		return Ok(v);
	};
	if let Some(new) = RegistryKey::SoundEvent.remap_id(from, to, id) {
		return Ok(item_sound_holder::Ty::Id(new));
	}
	match RegistryKey::SoundEvent.name_of(from, id) {
		Some(name) => Ok(item_sound_holder::Ty::Inline(item_sound_event::Ty {
			sound_name: format!("minecraft:{name}"),
			fixed_range: None,
		})),
		None => Err(Error::Dropped),
	}
}

pub fn item_ids(from: Version, to: Version, v: &[ItemId]) -> Vec<ItemId> {
	v.iter()
		.filter_map(|id| RegistryKey::Item.remap_id(from, to, id.0))
		.map(ItemId)
		.collect()
}

macro_rules! sets {
	($($name:ident: $ty:ident, $id:ident, $kind:ident;)*) => {
		$(
			pub fn $name(from: Version, to: Version, v: $ty::Ty) -> $ty::Ty {
				match v {
					$ty::Ty::Ids(ids) => $ty::Ty::Ids(
						ids.into_iter()
							.filter_map(|id| RegistryKey::$kind.remap_id(from, to, id.0))
							.map($id)
							.collect(),
					),
					named => named,
				}
			}
		)*
	};
}

sets! {
	items: item_set, ItemId, Item;
	blocks: block_set, BlockId, Block;
	entities: entity_set, EntityType, EntityType;
}
