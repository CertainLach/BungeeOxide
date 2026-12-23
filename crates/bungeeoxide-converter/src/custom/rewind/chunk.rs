use bungeeoxide_pds_natives::{ChunkColumn, ColumnSection, SectionLight};

use crate::custom::sections::{LegacyState, present};
use crate::generated::convert::{Version, v1_8, v1_9};
use crate::pds::convert::Result;
use crate::registry::remap_state;
use crate::session::Session;

type C8 = v1_8::play_to_client_packet::Ty;
type States = bungeeoxide_pds_natives::Paletted<LegacyState>;

const LIGHT: usize = 2048;
const BIOMES: usize = 256;

fn column_1_8(x: i32, z: i32, full: bool, bit_map: u16, column: ChunkColumn<LegacyState>) -> C8 {
	let sections = &column.sections;
	let mut chunk_data = Vec::with_capacity(sections.len() * (4096 * 2 + LIGHT * 2) + BIOMES);
	for state in sections.iter().flat_map(|s| s.states.iter()) {
		chunk_data.extend_from_slice(&(state.0 as u16).to_le_bytes());
	}
	for light in sections.iter().filter_map(|s| s.light.as_ref()) {
		chunk_data.extend_from_slice(&light.block);
	}
	for light in sections.iter().filter_map(|s| s.light.as_ref()) {
		chunk_data.extend_from_slice(light.sky.as_deref().unwrap_or_default());
	}
	chunk_data.extend(column.biomes.iter().flatten().map(|b| *b as u8));
	C8::MapChunk(v1_8::play_to_client_packet_map_chunk::Ty {
		x,
		z,
		ground_up: full,
		bit_map,
		chunk_data,
	})
}

pub fn legacy_down_map_chunk_1_8(
	p: v1_9::play_to_client_packet_map_chunk::Ty,
	_cx: &mut Session,
) -> Result<Vec<C8>> {
	let _ = present(p.bit_map & 0xffff, p.chunk_data.sections.len())?;
	let mut column = p
		.chunk_data
		.map(|s| LegacyState(remap_state(Version::V1_9, Version::V1_8, s.0 as u32) as i32));
	let mut bit_map = p.bit_map as u16;
	if p.ground_up && bit_map == 0 {
		bit_map = 1;
		column.sections.push(ColumnSection {
			count: 0,
			states: States::filled(LegacyState(0), 4096),
			light: Some(SectionLight {
				block: vec![0; LIGHT],
				sky: Some(vec![0xff; LIGHT]),
			}),
		});
	}
	Ok(vec![column_1_8(p.x, p.z, p.ground_up, bit_map, column)])
}

pub fn legacy_down_unload_chunk_1_8(
	p: v1_9::play_to_client_packet_unload_chunk::Ty,
	_cx: &mut Session,
) -> Result<Vec<C8>> {
	let column = ChunkColumn {
		sections: Vec::new(),
		biomes: Some(vec![0; BIOMES]),
	};
	Ok(vec![column_1_8(p.chunk_x, p.chunk_z, true, 0, column)])
}
