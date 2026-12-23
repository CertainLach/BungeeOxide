use super::sections::{Section15, remap};
use super::v1_13_2_to_1_14::{entity_name, item, state};
use crate::custom::ids::EntityType;
use crate::generated::convert::{
	MetadataKey, MetadataOf, RegistryKey, Root, Version, metadata_name, up_v1_14_4_1_15_metadata,
	v1_14, v1_14_4, v1_15,
};
use crate::pds::Input;
use crate::pds::convert::{Error, Result, unconvertible};
use crate::session::Session;
use bungeeoxide_pds_natives::{ChunkColumn, ColumnSection};

type Client144 = v1_14_4::play_to_client_packet::Ty;
type Client15 = v1_15::play_to_client_packet::Ty;
type Slot = v1_14::slot::Ty;
type M14 = v1_14::entity_metadata_item::Ty;
type E14 = v1_14::entity_metadata_items::Ty;
type P14 = v1_14::particle_data::Ty;
const OLD: Version = Version::V1_14_4;
const NEW: Version = Version::V1_15;

#[derive(Default)]
struct State15 {
	immediate_respawn: bool,
}

fn particle_data(id: i32, data: P14, from: Version, to: Version) -> Result<(i32, P14)> {
	let id = RegistryKey::ParticleType
		.remap_id(from, to, id)
		.ok_or(Error::Dropped)?;
	Ok((
		id,
		match data {
			P14::V3(s) => P14::V3(state(from, to, s)),
			P14::V23(s) => P14::V23(state(from, to, s)),
			P14::V32(s) => P14::V32(item(from, to, s)),
			d => d,
		},
	))
}

pub fn village_particle(
	p: v1_14::particle::Ty,
	from: Version,
	to: Version,
	_cx: &mut Session,
) -> Result<v1_14::particle::Ty> {
	let (particle_id, data) = particle_data(p.particle_id, p.data, from, to)?;
	Ok(v1_14::particle::Ty { particle_id, data })
}

pub fn village_tail_health_1_14_4(
	entries: &[E14],
	of: &MetadataOf,
	_cx: &mut Session,
) -> Result<Vec<E14>> {
	let mut out = Vec::new();
	for e in entries {
		if let (Some(MetadataKey::Health), M14::Float(health)) =
			(metadata_name(NEW, of.from, e.key), &e.value)
		{
			of.push(&mut out, OLD, MetadataKey::TailHealth, M14::Float(*health));
		}
	}
	Ok(out)
}

fn metadata_1_15(id: i32, entries: Vec<E14>, cx: &mut Session) -> Result<Option<Client15>> {
	let of = MetadataOf::new(&cx.known.entities, id, OLD, NEW, true);
	let metadata = up_v1_14_4_1_15_metadata(entries, of, cx)?;
	Ok((!metadata.is_empty()).then(|| {
		Client15::EntityMetadata(v1_15::play_to_client_packet_entity_metadata::Ty {
			entity_id: id,
			metadata,
		})
	}))
}

pub fn village_spawn_entity_living_1_15(
	p: v1_14_4::play_to_client_packet_spawn_entity_living::Ty,
	cx: &mut Session,
) -> Result<Vec<Client15>> {
	let Some(ty) = RegistryKey::EntityType.remap_id(OLD, NEW, p.r#type.0) else {
		return Ok(vec![]);
	};
	let mut out = vec![Client15::SpawnEntityLiving(
		v1_15::play_to_client_packet_spawn_entity_living::Ty {
			entity_id: p.entity_id,
			entity_uuid: p.entity_uuid,
			r#type: EntityType(ty),
			x: p.x,
			y: p.y,
			z: p.z,
			yaw: p.yaw,
			pitch: p.pitch,
			head_pitch: p.head_pitch,
			velocity: p.velocity,
		},
	)];
	out.extend(metadata_1_15(p.entity_id, p.metadata, cx)?);
	Ok(out)
}

pub fn village_named_entity_spawn_1_15(
	p: v1_14_4::play_to_client_packet_named_entity_spawn::Ty,
	cx: &mut Session,
) -> Result<Vec<Client15>> {
	let mut out = vec![Client15::NamedEntitySpawn(
		v1_15::play_to_client_packet_named_entity_spawn::Ty {
			entity_id: p.entity_id,
			player_uuid: p.player_uuid,
			x: p.x,
			y: p.y,
			z: p.z,
			yaw: p.yaw,
			pitch: p.pitch,
		},
	)];
	out.extend(metadata_1_15(p.entity_id, p.metadata, cx)?);
	Ok(out)
}

