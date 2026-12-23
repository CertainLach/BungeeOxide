mod chunk;
mod items;
mod sounds;

use super::v1_7_to_1_8::{parse_uuid, uuid_string};
pub use chunk::*;
pub use sounds::*;

use std::collections::{HashMap, HashSet, VecDeque};

use crate::custom::ids::LegacyItemId;
use crate::custom::v1_21_4_to_26_1::util::recode;
use crate::generated::convert::{
	EntityTypeName, MetadataKey, MetadataOf, RegistryKey, Version, down_v1_8_1_9_metadata,
	down_v1_9_4_1_10_metadata, down_v1_10_1_11_metadata, down_v1_11_1_12_metadata, metadata_name,
	v1_8, v1_9, v1_9_2, v1_9_4, v1_10, v1_11, v1_12, v1_12_1, v1_12_2,
};
use crate::pds::convert::{Result, unconvertible};
use crate::session::{Kind, Session};

type C8 = v1_8::play_to_client_packet::Ty;
type C92 = v1_9_2::play_to_client_packet::Ty;
type C94 = v1_9_4::play_to_client_packet::Ty;
type C10 = v1_10::play_to_client_packet::Ty;
type C11 = v1_11::play_to_client_packet::Ty;
type C121 = v1_12_1::play_to_client_packet::Ty;
type S9 = v1_9::play_to_server_packet::Ty;
type S122 = v1_12_2::play_to_server_packet::Ty;
type Slot = items::Slot;

#[derive(Default)]
struct Player {
	x: f64,
	y: f64,
	z: f64,
	yaw: f32,
	pitch: f32,
}

#[derive(Clone, Copy)]
struct Teleport {
	id: i32,
	at: (f64, f64, f64),
	relative: bool,
}

const RELATIVE_SLACK: f64 = 16.0;
const UNANSWERED: u32 = 60;
const MAX_PASSENGERS: usize = 4096;

impl Teleport {
	fn answered_by(&self, (x, y, z): (f64, f64, f64), look: bool) -> bool {
		let (tx, ty, tz) = self.at;
		if self.relative {
			return look
				&& [tx - x, ty - y, tz - z]
					.iter()
					.all(|d| d.abs() <= RELATIVE_SLACK);
		}
		tx == x && (ty - y).abs() <= 1e-7 && tz == z
	}
}

#[derive(Default)]
struct Using {
	flags: i8,
	hand: bool,
}

#[derive(Default)]
struct Rewind {
	moves: HashMap<i32, [i32; 3]>,
	using: HashMap<i32, Using>,
	horses: HashMap<i32, i8>,
	passengers: HashMap<i32, Vec<i32>>,
	windows: HashMap<u8, String>,
	enchantments: [i16; 3],
	teleports: VecDeque<Teleport>,
	unanswered: u32,
	player: Player,
	swing: bool,
	keep_alive: VecDeque<(i32, i64)>,
}

fn state(cx: &mut Session) -> &mut Rewind {
	cx.state::<Rewind>()
}

pub(super) fn forget(cx: &mut Session, id: i32) {
	let st = state(cx);
	st.horses.remove(&id);
	st.using.remove(&id);
}

fn kind(cx: &mut Session, step: Version, id: i32) -> Kind {
	let kind = match cx.kind(step, id) {
		Some(Kind::Object(_)) if step == Version::V1_9 => cx.kind(Version::V1_8, id),
		kind => kind,
	};
	kind.unwrap_or(Kind::Player)
}

fn fixed(v: f64) -> i32 {
	(v * 32.0).floor() as i32
}

fn remainder(v: f64) -> i32 {
	((v * 4096.0).round() as i64 - (v * 32.0).floor() as i64 * 128) as i32
}

fn tracked(cx: &mut Session, id: i32, x: f64, y: f64, z: f64) {
	state(cx)
		.moves
		.insert(id, [remainder(x), remainder(y), remainder(z)]);
}

fn split_move(cx: &mut Session, id: i32, delta: [i16; 3]) -> Vec<[i8; 3]> {
	let r = state(cx).moves.entry(id).or_default();
	let mut total = [0i32; 3];
	for i in 0..3 {
		let t = r[i] + delta[i] as i32;
		total[i] = t.div_euclid(128);
		r[i] = t.rem_euclid(128);
	}
	if total.iter().all(|t| (-128..=127).contains(t)) {
		return vec![total.map(|t| t as i8)];
	}
	let half = total.map(|t| t / 2);
	vec![
		half.map(|t| t as i8),
		[0, 1, 2].map(|i| (total[i] - half[i]) as i8),
	]
}

fn boat(cx: &mut Session, id: i32) -> bool {
	kind(cx, Version::V1_9, id) == Kind::Object(1)
}

pub fn legacy_slot_step(v: Slot, from: Version, to: Version, _cx: &mut Session) -> Result<Slot> {
	if from < to {
		return Ok(items::up(to, from, v));
	}
	Ok(items::down(to, from, v, |m| mob_back(from, to, m)))
}

