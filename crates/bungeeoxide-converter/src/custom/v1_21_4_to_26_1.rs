mod hash;
mod ids;
mod items5;
mod registries;
mod remap;
mod rules;
mod shared;
mod slots;
mod tags;
mod text;
pub(super) mod util;
mod world;

mod s1_21_11;
mod s1_21_5;
mod s1_21_6;
mod s1_21_8;
mod s1_21_9;
mod s26_1;
mod s26_2;
mod s26_3;
mod s26_4;
mod s26_4_1;
mod s26_4_commands;

pub(super) fn forget(cx: &mut crate::Session, id: i32) {
	world::world(cx).entities.remove(&id);
	s1_21_5::forget(cx, id);
	s26_4::forget(cx, id);
}

pub use s1_21_5::*;
pub use s1_21_6::*;
pub use s1_21_8::*;
pub use s1_21_9::*;
pub use s1_21_11::*;
pub use s26_1::*;
pub use s26_2::*;
pub use s26_3::*;
pub use s26_4::*;
pub use s26_4_1::*;
pub use s26_4_commands::*;
pub use tags::{late_config_tags, late_play_tags};