pub fn village_spawn_entity_living_1_14_4(
	p: v1_15::play_to_client_packet_spawn_entity_living::Ty,
	cx: &mut Session,
) -> Result<Vec<Client144>> {
	let Some(ty) = RegistryKey::EntityType.remap_id(NEW, OLD, p.r#type.0) else {
		return Ok(vec![]);
	};
	let name = entity_name(NEW, p.r#type.0);
	let mut metadata = Vec::new();
	if name == "bee" {
		let of = MetadataOf::new(&cx.known.entities, p.entity_id, NEW, OLD, true);
		let name = serde_json::json!({ "text": "Bee" }).to_string();
		for (key, value) in [
			(MetadataKey::FromBucket, M14::Boolean(false)),
			(MetadataKey::PuffState, M14::Int(2)),
			(MetadataKey::CustomName, M14::OptionalComponent(Some(name))),
		] {
			of.push(&mut metadata, OLD, key, value);
		}
	}
	Ok(vec![Client144::SpawnEntityLiving(
		v1_14_4::play_to_client_packet_spawn_entity_living::Ty {
			entity_id: p.entity_id,
			entity_uuid: p.entity_uuid,
			r#type: EntityType(ty),
			x: p.x,
			y: p.y,
			z: p.z,
			yaw: p.yaw,
			pitch: p.pitch,
			head_pitch: p.head_pitch,
			velocity: p.velocity,
			metadata,
		},
	)])
}

pub fn village_named_entity_spawn_1_14_4(
	p: v1_15::play_to_client_packet_named_entity_spawn::Ty,
	_cx: &mut Session,
) -> Result<Vec<Client144>> {
	Ok(vec![Client144::NamedEntitySpawn(
		v1_14_4::play_to_client_packet_named_entity_spawn::Ty {
			entity_id: p.entity_id,
			player_uuid: p.player_uuid,
			x: p.x,
			y: p.y,
			z: p.z,
			yaw: p.yaw,
			pitch: p.pitch,
			metadata: Vec::new(),
		},
	)])
}

pub fn village_login_1_15(
	p: v1_14_4::play_to_client_packet_login::Ty,
	_cx: &mut Session,
) -> Result<Vec<Client15>> {
	Ok(vec![Client15::Login(
		v1_15::play_to_client_packet_login::Ty {
			entity_id: p.entity_id,
			game_mode: p.game_mode,
			dimension: p.dimension,
			hashed_seed: 0,
			max_players: p.max_players,
			level_type: p.level_type,
			view_distance: p.view_distance,
			reduced_debug_info: p.reduced_debug_info,
			enable_respawn_screen: true,
		},
	)])
}

pub fn village_game_state_change_1_14_4(
	p: v1_15::play_to_client_packet_game_state_change::Ty,
	cx: &mut Session,
) -> Result<Vec<Client144>> {
	let reason = v1_15::play_to_client_packet_game_state_change_reason::virtual_tag(&p.reason);
	if reason == 11 {
		cx.state::<State15>().immediate_respawn = p.game_mode == 1.0;
		return Ok(vec![]);
	}
	let reason =
		v1_14_4::play_to_client_packet_game_state_change_reason::deserialize(&mut Input::new(&[
			reason,
		]))
		.map_err(|e| Error::Unconvertible(format!("game state {reason}: {e:?}")))?;
	Ok(vec![Client144::GameStateChange(
		v1_14_4::play_to_client_packet_game_state_change::Ty {
			reason,
			game_mode: p.game_mode,
		},
	)])
}

pub fn village_update_health_1_14_4(
	p: v1_15::play_to_client_packet_update_health::Ty,
	cx: &mut Session,
) -> Result<Vec<Client144>> {
	if p.health <= 0.0 && cx.state::<State15>().immediate_respawn {
		let respawn = v1_15::play_to_server_packet::Ty::ClientCommand(
			v1_15::play_to_server_packet_client_command::Ty::PerformRespawn,
		);
		cx.send(Root::PlayToServer, NEW, respawn)?;
	}
	Ok(vec![Client144::UpdateHealth(p)])
}

pub fn village_login_1_14_4(
	p: v1_15::play_to_client_packet_login::Ty,
	cx: &mut Session,
) -> Result<Vec<Client144>> {
	cx.state::<State15>().immediate_respawn = !p.enable_respawn_screen;
	Ok(vec![Client144::Login(
		v1_14_4::play_to_client_packet_login::Ty {
			entity_id: p.entity_id,
			game_mode: p.game_mode,
			dimension: p.dimension,
			max_players: p.max_players,
			level_type: p.level_type,
			view_distance: p.view_distance,
			reduced_debug_info: p.reduced_debug_info,
		},
	)])
}

fn village_biomes_1_15(old: &[i32]) -> Vec<i32> {
	(0..1024)
		.map(|i| old[((i >> 2 & 3) * 4 + 2) * 16 + (i & 3) * 4 + 2])
		.collect()
}

fn village_biomes_1_14_4(new: &[i32]) -> Vec<i32> {
	(0..256).map(|i| new[(i >> 6) * 4 + (i & 15) / 4]).collect()
}

pub fn village_map_chunk_1_15(
	p: v1_14_4::play_to_client_packet_map_chunk::Ty,
	_cx: &mut Session,
) -> Result<Vec<Client15>> {
	use v1_15::play_to_client_packet_map_chunk_biomes::Ty as Biomes;
	let biomes = match (p.ground_up, &p.chunk_data.biomes) {
		(true, Some(old)) => Biomes::True(village_biomes_1_15(old).try_into().expect("1024 cells")),
		(false, None) => Biomes::False,
		_ => return unconvertible("biomes don't match the kind of the chunk"),
	};
	Ok(vec![Client15::MapChunk(
		v1_15::play_to_client_packet_map_chunk::Ty {
			x: p.x,
			z: p.z,
			bit_map: p.bit_map,
			heightmaps: p.heightmaps,
			biomes,
			chunk_data: p
				.chunk_data
				.sections
				.into_iter()
				.map(|s| Section15 {
					block_count: s.count,
					states: remap(OLD, NEW, s.states),
				})
				.collect(),
			block_entities: p.block_entities,
		},
	)])
}

pub fn village_map_chunk_1_14_4(
	p: v1_15::play_to_client_packet_map_chunk::Ty,
	_cx: &mut Session,
) -> Result<Vec<Client144>> {
	use v1_15::play_to_client_packet_map_chunk_biomes::Ty as Biomes;
	let biomes = match p.biomes {
		Biomes::True(b) => Some(village_biomes_1_14_4(&b[..])),
		Biomes::False => None,
	};
	Ok(vec![Client144::MapChunk(
		v1_14_4::play_to_client_packet_map_chunk::Ty {
			x: p.x,
			z: p.z,
			ground_up: biomes.is_some(),
			bit_map: p.bit_map,
			heightmaps: p.heightmaps,
			chunk_data: ChunkColumn {
				sections: p
					.chunk_data
					.into_iter()
					.map(|s| ColumnSection {
						count: s.block_count,
						states: remap(NEW, OLD, s.states),
						light: None,
					})
					.collect(),
				biomes,
			},
			block_entities: p.block_entities,
		},
	)])
}

pub fn village_world_particles_1_15(
	p: v1_14_4::play_to_client_packet_world_particles::Ty,
	_cx: &mut Session,
) -> Result<v1_15::play_to_client_packet_world_particles::Ty> {
	let (particle_id, data) = particle_data(p.particle_id, p.data, OLD, NEW)?;
	Ok(v1_15::play_to_client_packet_world_particles::Ty {
		particle_id,
		long_distance: p.long_distance,
		x: p.x as f64,
		y: p.y as f64,
		z: p.z as f64,
		offset_x: p.offset_x,
		offset_y: p.offset_y,
		offset_z: p.offset_z,
		particle_data: p.particle_data,
		particles: p.particles,
		data,
	})
}

pub fn village_world_particles_1_14_4(
	p: v1_15::play_to_client_packet_world_particles::Ty,
	_cx: &mut Session,
) -> Result<v1_14_4::play_to_client_packet_world_particles::Ty> {
	let (particle_id, data) = particle_data(p.particle_id, p.data, NEW, OLD)?;
	Ok(v1_14_4::play_to_client_packet_world_particles::Ty {
		particle_id,
		long_distance: p.long_distance,
		x: p.x as f32,
		y: p.y as f32,
		z: p.z as f32,
		offset_x: p.offset_x,
		offset_y: p.offset_y,
		offset_z: p.offset_z,
		particle_data: p.particle_data,
		particles: p.particles,
		data,
	})
}

pub fn village_slot(v: Slot, from: Version, to: Version, _cx: &mut Session) -> Result<Slot> {
	Ok(item(from, to, v))
}