fn mob_back(from: Version, to: Version, ty: u32) -> u32 {
	RegistryKey::EntityType.remap(from, to, ty).unwrap_or(ty)
}

type E8 = v1_8::entity_metadata_items::Ty;
type E9 = v1_9::entity_metadata_items::Ty;
type V8 = v1_8::entity_metadata_item::Ty;
type V9 = v1_9::entity_metadata_item::Ty;

const USING: i8 = 0x10;

pub fn legacy_without_using(
	flags: &i8,
	_from: Version,
	_to: Version,
	_cx: &mut Session,
) -> Result<i8> {
	Ok(flags & !USING)
}

pub fn legacy_without_invisible(flags: &i8, _cx: &mut Session) -> Result<i8> {
	Ok(flags & !0x20)
}

pub fn legacy_using_1_9(entries: &[E8], of: &MetadataOf, _cx: &mut Session) -> Result<Vec<E9>> {
	let mut out = Vec::new();
	for e in entries {
		let name = metadata_name(Version::V1_8, of.from, e.anon.key);
		if let (Some(MetadataKey::SharedFlags), V8::Byte(flags)) = (name, &e.value) {
			let hand = V9::Byte((flags & USING != 0) as i8);
			of.push(
				&mut out,
				Version::V1_9,
				MetadataKey::LivingEntityFlags,
				hand,
			);
		}
	}
	Ok(out)
}

pub fn legacy_using_1_8(entries: &[E9], of: &MetadataOf, cx: &mut Session) -> Result<Vec<E8>> {
	let using = state(cx).using.entry(of.key).or_default();
	let mut given = false;
	for e in entries {
		match (metadata_name(Version::V1_9, of.from, e.key), &e.value) {
			(Some(MetadataKey::SharedFlags), V9::Byte(flags)) => using.flags = flags & !USING,
			(Some(MetadataKey::LivingEntityFlags), V9::Byte(hand)) => using.hand = hand & 1 != 0,
			_ => continue,
		}
		given = true;
	}
	let mut out = Vec::new();
	if given {
		let flags = using.flags | if using.hand { USING } else { 0 };
		of.push(
			&mut out,
			Version::V1_8,
			MetadataKey::SharedFlags,
			V8::Byte(flags),
		);
	}
	Ok(out)
}

pub fn legacy_owner_1_9(owner: &String, _cx: &mut Session) -> Result<Option<u128>> {
	Ok(parse_uuid(owner))
}

pub fn legacy_owner_1_8(owner: &Option<u128>, _cx: &mut Session) -> Result<String> {
	Ok(owner.map(uuid_string).unwrap_or_default())
}

pub fn legacy_carried_1_8(state: &i32, _cx: &mut Session) -> Result<i16> {
	Ok(items::state_back(Version::V1_8, *state) as i16)
}

pub fn legacy_display_1_8(state: &i32, _cx: &mut Session) -> Result<i32> {
	Ok(items::state_back(Version::V1_8, *state))
}

const HORSE_LOW: i8 = 0x06;
const HORSE_CHEST: i8 = 0x08;

pub fn legacy_horse_flags_1_11(
	entries: &[E9],
	of: &MetadataOf,
	_cx: &mut Session,
) -> Result<Vec<E9>> {
	let mut out = Vec::new();
	for e in entries {
		let name = metadata_name(Version::V1_10, of.from, e.key);
		if let (Some(MetadataKey::ChestFlags), V9::Byte(flags)) = (name, &e.value) {
			let high = (*flags as u8 >> 1) as i8 & 0x78;
			let chest = V9::Boolean(flags & HORSE_CHEST != 0);
			let flags = V9::Byte(flags & HORSE_LOW | high);
			of.push(&mut out, Version::V1_11, MetadataKey::Flags, flags);
			of.push(&mut out, Version::V1_11, MetadataKey::Chest, chest);
		}
	}
	Ok(out)
}

pub fn legacy_horse_flags_1_10(
	entries: &[E9],
	of: &MetadataOf,
	cx: &mut Session,
) -> Result<Vec<E9>> {
	let shown = state(cx).horses.entry(of.key).or_default();
	let mut given = false;
	for e in entries {
		match (metadata_name(Version::V1_11, of.from, e.key), &e.value) {
			(Some(MetadataKey::Flags), V9::Byte(flags)) => {
				*shown = *shown & HORSE_CHEST | flags & HORSE_LOW | (flags & 0x78) << 1;
			}
			(Some(MetadataKey::Chest), V9::Boolean(chest)) => {
				*shown = *shown & !HORSE_CHEST | if *chest { HORSE_CHEST } else { 0 };
			}
			_ => continue,
		}
		given = true;
	}
	let mut out = Vec::new();
	if given {
		of.push(
			&mut out,
			Version::V1_10,
			MetadataKey::ChestFlags,
			V9::Byte(*shown),
		);
	}
	Ok(out)
}

