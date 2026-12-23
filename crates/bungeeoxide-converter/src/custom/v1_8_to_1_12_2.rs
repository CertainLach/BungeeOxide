use super::sections::LegacyState;
use crate::generated::convert::{v1_8, v1_9, v1_9_2, v1_9_4};
use crate::pds::convert::{Result, unconvertible};
use crate::session::Session;
use bungeeoxide_pds_natives::{ChunkColumn, ColumnSection, Paletted, SectionLight};

type Client9 = v1_9::play_to_client_packet::Ty;
type Client94 = v1_9_4::play_to_client_packet::Ty;
fn uuid_of(entity: i32) -> u128 {
	(0x7064_7332_0000_4000_8000_0000_0000_0000u128) | (entity as u32 as u128)
}

pub fn mob_uuid_1_9(
	src: &v1_8::play_to_client_packet_spawn_entity_living::Ty,
	_cx: &mut Session,
) -> Result<u128> {
	Ok(uuid_of(src.entity_id))
}

pub fn object_uuid_1_9(
	src: &v1_8::play_to_client_packet_spawn_entity::Ty,
	_cx: &mut Session,
) -> Result<u128> {
	Ok(uuid_of(src.entity_id))
}

pub fn painting_uuid_1_9(
	src: &v1_8::play_to_client_packet_spawn_entity_painting::Ty,
	_cx: &mut Session,
) -> Result<u128> {
	Ok(uuid_of(src.entity_id))
}

#[derive(Default)]
struct Spawn(Option<v1_9::position::Ty>);

pub fn spawn_position_1_9(p: v1_8::position::Ty, cx: &mut Session) -> Result<Vec<Client9>> {
	cx.state::<Spawn>().0 = Some(p.clone());
	Ok(vec![Client9::SpawnPosition(p)])
}

pub fn last_spawn_position_1_9(
	_p: &v1_8::play_to_client_packet_respawn::Ty,
	cx: &mut Session,
) -> Result<Vec<Client9>> {
	let spawn = cx.state::<Spawn>().0.clone();
	Ok(spawn.map(Client9::SpawnPosition).into_iter().collect())
}

pub fn teleport_id_1_9(
	_src: &v1_8::play_to_client_packet_position::Ty,
	cx: &mut Session,
) -> Result<i32> {
	Ok(cx.next_teleport_id())
}

pub fn attach_entity_1_9(
	p: v1_8::play_to_client_packet_attach_entity::Ty,
	cx: &mut Session,
) -> Result<Vec<Client9>> {
	if p.leash {
		return Ok(vec![Client9::AttachEntity(
			v1_9::play_to_client_packet_attach_entity::Ty {
				entity_id: p.entity_id,
				vehicle_id: p.vehicle_id,
			},
		)]);
	}
	let passengers = |vehicle: i32, cx: &Session| {
		Client9::SetPassengers(v1_9::play_to_client_packet_set_passengers::Ty {
			entity_id: vehicle,
			passengers: cx.passengers(vehicle),
		})
	};
	let mut out = Vec::new();
	if let Some(old) = cx.dismount(p.entity_id) {
		out.push(passengers(old, cx));
	}
	if p.vehicle_id != -1 {
		cx.mount(p.entity_id, p.vehicle_id);
		out.push(passengers(p.vehicle_id, cx));
	}
	Ok(out)
}

const BLOCKS: usize = 4096;
const LIGHT: usize = 2048;
const BIOMES: usize = 256;

