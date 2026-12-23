use super::blocks::{FLAT, OLD, packed_of_state, state_of_packed};
use super::text::{json_to_legacy, legacy_to_json};
use super::world::{particle_data_down, particle_up};
use crate::generated::convert::v1_13::block_state::BlockState;
use crate::generated::convert::{
	MetadataKey, MetadataOf, RegistryKey, Version, metadata_name, v1_12_2 as a, v1_13 as b,
};
use crate::pds::convert::{Error, Result};
use crate::session::Session;

type M12 = a::entity_metadata_item::Ty;
type M13 = b::entity_metadata_item::Ty;

pub(super) fn entity_wire_name(from: Version, to: Version, name: &str) -> Option<&'static str> {
	[RegistryKey::EntityType, RegistryKey::Object]
		.into_iter()
		.find_map(|key| {
			let id = key
				.wire_id(from, name)
				.or_else(|| key.list(from)?.id(name))?;
			key.wire_name(to, key.remap(from, to, id)?)
		})
}

fn entity_name(name: &str, from: Version, to: Version) -> String {
	let bare = name
		.strip_prefix("minecraft:")
		.unwrap_or(name)
		.to_ascii_lowercase();
	format!(
		"minecraft:{}",
		entity_wire_name(from, to, &bare).unwrap_or(&bare)
	)
}

pub(super) fn flat_entity_name(name: &str) -> String {
	entity_name(name, OLD, FLAT)
}

pub(super) fn legacy_entity_name(name: &str) -> String {
	entity_name(name, FLAT, OLD)
}

fn mob(from: Version, to: Version, id: i32) -> Result<i32> {
	RegistryKey::EntityType
		.remap_id(from, to, id)
		.ok_or(Error::Dropped)
}

pub fn flattening_name_1_13(name: &String, _cx: &mut Session) -> Result<Option<String>> {
	Ok((!name.is_empty()).then(|| legacy_to_json(name, false)))
}

pub fn flattening_name_1_12_2(name: &Option<String>, _cx: &mut Session) -> Result<String> {
	Ok(name.as_deref().map(json_to_legacy).unwrap_or_default())
}

pub fn flattening_carried_1_13(block: &i32, _cx: &mut Session) -> Result<BlockState> {
	Ok(BlockState(state_of_packed(*block) as i32))
}

pub fn flattening_carried_1_12_2(state: &BlockState, _cx: &mut Session) -> Result<i32> {
	Ok(match state.0 {
		..=0 => 0,
		state => packed_of_state(state as u32),
	})
}

pub fn flattening_display_1_13(block: &i32, _cx: &mut Session) -> Result<i32> {
	Ok(state_of_packed(*block) as i32)
}

pub fn flattening_display_1_12_2(state: &i32, _cx: &mut Session) -> Result<i32> {
	Ok(packed_of_state((*state).max(0) as u32))
}

pub fn flattening_cloud_1_13(
	entries: &[a::entity_metadata_items::Ty],
	of: &MetadataOf,
	_cx: &mut Session,
) -> Result<Vec<b::entity_metadata_items::Ty>> {
	let (mut id, mut args) = (None, [0, 0]);
	for e in entries {
		match (metadata_name(OLD, of.from, e.key), &e.value) {
			(Some(MetadataKey::Particle), M12::Int(n)) => id = Some(*n),
			(Some(MetadataKey::ParticleParam1), M12::Int(n)) => args[0] = *n,
			(Some(MetadataKey::ParticleParam2), M12::Int(n)) => args[1] = *n,
			_ => {}
		}
	}
	let mut out = Vec::new();
	if let Some((particle_id, data)) = id.and_then(|id| particle_up(id, &args)) {
		let particle = M13::Particle(b::particle::Ty { particle_id, data });
		of.push(&mut out, FLAT, MetadataKey::Particle, particle);
	}
	Ok(out)
}

