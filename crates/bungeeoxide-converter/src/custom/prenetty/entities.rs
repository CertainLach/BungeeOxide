use super::c::meta_1_3_2;
use super::{Kind, OldMetaItem, older, text};
use crate::generated::convert::Version;
use crate::generated::convert::{v1_0_1, v1_1, v1_2_3, v1_3_2, v1_4_2, v1_5_2, v1_6_4, v1_7};
use crate::pds::convert::Result;
use crate::session::Session;

fn effect_exists(id: i8, to: Version) -> bool {
	let since = match id {
		1..=19 => Version::V1_0_1,
		20 => Version::V1_4_2,
		21..=23 => Version::V1_6_1,
		_ => return false,
	};
	since <= to
}

macro_rules! effects {
	($to:expr_2021, $m:ident, $effect:ident, $remove:ident) => {
		pub fn $effect(
			p: $m::play_to_client_packet_entity_effect::Ty,
			_cx: &mut Session,
		) -> Result<Vec<$m::play_to_client_packet::Ty>> {
			if !effect_exists(p.effect_id.0, $to) {
				return Ok(vec![]);
			}
			Ok(vec![$m::play_to_client_packet::Ty::EntityEffect(p)])
		}

		pub fn $remove(
			p: $m::play_to_client_packet_remove_entity_effect::Ty,
			_cx: &mut Session,
		) -> Result<Vec<$m::play_to_client_packet::Ty>> {
			if !effect_exists(p.effect_id.0, $to) {
				return Ok(vec![]);
			}
			Ok(vec![$m::play_to_client_packet::Ty::RemoveEntityEffect(p)])
		}
	};
}

effects!(
	Version::V1_5_2,
	v1_5_2,
	prenetty_entity_effect_1_5_2,
	prenetty_remove_entity_effect_1_5_2
);
effects!(
	Version::V1_3_2,
	v1_3_2,
	prenetty_entity_effect_1_3_2,
	prenetty_remove_entity_effect_1_3_2
);

fn player(cx: &Session, from: Version, id: i32) -> bool {
	cx.kind(from, id) == Some(Kind::Player)
}

fn object(cx: &Session, from: Version, id: i32) -> bool {
	matches!(cx.kind(from, id), Some(Kind::Object(_)))
}

pub(super) fn mob_stand_in(ty: u8, to: Version) -> Option<u8> {
	let (since, with) = match ty {
		100 => (Version::V1_6_1, 90),
		64 => (Version::V1_4_2, 56),
		65 => (Version::V1_4_2, 93),
		66 => (Version::V1_4_2, 61),
		98 => (Version::V1_2_3, 95),
		99 => (Version::V1_2_3, 97),
		_ => return None,
	};
	(to < since).then_some(with)
}

pub(super) fn object_stand_in(ty: i8, to: Version) -> Option<i8> {
	let (since, with) = match ty {
		66 => (Version::V1_4_2, 64),
		75 => (Version::V1_2_3, 61),
		_ => return None,
	};
	(to < since).then_some(with)
}

fn base_entry(living: bool, key: u8, ty: u8, to: Version) -> bool {
	match (key, ty) {
		(0, 0) | (1, 1) => true,
		_ if !living => false,
		(8, 2) => true,
		(9, 0) => to >= Version::V1_4_2,
		(10, 0) => to >= Version::V1_4_5,
		(5, 4) | (6, 0) => to >= Version::V1_5_1,
		_ => false,
	}
}

pub(super) fn keeps(cx: &Session, id: i32, key: u8, ty: u8, to: Version) -> bool {
	let from = to.next().expect("metadata goes down");
	let own = cx.known.entities.get(id, from);
	if own.is_none_or(|own| own.next(from, to) == Some(own)) {
		return true;
	}
	let living = matches!(cx.kind(from, id), Some(Kind::Mob(_)));
	base_entry(living, key, ty, to)
}

pub fn prenetty_collect_1_6_4(
	p: v1_7::play_to_client_packet_collect::Ty,
	cx: &mut Session,
) -> Result<Vec<v1_6_4::play_to_client_packet::Ty>> {
	if object(cx, Version::V1_7, p.collector_entity_id) {
		return Ok(vec![]);
	}
	Ok(vec![v1_6_4::play_to_client_packet::Ty::Collect(
		v1_6_4::play_to_client_packet_collect::Ty {
			collected_entity_id: p.collected_entity_id,
			collector_entity_id: p.collector_entity_id,
		},
	)])
}

