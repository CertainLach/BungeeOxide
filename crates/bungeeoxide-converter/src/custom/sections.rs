use std::sync::OnceLock;

use bungeeoxide_pds_natives::{ChunkContext, ExtensionRegistry, Get, Paletted, pds_varint};

use super::ids::BlockState;
use crate::Session;
use crate::generated::convert::{
	RegistryKey, Version, v1_9, v1_15, v1_16, v1_18, v1_21_5, v26_3, v26_4,
};
use crate::pds::convert::{Error, Result, unconvertible};
use crate::pds::{Backing, Input, Output};
use crate::registry::state_table;

pub(crate) const BLOCKS: u16 = 4096;
pub(crate) const CELLS: u16 = 64;
const BIOMES: &str = "worldgen/biome";

pub(crate) type States = Paletted<BlockState>;
pub(crate) use v1_18::biome_id::BiomeId;
pub(crate) type Biomes = Paletted<BiomeId>;
pub(crate) use v1_9::legacy_state::LegacyState;
pub(crate) type Section15 = v1_15::chunk_section::Ty;
pub(crate) type Section16 = v1_16::chunk_section::Ty;
pub(crate) type Section18 = v1_18::chunk_section::Ty;

pub struct SessionInput<'i> {
	data: &'i [u8],
	cx: &'i Session,
}

impl<'i> Backing<'i> for SessionInput<'i> {
	type Slice = &'i [u8];

	fn bytes(&self) -> &[u8] {
		self.data
	}
	fn slice(&self, start: usize, end: usize) -> &'i [u8] {
		&self.data[start..end]
	}
	fn of(&self, data: &'i [u8]) -> Self {
		Self { data, cx: self.cx }
	}
}

impl<K: bungeeoxide_pds_natives::ExtensionKind> Get<ExtensionRegistry<K>> for SessionInput<'_> {
	fn get(&self) -> &ExtensionRegistry<K> {
		const { &ExtensionRegistry::new() }
	}
}

impl ChunkContext for SessionInput<'_> {
	fn sections(&self) -> Option<usize> {
		super::caves_known_sections(self.cx)
	}
}

pub struct SessionOutput<'a> {
	cx: &'a Session,
	version: Version,
}

impl ChunkContext for SessionOutput<'_> {
	fn biomes(&self) -> Option<usize> {
		let registries = &self.cx.registries;
		registries
			.synced_len(self.version, BIOMES)
			.or_else(|| super::caves_known_biomes(self.cx))
			.or_else(|| registries.len(self.version, BIOMES))
	}
}

impl Session {
	pub fn input<'i>(&'i self, _version: Version, data: &'i [u8]) -> Input<'i, SessionInput<'i>> {
		Input::over(SessionInput { data, cx: self })
	}

	pub fn same_output(&self, from: Version, to: Version) -> bool {
		let biomes = |version| SessionOutput { cx: self, version }.biomes();
		biomes(from) == biomes(to)
	}

	pub fn output(&self, version: Version) -> Output<SessionOutput<'_>> {
		Output::with_sink(SessionOutput { cx: self, version })
	}
}

pub(crate) fn states(ids: impl ExactSizeIterator<Item = u32>) -> States {
	Paletted::from_ids(ids, |s| BlockState(s as i32))
}

pub(crate) fn remap(from: Version, to: Version, states: States) -> States {
	let table = state_table(from, to).unwrap_or_default();
	states.map(|s| BlockState(table.get(s.0 as usize).copied().unwrap_or(0) as i32))
}

pub(crate) fn late_fluid_count(version: Version, states: &States) -> i16 {
	static CACHE: OnceLock<Vec<OnceLock<Vec<bool>>>> = OnceLock::new();
	const FLUIDS: &[&str] = &[
		"water",
		"lava",
		"seagrass",
		"tall_seagrass",
		"kelp",
		"kelp_plant",
		"bubble_column",
	];
	let fluid = CACHE.get_or_init(|| Version::ALL.iter().map(|_| OnceLock::new()).collect())
		[version.index()]
	.get_or_init(|| {
		let blocks = RegistryKey::Block;
		(0..blocks.states(version).map_or(0, |b| b.len()))
			.map(|s| {
				blocks.owner(version, s).is_some_and(|(name, b)| {
					FLUIDS.contains(&name) || b.values(s).any(|p| p == ("waterlogged", "true"))
				})
			})
			.collect()
	});
	states.count(|s| fluid.as_slice().get(s.0 as usize) == Some(&true)) as i16
}