pub fn flattening_cloud_1_12_2(
	entries: &[b::entity_metadata_items::Ty],
	of: &MetadataOf,
	_cx: &mut Session,
) -> Result<Vec<a::entity_metadata_items::Ty>> {
	let mut out = Vec::new();
	for e in entries {
		let M13::Particle(p) = &e.value else {
			continue;
		};
		let old = particle_data_down(p.data.clone(), p.particle_id);
		let (id, args) = old.unwrap_or((0, vec![]));
		let first = match (id, args.first()) {
			(37 | 38 | 46, Some(0)) => 102,
			(_, first) => first.copied().unwrap_or(0),
		};
		let second = args.get(1).copied().unwrap_or(0);
		for (key, n) in [
			(MetadataKey::Particle, id),
			(MetadataKey::ParticleParam1, first),
			(MetadataKey::ParticleParam2, second),
		] {
			of.push(&mut out, OLD, key, M12::Int(n));
		}
	}
	Ok(out)
}

#[derive(Default)]
pub(super) struct Position {
	pub x: f64,
	pub y: f64,
	pub z: f64,
}

pub fn flattening_object_data_1_13(
	src: &a::play_to_client_packet_spawn_entity::Ty,
	_cx: &mut Session,
) -> Result<i32> {
	Ok(match (src.r#type, src.object_data) {
		(70, data) => state_of_packed(data) as i32,
		(71, 0) => 3,
		(71, 1) => 4,
		(71, 3) => 5,
		(_, data) => data,
	})
}

pub fn flattening_object_data_1_12_2(
	src: &b::play_to_client_packet_spawn_entity::Ty,
	_cx: &mut Session,
) -> Result<i32> {
	Ok(match (src.r#type, src.object_data) {
		(70, data) => packed_of_state(data.max(0) as u32),
		(71, 3) => 0,
		(71, 4) => 1,
		(71, 5) => 3,
		(_, data) => data,
	})
}

pub fn flattening_mob_type_1_13(
	src: &a::play_to_client_packet_spawn_entity_living::Ty,
	_cx: &mut Session,
) -> Result<i32> {
	mob(OLD, FLAT, src.r#type)
}

pub fn flattening_mob_type_1_12_2(
	src: &b::play_to_client_packet_spawn_entity_living::Ty,
	_cx: &mut Session,
) -> Result<i32> {
	mob(FLAT, OLD, src.r#type)
}

fn track(cx: &mut Session, x: f64, y: f64, z: f64) {
	let p = cx.state::<Position>();
	(p.x, p.y, p.z) = (x, y, z);
}

pub fn flattening_moved_1_13(
	src: &a::play_to_server_packet_position::Ty,
	cx: &mut Session,
) -> Result<f64> {
	track(cx, src.x, src.y, src.z);
	Ok(src.x)
}

pub fn flattening_moved_look_1_13(
	src: &a::play_to_server_packet_position_look::Ty,
	cx: &mut Session,
) -> Result<f64> {
	track(cx, src.x, src.y, src.z);
	Ok(src.x)
}

pub fn flattening_vehicle_moved_1_13(
	src: &a::play_to_server_packet_vehicle_move::Ty,
	cx: &mut Session,
) -> Result<f64> {
	track(cx, src.x, src.y, src.z);
	Ok(src.x)
}

pub fn flattening_teleported_1_12_2(
	src: &b::play_to_client_packet_position::Ty,
	cx: &mut Session,
) -> Result<f64> {
	let p = cx.state::<Position>();
	let rel = |bit: i8, old: f64, new: f64| if src.flags & bit != 0 { old + new } else { new };
	(p.x, p.y, p.z) = (rel(1, p.x, src.x), rel(2, p.y, src.y), rel(4, p.z, src.z));
	Ok(src.x)
}

pub fn flattening_face_player_1_12_2(
	p: b::play_to_client_packet_face_player::Ty,
	cx: &mut Session,
) -> Result<Vec<a::play_to_client_packet::Ty>> {
	let at = cx.state::<Position>();
	let eyes = if p.feet_eyes == 1 { 1.62 } else { 0.0 };
	let (dx, dy, dz) = (p.x - at.x, p.y - (at.y + eyes), p.z - at.z);
	let r = (dx * dx + dy * dy + dz * dz).sqrt();
	let yaw = -dx.atan2(dz).to_degrees();
	let yaw = if yaw < 0.0 { 360.0 + yaw } else { yaw } as f32;
	let pitch = -(dy / r).asin().to_degrees() as f32;
	Ok(vec![a::play_to_client_packet::Ty::Position(
		a::play_to_client_packet_position::Ty {
			x: 0.0,
			y: 0.0,
			z: 0.0,
			yaw,
			pitch,
			flags: 7,
			teleport_id: -1,
		},
	)])
}
