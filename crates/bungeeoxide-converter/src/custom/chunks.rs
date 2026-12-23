use bungeeoxide_nbt::Entry;
use bungeeoxide_pds_natives::MAX_SECTIONS;

use crate::pds::convert::{Result, unconvertible};

mod packed;

pub(crate) use packed::Packed;

pub(crate) const BLOCKS: usize = 4096;
pub(crate) const NIBBLES: usize = 2048;
const MAX_HEIGHT: i64 = MAX_SECTIONS as i64 * 16;
const MAX_Y: i64 = 2032;

pub(crate) fn dimension_height(min_y: i64, height: i64) -> Result<(i32, i32)> {
	let valid = (16..=MAX_HEIGHT).contains(&height)
		&& (-MAX_Y..=MAX_Y - height).contains(&min_y)
		&& height % 16 == 0
		&& min_y % 16 == 0;
	match valid {
		true => Ok((min_y as i32, height as i32)),
		false => unconvertible(format!("a dimension of {height} blocks from {min_y}")),
	}
}

pub(crate) type Section = Vec<u32>;

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Nibbles {
	Missing,
	Empty,
	Data(Vec<u8>),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Light {
	pub sky: Vec<Nibbles>,
	pub block: Vec<Nibbles>,
	pub trust: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) enum Biomes {
	Absent,
	Flat(Vec<u8>),
	Cells(Vec<i32>),
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Heightmap {
	pub kind: String,
	pub data: Vec<i64>,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct BlockEntity {
	pub x: i32,
	pub y: i32,
	pub z: i32,
	pub nbt: Entry,
}

#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Column {
	pub x: i32,
	pub z: i32,
	pub full: bool,
	pub sections: Vec<Option<Section>>,
	pub light: Option<Light>,
	pub biomes: Biomes,
	pub heightmaps: Vec<Heightmap>,
	pub entities: Vec<BlockEntity>,
}

impl Column {
	pub(crate) fn new(x: i32, z: i32, full: bool) -> Self {
		Self {
			x,
			z,
			full,
			sections: Vec::new(),
			light: None,
			biomes: Biomes::Absent,
			heightmaps: Vec::new(),
			entities: Vec::new(),
		}
	}
}
