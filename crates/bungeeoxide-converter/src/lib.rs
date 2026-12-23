#![allow(clippy::all)]

mod custom;
#[allow(
	non_camel_case_types,
	non_snake_case,
	dead_code,
	unused_imports,
	unused_variables,
	unused_parens,
	unused_mut,
	unreachable_patterns
)]
pub mod generated;
pub mod languages;
pub mod registry;
pub mod session;
pub mod world;

pub use bungeeoxide_minecraft as minecraft;

pub use custom::localize::legacy as legacy_text;
pub use custom::{configuration_capture_1_20_2, localize_status, tricky_enable_legacy_combat};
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
	use generated::convert::{observe, step};
	let packet = Packet::read(root, from, &mut cx.input(from, data))?;
	observe(&packet, from, None, cx)?;
	let packets = step(root, from, to, packet, cx)?;
	for packet in &packets {
		observe(packet, to, Some(from), cx)?;
	}
	let encoded = packets.iter().map(|p| p.encode_to(cx.output(to)));
	encoded.collect()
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
	pub use pds_bytes_runtime::natives::{pds_bool, pds_i32be, pds_u8};
}