fn sections_1_9(
	bitmap: u16,
	sky: bool,
	full: bool,
	data: &[u8],
) -> Result<ChunkColumn<LegacyState>> {
	let n = bitmap.count_ones() as usize;
	let need =
		n * (BLOCKS * 2 + LIGHT + if sky { LIGHT } else { 0 }) + if full { BIOMES } else { 0 };
	if data.len() < need {
		return unconvertible(format!(
			"chunk data is {} bytes, expected {need}",
			data.len()
		));
	}
	let (blocks, rest) = data.split_at(n * BLOCKS * 2);
	let (block_light, rest) = rest.split_at(n * LIGHT);
	let (sky_light, rest) = rest.split_at(if sky { n * LIGHT } else { 0 });
	let sections = (0..n)
		.map(|s| {
			let state = |i: usize| {
				let at = (s * BLOCKS + i) * 2;
				u16::from_le_bytes([blocks[at], blocks[at + 1]]) as u32 & 0x1fff
			};
			let light = |data: &[u8]| data[s * LIGHT..(s + 1) * LIGHT].to_vec();
			ColumnSection {
				count: 0,
				states: Paletted::from_ids((0..BLOCKS).map(state), |s| LegacyState(s as i32)),
				light: Some(SectionLight {
					block: light(block_light),
					sky: sky.then(|| light(sky_light)),
				}),
			}
		})
		.collect();
	Ok(ChunkColumn {
		sections,
		biomes: full.then(|| rest[..BIOMES].iter().map(|b| *b as i32).collect()),
	})
}

fn column_size(bitmap: u16, sky: bool, full: bool) -> usize {
	let n = bitmap.count_ones() as usize;
	n * (BLOCKS * 2 + LIGHT + if sky { LIGHT } else { 0 }) + if full { BIOMES } else { 0 }
}

fn column_1_9(x: i32, z: i32, full: bool, bitmap: u16, sky: bool, data: &[u8]) -> Result<Client9> {
	if full && bitmap == 0 {
		return Ok(Client9::UnloadChunk(
			v1_9::play_to_client_packet_unload_chunk::Ty {
				chunk_x: x,
				chunk_z: z,
			},
		));
	}
	Ok(Client9::MapChunk(
		v1_9::play_to_client_packet_map_chunk::Ty {
			x,
			z,
			ground_up: full,
			bit_map: bitmap as i32,
			chunk_data: sections_1_9(bitmap, sky, full, data)?,
		},
	))
}

pub fn map_chunk_1_9(
	p: v1_8::play_to_client_packet_map_chunk::Ty,
	_cx: &mut Session,
) -> Result<Vec<Client9>> {
	let sky = p.chunk_data.len() == column_size(p.bit_map, true, p.ground_up);
	Ok(vec![column_1_9(
		p.x,
		p.z,
		p.ground_up,
		p.bit_map,
		sky,
		&p.chunk_data,
	)?])
}

pub fn map_chunk_bulk_1_9(
	p: v1_8::play_to_client_packet_map_chunk_bulk::Ty,
	_cx: &mut Session,
) -> Result<Vec<Client9>> {
	let mut at = 0;
	let mut out = Vec::with_capacity(p.meta.len());
	for m in &p.meta {
		let size = column_size(m.bit_map, p.sky_light_sent, true);
		let Some(data) = p.data.get(at..at + size) else {
			return unconvertible("map_chunk_bulk data is shorter than its columns");
		};
		out.push(column_1_9(
			m.x,
			m.z,
			true,
			m.bit_map,
			p.sky_light_sent,
			data,
		)?);
		at += size;
	}
	Ok(out)
}

pub fn update_sign_1_9_4(
	p: v1_9_2::play_to_client_packet_update_sign::Ty,
	_cx: &mut Session,
) -> Result<Vec<Client94>> {
	use bungeeoxide_nbt::generated::payload::Ty as P;
	let loc = &p.location;
	let compound = vec![
		bungeeoxide_nbt::Entry::new("id", P::String("Sign".to_owned())),
		bungeeoxide_nbt::Entry::new("x", P::Int(loc.x)),
		bungeeoxide_nbt::Entry::new("y", P::Int(loc.y as i32)),
		bungeeoxide_nbt::Entry::new("z", P::Int(loc.z)),
		bungeeoxide_nbt::Entry::new("Text1", P::String(p.text1)),
		bungeeoxide_nbt::Entry::new("Text2", P::String(p.text2)),
		bungeeoxide_nbt::Entry::new("Text3", P::String(p.text3)),
		bungeeoxide_nbt::Entry::new("Text4", P::String(p.text4)),
	];
	Ok(vec![Client94::TileEntityData(
		v1_9_4::play_to_client_packet_tile_entity_data::Ty {
			location: p.location,
			action: 9,
			nbt_data: Some(bungeeoxide_nbt::Entry::new("", P::Compound(compound))),
		},
	)])
}
