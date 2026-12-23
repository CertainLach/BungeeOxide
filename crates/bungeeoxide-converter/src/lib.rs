#![allow(
	non_camel_case_types,
	non_snake_case,
	dead_code,
	unused_imports,
	unused_variables,
	unused_parens,
	unused_mut,
	unreachable_patterns,
	clippy::all
)]

pub mod custom;
pub mod generated;
pub mod languages;
pub mod registry;
pub mod session;
pub mod world;

pub use bungeeoxide_minecraft as minecraft;

pub use session::{Outgoing, Session};

pub use generated::convert::{
	LEGACY_PROTOCOLS, PROTOCOLS, Packet, Root, STEPS, VERSIONS, Version, legacy_version_of,
	reachable, version_of,
};

pub const STACK_BUDGET: usize = 512 << 10;

pub const THREAD_STACK: usize = 8 << 20;

pub fn convert(
	root: Root,
	from: Version,
	to: Version,
	data: &[u8],
	cx: &mut Session,
) -> pds::convert::Result<Vec<Vec<u8>>> {
	pds::stack::budget(STACK_BUDGET, || {
		let out = custom::copies::scope(|| generated::convert::convert(root, from, to, data, cx));
		if root == Root::PlayToClient {
			custom::forget_destroyed(from, data, cx);
		}
		out
	})
}

pub fn step(
	root: Root,
	from: Version,
	to: Version,
	data: &[u8],
	cx: &mut Session,
) -> pds::convert::Result<Vec<Vec<u8>>> {
	let packet = Packet::read(root, from, &mut cx.input(from, data))?;
	generated::convert::step(root, from, to, packet, cx)?
		.iter()
		.map(|p| p.encode_to(cx.output(to)))
		.collect()
}

pub fn inspect(root: Root, version: Version, data: &[u8]) -> Result<String, String> {
	pds::stack::budget(STACK_BUDGET, || {
		generated::convert::inspect(root, version, data)
	})
}

pub const CONFIGURATION: Version = Version::V1_20_2;

pub fn configuration_packets(cx: &mut Session) -> pds::convert::Result<Vec<Vec<u8>>> {
	custom::configuration_1_20_2(cx)
}
pub mod pds {
	pub use pds_bytes_runtime::*;
}
pub mod pds_native {
	pub use bungeeoxide_pds_natives::*;
	pub use pds_bytes_runtime::natives::{
		pds_bool, pds_f32be, pds_f64be, pds_i8, pds_i16be, pds_i32be, pds_i64be, pds_u8, pds_u16be,
		pds_u32be, pds_u64be, pds_void,
	};
	pub use pds_bytes_runtime::natives::{
		pds_f32be as pds_f32, pds_f64be as pds_f64, pds_i16be as pds_i16, pds_i32be as pds_i32,
		pds_i64be as pds_i64, pds_u16be as pds_u16, pds_u32be as pds_u32, pds_u64be as pds_u64,
	};
}
