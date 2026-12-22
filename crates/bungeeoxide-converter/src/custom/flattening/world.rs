use super::blocks::{
	FLAT, OLD, item_earlier, item_later, new_items, packed_of_state, state_earlier, state_later,
	state_of_packed,
};
use super::items::{
	item_down, item_up, legacy_item_name, legacy_of_item, slot_earlier, slot_later,
};
use crate::custom::ids::ItemId;
use crate::generated::convert::{Version, v1_12_2 as a, v1_13 as b};
use crate::pds::convert::{Error, Result};
use crate::registry;
use crate::session::Session;

type Data13 = b::particle_data::Ty;

fn dust(red: f32, green: f32, blue: f32) -> Data13 {
	Data13::V11(b::particle_data_v11::Ty {
		red,
		green,
		blue,
		scale: 1.0,
	})
}

pub(super) fn particle_up(id: i32, args: &[i32]) -> Option<(i32, Data13)> {
	let new = registry::remap_name("particles", OLD, FLAT, u32::try_from(id).ok()?)?;
	let name = registry::names(FLAT, "particles")?.name(new)?;
	let new = new as i32;
	let first = args.first().copied().unwrap_or(0);
	let data = match name {
		"dust" => dust(1.0, 0.0, 0.0),
		"item" => {
			let (item, nbt_data) =
				item_up(first as i16, args.get(1).copied().unwrap_or(0) as i16, None);
			Data13::V27(b::slot::Ty::Default(b::slot_default::Ty {
				item_id: ItemId(item.into()),
				item_count: 1,
				nbt_data,
			}))
		}
		"block" => Data13::V3(state_of_packed(first) as i32),
		"falling_dust" => {
			let first = if first & 4095 == 160 {
				first & !4095 | 95
			} else {
				first
			};
			Data13::V20(state_of_packed(first) as i32)
		}
		_ => Data13::Default(new),
	};
	Some((new, data))
}

pub(super) fn particle_data_down(data: Data13, id: i32) -> Option<(i32, Vec<i32>)> {
	let old = registry::remap_name("particles", FLAT, OLD, u32::try_from(id).ok()?)? as i32;
	Some(match data {
		Data13::V3(state) | Data13::V20(state) => (old, vec![packed_of_state(state.max(0) as u32)]),
		Data13::V27(b::slot::Ty::Default(s)) => {
			let (item, damage, _) = item_down(s.item_id.0 as i16, s.nbt_data);
			(old, vec![item as i32, damage as i32])
		}
		Data13::V27(b::slot::Ty::_1) => (old, vec![0, 0]),
		Data13::V11(_) | Data13::Default(_) => (old, vec![]),
	})
}

fn particle_args<const N: usize>(args: Vec<i32>) -> Result<[i32; N]> {
	args.try_into().map_err(|args: Vec<i32>| {
		Error::Unconvertible(format!("{} particle arguments instead of {N}", args.len()))
	})
}

fn dust_color(speed: f32, offset: f32, red: bool) -> f32 {
	let color = speed * offset;
	if red && color == 0.0 {
		return 1.0;
	}
	((color * 255.0) as i32 & 255) as f32 / 255.0
}

pub fn flattening_world_particles_1_13(
	p: a::play_to_client_packet_world_particles::Ty,
	_cx: &mut Session,
) -> Result<b::play_to_client_packet_world_particles::Ty> {
	use a::play_to_client_packet_world_particles_data::Ty as Old;
	let (id, args) = match &p.data {
		Old::V36(v) => (36, v.to_vec()),
		Old::V37(v) => (37, v.to_vec()),
		Old::V38(v) => (38, v.to_vec()),
		Old::V46(v) => (46, v.to_vec()),
		Old::Default(t) => (*t, vec![]),
	};
	let (particle_id, mut data) = particle_up(id, &args).ok_or(Error::Dropped)?;
	let mut out = b::play_to_client_packet_world_particles::Ty {
		particle_id,
		long_distance: p.long_distance,
		x: p.x,
		y: p.y,
		z: p.z,
		offset_x: p.offset_x,
		offset_y: p.offset_y,
		offset_z: p.offset_z,
		particle_data: p.particle_data,
		particles: p.particles,
		data: Data13::Default(particle_id),
	};
	if matches!(data, Data13::V11(_)) && p.particles == 0 {
		data = dust(
			dust_color(p.particle_data, p.offset_x, true),
			dust_color(p.particle_data, p.offset_y, false),
			dust_color(p.particle_data, p.offset_z, false),
		);
		out.particles = 1;
		out.particle_data = 0.0;
		out.offset_x = 0.0;
		out.offset_y = 0.0;
		out.offset_z = 0.0;
	}
	out.data = data;
	Ok(out)
}

