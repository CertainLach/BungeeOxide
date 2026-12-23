use super::c::{blocks, remap_bulk};
use super::ids;
use super::text;
use super::{Kind, falling_block, older, older_id, state};
use crate::generated::convert::{Root, Version, v1_5_2, v1_6_1, v1_6_2};
use crate::pds::convert::Result;
use crate::session::Session;

type Client152 = v1_5_2::play_to_client_packet::Ty;
type Client161 = v1_6_1::play_to_client_packet::Ty;
type Server152 = v1_5_2::play_to_server_packet::Ty;
type Entry = v1_6_1::entity_metadata_items::Ty;
type Value = v1_6_1::entity_metadata_item::Ty;

const TO: Version = Version::V1_5_2;

blocks!(
	Version::V1_5_2,
	v1_5_2,
	prenetty_map_chunk_1_5_2_down,
	prenetty_world_event_1_5_2_down
);

pub fn prenetty_map_chunk_bulk_1_5_2_down(
	mut p: v1_6_1::play_to_client_packet_map_chunk_bulk::Ty,
	_cx: &mut Session,
) -> Result<Vec<Client152>> {
	let columns: Vec<_> = p
		.meta
		.iter()
		.map(|m| (m.x, m.z, m.bit_map, m.add_bit_map))
		.collect();
	p.compressed_chunk_data = remap_bulk(&p.compressed_chunk_data, &columns, p.sky_light_sent, TO)?;
	Ok(vec![Client152::MapChunkBulk(p)])
}

pub fn prenetty_chat_1_6_1(message: String, _cx: &mut Session) -> Result<Vec<Client161>> {
	Ok(vec![Client161::Chat(text::legacy_to_json(&message))])
}

pub fn prenetty_chat_1_5_2(message: String, _cx: &mut Session) -> Result<Vec<Client152>> {
	Ok(vec![Client152::Chat(text::truncate(
		&text::json_to_legacy(&message),
		119,
	))])
}

#[derive(Clone, Copy, PartialEq)]
enum Slot {
	Byte,
	Int,
	Float,
	String,
}

fn kind_of(v: &Value) -> Option<Slot> {
	Some(match v {
		Value::V0(_) => Slot::Byte,
		Value::V2(_) => Slot::Int,
		Value::V3(_) => Slot::Float,
		Value::V4(_) => Slot::String,
		_ => return None,
	})
}

fn number(v: &Value) -> f64 {
	match v {
		Value::V0(x) => *x as f64,
		Value::V1(x) => *x as f64,
		Value::V2(x) => *x as f64,
		Value::V3(x) => *x as f64,
		_ => 0.0,
	}
}

fn cast(v: Value, to: Slot) -> (u8, Value) {
	match to {
		Slot::Byte => (0, Value::V0(number(&v) as i8)),
		Slot::Int => (2, Value::V2(number(&v) as i32)),
		Slot::Float => (3, Value::V3(number(&v) as f32)),
		Slot::String => (4, v),
	}
}

fn living(kind: Option<Kind>) -> bool {
	matches!(kind, Some(Kind::Player | Kind::Mob(_)))
}

fn rule(kind: Option<Kind>, key: u8, up: bool) -> Option<Option<(Slot, u8, Slot)>> {
	let special = match (kind, up, key) {
		(Some(Kind::Mob(63 | 64)), true, 16) => Some((Slot::Int, 6, Slot::Float)),
		(Some(Kind::Mob(63 | 64)), false, 6) => Some((Slot::Float, 16, Slot::Int)),
		(Some(Kind::Mob(95)), true, 18) => Some((Slot::Int, 18, Slot::Float)),
		(Some(Kind::Mob(95)), false, 18) => Some((Slot::Float, 18, Slot::Int)),
		(Some(Kind::Player), true, 17) => Some((Slot::Byte, 17, Slot::Float)),
		(Some(Kind::Player), false, 17) => Some((Slot::Float, 17, Slot::Byte)),
		(Some(Kind::Object(1 | 10)), true, 19) => Some((Slot::Int, 19, Slot::Float)),
		(Some(Kind::Object(1 | 10)), false, 19) => Some((Slot::Float, 19, Slot::Int)),
		_ => None,
	};
	if special.is_some() {
		return Some(special);
	}
	if !living(kind) {
		return None;
	}
	let table: [(u8, Slot, u8); 5] = [
		(8, Slot::Int, 7),
		(9, Slot::Byte, 8),
		(10, Slot::Byte, 9),
		(5, Slot::String, 10),
		(6, Slot::Byte, 11),
	];
	for (old, ty, new) in table {
		if up && key == old {
			return Some(Some((ty, new, ty)));
		}
		if !up && key == new {
			return Some(Some((ty, old, ty)));
		}
	}
	if !up && key == 6 {
		return Some(None);
	}
	None
}