pub fn late_fluid_count_26_1(src: &v1_21_5::chunk_section::Ty, _cx: &mut Session) -> Result<i16> {
	Ok(match src.block_count {
		0 => 0,
		_ => late_fluid_count(Version::V1_21_11, &src.states),
	})
}

fn cell_block(cell: usize, offset: usize) -> usize {
	(cell >> 4 << 2 | offset >> 4) << 8
		| (cell >> 2 & 3) << 6
		| (offset >> 2 & 3) << 4
		| (cell & 3) << 2
		| (offset & 3)
}

pub fn late_biomes_up_26_4(
	cells: v26_3::chunk_biomes::Ty,
	_cx: &mut Session,
) -> Result<v26_4::chunk_biomes::Ty> {
	Ok(cells.expand())
}

pub fn late_biomes_down_26_3(
	blocks: v26_4::chunk_biomes::Ty,
	_cx: &mut Session,
) -> Result<v26_3::chunk_biomes::Ty> {
	Ok(blocks.sample(CELLS, |blocks, c| {
		let mut counts: Vec<(u16, usize)> = Vec::with_capacity(4);
		for k in 0..64 {
			let v = blocks.index(cell_block(c, k));
			match counts.iter_mut().find(|(x, _)| *x == v) {
				Some((_, n)) => *n += 1,
				None => counts.push((v, 1)),
			}
		}
		let center = blocks.index(cell_block(c, 0b10_10_10));
		let start = counts.iter().copied().find(|(x, _)| *x == center);
		counts
			.iter()
			.copied()
			.fold(start.unwrap_or((center, 0)), |best, c| {
				if c.1 > best.1 { c } else { best }
			})
			.0
	}))
}

pub(crate) fn remapped(from: Version, to: Version, sections: Vec<Section18>) -> Vec<Section18> {
	sections
		.into_iter()
		.map(|s| Section18 {
			states: remap(from, to, s.states),
			..s
		})
		.collect()
}

pub(crate) fn present(mask: i32, sections: usize) -> Result<impl Iterator<Item = usize>> {
	if mask as u32 >> 16 != 0 || mask.count_ones() as usize != sections {
		return unconvertible(format!(
			"a chunk has {sections} sections for the mask {mask:#x}"
		));
	}
	Ok((0..16).filter(move |y| mask & 1 << y != 0))
}

pub(crate) fn ids(states: &States) -> Vec<u32> {
	states.iter().map(|s| s.0 as u32).collect()
}

pub(crate) fn longs(data: &[i64]) -> Vec<u64> {
	data.iter().map(|l| *l as u64).collect()
}

pub(crate) fn signed(data: Vec<u64>) -> Vec<i64> {
	data.into_iter().map(|l| l as i64).collect()
}

pub(crate) fn light_arrays(input: &mut Input, mask: i32) -> Result<Vec<(usize, Vec<u8>)>> {
	let encoding = |e: crate::pds::Error| Error::Encoding(e.to_string());
	(0..32)
		.filter(|i| mask as u32 & 1 << i != 0)
		.map(|i| {
			let n = pds_varint::deserialize(input).map_err(encoding)?;
			if n != 2048 {
				return unconvertible(format!("a light array of {n} bytes"));
			}
			let bytes = input.u8_slice(2048).map_err(encoding)?;
			Ok((i, bytes.to_vec()))
		})
		.collect()
}

pub(crate) fn remapped_16(from: Version, to: Version, sections: Vec<Section16>) -> Vec<Section16> {
	sections
		.into_iter()
		.map(|s| Section16 {
			states: remap(from, to, s.states),
			..s
		})
		.collect()
}

