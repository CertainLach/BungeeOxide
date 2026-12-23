use super::*;
use crate::custom::sections::{BLOCKS, BiomeId, Biomes, CELLS, Section16, Section18, states};
use crate::generated::convert::{v1_18, v1_18_2};

type Client17 = v1_17_1::play_to_client_packet::Ty;
type Client18 = v1_18::play_to_client_packet::Ty;
type Chunk17 = v1_17_1::play_to_client_packet_map_chunk::Ty;
type Chunk18 = v1_18::play_to_client_packet_map_chunk::Ty;
type BlockEntity18 = v1_18::chunk_block_entity::Ty;

const PENDING_LIGHT: usize = 64;
const OLD: V = V::V1_17_1;
const NEW: V = V::V1_18;

pub fn caves_slot_1_18(v: Slot, _cx: &mut Session) -> Result<Slot> {
	Ok(slot(OLD, NEW, v))
}

pub fn caves_slot_down_1_17_1(v: Slot, _cx: &mut Session) -> Result<Slot> {
	Ok(slot(NEW, OLD, v))
}

pub fn caves_particle_1_18(
	v: v1_17_1::particle::Ty,
	_cx: &mut Session,
) -> Result<v1_18::particle::Ty> {
	particle(
		OLD,
		NEW,
		&v,
		v1_17_1::particle::serialize,
		v1_18::particle::deserialize,
	)
}

pub fn caves_particle_down_1_17_1(
	v: v1_18::particle::Ty,
	_cx: &mut Session,
) -> Result<v1_17_1::particle::Ty> {
	particle(
		NEW,
		OLD,
		&v,
		v1_18::particle::serialize,
		v1_17_1::particle::deserialize,
	)
}

pub fn caves_world_particles_1_18(
	v: v1_17_1::play_to_client_packet_world_particles::Ty,
	_cx: &mut Session,
) -> Result<v1_18::play_to_client_packet_world_particles::Ty> {
	let data = encode(&v.data, v1_17_1::particle_data::serialize)?;
	let Some((id, data)) = particle_data(OLD, NEW, v.particle_id, &data)? else {
		return Err(Error::Dropped);
	};
	let data = v1_18::particle_data::deserialize(
		&mut Input::new(&data),
		v1_18::particle_data::Args { compare_to: &id },
	)
	.map_err(encoding)?;
	Ok(v1_18::play_to_client_packet_world_particles::Ty {
		particle_id: id,
		long_distance: v.long_distance,
		x: v.x,
		y: v.y,
		z: v.z,
		offset_x: v.offset_x,
		offset_y: v.offset_y,
		offset_z: v.offset_z,
		particle_data: v.particle_data,
		particles: v.particles,
		data,
	})
}

pub fn caves_world_particles_down_1_17_1(
	v: v1_18::play_to_client_packet_world_particles::Ty,
	_cx: &mut Session,
) -> Result<v1_17_1::play_to_client_packet_world_particles::Ty> {
	let data = encode(&v.data, v1_18::particle_data::serialize)?;
	let Some((id, data)) = particle_data(NEW, OLD, v.particle_id, &data)? else {
		return Err(Error::Dropped);
	};
	let data = v1_17_1::particle_data::deserialize(
		&mut Input::new(&data),
		v1_17_1::particle_data::Args { compare_to: &id },
	)
	.map_err(encoding)?;
	Ok(v1_17_1::play_to_client_packet_world_particles::Ty {
		particle_id: id,
		long_distance: v.long_distance,
		x: v.x,
		y: v.y,
		z: v.z,
		offset_x: v.offset_x,
		offset_y: v.offset_y,
		offset_z: v.offset_z,
		particle_data: v.particle_data,
		particles: v.particles,
		data,
	})
}

pub fn caves_simulation_distance_1_18(
	src: &v1_17_1::play_to_client_packet_login::Ty,
	cx: &mut Session,
) -> Result<i32> {
	let w = world(cx);
	w.track_codec(&src.dimension_codec);
	w.track_dimension(&src.dimension);
	w.forget_chunks();
	Ok(src.view_distance)
}

pub fn caves_respawn_1_18(
	v: v1_17_1::play_to_client_packet_respawn::Ty,
	cx: &mut Session,
) -> Result<v1_18::play_to_client_packet_respawn::Ty> {
	let w = world(cx);
	w.track_dimension(&v.dimension);
	w.forget_chunks();
	Ok(v)
}

pub fn caves_unload_chunk_1_18(
	v: v1_17_1::play_to_client_packet_unload_chunk::Ty,
	cx: &mut Session,
) -> Result<v1_18::play_to_client_packet_unload_chunk::Ty> {
	let w = world(cx);
	w.loaded.remove(&(v.chunk_x, v.chunk_z));
	w.light.remove(&(v.chunk_x, v.chunk_z));
	Ok(v)
}

