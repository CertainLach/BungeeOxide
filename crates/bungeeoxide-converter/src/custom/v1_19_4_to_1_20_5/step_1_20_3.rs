use super::common::{self, ParticleMap, decode, encode, varint};
use super::text;
use crate::Session;
use crate::custom::ids::ItemId;
use crate::generated::convert::{RegistryKey, Version};
use crate::generated::convert::{v1_20_2 as old, v1_20_3 as new};
use crate::pds::convert::{Error, Result};
use bungeeoxide_nbt::{CompoundExt, Tag};

const OLD: Version = Version::V1_20_2;
const NEW: Version = Version::V1_20_3;

type Client = new::play_to_client_packet::Ty;
type ClientOld = old::play_to_client_packet::Ty;
type Config = new::configuration_to_client_packet::Ty;
type ConfigOld = old::configuration_to_client_packet::Ty;

pub fn trails_text_1_20_2_to_1_20_3(v: String, _cx: &mut Session) -> Result<Tag> {
	Ok(text::to_nbt(&v))
}

pub fn trails_text_1_20_3_to_1_20_2(v: Tag, _cx: &mut Session) -> Result<String> {
	Ok(text::from_nbt(&v))
}

fn normalize_book(s: &mut old::slot_true::Ty) {
	let Some(Tag {
		value: bungeeoxide_nbt::Payload::Compound(c),
		..
	}) = &mut s.nbt_data
	else {
		return;
	};
	if RegistryKey::Item.name_of(NEW, s.item_id.0) != Some("written_book") {
		return;
	}
	if let Some(bungeeoxide_nbt::Payload::List(l)) = c.field_mut("pages").as_deref_mut() {
		if let Some(pages) = l.strings_mut() {
			for page in pages.iter_mut() {
				*page = text::from_nbt(&text::to_nbt(page));
			}
		}
	}
}

fn remap_slot(v: old::slot::Ty, from: Version, to: Version) -> old::slot::Ty {
	match v {
		old::slot::Ty::True(mut s) => match RegistryKey::Item.remap_id(from, to, s.item_id.0) {
			Some(id) => {
				s.item_id = ItemId(id);
				if common::later(from, to) {
					normalize_book(&mut s);
				}
				old::slot::Ty::True(s)
			}
			None => old::slot::Ty::False,
		},
		v => v,
	}
}

pub fn trails_slot_1_20_3(
	v: old::slot::Ty,
	from: Version,
	to: Version,
	_cx: &mut Session,
) -> Result<old::slot::Ty> {
	Ok(remap_slot(v, from, to))
}

fn slot_bytes(from: Version, to: Version) -> impl Fn(&[u8]) -> Result<Vec<u8>> {
	move |b: &[u8]| {
		encode(
			&remap_slot(decode(b, |i| old::slot::deserialize(i))?, from, to),
			old::slot::serialize,
		)
	}
}

macro_rules! world_particles {
	($name:ident, $root:ty, $src:ident, $dst:ident, $from:expr_2021, $to:expr_2021) => {
		arm!(
			$name,
			$root,
			WorldParticles,
			$src::play_to_client_packet_world_particles::Ty,
			|p, _cx| {
				let payload = encode(&p.data, $src::particle_data::serialize)?;
				let item = slot_bytes($from, $to);
				let (id, payload) = common::particle(
					&ParticleMap {
						from: $from,
						to: $to,
						item: &item,
					},
					p.particle_id,
					&payload,
				)?;
				$dst::play_to_client_packet_world_particles::Ty {
					particle_id: id,
					long_distance: p.long_distance,
					x: p.x,
					y: p.y,
					z: p.z,
					offset_x: p.offset_x,
					offset_y: p.offset_y,
					offset_z: p.offset_z,
					particle_data: p.particle_data,
					particles: p.particles,
					data: decode(&payload, |i| {
						$dst::particle_data::deserialize(
							i,
							$dst::particle_data::Args { compare_to: &id },
						)
					})?,
				}
			}
		);
	};
}

world_particles!(
	trails_world_particles_1_20_2_to_1_20_3,
	Client,
	old,
	new,
	OLD,
	NEW
);
world_particles!(
	trails_world_particles_1_20_3_to_1_20_2,
	ClientOld,
	new,
	old,
	NEW,
	OLD
);

