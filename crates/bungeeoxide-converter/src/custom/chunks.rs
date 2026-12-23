use bungeeoxide_nbt::Entry;

pub(crate) const BLOCKS: usize = 4096;
pub(crate) const NIBBLES: usize = 2048;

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