#[cfg(test)]
mod tests {
	use super::*;
	use crate::generated::convert::{Packet, Root, convert};

	fn block(x: usize, y: usize, z: usize) -> usize {
		y << 8 | z << 4 | x
	}

	fn biomes(ids: impl ExactSizeIterator<Item = u32>) -> Biomes {
		Paletted::from_ids(ids, |b| BiomeId(b as i32))
	}

	#[test]
	fn block_biomes_repeat_cells_and_cells_take_the_majority() {
		let cx = &mut Session::new();
		let cells = biomes((0..64).map(|c| c * 5 % 64));
		let blocks = late_biomes_up_26_4(cells.clone(), cx).unwrap();
		assert_eq!(blocks.len(), 4096);
		assert_eq!(blocks.get(block(5, 9, 14)), cells.get(2 << 4 | 3 << 2 | 1));
		assert_eq!(late_biomes_down_26_3(blocks, cx).unwrap(), cells);

		let mut ids = vec![1u32; 4096];
		for k in 0..64 {
			let (x, y, z) = (k & 3, k >> 4, k >> 2 & 3);
			ids[block(4 + x, 8 + y, 12 + z)] = if x >= 2 && y >= 2 { 6 } else { 5 };
			ids[block(x, y, z)] = if x >= 2 { 8 } else { 7 };
		}
		let cells = late_biomes_down_26_3(biomes(ids.into_iter()), cx).unwrap();
		assert_eq!((cells.get(0).0, cells.get(2 << 4 | 3 << 2 | 1).0), (8, 5));
		assert_eq!(cells.count(|b| b.0 == 1), 62);
	}

	#[test]
	fn fluids_are_counted_and_biome_bits_follow_the_registry() {
		use crate::generated::convert::v1_21_11::{
			play_to_client_packet::Ty as Client, play_to_client_packet_map_chunk::Ty as Chunk,
		};
		const OLD: Version = Version::V1_21_11;
		let mut cx = Session::new();
		cx.registries.learn(
			OLD,
			"worldgen/biome",
			(0..200).map(|i| (format!("example:{i}"), None)),
		);
		let state = |name| RegistryKey::Block.default_state(OLD, name).unwrap();
		let (stone, water) = (state("stone"), state("water"));
		let section = v1_21_5::chunk_section::Ty {
			block_count: 4096,
			states: states((0..4096).map(|i| if i % 4 == 0 { water } else { stone })),
			biomes: biomes((0..64).map(|c| c % 12 + 150)),
		};
		let packet = Packet::from(Client::MapChunk(Chunk {
			x: 0,
			z: 0,
			heightmaps: vec![],
			chunk_data: vec![section.clone()],
			block_entities: vec![],
			sky_light_mask: vec![],
			block_light_mask: vec![],
			empty_sky_light_mask: vec![],
			empty_block_light_mask: vec![],
			sky_light: vec![],
			block_light: vec![],
		}));
		let bytes = packet.encode_to(cx.output(OLD)).unwrap();
		let up = convert(Root::PlayToClient, OLD, Version::V26_1, &bytes, &mut cx).unwrap();
		let Packet::PlayToClientV26_1(p) =
			Packet::decode(Root::PlayToClient, Version::V26_1, &up[0]).unwrap()
		else {
			panic!()
		};
		let crate::generated::convert::v26_1::play_to_client_packet::Ty::MapChunk(c) = p else {
			panic!()
		};
		assert_eq!(c.chunk_data[0].fluid_count, 1024);
		assert_eq!(c.chunk_data[0].biomes, section.biomes);
		let direct = [vec![8u8], pack_biomes(&section.biomes, 8)].concat();
		assert!(up[0].windows(direct.len()).any(|w| w == direct));
	}

	fn pack_biomes(biomes: &Biomes, bits: u32) -> Vec<u8> {
		bungeeoxide_pds_natives::pack(
			biomes
				.iter()
				.map(|b| b.0 as u32)
				.collect::<Vec<_>>()
				.into_iter(),
			bits,
			false,
		)
		.into_iter()
		.flat_map(u64::to_be_bytes)
		.collect()
	}
}