pub fn trails_explosion_1_20_2_to_1_20_3(
	p: old::play_to_client_packet_explosion::Ty,
	_cx: &mut Session,
) -> Result<Vec<Client>> {
	let mut bytes = encode(&p, old::play_to_client_packet_explosion::serialize)?;
	varint(&mut bytes, 1);
	for name in ["explosion", "explosion_emitter"] {
		varint(
			&mut bytes,
			RegistryKey::ParticleType
				.id_of(NEW, name)
				.ok_or(Error::Dropped)?,
		);
	}
	let sound = new::item_sound_event::Ty {
		sound_name: "minecraft:entity.generic.explode".to_owned(),
		fixed_range: None,
	};
	bytes.extend(encode(&sound, new::item_sound_event::serialize)?);
	Ok(vec![Client::Explosion(decode(&bytes, |i| {
		new::play_to_client_packet_explosion::deserialize(i)
	})?)])
}

pub fn trails_feet_eyes_1_20_2_to_1_20_3(v: String, _cx: &mut Session) -> Result<i32> {
	Ok(match v.as_str() {
		"eyes" => 1,
		"feet" => 0,
		v => v.parse().unwrap_or(0),
	})
}

pub fn trails_scoreboard_score_1_20_2_to_1_20_3(
	p: old::play_to_client_packet_scoreboard_score::Ty,
	_cx: &mut Session,
) -> Result<Vec<Client>> {
	Ok(vec![match p.value {
		old::play_to_client_packet_scoreboard_score_value::Ty::V1 => {
			Client::ResetScore(new::play_to_client_packet_reset_score::Ty {
				entity_name: p.item_name,
				objective_name: Some(p.score_name).filter(|s| !s.is_empty()),
			})
		}
		old::play_to_client_packet_scoreboard_score_value::Ty::Default(_, value) => {
			Client::ScoreboardScore(new::play_to_client_packet_scoreboard_score::Ty {
				item_name: p.item_name,
				score_name: p.score_name,
				value,
				display_name: None,
				styling: new::play_to_client_packet_scoreboard_score_styling::Ty::Default(None),
			})
		}
	}])
}

pub fn trails_scoreboard_score_1_20_3_to_1_20_2(
	p: new::play_to_client_packet_scoreboard_score::Ty,
	_cx: &mut Session,
) -> Result<Vec<ClientOld>> {
	Ok(vec![ClientOld::ScoreboardScore(
		old::play_to_client_packet_scoreboard_score::Ty {
			item_name: p.item_name,
			score_name: p.score_name,
			value: old::play_to_client_packet_scoreboard_score_value::Ty::Default(0, p.value),
		},
	)])
}

pub(super) fn pack_uuid(url: &str) -> u128 {
	let mut h: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
	for b in url.bytes() {
		h ^= b as u128;
		h = h.wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b);
	}
	(h & !(0xf << 76) | (0x3 << 76)) & !(0x3 << 62) | (0x2 << 62)
}

pub fn trails_resource_pack_send_1_20_2_to_1_20_3(
	p: old::play_to_client_packet_resource_pack_send::Ty,
	_cx: &mut Session,
) -> Result<Vec<Client>> {
	Ok(vec![
		Client::RemoveResourcePack(None),
		Client::AddResourcePack(new::play_to_client_packet_add_resource_pack::Ty {
			uuid: pack_uuid(&p.url),
			url: p.url,
			hash: p.hash,
			forced: p.forced,
			prompt_message: p.prompt_message.map(|m| text::to_nbt(&m)),
		}),
	])
}

pub fn trails_add_resource_pack_1_20_3_to_1_20_2(
	p: new::play_to_client_packet_add_resource_pack::Ty,
	cx: &mut Session,
) -> Result<Vec<ClientOld>> {
	common::state(cx).packs.push(p.uuid);
	Ok(vec![ClientOld::ResourcePackSend(
		old::play_to_client_packet_resource_pack_send::Ty {
			url: p.url,
			hash: p.hash,
			forced: p.forced,
			prompt_message: p.prompt_message.map(|m| text::from_nbt(&m)),
		},
	)])
}

pub fn trails_config_resource_pack_send_1_20_2_to_1_20_3(
	p: old::configuration_to_client_packet_resource_pack_send::Ty,
	_cx: &mut Session,
) -> Result<Vec<Config>> {
	Ok(vec![
		Config::RemoveResourcePack(None),
		Config::AddResourcePack(new::configuration_to_client_packet_add_resource_pack::Ty {
			uuid: pack_uuid(&p.url),
			url: p.url,
			hash: p.hash,
			forced: p.forced,
			prompt_message: p.prompt_message.map(|m| text::to_nbt(&m)),
		}),
	])
}