pub fn caves_update_light_1_18(p: Light, cx: &mut Session) -> Result<Vec<Client18>> {
	let w = world(cx);
	let at = (p.chunk_x, p.chunk_z);
	if w.loaded.contains(&at) || w.light.len() >= PENDING_LIGHT {
		return Ok(vec![Client18::UpdateLight(p)]);
	}
	w.light.insert(at, p);
	Ok(vec![])
}

fn empty_light(x: i32, z: i32, sections: usize) -> Light {
	let all: Vec<i64> = (0..(sections + 2).div_ceil(64))
		.map(|i| match (sections + 2 - i * 64).min(64) {
			64 => -1,
			n => (1i64 << n) - 1,
		})
		.collect();
	Light {
		chunk_x: x,
		chunk_z: z,
		trust_edges: false,
		sky_light_mask: vec![],
		block_light_mask: vec![],
		empty_sky_light_mask: all.clone(),
		empty_block_light_mask: all,
		sky_light: vec![],
		block_light: vec![],
	}
}

fn wrap_spawn_data(tag: &mut Entry) {
	if let Payload::Compound(c) = &mut tag.value {
		if let Some(spawn) = c.take("SpawnData") {
			c.push(Entry::new("SpawnData", vec![Entry::new("entity", spawn)]));
		}
	}
}

fn unwrap_spawn_data(c: &mut Vec<Entry>) {
	if let Some(entity) = c
		.compound_mut("SpawnData")
		.and_then(|spawn| spawn.take("entity"))
	{
		c.put("SpawnData", entity);
	}
}

pub fn caves_tile_entity_nbt_1_18(
	src: &v1_17_1::play_to_client_packet_tile_entity_data::Ty,
	_cx: &mut Session,
) -> Result<Option<Entry>> {
	let mut tag = src.nbt_data.clone();
	if let (1, Some(t)) = (src.action, &mut tag) {
		wrap_spawn_data(t);
	}
	Ok(tag)
}

pub fn caves_tile_entity_nbt_down_1_17_1(
	src: &v1_18::play_to_client_packet_tile_entity_data::Ty,
	_cx: &mut Session,
) -> Result<Option<Entry>> {
	let mut tag = src.nbt_data.clone();
	if let (
		BlockEntityType(8),
		Some(Entry {
			value: Payload::Compound(c),
			..
		}),
	) = (src.action, &mut tag)
	{
		unwrap_spawn_data(c);
	}
	Ok(tag)
}

fn block_entity_1_18(mut tag: Entry) -> Option<BlockEntity18> {
	let c = tag.value.as_compound()?;
	let id = c
		.field("id")
		.and_then(Payload::as_str)?
		.trim_start_matches("minecraft:");
	let ty = RegistryKey::BlockEntityType.id_of(NEW, id)?;
	let (bx, by, bz) = (
		c.field("x").and_then(Payload::as_i64)?,
		c.field("y").and_then(Payload::as_i64)?,
		c.field("z").and_then(Payload::as_i64)?,
	);
	if id == "mob_spawner" {
		wrap_spawn_data(&mut tag);
	}
	Some(BlockEntity18 {
		anon: v1_18::chunk_block_entity_anon::Ty {
			x: (bx & 15) as u8,
			z: (bz & 15) as u8,
		},
		y: by as i16,
		r#type: BlockEntityType(ty),
		nbt_data: Some(tag),
	})
}

