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
mod pds {
	pub use ::bungeeoxide_pds_natives::ExtensionError;
	pub use ::pds_bytes_runtime::*;
}
mod pds_native {
	pub use bungeeoxide_pds_natives::*;
	pub use pds_bytes_runtime::natives::{
		pds_bool, pds_f32be, pds_f64be, pds_i8, pds_i16be, pds_i32be, pds_i64be, pds_u8, pds_u16be,
		pds_u32be, pds_u64be, pds_void,
	};
}
