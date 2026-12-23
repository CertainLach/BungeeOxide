mod a;
mod b;
mod c;
mod chunk;
mod d;
mod e;
mod entities;
mod f;
mod heights;
mod ids;
mod tables;
mod text;

use crate::generated::convert::Version;
use std::collections::{HashMap, HashSet};

use crate::custom::ids::{LegacyBlock, LegacyItem, LegacyItemId};
use crate::custom::tracked::TrackedBlocks;
use crate::generated::convert::{v1_0_1, v1_4_2, v1_6_4};
use crate::pds_native::pds_legacySlot;
use crate::registry;
use crate::session::Session;

pub use a::*;
pub use b::*;
pub use c::*;
pub use d::*;
pub use e::*;
pub use entities::*;
pub use f::*;
pub use heights::*;

type LegacySlot = pds_legacySlot::Ty;
type Slot = v1_6_4::slot::Ty;
type OldMetaItem = v1_0_1::entity_metadata_item::Ty;
type MidMetaItem = v1_4_2::entity_metadata_item::Ty;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Kind {
	Player,
	Mob(u8),
	Object(i8, i32),
}

#[derive(Default)]
struct Pending {
	x: i32,
	y: i32,
	z: i32,
	velocity: (i16, i16, i16),
}

#[derive(Default)]
struct State {
	player: i32,
	joined: bool,
	kinds: HashMap<i32, Kind>,
	stand_ins: HashSet<i32>,
	x: f64,
	y: f64,
	z: f64,
	yaw: f32,
	pitch: f32,
	stats: HashMap<i32, i32>,
	stat_values: HashMap<String, i32>,
	vehicle: Option<i32>,
	sneaking: bool,
	pending: HashMap<i32, Pending>,
	events: TrackedBlocks<u16>,
}

fn state(cx: &mut Session) -> &mut State {
	cx.state::<State>()
}

pub(super) fn forget(cx: &mut Session, id: i32) {
	let st = state(cx);
	st.kinds.remove(&id);
	st.stand_ins.remove(&id);
	st.pending.remove(&id);
}

fn older(item: LegacyItem, to: Version) -> LegacyItem {
	let (id, damage) = registry::older_item(to, item.id, item.damage);
	LegacyItem { id, damage }
}

fn older_id(item: LegacyItemId, to: Version) -> LegacyItemId {
	LegacyItemId(registry::older_item(to, item.0, 0).0)
}

fn older_block(block: LegacyBlock, to: Version) -> LegacyBlock {
	let (id, metadata) = registry::older_block(to, block.id, block.metadata);
	LegacyBlock { id, metadata }
}

fn legacy_slot(v: LegacySlot, to: Version) -> LegacySlot {
	v.map(|mut item| {
		let (id, damage) = registry::older_item(to, item.id, item.itemDamage);
		if id != item.id && !pds_legacySlot::has_nbt(id) {
			item.nbtData = None;
		}
		item.id = id;
		item.itemDamage = damage;
		item
	})
}

fn mid_meta_item(v: MidMetaItem, to: Version) -> MidMetaItem {
	use crate::generated::convert::v1_4_2::entity_metadata_item_v5 as Item;
	match v {
		MidMetaItem::V5(Item::Ty::Default(mut stack)) => {
			stack.item = older(stack.item, to);
			MidMetaItem::V5(Item::Ty::Default(stack))
		}
		other => other,
	}
}

fn falling_block(data: i32, to: Version, packed: bool) -> i32 {
	let (id, meta) = if packed {
		((data & 0xffff) as u16, (data >> 16) as u8)
	} else {
		(data as u16, 0)
	};
	let (id, meta) = registry::older_block(to, id, meta);
	if packed {
		id as i32 | (meta as i32) << 16
	} else {
		id as i32
	}
}

fn world_event_data(effect: i32, data: i32, to: Version) -> i32 {
	if effect != 2001 {
		return data;
	}
	let (id, meta) = registry::older_block(to, (data & 4095) as u16, (data >> 12 & 255) as u8);
	id as i32 | (meta as i32) << 12
}

#[cfg(test)]
fn one<T>(mut v: Vec<T>) -> T {
	assert_eq!(v.len(), 1);
	v.pop().expect("one element")
}