fn block_entity_down_1_17_1(x: i32, z: i32, be: BlockEntity18) -> Option<Entry> {
	let id = RegistryKey::BlockEntityType.name_of(NEW, be.r#type.0)?;
	let mut c = match be.nbt_data.map(|e| e.value) {
		Some(Payload::Compound(c)) => c,
		_ => Vec::new(),
	};
	if id == "mob_spawner" {
		unwrap_spawn_data(&mut c);
	}
	c.put("id", Payload::String(format!("minecraft:{id}")));
	c.put("x", Payload::Int(x * 16 + be.anon.x as i32));
	c.put("y", Payload::Int(be.y as i32));
	c.put("z", Payload::Int(z * 16 + be.anon.z as i32));
	Some(Entry::new("", Payload::Compound(c)))
}

pub fn caves_block_entities_1_18(list: Vec<Entry>) -> Vec<BlockEntity18> {
	list.into_iter().filter_map(block_entity_1_18).collect()
}

pub fn caves_block_entities_1_17_1(x: i32, z: i32, list: Vec<BlockEntity18>) -> Vec<Entry> {
	list.into_iter()
		.filter_map(|b| block_entity_down_1_17_1(x, z, b))
		.collect()
}

pub fn caves_map_chunk_1_18(p: Chunk17, cx: &mut Session) -> Result<Vec<Client18>> {
	let w = world(cx);
	let n = w.sections();
	w.loaded.insert((p.x, p.z));
	let light = w
		.light
		.remove(&(p.x, p.z))
		.unwrap_or_else(|| empty_light(p.x, p.z, n));
	let biomes: Vec<u32> = p.biomes.iter().map(|b| (*b).max(0) as u32).collect();
	let shown = |y: usize| {
		let mask = p.bit_map.get(y / 64).copied().unwrap_or(0);
		mask >> (y % 64) & 1 != 0
	};
	let mut sections = p.chunk_data.into_iter();
	let chunk_data = (0..n)
		.map(|y| {
			let section = shown(y).then(|| sections.next()).flatten();
			let (block_count, states) = section.map_or_else(
				|| (0, states((0..BLOCKS as u32).map(|_| 0))),
				|s| (s.block_count, s.states),
			);
			let cell = |i: usize| biomes.get(y * CELLS as usize + i).copied().unwrap_or(0);
			Section18 {
				block_count,
				states,
				biomes: Biomes::from_ids((0..CELLS as usize).map(cell), |b| BiomeId(b as i32)),
			}
		})
		.collect();
	Ok(vec![Client18::MapChunk(Chunk18 {
		x: p.x,
		z: p.z,
		heightmaps: p.heightmaps,
		chunk_data,
		block_entities: caves_block_entities_1_18(p.block_entities),
		trust_edges: light.trust_edges,
		sky_light_mask: light.sky_light_mask,
		block_light_mask: light.block_light_mask,
		empty_sky_light_mask: light.empty_sky_light_mask,
		empty_block_light_mask: light.empty_block_light_mask,
		sky_light: light.sky_light,
		block_light: light.block_light,
	})])
}

pub fn caves_map_chunk_down_1_17_1(p: Chunk18, _cx: &mut Session) -> Result<Vec<Client17>> {
	let biomes = p
		.chunk_data
		.iter()
		.flat_map(|s| s.biomes.iter().map(|b| b.0))
		.collect();
	let mut bit_map = vec![0i64; p.chunk_data.len().div_ceil(64)];
	let mut chunk_data = Vec::new();
	for (y, s) in p.chunk_data.into_iter().enumerate() {
		if s.block_count != 0 {
			bit_map[y / 64] |= 1 << (y % 64);
			chunk_data.push(Section16 {
				block_count: s.block_count,
				states: s.states,
			});
		}
	}
	while bit_map.last() == Some(&0) {
		bit_map.pop();
	}
	let light = Light {
		chunk_x: p.x,
		chunk_z: p.z,
		trust_edges: p.trust_edges,
		sky_light_mask: p.sky_light_mask,
		block_light_mask: p.block_light_mask,
		empty_sky_light_mask: p.empty_sky_light_mask,
		empty_block_light_mask: p.empty_block_light_mask,
		sky_light: p.sky_light,
		block_light: p.block_light,
	};
	Ok(vec![
		Client17::UpdateLight(light),
		Client17::MapChunk(Chunk17 {
			x: p.x,
			z: p.z,
			bit_map,
			heightmaps: p.heightmaps,
			biomes,
			chunk_data,
			block_entities: caves_block_entities_1_17_1(p.x, p.z, p.block_entities),
		}),
	])
}

const TILE_ACTIONS: [(u8, &str); 13] = [
	(1, "mob_spawner"),
	(2, "command_block"),
	(3, "beacon"),
	(4, "skull"),
	(5, "conduit"),
	(6, "banner"),
	(7, "structure_block"),
	(8, "end_gateway"),
	(9, "sign"),
	(11, "bed"),
	(12, "jigsaw"),
	(13, "campfire"),
	(14, "beehive"),
];

pub fn caves_tile_entity_action_1_18(
	src: &v1_17_1::play_to_client_packet_tile_entity_data::Ty,
	_cx: &mut Session,
) -> Result<BlockEntityType> {
	let name = TILE_ACTIONS
		.iter()
		.find(|(a, _)| *a == src.action)
		.ok_or(Error::Dropped)?
		.1;
	RegistryKey::BlockEntityType
		.id_of(NEW, name)
		.map(BlockEntityType)
		.ok_or(Error::Dropped)
}

pub fn caves_tile_entity_action_down_1_17_1(
	src: &v1_18::play_to_client_packet_tile_entity_data::Ty,
	_cx: &mut Session,
) -> Result<u8> {
	let name = RegistryKey::BlockEntityType
		.name_of(NEW, src.action.0)
		.ok_or(Error::Dropped)?;
	TILE_ACTIONS
		.iter()
		.find(|(_, n)| *n == name)
		.map(|(a, _)| *a)
		.ok_or(Error::Dropped)
}

const LAVA_POOL: (&str, &str) = (
	"minecraft:lava_pool_stone_replaceables",
	"minecraft:lava_pool_stone_cannot_replace",
);

pub fn caves_tags_1_18(p: Tags, _cx: &mut Session) -> Result<Vec<Client18>> {
	Ok(vec![Client18::Tags(tags(
		OLD,
		NEW,
		p,
		&[LAVA_POOL],
		super::new_tags::NEW_1_18,
	))])
}

pub fn caves_tags_down_1_17_1(p: Tags, _cx: &mut Session) -> Result<Vec<Client17>> {
	Ok(vec![Client17::Tags(tags(
		NEW,
		OLD,
		p,
		&[(LAVA_POOL.1, LAVA_POOL.0)],
		&[],
	))])
}

pub fn caves_statistics_1_18(p: Stats, _cx: &mut Session) -> Result<Vec<Client18>> {
	Ok(vec![Client18::Statistics(statistics(OLD, NEW, p))])
}

pub fn caves_statistics_down_1_17_1(p: Stats, _cx: &mut Session) -> Result<Vec<Client17>> {
	Ok(vec![Client17::Statistics(statistics(NEW, OLD, p))])
}

fn infiniburn(c: &mut [Entry], up: bool) {
	if let Some(Payload::String(s)) = c.field_mut("infiniburn").as_deref_mut() {
		match (up, s.strip_prefix('#')) {
			(true, None) => s.insert(0, '#'),
			(false, Some(rest)) => *s = rest.to_owned(),
			_ => {}
		}
	}
}

fn dimension_infiniburn(dimension: &mut Entry, up: bool) {
	if let Payload::Compound(c) = &mut dimension.value {
		infiniburn(c, up);
	}
}

fn codec_infiniburn(codec: &mut Entry, up: bool) {
	for d in registry_entries(codec, "minecraft:dimension_type")
		.into_iter()
		.flatten()
	{
		if let Some(element) = d.compound_mut("element") {
			infiniburn(element, up);
		}
	}
}

pub fn caves_codec_1_18_2(
	src: &v1_18::play_to_client_packet_login::Ty,
	_cx: &mut Session,
) -> Result<Entry> {
	let mut codec = src.dimension_codec.clone();
	codec_infiniburn(&mut codec, true);
	Ok(codec)
}

pub fn caves_codec_down_1_18(
	src: &v1_18::play_to_client_packet_login::Ty,
	_cx: &mut Session,
) -> Result<Entry> {
	let mut codec = src.dimension_codec.clone();
	codec_infiniburn(&mut codec, false);
	Ok(codec)
}

fn tracked_dimension(cx: &mut Session, dimension: &Entry, up: bool) -> Result<Entry> {
	world(cx).track_dimension(dimension);
	let mut d = dimension.clone();
	dimension_infiniburn(&mut d, up);
	Ok(d)
}

pub fn caves_login_dimension_1_18_2(
	src: &v1_18::play_to_client_packet_login::Ty,
	cx: &mut Session,
) -> Result<Entry> {
	tracked_dimension(cx, &src.dimension, true)
}

pub fn caves_login_dimension_down_1_18(
	src: &v1_18::play_to_client_packet_login::Ty,
	cx: &mut Session,
) -> Result<Entry> {
	tracked_dimension(cx, &src.dimension, false)
}

pub fn caves_respawn_dimension_1_18_2(
	src: &v1_18::play_to_client_packet_respawn::Ty,
	cx: &mut Session,
) -> Result<Entry> {
	tracked_dimension(cx, &src.dimension, true)
}

pub fn caves_respawn_dimension_down_1_18(
	src: &v1_18::play_to_client_packet_respawn::Ty,
	cx: &mut Session,
) -> Result<Entry> {
	tracked_dimension(cx, &src.dimension, false)
}

const FALL_DAMAGE_RESETTING: &[&str] = &[
	"ladder",
	"vine",
	"scaffolding",
	"weeping_vines",
	"weeping_vines_plant",
	"twisting_vines",
	"twisting_vines_plant",
	"cave_vines",
	"cave_vines_plant",
	"sweet_berry_bush",
	"cobweb",
];

pub fn caves_tags_1_18_2(
	p: Tags,
	_cx: &mut Session,
) -> Result<Vec<v1_18_2::play_to_client_packet::Ty>> {
	let added = [(
		"minecraft:block",
		"minecraft:fall_damage_resetting",
		FALL_DAMAGE_RESETTING,
	)];
	Ok(vec![v1_18_2::play_to_client_packet::Ty::Tags(tags(
		NEW,
		V::V1_18_2,
		p,
		&[],
		&added,
	))])
}