pub fn flattening_world_particles_1_12_2(
	p: b::play_to_client_packet_world_particles::Ty,
	_cx: &mut Session,
) -> Result<a::play_to_client_packet_world_particles::Ty> {
	use a::play_to_client_packet_world_particles_data::Ty as Old;
	let mut out = a::play_to_client_packet_world_particles::Ty {
		long_distance: p.long_distance,
		x: p.x,
		y: p.y,
		z: p.z,
		offset_x: p.offset_x,
		offset_y: p.offset_y,
		offset_z: p.offset_z,
		particle_data: p.particle_data,
		particles: p.particles,
		data: Old::Default(0),
	};
	if let Data13::V11(color) = &p.data {
		out.offset_x = if color.red == 0.0 {
			f32::MIN_POSITIVE
		} else {
			color.red
		};
		out.offset_y = color.green;
		out.offset_z = color.blue;
		out.particle_data = color.scale;
		out.particles = 0;
	}
	let block = matches!(p.data, Data13::V3(_) | Data13::V20(_));
	let (id, args) = particle_data_down(p.data, p.particle_id).ok_or(Error::Dropped)?;
	if block && args.first() == Some(&0) {
		return Err(Error::Dropped);
	}
	out.data = match id {
		36 => Old::V36(particle_args(args)?),
		37 => Old::V37(particle_args(args)?),
		38 => Old::V38(particle_args(args)?),
		46 => Old::V46(particle_args(args)?),
		_ => Old::Default(id),
	};
	Ok(out)
}

fn particle_data(
	data: Data13,
	state: fn(u32) -> u32,
	slot: fn(b::slot::Ty) -> b::slot::Ty,
) -> Data13 {
	match data {
		Data13::V3(s) => Data13::V3(state(s.max(0) as u32) as i32),
		Data13::V20(s) => Data13::V20(state(s.max(0) as u32) as i32),
		Data13::V27(item) => Data13::V27(slot(item)),
		d => d,
	}
}

pub(super) fn particle_data_later(data: Data13) -> Data13 {
	particle_data(data, state_later, slot_later)
}

pub(super) fn particle_data_earlier(data: Data13) -> Data13 {
	particle_data(data, state_earlier, slot_earlier)
}

pub fn flattening_particle_data_1_13_1(data: Data13, _cx: &mut Session) -> Result<Data13> {
	Ok(particle_data_later(data))
}

pub fn flattening_particle_data_1_13(data: Data13, _cx: &mut Session) -> Result<Data13> {
	Ok(particle_data_earlier(data))
}

type Event = b::play_to_client_packet_world_event::Ty;

pub fn flattening_world_event_data_1_13(
	src: &a::play_to_client_packet_world_event::Ty,
	_cx: &mut Session,
) -> Result<i32> {
	Ok(match src.effect_id {
		1010 => item_of_legacy(src.data).first().copied().unwrap_or(0),
		2001 => state_of_packed(src.data) as i32,
		_ => src.data,
	})
}

pub fn flattening_world_event_data_1_12_2(src: &Event, _cx: &mut Session) -> Result<i32> {
	Ok(match src.effect_id {
		1010 => legacy_of_item(src.data.max(0) as u32).map_or(0, |(id, _)| id as i32),
		2001 => packed_of_state(src.data.max(0) as u32),
		_ => src.data,
	})
}

const SMOKE_UP: [i32; 9] = [4, 2, 5, 4, 0, 5, 4, 3, 5];

pub fn flattening_event_data_1_13_1(src: &Event, _cx: &mut Session) -> Result<i32> {
	Ok(match src.effect_id {
		1010 => item_later(src.data).unwrap_or(0),
		2000 => SMOKE_UP.get(src.data.max(0) as usize).copied().unwrap_or(0),
		2001 => state_later(src.data.max(0) as u32) as i32,
		_ => src.data,
	})
}

pub fn flattening_event_data_1_13(src: &Event, _cx: &mut Session) -> Result<i32> {
	Ok(match src.effect_id {
		1010 => item_earlier(src.data).unwrap_or(0),
		2000 => match src.data {
			2 => 1,
			3 => 7,
			4 => 3,
			5 => 5,
			_ => 4,
		},
		2001 => state_earlier(src.data.max(0) as u32) as i32,
		_ => src.data,
	})
}

pub fn flattening_event_location_1_13(src: &Event, _cx: &mut Session) -> Result<b::position::Ty> {
	let mut at = src.location.clone();
	if src.effect_id == 2000 {
		match src.data {
			0 => at.y -= 1,
			1 => at.y += 1,
			_ => {}
		}
	}
	Ok(at)
}

fn sound_up(name: &str) -> String {
	registry::translate("sounds", OLD, FLAT, name).map_or_else(
		|| {
			name.strip_prefix("minecraft:")
				.unwrap_or(name)
				.to_ascii_lowercase()
		},
		str::to_owned,
	)
}

fn sound_down(name: &str) -> String {
	registry::translate("sounds", FLAT, OLD, name)
		.unwrap_or(name.strip_prefix("minecraft:").unwrap_or(name))
		.to_owned()
}

