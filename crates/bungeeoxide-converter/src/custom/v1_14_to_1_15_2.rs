use super::sections::{Section15, remap};
use super::v1_13_2_to_1_14::{entity_name, entry_14, is_living, item, state};
use crate::custom::ids::EntityType;
use crate::generated::convert::{RegistryKey, Root, Version, v1_14, v1_14_1, v1_14_4, v1_15};
use crate::pds::Input;
use crate::pds::convert::{Error, Result, unconvertible};
use crate::session::Session;
use bungeeoxide_pds_natives::{ChunkColumn, ColumnSection};

type Client14 = v1_14::play_to_client_packet::Ty;
type Client141 = v1_14_1::play_to_client_packet::Ty;
type Client144 = v1_14_4::play_to_client_packet::Ty;
type Client15 = v1_15::play_to_client_packet::Ty;
type Slot = v1_14::slot::Ty;
type M14 = v1_14::entity_metadata_item::Ty;
type E14 = v1_14::entity_metadata_items::Ty;
type P14 = v1_14::particle_data::Ty;
const OLD: Version = Version::V1_14_4;
const NEW: Version = Version::V1_15;

fn is_trader(name: &str) -> bool {
	matches!(name, "villager" | "wandering_trader")
}

fn head_shake(items: Vec<E14>, up: bool) -> Vec<E14> {
	items
		.into_iter()
		.filter_map(|mut e| {
			match (up, e.key) {
				(true, k) if k >= 15 => e.key = k + 1,
				(false, 15) => return None,
				(false, k) if k > 15 => e.key = k - 1,
				_ => {}
			}
			Some(e)
		})
		.collect()
}

