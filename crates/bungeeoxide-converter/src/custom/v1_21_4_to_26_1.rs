mod hash;
mod ids;
mod items5;
mod registries;
mod remap;
mod shared;
mod slots;
mod text;
pub(super) mod util;
mod world;

use crate::generated::convert::{self, Version};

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

macro_rules! component_names {
	($($version:ident: $m:ident,)*) => {
		pub(super) fn component_names(version: Version) -> Vec<&'static str> {
			match version {
				$(Version::$version => util::arms(
					convert::$m::slot_component_type::deserialize,
					convert::$m::slot_component_type::name,
				),)*
				_ => Vec::new(),
			}
		}
	};
}

component_names! {
	V1_20_5: v1_20_5,
	V1_21_1: v1_21_1,
	V1_21_3: v1_21_3,
	V1_21_4: v1_21_4,
	V1_21_5: v1_21_5,
	V1_21_6: v1_21_6,
	V1_21_8: v1_21_8,
	V1_21_9: v1_21_9,
	V1_21_11: v1_21_11,
	V26_1: v26_1,
	V26_2: v26_2,
	V26_3: v26_3,
	V26_4: v26_4,
	V26_4_1: v26_4_1,
}

pub(super) fn forget(cx: &mut crate::Session, id: i32) {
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
