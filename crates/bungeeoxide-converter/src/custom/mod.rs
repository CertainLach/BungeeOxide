mod chat_types;
mod chunks;
pub(crate) mod copies;
mod entities;
mod flattening;
pub mod ids;
mod json;
pub mod localize;
mod parsers;
mod prenetty;
mod references;
mod rewind;
pub(crate) mod sections;
mod sound_refs;
mod tracked;
mod v1_13_2_to_1_14;
mod v1_14_to_1_15_2;
mod v1_15_2_to_1_17_1;
mod v1_17_1_to_1_19_4;
mod v1_19_4_to_1_20_5;
mod v1_20_5_to_1_21_4;
mod v1_21_4_to_26_1;
mod v1_7_to_1_8;
mod v1_8_to_1_12_2;
mod window;
mod zlib;

use crate::Session;
use crate::generated::convert::{Packet, RegistryKey, Root, Version, step};
use crate::pds::convert::{Error, Result};

pub(crate) fn nested<T: TryFrom<Packet, Error = Error>>(
	root: Root,
	(from, to): (Version, Version),
	packet: impl Into<Packet>,
	cx: &mut Session,
) -> Result<Vec<T>> {
	step(root, from, to, packet.into(), cx)?
		.into_iter()
		.map(T::try_from)
		.collect()
}

pub(crate) fn legacy_state(from: Version, to: Version, state: u32) -> Option<u32> {
	match to {
		_ if from != to.next()? && to != from.next()? => None,
		_ if from >= Version::V1_13 || to >= Version::V1_13 => {
			Some(flattening::flattened_state(to, state))
		}
		_ if from < to => Some(state),
		_ => {
			let older =
				RegistryKey::Block.remap_metadata(from, to, state >> 4, (state & 15) as u16);
			let missing = if to == Version::V1_7 { 0 } else { state };
			Some(older.map_or(missing, |(id, metadata)| id << 4 | u32::from(metadata)))
		}
	}
}

pub(crate) use entities::forget_destroyed;
pub use flattening::*;
pub use localize::{localize, localize_nbt, localize_status, names_translation};
pub use parsers::*;
pub use prenetty::*;
pub use references::*;
pub use rewind::*;
pub use sections::*;
pub use v1_7_to_1_8::*;
pub use v1_8_to_1_12_2::*;
pub use v1_13_2_to_1_14::*;
pub use v1_14_to_1_15_2::*;
pub use v1_15_2_to_1_17_1::*;
pub use v1_17_1_to_1_19_4::*;
pub use v1_19_4_to_1_20_5::*;
pub use v1_20_5_to_1_21_4::*;
pub use v1_21_4_to_26_1::*;