fn trader_spawn(
	p: v1_14::play_to_client_packet_spawn_entity_living::Ty,
	up: bool,
) -> v1_14::play_to_client_packet_spawn_entity_living::Ty {
	match is_trader(entity_name(Version::V1_14, p.r#type.0)) {
		true => v1_14::play_to_client_packet_spawn_entity_living::Ty {
			metadata: head_shake(p.metadata, up),
			..p
		},
		false => p,
	}
}

fn trader_metadata(
	p: v1_14::play_to_client_packet_entity_metadata::Ty,
	up: bool,
	cx: &mut Session,
) -> v1_14::play_to_client_packet_entity_metadata::Ty {
	match is_trader(cx.entity(Version::V1_14, p.entity_id)) {
		true => v1_14::play_to_client_packet_entity_metadata::Ty {
			entity_id: p.entity_id,
			metadata: head_shake(p.metadata, up),
		},
		false => p,
	}
}

pub fn village_trader_spawn_1_14_1(
	p: v1_14::play_to_client_packet_spawn_entity_living::Ty,
	_cx: &mut Session,
) -> Result<Vec<Client141>> {
	Ok(vec![Client141::SpawnEntityLiving(trader_spawn(p, true))])
}

pub fn village_trader_spawn_1_14(
	p: v1_14_1::play_to_client_packet_spawn_entity_living::Ty,
	_cx: &mut Session,
) -> Result<Vec<Client14>> {
	Ok(vec![Client14::SpawnEntityLiving(trader_spawn(p, false))])
}

pub fn village_trader_metadata_1_14_1(
	p: v1_14::play_to_client_packet_entity_metadata::Ty,
	cx: &mut Session,
) -> Result<Vec<Client141>> {
	Ok(vec![Client141::EntityMetadata(trader_metadata(
		p, true, cx,
	))])
}

pub fn village_trader_metadata_1_14(
	p: v1_14_1::play_to_client_packet_entity_metadata::Ty,
	cx: &mut Session,
) -> Result<Vec<Client14>> {
	Ok(vec![Client14::EntityMetadata(trader_metadata(
		p, false, cx,
	))])
}

#[derive(Default)]
struct State15 {
	immediate_respawn: bool,
}

fn key_1_15(name: &str, k: u8) -> Option<u8> {
	match (name, k) {
		("wolf", 17) => None,
		("wolf", 18..) => Some(k),
		(n, 12..) if is_living(n) => Some(k + 1),
		_ => Some(k),
	}
}

fn key_1_14_4(name: &str, k: u8) -> Option<u8> {
	match (name, k) {
		("bee", 15..) | ("enderman", 17) | ("trident", 11) => None,
		_ => (0..=k).find(|old| key_1_15(name, *old) == Some(k)),
	}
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

fn value(v: M14, from: Version, to: Version) -> Option<M14> {
	Some(match v {
		M14::V6(s) => M14::V6(item(from, to, s)),
		M14::V13(s) => M14::V13(state(from, to, s)),
		M14::V15(p) => {
			let (particle_id, data) = particle_data(p.particle_id, p.data, from, to).ok()?;
			M14::V15(v1_14::particle::Ty { particle_id, data })
		}
		v => v,
	})
}

fn metadata(name: &str, items: Vec<E14>, up: bool) -> Vec<E14> {
	let (from, to) = if up { (OLD, NEW) } else { (NEW, OLD) };
	let mut out = Vec::with_capacity(items.len() + 1);
	for e in items {
		let Some(key) = (if up {
			key_1_15(name, e.key)
		} else {
			key_1_14_4(name, e.key)
		}) else {
			continue;
		};
		let v = match (e.value, name.ends_with("minecart") && e.key == 10) {
			(M14::V1(s), true) => M14::V1(state(from, to, s)),
			(v, _) => match value(v, from, to) {
				Some(v) => v,
				None => continue,
			},
		};
		if let (false, "wolf", 8, M14::V2(health)) = (up, name, key, &v) {
			out.push(entry_14(17, M14::V2(*health)));
		}
		out.push(entry_14(key, v));
	}
	out
}

fn custom_name(text: &str) -> E14 {
	entry_14(
		2,
		M14::V5(Some(serde_json::json!({ "text": text }).to_string())),
	)
}

fn metadata_packet_15(entity_id: i32, metadata: Vec<E14>) -> Option<Client15> {
	(!metadata.is_empty()).then(|| {
		Client15::EntityMetadata(v1_15::play_to_client_packet_entity_metadata::Ty {
			entity_id,
			metadata,
		})
	})
}

pub fn village_spawn_entity_living_1_15(
	p: v1_14_4::play_to_client_packet_spawn_entity_living::Ty,
	_cx: &mut Session,
) -> Result<Vec<Client15>> {
	let Some(ty) = RegistryKey::EntityType.remap_id(OLD, NEW, p.r#type.0) else {
		return Ok(vec![]);
	};
	let name = entity_name(NEW, ty);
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
	out.extend(metadata_packet_15(
		p.entity_id,
		metadata(name, p.metadata, true),
	));
	Ok(out)
}

pub fn village_named_entity_spawn_1_15(
	p: v1_14_4::play_to_client_packet_named_entity_spawn::Ty,
	_cx: &mut Session,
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
	out.extend(metadata_packet_15(
		p.entity_id,
		metadata("player", p.metadata, true),
	));
	Ok(out)
}

pub fn village_spawn_entity_living_1_14_4(
	p: v1_15::play_to_client_packet_spawn_entity_living::Ty,
	_cx: &mut Session,
) -> Result<Vec<Client144>> {
	let Some(ty) = RegistryKey::EntityType.remap_id(NEW, OLD, p.r#type.0) else {
		return Ok(vec![]);
	};
	let name = entity_name(NEW, p.r#type.0);
	let metadata = match name {
		"bee" => vec![
			entry_14(14, M14::V7(false)),
			entry_14(15, M14::V1(2)),
			custom_name("Bee"),
		],
		_ => Vec::new(),
	};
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

pub fn village_entity_metadata_1_15(
	p: v1_14_4::play_to_client_packet_entity_metadata::Ty,
	cx: &mut Session,
) -> Result<Vec<Client15>> {
	let name = cx.entity(NEW, p.entity_id);
	Ok(vec![Client15::EntityMetadata(
		v1_15::play_to_client_packet_entity_metadata::Ty {
			entity_id: p.entity_id,
			metadata: metadata(name, p.metadata, true),
		},
	)])
}

pub fn village_entity_metadata_1_14_4(
	p: v1_15::play_to_client_packet_entity_metadata::Ty,
	cx: &mut Session,
) -> Result<Vec<Client144>> {
	let name = cx.entity(NEW, p.entity_id);
	Ok(vec![Client144::EntityMetadata(
		v1_14_4::play_to_client_packet_entity_metadata::Ty {
			entity_id: p.entity_id,
			metadata: metadata(name, p.metadata, false),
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