pub fn trails_config_add_resource_pack_1_20_3_to_1_20_2(
	p: new::configuration_to_client_packet_add_resource_pack::Ty,
	cx: &mut Session,
) -> Result<Vec<ConfigOld>> {
	common::state(cx).packs.push(p.uuid);
	Ok(vec![ConfigOld::ResourcePackSend(
		old::configuration_to_client_packet_resource_pack_send::Ty {
			url: p.url,
			hash: p.hash,
			forced: p.forced,
			prompt_message: p.prompt_message.map(|m| text::from_nbt(&m)),
		},
	)])
}

fn pack(cx: &mut Session, result: i32) -> u128 {
	let packs = &mut common::state(cx).packs;
	let uuid = packs.first().copied().unwrap_or(0);
	if result != 3 && !packs.is_empty() {
		packs.remove(0);
	}
	uuid
}

pub fn trails_resource_pack_receive_1_20_2_to_1_20_3(
	result: i32,
	cx: &mut Session,
) -> Result<Vec<new::play_to_server_packet::Ty>> {
	Ok(vec![new::play_to_server_packet::Ty::ResourcePackReceive(
		new::play_to_server_packet_resource_pack_receive::Ty {
			uuid: pack(cx, result),
			result,
		},
	)])
}

pub fn trails_config_resource_pack_receive_1_20_2_to_1_20_3(
	result: i32,
	cx: &mut Session,
) -> Result<Vec<new::configuration_to_server_packet::Ty>> {
	Ok(vec![
		new::configuration_to_server_packet::Ty::ResourcePackReceive(
			new::configuration_to_server_packet_resource_pack_receive::Ty {
				uuid: pack(cx, result),
				result,
			},
		),
	])
}

fn menu(from: Version, to: Version, id: i32) -> Option<i32> {
	match (from, to) {
		(OLD, NEW) => Some(if id >= 7 { id + 1 } else { id }),
		_ => match id {
			7 => None,
			id if id > 7 => Some(id - 1),
			id => Some(id),
		},
	}
}

arm!(
	trails_open_window_1_20_2_to_1_20_3,
	Client,
	OpenWindow,
	old::play_to_client_packet_open_window::Ty,
	|p, _cx| {
		new::play_to_client_packet_open_window::Ty {
			window_id: p.window_id,
			inventory_type: menu(OLD, NEW, p.inventory_type).ok_or(Error::Dropped)?,
			window_title: text::to_nbt(&p.window_title),
		}
	}
);

arm!(
	trails_open_window_1_20_3_to_1_20_2,
	ClientOld,
	OpenWindow,
	new::play_to_client_packet_open_window::Ty,
	|p, _cx| {
		old::play_to_client_packet_open_window::Ty {
			window_id: p.window_id,
			inventory_type: menu(NEW, OLD, p.inventory_type).ok_or(Error::Dropped)?,
			window_title: text::from_nbt(&p.window_title),
		}
	}
);

macro_rules! particles {
	($($name:ident: $a:ident => $b:ident, $from:expr_2021 => $to:expr_2021;)*) => {
		$(
			pub fn $name(v: $a::particle::Ty, _cx: &mut Session) -> Result<$b::particle::Ty> {
				let bytes = encode(&v, $a::particle::serialize)?;
				let (id, payload) = common::read_varint(&bytes)?;
				let item = slot_bytes($from, $to);
				let map = ParticleMap {
					from: $from,
					to: $to,
					item: &item,
				};
				let (id, payload) = common::particle(&map, id, payload)?;
				let mut out = Vec::new();
				varint(&mut out, id);
				out.extend(payload);
				decode(&out, |i| $b::particle::deserialize(i))
			}
		)*
	};
}

particles! {
	trails_particle_1_20_2_to_1_20_3: old => new, OLD => NEW;
	trails_particle_1_20_3_to_1_20_2: new => old, NEW => OLD;
}

pub fn trails_component_1_20_3(v: String, _cx: &mut Session) -> Result<Tag> {
	Ok(text::to_nbt(&v))
}

pub fn trails_component_1_20_2(v: Tag, _cx: &mut Session) -> Result<String> {
	Ok(text::from_nbt(&v))
}
