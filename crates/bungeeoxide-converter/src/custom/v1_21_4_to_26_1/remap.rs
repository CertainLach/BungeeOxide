use crate::custom::ids::ItemId;
use crate::generated::convert::v1_21_5::{id_set, item_sound_event, item_sound_holder};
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

pub fn items(from: Version, to: Version, v: Vec<i32>) -> Result<Vec<i32>> {
	Ok(v.into_iter()
		.filter_map(|id| RegistryKey::Item.remap_id(from, to, id))
		.collect())
}

fn set(v: id_set::Ty, map: impl Fn(i32) -> Option<i32>) -> Result<id_set::Ty> {
	Ok(match v {
		id_set::Ty::Ids(ids) => id_set::Ty::Ids(ids.into_iter().filter_map(map).collect()),
		named => named,
	})
}

pub fn item_set(from: Version, to: Version, v: id_set::Ty) -> Result<id_set::Ty> {
	set(v, |id| RegistryKey::Item.remap_id(from, to, id))
}

pub fn block_set(from: Version, to: Version, v: id_set::Ty) -> Result<id_set::Ty> {
	set(v, |id| RegistryKey::Block.remap_id(from, to, id))
}

pub fn entity_set(from: Version, to: Version, v: id_set::Ty) -> Result<id_set::Ty> {
	set(v, |id| RegistryKey::EntityType.remap_id(from, to, id))
}

macro_rules! remaps {
	($from:path => $to:path { $($name:ident: $ty:ty = $f:path;)* }) => {
		$(
			pub fn $name(v: $ty, _cx: &mut crate::Session) -> crate::pds::convert::Result<$ty> {
				$f($from, $to, v)
			}
		)*
	};
}

pub(crate) use remaps;
