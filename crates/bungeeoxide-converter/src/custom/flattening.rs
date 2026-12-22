mod blocks;
mod chunk;
mod connect;
mod entities;
mod items;
mod nbtx;
mod packets;
mod remap;
mod text;
mod wire;
mod world;

use crate::generated::convert::Version;

pub(crate) fn flattened(kind: &str, to: Version, id: u32) -> Option<u32> {
	match (kind, to == blocks::FLAT) {
		("blocks", true) => blocks::flat_block(id),
		("blocks", false) => blocks::legacy_block(id),
		(_, true) => items::flat_item(id),
		(_, false) => items::legacy_id(id),
	}
}

pub(crate) fn flattened_state(to: Version, state: u32) -> u32 {
	if to == blocks::FLAT {
		blocks::state_of_raw(state)
	} else {
		blocks::raw_of_state(state)
	}
}

pub use self::chunk::*;
pub use self::entities::*;
pub use self::items::*;
pub use self::packets::*;
pub use self::remap::*;
pub use self::world::*;