pub(super) fn sound_name_down(name: &str) -> String {
	sound_down(name)
}

pub fn flattening_sound_name_1_13(
	src: &a::play_to_client_packet_named_sound_effect::Ty,
	_cx: &mut Session,
) -> Result<String> {
	Ok(sound_up(&src.sound_name))
}

pub fn flattening_sound_name_1_12_2(
	src: &b::play_to_client_packet_named_sound_effect::Ty,
	_cx: &mut Session,
) -> Result<String> {
	Ok(sound_down(&src.sound_name))
}

pub fn flattening_effect_flags_1_13(
	src: &a::play_to_client_packet_entity_effect::Ty,
	_cx: &mut Session,
) -> Result<i8> {
	Ok(src.hide_particles | 4)
}

pub fn flattening_effect_flags_1_12_2(
	src: &b::play_to_client_packet_entity_effect::Ty,
	_cx: &mut Session,
) -> Result<i8> {
	Ok(src.hide_particles & 3)
}

fn enchantment(
	id: i16,
	from: crate::generated::convert::Version,
	to: crate::generated::convert::Version,
) -> i16 {
	if id < 0 {
		return id;
	}
	registry::remap_name("enchantments", from, to, id as u32).map_or(-1, |n| n as i16)
}

pub fn flattening_window_property_1_13(
	src: &a::play_to_client_packet_craft_progress_bar::Ty,
	_cx: &mut Session,
) -> Result<i16> {
	Ok(match src.property {
		4..=6 => enchantment(src.value, OLD, FLAT),
		_ => src.value,
	})
}

pub fn flattening_window_property_1_12_2(
	src: &b::play_to_client_packet_craft_progress_bar::Ty,
	_cx: &mut Session,
) -> Result<i16> {
	Ok(match src.property {
		4..=6 => enchantment(src.value, FLAT, OLD),
		_ => src.value,
	})
}

const PAINTINGS: [&str; 26] = [
	"Kebab",
	"Aztec",
	"Alban",
	"Aztec2",
	"Bomb",
	"Plant",
	"Wasteland",
	"Pool",
	"Courbet",
	"Sea",
	"Sunset",
	"Creebet",
	"Wanderer",
	"Graham",
	"Match",
	"Bust",
	"Stage",
	"Void",
	"SkullAndRoses",
	"Wither",
	"Fighters",
	"Pointer",
	"Pigscene",
	"BurningSkull",
	"Skeleton",
	"DonkeyKong",
];

pub fn flattening_painting_1_13(
	src: &a::play_to_client_packet_spawn_entity_painting::Ty,
	_cx: &mut Session,
) -> Result<i32> {
	let title = src
		.title
		.strip_prefix("minecraft:")
		.unwrap_or(&src.title)
		.replace('_', "");
	Ok(PAINTINGS
		.iter()
		.position(|p| p.eq_ignore_ascii_case(&title))
		.unwrap_or(0) as i32)
}

pub fn flattening_painting_1_12_2(
	src: &b::play_to_client_packet_spawn_entity_painting::Ty,
	_cx: &mut Session,
) -> Result<String> {
	Ok(PAINTINGS
		.get(src.title.max(0) as usize)
		.copied()
		.unwrap_or("Kebab")
		.to_owned())
}

pub fn flattening_map_icon_1_13(
	v: a::play_to_client_packet_map_icons_items::Ty,
	_cx: &mut Session,
) -> Result<b::play_to_client_packet_map_icons_items::Ty> {
	Ok(b::play_to_client_packet_map_icons_items::Ty {
		r#type: (v.direction_and_type as u8 >> 4) as i32,
		x: v.x,
		z: v.z,
		direction: v.direction_and_type as u8 & 15,
		display_name: None,
	})
}

pub fn flattening_map_icon_1_12_2(
	v: b::play_to_client_packet_map_icons_items::Ty,
	_cx: &mut Session,
) -> Result<a::play_to_client_packet_map_icons_items::Ty> {
	if !(0..=9).contains(&v.r#type) {
		return Err(Error::Dropped);
	}
	Ok(a::play_to_client_packet_map_icons_items::Ty {
		direction_and_type: ((v.r#type as u8) << 4 | (v.direction & 15)) as i8,
		x: v.x,
		z: v.z,
	})
}

pub(super) fn item_of_legacy(id: i32) -> Vec<i32> {
	let names = new_items();
	if id == 383 {
		let mut eggs: Vec<i32> = names
			.names
			.iter()
			.filter(|(_, n)| n.ends_with("_spawn_egg"))
			.map(|(i, _)| *i as i32)
			.collect();
		eggs.sort();
		return eggs;
	}
	let mut out: Vec<i32> = Vec::new();
	for meta in 0..16 {
		if let Some(n) = legacy_item_name(id as u16, meta).and_then(|n| names.id(n)) {
			if !out.contains(&(n as i32)) {
				out.push(n as i32);
			}
		}
	}
	out
}