fn split_1_11(mob: EntityTypeName, entries: &[E9]) -> Option<&'static str> {
	entries.iter().find_map(|e| {
		Some(
			match (
				mob.name(),
				metadata_name(Version::V1_10, mob, e.key)?,
				&e.value,
			) {
				("guardian", MetadataKey::Flags, V9::Byte(flags)) if flags & 4 != 0 => {
					"elder_guardian"
				}
				("horse", MetadataKey::Type, V9::Int(1)) => "donkey",
				("horse", MetadataKey::Type, V9::Int(2)) => "mule",
				("horse", MetadataKey::Type, V9::Int(3)) => "zombie_horse",
				("horse", MetadataKey::Type, V9::Int(4)) => "skeleton_horse",
				("skeleton", MetadataKey::Type, V9::Int(1)) => "wither_skeleton",
				("skeleton", MetadataKey::Type, V9::Int(2)) => "stray",
				("zombie", MetadataKey::ZombieType, V9::Int(1..=5)) => "zombie_villager",
				("zombie", MetadataKey::ZombieType, V9::Int(6)) => "husk",
				_ => return None,
			},
		)
	})
}

pub fn legacy_mob_type_1_11(
	p: &v1_10::play_to_client_packet_spawn_entity_living::Ty,
	cx: &mut Session,
) -> Result<i32> {
	let (old, new) = (Version::V1_10, Version::V1_11);
	let mob = cx.known.entities.get(p.entity_id, old);
	let split = mob.and_then(|mob| split_1_11(mob, &p.metadata));
	let Some(name) = split.and_then(EntityTypeName::of) else {
		return Ok(p.r#type.into());
	};
	cx.known.entities.became(p.entity_id, old, new, name);
	let id = RegistryKey::EntityType.id_of(new, name.name());
	Ok(id.unwrap_or(p.r#type.into()))
}

fn object_back(from: Version, to: Version, ty: i8) -> Option<i8> {
	RegistryKey::Object
		.remap(from, to, u32::from(ty as u8))
		.map(|t| t as i8)
}

pub fn legacy_down_spawn_entity_1_8(
	p: v1_9::play_to_client_packet_spawn_entity::Ty,
	cx: &mut Session,
) -> Result<Vec<C8>> {
	use v1_8::play_to_client_packet_spawn_entity_velocity::Ty as V8;
	let Some(ty) = object_back(Version::V1_9, Version::V1_8, p.r#type) else {
		return Ok(vec![]);
	};
	let ty = ty as u8;
	tracked(cx, p.entity_id, p.x, p.y, p.z);
	let (mut y, mut yaw, mut data) = (fixed(p.y), p.yaw, p.object_data);
	match ty {
		1 => {
			yaw = yaw.wrapping_sub(64);
			y += 6;
		}
		60 if data > 0 => data -= 1,
		70 => data = items::state_back(Version::V1_8, data),
		_ => {}
	}
	let mut out = Vec::with_capacity(2);
	let velocity = if data > 0 {
		V8::Default(data, p.velocity.clone())
	} else {
		if (p.velocity.x, p.velocity.y, p.velocity.z) != (0, 0, 0) {
			out.push(C8::EntityVelocity(
				v1_8::play_to_client_packet_entity_velocity::Ty {
					entity_id: p.entity_id,
					velocity: p.velocity.clone(),
				},
			));
		}
		V8::V0
	};
	out.insert(
		0,
		C8::SpawnEntity(v1_8::play_to_client_packet_spawn_entity::Ty {
			entity_id: p.entity_id,
			r#type: ty as i8,
			x: fixed(p.x),
			y,
			z: fixed(p.z),
			pitch: p.pitch,
			yaw,
			velocity,
		}),
	);
	Ok(out)
}

fn metadata_1_8(id: i32, entries: Vec<E9>, cx: &mut Session) -> Result<Vec<E8>> {
	let of = MetadataOf::new(&cx.known.entities, id, Version::V1_9, Version::V1_8, true);
	down_v1_8_1_9_metadata(entries, of, cx)
}

pub fn legacy_down_spawn_entity_living_1_8(
	p: v1_9::play_to_client_packet_spawn_entity_living::Ty,
	cx: &mut Session,
) -> Result<Vec<C8>> {
	tracked(cx, p.entity_id, p.x, p.y, p.z);
	let metadata = metadata_1_8(p.entity_id, p.metadata, cx)?;
	Ok(vec![C8::SpawnEntityLiving(
		v1_8::play_to_client_packet_spawn_entity_living::Ty {
			entity_id: p.entity_id,
			r#type: mob_back(Version::V1_9, Version::V1_8, p.r#type.into()) as u8,
			x: fixed(p.x),
			y: fixed(p.y),
			z: fixed(p.z),
			yaw: p.yaw,
			pitch: p.pitch,
			head_pitch: p.head_pitch,
			velocity: p.velocity,
			metadata,
		},
	)])
}

pub fn legacy_down_named_entity_spawn_1_8(
	p: v1_9::play_to_client_packet_named_entity_spawn::Ty,
	cx: &mut Session,
) -> Result<Vec<C8>> {
	tracked(cx, p.entity_id, p.x, p.y, p.z);
	let metadata = metadata_1_8(p.entity_id, p.metadata, cx)?;
	Ok(vec![C8::NamedEntitySpawn(
		v1_8::play_to_client_packet_named_entity_spawn::Ty {
			entity_id: p.entity_id,
			player_uuid: p.player_uuid,
			x: fixed(p.x),
			y: fixed(p.y),
			z: fixed(p.z),
			yaw: p.yaw,
			pitch: p.pitch,
			current_item: LegacyItemId(0),
			metadata,
		},
	)])
}

pub fn legacy_down_rel_entity_move_1_8(
	p: v1_9::play_to_client_packet_rel_entity_move::Ty,
	cx: &mut Session,
) -> Result<Vec<C8>> {
	Ok(split_move(cx, p.entity_id, [p.d_x, p.d_y, p.d_z])
		.into_iter()
		.map(|[d_x, d_y, d_z]| {
			C8::RelEntityMove(v1_8::play_to_client_packet_rel_entity_move::Ty {
				entity_id: p.entity_id,
				d_x,
				d_y,
				d_z,
				on_ground: p.on_ground,
			})
		})
		.collect())
}

pub fn legacy_down_entity_move_look_1_8(
	p: v1_9::play_to_client_packet_entity_move_look::Ty,
	cx: &mut Session,
) -> Result<Vec<C8>> {
	let yaw = if boat(cx, p.entity_id) {
		p.yaw.wrapping_sub(64)
	} else {
		p.yaw
	};
	Ok(split_move(cx, p.entity_id, [p.d_x, p.d_y, p.d_z])
		.into_iter()
		.map(|[d_x, d_y, d_z]| {
			C8::EntityMoveLook(v1_8::play_to_client_packet_entity_move_look::Ty {
				entity_id: p.entity_id,
				d_x,
				d_y,
				d_z,
				yaw,
				pitch: p.pitch,
				on_ground: p.on_ground,
			})
		})
		.collect())
}

pub fn legacy_down_entity_look_1_8(
	mut p: v1_9::play_to_client_packet_entity_look::Ty,
	cx: &mut Session,
) -> Result<Vec<C8>> {
	if boat(cx, p.entity_id) {
		p.yaw = p.yaw.wrapping_sub(64);
	}
	Ok(vec![C8::EntityLook(p)])
}

pub fn legacy_down_entity_teleport_1_8(
	p: v1_9::play_to_client_packet_entity_teleport::Ty,
	cx: &mut Session,
) -> Result<Vec<C8>> {
	tracked(cx, p.entity_id, p.x, p.y, p.z);
	let (mut y, mut yaw) = (fixed(p.y), p.yaw);
	if boat(cx, p.entity_id) {
		y += 6;
		yaw = yaw.wrapping_sub(64);
	}
	Ok(vec![C8::EntityTeleport(
		v1_8::play_to_client_packet_entity_teleport::Ty {
			entity_id: p.entity_id,
			x: fixed(p.x),
			y,
			z: fixed(p.z),
			yaw,
			pitch: p.pitch,
			on_ground: p.on_ground,
		},
	)])
}

pub fn legacy_down_entity_destroy_1_8(ids: Vec<i32>, cx: &mut Session) -> Result<Vec<C8>> {
	let st = state(cx);
	for id in &ids {
		st.moves.remove(id);
		st.using.remove(id);
		st.horses.remove(id);
		st.passengers.remove(id);
	}
	Ok(vec![C8::EntityDestroy(ids)])
}

fn link(entity: i32, vehicle: i32) -> C8 {
	C8::AttachEntity(v1_8::play_to_client_packet_attach_entity::Ty {
		entity_id: entity,
		vehicle_id: vehicle,
		leash: false,
	})
}

pub fn legacy_down_set_passengers_1_8(
	p: v1_9::play_to_client_packet_set_passengers::Ty,
	cx: &mut Session,
) -> Result<Vec<C8>> {
	if p.passengers.len() > MAX_PASSENGERS {
		return unconvertible(format!("{} passengers on one entity", p.passengers.len()));
	}
	let vehicles = &mut state(cx).passengers;
	let old = vehicles.remove(&p.entity_id).unwrap_or_default();
	if !p.passengers.is_empty() && vehicles.len() < MAX_PASSENGERS {
		vehicles.insert(p.entity_id, p.passengers.clone());
	}
	let kept: HashSet<i32> = p.passengers.iter().copied().collect();
	let mut out: Vec<C8> = old
		.iter()
		.filter(|o| !kept.contains(o))
		.map(|o| link(*o, -1))
		.collect();
	let mut holder = p.entity_id;
	for passenger in &p.passengers {
		out.push(link(*passenger, holder));
		holder = *passenger;
	}
	Ok(out)
}

pub fn legacy_down_position_1_8(
	p: v1_9::play_to_client_packet_position::Ty,
	cx: &mut Session,
) -> Result<Vec<C8>> {
	let st = state(cx);
	let me = &mut st.player;
	let rel = |bit: i8, v: f64, base: f64| if p.flags & bit != 0 { v + base } else { v };
	(me.x, me.y, me.z) = (rel(1, p.x, me.x), rel(2, p.y, me.y), rel(4, p.z, me.z));
	let relative = p.flags & 7 == 7;
	let pending = Teleport {
		id: p.teleport_id,
		at: (me.x, me.y, me.z),
		relative,
	};
	let (x, y, z) = if relative {
		(p.x, p.y, p.z)
	} else {
		(me.x, me.y, me.z)
	};
	if st.teleports.len() >= 16 {
		st.teleports.pop_front();
	}
	st.teleports.push_back(pending);
	Ok(vec![C8::Position(
		v1_8::play_to_client_packet_position::Ty {
			x,
			y,
			z,
			yaw: p.yaw,
			pitch: p.pitch,
			flags: p.flags & if relative { 0x1f } else { 0x18 },
		},
	)])
}

fn movement(
	cx: &mut Session,
	at: Option<(f64, f64, f64)>,
	look: Option<(f32, f32)>,
	packet: S9,
) -> Vec<S9> {
	let st = state(cx);
	let mut out = Vec::with_capacity(3);
	if std::mem::take(&mut st.swing) {
		out.push(S9::ArmAnimation(0));
	}
	if let Some((x, y, z)) = at {
		match st
			.teleports
			.iter()
			.rposition(|t| t.answered_by((x, y, z), look.is_some()))
		{
			Some(i) => {
				let id = st.teleports[i].id;
				st.teleports.drain(..=i);
				st.unanswered = 0;
				if st.teleports.is_empty() {
					(st.player.x, st.player.y, st.player.z) = (x, y, z);
				}
				out.push(S9::TeleportConfirm(id));
			}
			None if st.teleports.is_empty() => (st.player.x, st.player.y, st.player.z) = (x, y, z),
			None => {
				st.unanswered += 1;
				if st.unanswered > UNANSWERED {
					st.teleports.clear();
					st.unanswered = 0;
					(st.player.x, st.player.y, st.player.z) = (x, y, z);
				}
			}
		}
	}
	if let Some((yaw, pitch)) = look {
		(st.player.yaw, st.player.pitch) = (yaw, pitch);
	}
	out.push(packet);
	out
}

pub fn legacy_up_flying_1_9(on_ground: bool, cx: &mut Session) -> Result<Vec<S9>> {
	Ok(movement(cx, None, None, S9::Flying(on_ground)))
}

pub fn legacy_up_position_1_9(
	p: v1_8::play_to_server_packet_position::Ty,
	cx: &mut Session,
) -> Result<Vec<S9>> {
	let at = Some((p.x, p.y, p.z));
	Ok(movement(cx, at, None, S9::Position(p)))
}

pub fn legacy_up_look_1_9(
	p: v1_8::play_to_server_packet_look::Ty,
	cx: &mut Session,
) -> Result<Vec<S9>> {
	Ok(movement(cx, None, Some((p.yaw, p.pitch)), S9::Look(p)))
}

pub fn legacy_up_position_look_1_9(
	p: v1_8::play_to_server_packet_position_look::Ty,
	cx: &mut Session,
) -> Result<Vec<S9>> {
	let (at, look) = (Some((p.x, p.y, p.z)), Some((p.yaw, p.pitch)));
	Ok(movement(cx, at, look, S9::PositionLook(p)))
}

pub fn legacy_up_arm_animation_1_9(
	_p: v1_8::play_to_server_packet_arm_animation::Ty,
	cx: &mut Session,
) -> Result<Vec<S9>> {
	state(cx).swing = true;
	Ok(vec![])
}

pub fn legacy_plain_text(json: String, _cx: &mut Session) -> Result<String> {
	Ok(super::v1_7_to_1_8::text::to_legacy(&json))
}

fn brewing(cx: &mut Session, window: u8) -> bool {
	state(cx)
		.windows
		.get(&window)
		.is_some_and(|w| w == "minecraft:brewing_stand")
}

pub fn legacy_up_window_click_1_9(
	mut p: v1_8::play_to_server_packet_window_click::Ty,
	cx: &mut Session,
) -> Result<Vec<S9>> {
	if brewing(cx, p.window_id) && p.slot > 3 {
		p.slot += 1;
	}
	p.item = items::up(Version::V1_9, Version::V1_8, p.item);
	Ok(vec![S9::WindowClick(p)])
}

pub fn legacy_close_window(
	window: &mut u8,
	_from: Version,
	_to: Version,
	cx: &mut Session,
) -> Result<()> {
	state(cx).windows.remove(window);
	Ok(())
}

pub fn legacy_down_open_window_1_8(
	p: v1_9::play_to_client_packet_open_window::Ty,
	cx: &mut Session,
) -> Result<Vec<C8>> {
	state(cx)
		.windows
		.insert(p.window_id, p.inventory_type.clone());
	Ok(vec![C8::OpenWindow(p)])
}

fn slot_down_1_8(s: Slot) -> Slot {
	items::down(Version::V1_8, Version::V1_9, s, |m| {
		mob_back(Version::V1_9, Version::V1_8, m)
	})
}

pub fn legacy_down_attributes_1_8(
	mut p: v1_9::play_to_client_packet_entity_update_attributes::Ty,
	cx: &mut Session,
) -> Result<Vec<C8>> {
	let horse = kind(cx, Version::V1_9, p.entity_id) == Kind::Mob(100);
	p.properties.retain(|a| match a.key.as_str() {
		"generic.maxHealth" | "generic.movementSpeed" | "generic.knockbackResistance" => true,
		"horse.jumpStrength" => horse,
		_ => false,
	});
	Ok(vec![C8::UpdateAttributes(recode(
		&p,
		v1_9::play_to_client_packet_entity_update_attributes::serialize,
		v1_8::play_to_client_packet_update_attributes::deserialize,
	)?)])
}

pub fn legacy_down_window_items_1_8(
	p: v1_9::play_to_client_packet_window_items::Ty,
	cx: &mut Session,
) -> Result<Vec<C8>> {
	let mut items = p.items;
	if p.window_id == 0 && items.len() == 46 {
		items.truncate(45);
	} else if brewing(cx, p.window_id) && items.len() > 4 {
		items.remove(4);
	}
	Ok(vec![C8::WindowItems(
		v1_8::play_to_client_packet_window_items::Ty {
			window_id: p.window_id,
			items: items.into_iter().map(slot_down_1_8).collect(),
		},
	)])
}

pub fn legacy_down_set_slot_1_8(
	mut p: v1_9::play_to_client_packet_set_slot::Ty,
	cx: &mut Session,
) -> Result<Vec<C8>> {
	if p.window_id == 0 && p.slot == 45 {
		return Ok(vec![]);
	}
	if brewing(cx, p.window_id as u8) {
		match p.slot {
			4 => return Ok(vec![]),
			s if s > 4 => p.slot -= 1,
			_ => {}
		}
	}
	p.item = slot_down_1_8(p.item);
	Ok(vec![C8::SetSlot(p)])
}

pub fn legacy_down_craft_progress_bar_1_8(
	mut p: v1_9::play_to_client_packet_craft_progress_bar::Ty,
	cx: &mut Session,
) -> Result<Vec<C8>> {
	let st = state(cx);
	if st
		.windows
		.get(&p.window_id)
		.is_some_and(|w| w == "minecraft:enchanting_table")
	{
		match p.property {
			4..=6 => {
				st.enchantments[(p.property - 4) as usize] = p.value;
				return Ok(vec![]);
			}
			7..=9 => {
				p.property -= 3;
				p.value = st.enchantments[(p.property - 4) as usize] & 0xff | p.value << 8;
			}
			_ => {}
		}
	}
	Ok(vec![C8::CraftProgressBar(p)])
}

fn particles_down(
	from: Version,
	target: Version,
	mut p: v1_8::play_to_client_packet_world_particles::Ty,
) -> Option<v1_8::play_to_client_packet_world_particles::Ty> {
	use v1_8::play_to_client_packet_world_particles_data::Ty as D;
	p.data = match p.data {
		D::V36(d) => D::V36(items::item_pair_back(target, d)),
		D::V37(d) => D::V37(d.map(|s| items::state_back(target, s))),
		D::V38(d) => D::V38(d.map(|s| items::state_back(target, s))),
		D::Default(id) => D::Default(RegistryKey::ParticleType.remap_id(from, target, id)?),
	};
	Some(p)
}

pub fn legacy_down_world_particles_1_8(
	p: v1_9::play_to_client_packet_world_particles::Ty,
	_cx: &mut Session,
) -> Result<Vec<C8>> {
	Ok(particles_down(Version::V1_9, Version::V1_8, p)
		.map(C8::WorldParticles)
		.into_iter()
		.collect())
}

fn particles_before_1_10(
	p: v1_10::play_to_client_packet_world_particles::Ty,
) -> Option<v1_8::play_to_client_packet_world_particles::Ty> {
	use v1_8::play_to_client_packet_world_particles_data::Ty as D8;
	use v1_10::play_to_client_packet_world_particles_data::Ty as D10;
	let data = match p.data {
		D10::V36(d) => D8::V36(d),
		D10::V37(d) => D8::V37(d),
		D10::V38(d) => D8::V38(d),
		D10::V46(_) => return None,
		D10::Default(id) => D8::Default(id),
	};
	Some(v1_8::play_to_client_packet_world_particles::Ty {
		long_distance: p.long_distance,
		x: p.x,
		y: p.y,
		z: p.z,
		offset_x: p.offset_x,
		offset_y: p.offset_y,
		offset_z: p.offset_z,
		particle_data: p.particle_data,
		particles: p.particles,
		data,
	})
}

pub fn legacy_down_world_particles_1_9_4(
	p: v1_10::play_to_client_packet_world_particles::Ty,
	_cx: &mut Session,
) -> Result<Vec<C94>> {
	Ok(particles_before_1_10(p)
		.and_then(|p| particles_down(Version::V1_10, Version::V1_9_4, p))
		.map(C94::WorldParticles)
		.into_iter()
		.collect())
}

pub fn legacy_down_world_particles_1_10(
	mut p: v1_11::play_to_client_packet_world_particles::Ty,
	_cx: &mut Session,
) -> Result<Vec<C10>> {
	use v1_10::play_to_client_packet_world_particles_data::Ty as D;
	p.data = match p.data {
		D::V36(d) => D::V36(items::item_pair_back(Version::V1_10, d)),
		D::V37(d) => D::V37(d.map(|s| items::state_back(Version::V1_10, s))),
		D::V38(d) => D::V38(d.map(|s| items::state_back(Version::V1_10, s))),
		D::V46(d) => D::V46(d.map(|s| items::state_back(Version::V1_10, s))),
		D::Default(id) => {
			match RegistryKey::ParticleType.remap_id(Version::V1_11, Version::V1_10, id) {
				Some(id) => D::Default(id),
				None => return Ok(vec![]),
			}
		}
	};
	Ok(vec![C10::WorldParticles(p)])
}

const EFFECTS: [(i32, i32); 37] = [
	(1003, 1002),
	(1005, 1003),
	(1006, 1003),
	(1007, 1003),
	(1008, 1003),
	(1009, 1004),
	(1010, 1005),
	(1011, 1006),
	(1012, 1006),
	(1013, 1006),
	(1014, 1006),
	(1015, 1007),
	(1016, 1008),
	(1017, 1008),
	(1018, 1009),
	(1019, 1010),
	(1020, 1011),
	(1021, 1012),
	(1022, 1012),
	(1023, 1013),
	(1024, 1014),
	(1025, 1015),
	(1026, 1016),
	(1027, 1017),
	(1028, 1018),
	(1029, 1020),
	(1030, 1021),
	(1031, 1022),
	(1032, -1),
	(1033, -1),
	(1034, -1),
	(1035, -1),
	(1036, 1003),
	(1037, 1006),
	(3000, -1),
	(3001, -1),
	(2007, 2002),
];

pub fn legacy_down_world_event_1_8(
	mut p: v1_9::play_to_client_packet_world_event::Ty,
	_cx: &mut Session,
) -> Result<Vec<C8>> {
	p.effect_id = EFFECTS
		.iter()
		.find(|(new, _)| *new == p.effect_id)
		.map_or(p.effect_id, |(_, old)| *old);
	match p.effect_id {
		-1 => return Ok(vec![]),
		2001 => p.data = items::state_back(Version::V1_8, p.data),
		_ => {}
	}
	Ok(vec![C8::WorldEvent(p)])
}

const SPAWNER: u8 = 1;

pub fn legacy_down_tile_entity_data_1_8(
	mut p: v1_9::play_to_client_packet_tile_entity_data::Ty,
	_cx: &mut Session,
) -> Result<Vec<C8>> {
	use bungeeoxide_nbt::{CompoundExt, CompoundVecExt};
	if p.action == SPAWNER {
		if let Some(c) = p.nbt_data.as_mut().and_then(|e| e.value.as_compound_mut()) {
			let name = c
				.compound_mut("SpawnData")
				.and_then(|spawn| Some(spawn.field("id")?.as_str()?.to_owned()));
			let old = name.and_then(|name| {
				let id = RegistryKey::EntityType.wire_id(Version::V1_11, &name)?;
				let id = RegistryKey::EntityType.remap(Version::V1_11, Version::V1_8, id)?;
				RegistryKey::EntityType.wire_name(Version::V1_8, id)
			});
			c.put("EntityId", old.unwrap_or("Pig"));
		}
	}
	Ok(vec![C8::TileEntityData(p)])
}

pub fn legacy_down_tile_entity_data_1_9_2(
	p: v1_9_4::play_to_client_packet_tile_entity_data::Ty,
	_cx: &mut Session,
) -> Result<Vec<C92>> {
	use bungeeoxide_nbt::{CompoundExt, Entry, Payload};
	if p.action != 9 {
		return Ok(vec![C92::TileEntityData(p)]);
	}
	let Some(Entry {
		value: Payload::Compound(c),
		..
	}) = &p.nbt_data
	else {
		return Ok(vec![]);
	};
	let line = |k: &str| match c.field(k) {
		Some(Payload::String(s)) => s.clone(),
		_ => "\"\"".to_owned(),
	};
	Ok(vec![C92::UpdateSign(
		v1_9_2::play_to_client_packet_update_sign::Ty {
			location: p.location.clone(),
			text1: line("Text1"),
			text2: line("Text2"),
			text3: line("Text3"),
			text4: line("Text4"),
		},
	)])
}

pub fn legacy_down_spawn_entity_living_1_9_4(
	mut p: v1_10::play_to_client_packet_spawn_entity_living::Ty,
	cx: &mut Session,
) -> Result<Vec<C94>> {
	let of = MetadataOf::new(
		&cx.known.entities,
		p.entity_id,
		Version::V1_10,
		Version::V1_9_4,
		true,
	);
	p.metadata = down_v1_9_4_1_10_metadata(p.metadata, of, cx)?;
	p.r#type = mob_back(Version::V1_10, Version::V1_9_4, p.r#type.into()) as u8;
	Ok(vec![C94::SpawnEntityLiving(p)])
}

pub fn legacy_down_spawn_entity_1_10(
	mut p: v1_11::play_to_client_packet_spawn_entity::Ty,
	_cx: &mut Session,
) -> Result<Vec<C10>> {
	let Some(ty) = object_back(Version::V1_11, Version::V1_10, p.r#type) else {
		return Ok(vec![]);
	};
	p.r#type = ty;
	Ok(vec![C10::SpawnEntity(p)])
}

pub fn legacy_down_spawn_entity_living_1_10(
	p: v1_11::play_to_client_packet_spawn_entity_living::Ty,
	cx: &mut Session,
) -> Result<Vec<C10>> {
	let new = mob_back(Version::V1_11, Version::V1_10, p.r#type as u32);
	let of = MetadataOf::new(
		&cx.known.entities,
		p.entity_id,
		Version::V1_11,
		Version::V1_10,
		true,
	);
	let metadata = down_v1_10_1_11_metadata(p.metadata, of, cx)?;
	Ok(vec![C10::SpawnEntityLiving(
		v1_10::play_to_client_packet_spawn_entity_living::Ty {
			entity_id: p.entity_id,
			entity_uuid: p.entity_uuid,
			r#type: new as u8,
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

pub fn legacy_down_spawn_entity_living_1_11(
	p: v1_12::play_to_client_packet_spawn_entity_living::Ty,
	cx: &mut Session,
) -> Result<Vec<C11>> {
	let new = mob_back(Version::V1_12, Version::V1_11, p.r#type as u32);
	let of = MetadataOf::new(
		&cx.known.entities,
		p.entity_id,
		Version::V1_12,
		Version::V1_11,
		true,
	);
	let metadata = down_v1_11_1_12_metadata(p.metadata, of, cx)?;
	Ok(vec![C11::SpawnEntityLiving(
		v1_11::play_to_client_packet_spawn_entity_living::Ty {
			entity_id: p.entity_id,
			entity_uuid: p.entity_uuid,
			r#type: new as i32,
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

pub fn legacy_strict_text(json: String, _cx: &mut Session) -> Result<String> {
	let text = json.trim();
	Ok(match text.as_bytes().first() {
		Some(b'{' | b'[') => json,
		Some(b'"') => format!("{{\"text\":{text}}}"),
		_ if matches!(text, "" | "null") => "{\"text\":\"\"}".to_owned(),
		_ => super::v1_7_to_1_8::text::component(text),
	})
}

pub fn legacy_text_component(text: String, _cx: &mut Session) -> Result<String> {
	Ok(super::v1_7_to_1_8::text::component(&text))
}

pub fn legacy_without_keybinds(json: String, cx: &mut Session) -> Result<String> {
	legacy_strict_text(super::v1_7_to_1_8::text::without_keybinds(&json), cx)
}

pub fn legacy_signs_1_11<T>(
	blocks: &mut T,
	_from: Version,
	_to: Version,
	cx: &mut Session,
) -> Result<()>
where
	for<'a> &'a mut T: IntoIterator<Item = &'a mut bungeeoxide_nbt::Entry>,
{
	use bungeeoxide_nbt::Payload;
	for sign in blocks {
		for e in sign.value.as_compound_mut().into_iter().flatten() {
			if let ("Text1" | "Text2" | "Text3" | "Text4", Payload::String(json)) =
				(e.name.as_str(), &mut e.value)
			{
				*json = legacy_strict_text(std::mem::take(json), cx)?;
			}
		}
	}
	Ok(())
}

pub fn legacy_down_keep_alive_1_12_1(id: i64, cx: &mut Session) -> Result<Vec<C121>> {
	let st = state(cx);
	let short = id as i32;
	if st.keep_alive.len() >= 32 {
		st.keep_alive.pop_front();
	}
	st.keep_alive.push_back((short, id));
	Ok(vec![C121::KeepAlive(short)])
}

pub fn legacy_up_keep_alive_1_12_2(id: i32, cx: &mut Session) -> Result<Vec<S122>> {
	let st = state(cx);
	let asked = st.keep_alive.iter().position(|(s, _)| *s == id);
	Ok(asked
		.and_then(|at| st.keep_alive.remove(at))
		.map(|(_, full)| S122::KeepAlive(full))
		.into_iter()
		.collect())
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn relative_moves_keep_sub_pixel_precision() {
		let mut cx = Session::new();
		tracked(&mut cx, 1, 0.0, 0.0, 0.0);
		let mut sum = [0i32; 3];
		for _ in 0..1000 {
			for m in split_move(&mut cx, 1, [100, -100, 4000]) {
				for i in 0..3 {
					sum[i] += m[i] as i32;
				}
			}
		}
		assert_eq!(
			sum,
			[
				(100_000f64 / 128.0).floor() as i32,
				(-100_000f64 / 128.0).floor() as i32,
				4_000_000 / 128
			]
		);
		let big = split_move(&mut cx, 2, [32000, 0, -32000]);
		assert_eq!(big.len(), 2);
		assert_eq!(big.iter().map(|m| m[0] as i32).sum::<i32>(), 250);
	}
}
