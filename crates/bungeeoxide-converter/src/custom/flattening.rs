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

pub(crate) fn flattened_state(to: Version, state: u32) -> u32 {
	if to == blocks::FLAT {
		blocks::state_of_raw(state)
	} else {
		blocks::raw_of_state(state)
	}
}

pub(super) use self::blocks::{flattening, substitute};
pub use self::chunk::*;
pub use self::entities::*;
pub use self::items::*;
pub use self::packets::*;
pub use self::remap::*;
pub use self::world::*;
