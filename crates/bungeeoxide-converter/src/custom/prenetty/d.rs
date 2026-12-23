use super::c::{blocks, remap_bulk};
use super::ids;
use super::text;
use super::{falling_block, state};
use crate::generated::convert::{
	MetadataOf, Root, Version, down_v1_5_2_1_6_1_metadata, v1_5_2, v1_6_1, v1_6_2,
};
use crate::pds::convert::Result;
use crate::session::Session;

type Client152 = v1_5_2::play_to_client_packet::Ty;
type Client161 = v1_6_1::play_to_client_packet::Ty;
type Server152 = v1_5_2::play_to_server_packet::Ty;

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

pub fn prenetty_spawn_entity_living_1_5_2(
	mut p: v1_6_1::play_to_client_packet_spawn_entity_living::Ty,
	cx: &mut Session,
) -> Result<Vec<Client152>> {
	match super::entities::mob_stand_in(p.r#type, TO) {
		Some(with) => p.r#type = with,
		None if ids::mob_exists(p.r#type, TO) => {}
		None => return Ok(vec![]),
	}
	let of = MetadataOf::new(&cx.known.entities, p.entity_id, Version::V1_6_1, TO, true);
	p.metadata = down_v1_5_2_1_6_1_metadata(p.metadata, of, cx)?;
	Ok(vec![Client152::SpawnEntityLiving(p)])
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