fn remap_metadata(kind: Option<Kind>, entries: Vec<Entry>, up: bool) -> Vec<Entry> {
	let mut out = Vec::with_capacity(entries.len());
	for mut e in entries {
		match rule(kind, e.anon.key, up) {
			None => out.push(e),
			Some(None) => {}
			Some(Some((from, key, to))) => {
				if kind_of(&e.value) != Some(from) {
					continue;
				}
				let (ty, value) = cast(e.value, to);
				e.anon.r#type = ty;
				e.anon.key = key;
				e.value = value;
				out.push(e);
			}
		}
	}
	out
}

pub fn prenetty_entity_metadata_1_6_1(
	mut p: v1_5_2::play_to_client_packet_entity_metadata::Ty,
	cx: &mut Session,
) -> Result<Vec<Client161>> {
	let k = cx.kind(TO, p.entity_id);
	p.metadata = remap_metadata(k, p.metadata, true);
	Ok(vec![Client161::EntityMetadata(p)])
}

pub fn prenetty_entity_metadata_1_5_2(
	mut p: v1_6_1::play_to_client_packet_entity_metadata::Ty,
	cx: &mut Session,
) -> Result<Vec<Client152>> {
	let k = cx.kind(TO, p.entity_id);
	p.metadata = remap_metadata(k, p.metadata, false)
		.into_iter()
		.filter(|e| super::entities::keeps(cx, p.entity_id, e.anon.key, e.anon.r#type, TO))
		.collect();
	for e in &mut p.metadata {
		if let Value::V5(v1_6_2::slot::Ty::Default(stack)) = &mut e.value {
			stack.item = older(stack.item, TO);
		}
	}
	if p.metadata.is_empty() {
		return Ok(vec![]);
	}
	Ok(vec![Client152::EntityMetadata(p)])
}

pub fn prenetty_spawn_entity_living_1_6_1(
	mut p: v1_5_2::play_to_client_packet_spawn_entity_living::Ty,
	_cx: &mut Session,
) -> Result<Vec<Client161>> {
	p.metadata = remap_metadata(Some(Kind::Mob(p.r#type)), p.metadata, true);
	Ok(vec![Client161::SpawnEntityLiving(p)])
}

pub fn prenetty_spawn_entity_living_1_5_2(
	mut p: v1_6_1::play_to_client_packet_spawn_entity_living::Ty,
	cx: &mut Session,
) -> Result<Vec<Client152>> {
	match super::entities::mob_stand_in(p.r#type, TO) {
		Some(with) => p.r#type = with,
		None if ids::mob_exists(p.r#type, TO) => {}
		None => return Ok(vec![]),
	}
	p.metadata = remap_metadata(Some(Kind::Mob(p.r#type)), p.metadata, false)
		.into_iter()
		.filter(|e| super::entities::keeps(cx, p.entity_id, e.anon.key, e.anon.r#type, TO))
		.collect();
	if p.metadata.is_empty() {
		p.metadata.push(Entry {
			anon: v1_6_1::entity_metadata_items_anon::Ty { r#type: 0, key: 0 },
			value: Value::V0(0),
		});
	}
	Ok(vec![Client152::SpawnEntityLiving(p)])
}

pub fn prenetty_named_entity_spawn_1_6_1(
	mut p: v1_5_2::play_to_client_packet_named_entity_spawn::Ty,
	_cx: &mut Session,
) -> Result<Vec<Client161>> {
	p.metadata = remap_metadata(Some(Kind::Player), p.metadata, true);
	Ok(vec![Client161::NamedEntitySpawn(p)])
}

pub fn prenetty_named_entity_spawn_1_5_2(
	mut p: v1_6_1::play_to_client_packet_named_entity_spawn::Ty,
	_cx: &mut Session,
) -> Result<Vec<Client152>> {
	p.metadata = remap_metadata(Some(Kind::Player), p.metadata, false);
	p.current_item = older_id(p.current_item, TO);
	Ok(vec![Client152::NamedEntitySpawn(p)])
}

pub fn prenetty_spawn_entity_1_5_2(
	mut p: v1_6_1::play_to_client_packet_spawn_entity::Ty,
	_cx: &mut Session,
) -> Result<Vec<Client152>> {
	if !ids::object_exists(p.r#type, TO) {
		return Ok(vec![]);
	}
	if p.r#type == 70 {
		if let v1_6_1::play_to_client_packet_spawn_entity_object_data::Ty::Default(data, v) =
			p.object_data
		{
			p.object_data = v1_6_1::play_to_client_packet_spawn_entity_object_data::Ty::Default(
				falling_block(data, TO, true),
				v,
			);
		}
	}
	Ok(vec![Client152::SpawnEntity(p)])
}

pub fn prenetty_attach_entity_1_6_1(
	p: v1_5_2::play_to_client_packet_attach_entity::Ty,
	cx: &mut Session,
) -> Result<Vec<Client161>> {
	if Some(p.entity_id) == cx.known.player.get(TO) {
		state(cx).vehicle = (p.vehicle_id >= 0).then_some(p.vehicle_id);
	}
	Ok(vec![Client161::AttachEntity(
		v1_6_1::play_to_client_packet_attach_entity::Ty {
			entity_id: p.entity_id,
			vehicle_id: p.vehicle_id,
			leash: false,
		},
	)])
}

pub fn prenetty_custom_payload_1_6_1(
	mut p: v1_5_2::play_to_client_packet_custom_payload::Ty,
	_cx: &mut Session,
) -> Result<Vec<Client161>> {
	if p.channel == "MC|TPack" {
		let data = String::from_utf8_lossy(&p.data).into_owned();
		let mut parts = data.split('\0');
		let url = parts.next().unwrap_or_default().to_owned();
		if parts.next().is_some_and(|size| size != "16") {
			return Ok(vec![]);
		}
		p.channel = "MC|RPack".to_owned();
		p.data = url.into_bytes();
	}
	Ok(vec![Client161::CustomPayload(p)])
}

pub fn prenetty_custom_payload_1_5_2(
	mut p: v1_6_1::play_to_client_packet_custom_payload::Ty,
	_cx: &mut Session,
) -> Result<Vec<Client152>> {
	if p.channel == "MC|RPack" {
		p.channel = "MC|TPack".to_owned();
		p.data.extend_from_slice(b"\x0016");
	}
	Ok(vec![Client152::CustomPayload(p)])
}

pub fn prenetty_steer_vehicle_1_5_2(
	p: v1_6_1::play_to_server_packet_steer_vehicle::Ty,
	cx: &mut Session,
) -> Result<Vec<Server152>> {
	let player = cx.known.player.get(TO);
	let st = state(cx);
	let pressed = p.unmount && !st.sneaking;
	st.sneaking = p.unmount;
	match (pressed, st.vehicle) {
		(true, Some(vehicle)) => Ok(vec![Server152::UseEntity(
			v1_5_2::play_to_server_packet_use_entity::Ty {
				user: player.unwrap_or_default(),
				target: vehicle,
				mouse: 0,
			},
		)]),
		_ => Ok(vec![]),
	}
}

pub fn prenetty_block_place_1_6_1(
	p: v1_6_2::play_to_server_packet_block_place::Ty,
	cx: &mut Session,
) -> Result<Vec<v1_6_1::play_to_server_packet::Ty>> {
	let is_sign = matches!(&p.held_item, v1_6_2::slot::Ty::Default(s) if s.item.id == 323);
	if is_sign && p.direction != -1 && p.direction != 0 {
		let (dx, dy, dz) = match p.direction {
			1 => (0, 1, 0),
			2 => (0, 0, -1),
			3 => (0, 0, 1),
			4 => (-1, 0, 0),
			_ => (1, 0, 0),
		};
		let packet = v1_6_2::play_to_client_packet::Ty::OpenSignEntity(
			v1_6_2::play_to_client_packet_open_sign_entity::Ty {
				tile_entity_id: 0,
				location: v1_6_2::position_iii::Ty {
					x: p.location.x + dx,
					y: p.location.y as i32 + dy,
					z: p.location.z + dz,
				},
			},
		);
		cx.send(Root::PlayToClient, Version::V1_6_2, packet)?;
	}
	Ok(vec![v1_6_1::play_to_server_packet::Ty::BlockPlace(p)])
}