pub(super) fn animation_reaches_1_6_4(cx: &Session, id: i32, animation: u8) -> bool {
	match animation {
		1 => !object(cx, Version::V1_7, id),
		3 => player(cx, Version::V1_7, id),
		_ => true,
	}
}

pub(super) fn bed_reaches_1_6_4(cx: &Session, id: i32) -> bool {
	player(cx, Version::V1_7, id)
}

type Client132 = v1_3_2::play_to_client_packet::Ty;

pub fn prenetty_animation_1_3_2(
	p: v1_4_2::play_to_client_packet_animation::Ty,
	cx: &mut Session,
) -> Result<Vec<Client132>> {
	if matches!(p.animation, 1 | 3 | 4) && !player(cx, Version::V1_4_2, p.entity_id) {
		return Ok(vec![]);
	}
	Ok(vec![Client132::Animation(p)])
}

pub fn prenetty_bed_1_3_2(
	p: v1_4_2::play_to_client_packet_bed::Ty,
	cx: &mut Session,
) -> Result<Vec<Client132>> {
	if p.action == 0 && !player(cx, Version::V1_4_2, p.entity_id) {
		return Ok(vec![]);
	}
	Ok(vec![Client132::Bed(p)])
}

pub fn prenetty_collect_1_3_2(
	p: v1_4_2::play_to_client_packet_collect::Ty,
	cx: &mut Session,
) -> Result<Vec<Client132>> {
	if object(cx, Version::V1_4_2, p.collector_entity_id) {
		return Ok(vec![]);
	}
	Ok(vec![Client132::Collect(p)])
}

pub fn prenetty_entity_metadata_1_3_2(
	p: v1_4_2::play_to_client_packet_entity_metadata::Ty,
	cx: &mut Session,
) -> Result<Vec<Client132>> {
	let metadata: Vec<_> = meta_1_3_2(p.metadata)
		.into_iter()
		.filter(|e| keeps(cx, p.entity_id, e.anon.key, e.anon.r#type, Version::V1_3_2))
		.collect();
	if metadata.is_empty() {
		return Ok(vec![]);
	}
	Ok(vec![Client132::EntityMetadata(
		v1_3_2::play_to_client_packet_entity_metadata::Ty {
			entity_id: p.entity_id,
			metadata,
		},
	)])
}

type Client11 = v1_1::play_to_client_packet::Ty;

pub(super) fn meta_1_1(
	cx: &mut Session,
	id: i32,
	metadata: v1_2_3::entity_metadata::Ty,
) -> v1_1::entity_metadata::Ty {
	metadata
		.into_iter()
		.filter(|e| keeps(cx, id, e.anon.key, e.anon.r#type, Version::V1_1))
		.map(|mut e| {
			if let OldMetaItem::V5(stack) = &mut e.value {
				stack.item = older(stack.item, Version::V1_1);
			}
			e
		})
		.collect()
}

pub fn prenetty_entity_metadata_1_1(
	p: v1_2_3::play_to_client_packet_entity_metadata::Ty,
	cx: &mut Session,
) -> Result<Vec<Client11>> {
	let metadata = meta_1_1(cx, p.entity_id, p.metadata);
	if metadata.is_empty() {
		return Ok(vec![]);
	}
	Ok(vec![Client11::EntityMetadata(
		v1_1::play_to_client_packet_entity_metadata::Ty {
			entity_id: p.entity_id,
			metadata,
		},
	)])
}

pub fn prenetty_open_window_1_1(
	mut p: v1_2_3::play_to_client_packet_open_window::Ty,
	_cx: &mut Session,
) -> Result<Vec<Client11>> {
	p.window_title = text::truncate(&p.window_title, 16);
	Ok(vec![Client11::OpenWindow(p)])
}

pub fn prenetty_kick_1_0_1(
	reason: String,
	_cx: &mut Session,
) -> Result<Vec<v1_0_1::play_to_client_packet::Ty>> {
	Ok(vec![v1_0_1::play_to_client_packet::Ty::KickDisconnect(
		text::truncate(&reason, 100),
	)])
}
