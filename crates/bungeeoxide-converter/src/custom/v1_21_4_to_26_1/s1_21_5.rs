use super::items5::{components_down, components_up, slot_down, slot_up, slots_up};
use super::remap;
use super::rules::tags;
use super::shared;
use super::util::{encode, recode};
use super::{hash, text, world};
use crate::Session;
use crate::custom::ids::{BlockState, EntityType, ItemId};
use crate::generated::convert::{RegistryKey, Version, v1_21_4 as a, v1_21_5 as b};
use crate::pds::convert::{Error, Result, unconvertible};
use bungeeoxide_nbt::{Entry, List, ListItems, Payload, Tag};
use std::collections::HashMap;

const OLD: Version = Version::V1_21_4;
const NEW: Version = Version::V1_21_5;

const TAG_RENAMES_UP: &[(&str, &str, &str)] = &[(
	"block",
	"dead_bush_may_place_on",
	"dry_vegetation_may_place_on",
)];
const TAG_RENAMES_DOWN: &[(&str, &str, &str)] = &[(
	"block",
	"dry_vegetation_may_place_on",
	"dead_bush_may_place_on",
)];

tags!(a => b, Version::V1_21_4 => Version::V1_21_5, TAG_RENAMES_UP, { config: late_config_tags_up_1_21_5, play: late_play_tags_up_1_21_5 });
tags!(b => a, Version::V1_21_5 => Version::V1_21_4, TAG_RENAMES_DOWN, { config: late_config_tags_down_1_21_4, play: late_play_tags_down_1_21_4 });

pub fn late_slot_up_1_21_5(v: a::slot::Ty, _cx: &mut Session) -> Result<b::slot::Ty> {
	slot_up(v)
}

#[derive(Default)]
struct Sent {
	slots: HashMap<Vec<u8>, b::slot_default::Ty>,
	bytes: usize,
}

const SENT_SLOTS: usize = 4096;
const SENT_BYTES: usize = 1 << 23;

pub fn late_slot_down_1_21_4(v: b::slot::Ty, cx: &mut Session) -> Result<a::slot::Ty> {
	let down = slot_down(v.clone())?;
	if let (b::slot::Ty::Default(_, original), a::slot::Ty::Default(_, d)) = (v, &down) {
		if original.components.is_empty() && original.remove_components.is_empty() {
			return Ok(down);
		}
		let key = encode(&**d, a::slot_default::serialize)?;
		let sent = cx.state::<Sent>();
		if sent.slots.len() >= SENT_SLOTS || sent.bytes + key.len() > SENT_BYTES {
			*sent = Sent::default();
		}
		sent.bytes += key.len();
		sent.slots.insert(key, *original);
	}
	Ok(down)
}

pub fn late_trade_input1_up_1_21_5(
	v: &a::play_to_client_packet_trade_list_trades_items::Ty,
	_cx: &mut Session,
) -> Result<b::play_to_client_packet_trade_list_trades_items_input_item1::Ty> {
	let i = &v.input_item1;
	Ok(
		b::play_to_client_packet_trade_list_trades_items_input_item1::Ty {
			item_id: ItemId(remap::item(OLD, NEW, i.item_id.0)?),
			item_count: i.item_count,
			components: components_up(i.components.clone())?,
		},
	)
}

pub fn late_trade_input2_up_1_21_5(
	v: &a::play_to_client_packet_trade_list_trades_items::Ty,
	_cx: &mut Session,
) -> Result<Option<b::play_to_client_packet_trade_list_trades_items_input_item2_items::Ty>> {
	v.input_item2
		.as_ref()
		.map(|i| {
			Ok(
				b::play_to_client_packet_trade_list_trades_items_input_item2_items::Ty {
					item_id: ItemId(remap::item(OLD, NEW, i.item_id.0)?),
					item_count: i.item_count,
					components: components_up(i.components.clone())?,
				},
			)
		})
		.transpose()
}

pub fn late_trade_input1_down_1_21_4(
	v: &b::play_to_client_packet_trade_list_trades_items::Ty,
	_cx: &mut Session,
) -> Result<a::play_to_client_packet_trade_list_trades_items_input_item1::Ty> {
	let i = &v.input_item1;
	let components = components_down(i.components.clone())?;
	Ok(
		a::play_to_client_packet_trade_list_trades_items_input_item1::Ty {
			item_id: ItemId(remap::item(NEW, OLD, i.item_id.0)?),
			item_count: i.item_count,
			components,
		},
	)
}

pub fn late_trade_input2_down_1_21_4(
	v: &b::play_to_client_packet_trade_list_trades_items::Ty,
	_cx: &mut Session,
) -> Result<Option<a::play_to_client_packet_trade_list_trades_items_input_item2_items::Ty>> {
	v.input_item2
		.as_ref()
		.map(|i| {
			let components = components_down(i.components.clone())?;
			Ok(
				a::play_to_client_packet_trade_list_trades_items_input_item2_items::Ty {
					item_id: ItemId(remap::item(NEW, OLD, i.item_id.0)?),
					item_count: i.item_count,
					components,
				},
			)
		})
		.transpose()
}

pub fn late_object_data_up_1_21_5(
	v: &a::play_to_client_packet_spawn_entity::Ty,
	cx: &mut Session,
) -> Result<i32> {
	shared::object_data(OLD, NEW, v.entity_id, v.r#type, v.object_data, cx)
}

pub fn late_experience_orb_up_1_21_5(
	p: a::play_to_client_packet_spawn_entity_experience_orb::Ty,
	cx: &mut Session,
) -> Result<Vec<b::play_to_client_packet::Ty>> {
	let r#type = RegistryKey::EntityType
		.id_of(NEW, "experience_orb")
		.unwrap_or(0);
	world::spawned(cx, p.entity_id, NEW, r#type);
	let uuid = 0x7064_7332_0000_4000_8000_0000_0000_0000u128
		| (p.entity_id as u32 as u128)
		| 0x0001_0000_0000u128;
	Ok(vec![b::play_to_client_packet::Ty::SpawnEntity(
		b::play_to_client_packet_spawn_entity::Ty {
			entity_id: p.entity_id,
			object_uuid: uuid,
			r#type: EntityType(r#type),
			x: p.x,
			y: p.y,
			z: p.z,
			pitch: 0,
			yaw: 0,
			head_pitch: 0,
			object_data: p.count as i32,
			velocity: b::vec3i16::Ty { x: 0, y: 0, z: 0 },
		},
	)])
}

const HEIGHTMAPS: &[&str] = &[
	"WORLD_SURFACE_WG",
	"WORLD_SURFACE",
	"OCEAN_FLOOR_WG",
	"OCEAN_FLOOR",
	"MOTION_BLOCKING",
	"MOTION_BLOCKING_NO_LEAVES",
];

pub fn late_heightmap_type_1_21_5(name: &str) -> Option<i32> {
	HEIGHTMAPS.iter().position(|n| *n == name).map(|i| i as i32)
}

pub fn late_heightmap_name_1_21_4(id: i32) -> Option<&'static str> {
	HEIGHTMAPS.get(id as usize).copied()
}

pub fn late_heightmaps_up_1_21_5(
	v: &a::play_to_client_packet_map_chunk::Ty,
	_cx: &mut Session,
) -> Result<Vec<b::play_to_client_packet_map_chunk_heightmaps_items::Ty>> {
	let Payload::Compound(entries) = &v.heightmaps.value else {
		return Ok(Vec::new());
	};
	Ok(entries
		.iter()
		.filter_map(|e| {
			let r#type = late_heightmap_type_1_21_5(&e.name)?;
			match &e.value {
				Payload::LongArray(data) => {
					Some(b::play_to_client_packet_map_chunk_heightmaps_items::Ty {
						r#type,
						data: data.clone(),
					})
				}
				_ => None,
			}
		})
		.collect())
}

pub fn late_heightmaps_down_1_21_4(
	v: &b::play_to_client_packet_map_chunk::Ty,
	_cx: &mut Session,
) -> Result<bungeeoxide_nbt::Tag> {
	Ok(Tag::new(Payload::Compound(
		v.heightmaps
			.iter()
			.filter_map(|h| {
				Some(Entry::new(
					late_heightmap_name_1_21_4(h.r#type)?,
					Payload::LongArray(h.data.clone()),
				))
			})
			.collect(),
	)))
}

fn sign_text(side: &mut Payload) {
	for field in ["messages", "filtered_messages"] {
		if let Some(Payload::List(bungeeoxide_nbt::List {
			items: ListItems::String(lines),
			..
		})) = side.field(field)
		{
			let converted = lines
				.iter()
				.map(|l| match text::from_json(l) {
					Payload::Compound(c) => c,
					_ => Vec::new(),
				})
				.collect();
			side.put(field, List::new(ListItems::Compound(converted)));
		}
	}
}

fn block_entity(tag: Option<bungeeoxide_nbt::Tag>) -> Option<bungeeoxide_nbt::Tag> {
	let mut tag = tag?;
	for side in ["front_text", "back_text"] {
		if let Some(mut s) = tag.value.take(side) {
			sign_text(&mut s);
			tag.value.put(side, s);
		}
	}
	if let Some(Payload::String(name)) = tag.value.field("CustomName").cloned() {
		tag.value.put("CustomName", text::from_json(&name));
	}
	Some(Tag::new(tag.value))
}

pub fn late_chunk_block_entity_up_1_21_5(
	v: &a::chunk_block_entity::Ty,
	_cx: &mut Session,
) -> Result<Option<bungeeoxide_nbt::Tag>> {
	Ok(block_entity(v.nbt_data.clone()))
}

pub fn late_tile_entity_up_1_21_5(
	v: &a::play_to_client_packet_tile_entity_data::Ty,
	_cx: &mut Session,
) -> Result<Option<bungeeoxide_nbt::Tag>> {
	Ok(block_entity(v.nbt_data.clone()))
}

#[derive(Default)]
struct Chat {
	index: i32,
}

pub fn late_login_up_1_21_5(
	p: &a::play_to_client_packet_login::Ty,
	cx: &mut Session,
) -> Result<i32> {
	cx.state::<Chat>().index = 0;
	world::world(cx).player = Some(p.entity_id);
	Ok(p.entity_id)
}

pub fn late_player(entity: &mut i32, _from: Version, _to: Version, cx: &mut Session) -> Result<()> {
	world::world(cx).player = Some(*entity);
	Ok(())
}

pub fn late_chat_index_up_1_21_5(
	_p: &a::play_to_client_packet_player_chat::Ty,
	cx: &mut Session,
) -> Result<i32> {
	let chat = cx.state::<Chat>();
	let index = chat.index;
	chat.index += 1;
	Ok(index)
}

pub fn late_entity_status_up_1_21_5(
	p: a::play_to_client_packet_entity_status::Ty,
	_cx: &mut Session,
) -> Result<Vec<b::play_to_client_packet::Ty>> {
	let (sound, volume) = match p.entity_status {
		29 => ("item.shield.block", 1.0),
		30 => ("item.shield.break", 0.8),
		_ => return Ok(vec![b::play_to_client_packet::Ty::EntityStatus(p)]),
	};
	let Some(id) = RegistryKey::SoundEvent.id_of(NEW, sound) else {
		return Ok(vec![]);
	};
	let seed = (p.entity_id as i64).wrapping_mul(0x5DEECE66D) ^ 0x2545F491;
	Ok(vec![b::play_to_client_packet::Ty::EntitySoundEffect(
		b::play_to_client_packet_entity_sound_effect::Ty {
			sound: b::item_sound_holder::Ty::Id(id),
			sound_category: recode(
				&7,
				crate::pds_native::pds_varint::serialize,
				b::sound_source::deserialize,
			)?,
			entity_id: p.entity_id,
			volume,
			pitch: 0.8 + ((seed >> 8) & 0xff) as f32 / 255.0 * 0.4,
			seed,
		},
	)])
}

pub fn late_text_up_1_21_5(
	v: bungeeoxide_nbt::Tag,
	_cx: &mut Session,
) -> Result<bungeeoxide_nbt::Tag> {
	Ok(text::up(v))
}

pub fn late_text_down_1_21_4(
	v: bungeeoxide_nbt::Tag,
	_cx: &mut Session,
) -> Result<bungeeoxide_nbt::Tag> {
	Ok(text::down(v))
}

pub fn late_open_window_up_1_21_5(
	mut v: a::play_to_client_packet_open_window::Ty,
	cx: &mut Session,
) -> Result<b::play_to_client_packet_open_window::Ty> {
	v.window_title = text::up(v.window_title);
	cx.state::<Inventory>().open = (v.window_id, Vec::new());
	Ok(v)
}

#[derive(Default)]
struct Inventory {
	player: Vec<a::slot::Ty>,
	open: (i32, Vec<a::slot::Ty>),
	cursor: Option<a::slot::Ty>,
}

const CLICKED_SLOTS: usize = 128;

impl Inventory {
	fn window(&self, id: i32) -> &[a::slot::Ty] {
		match id {
			0 => &self.player,
			id if id == self.open.0 => &self.open.1,
			_ => &[],
		}
	}

	fn window_mut(&mut self, id: i32) -> &mut Vec<a::slot::Ty> {
		if id == 0 {
			return &mut self.player;
		}
		if id != self.open.0 {
			self.open = (id, Vec::new());
		}
		&mut self.open.1
	}
}

fn check_click(changed: usize) -> Result<()> {
	match changed <= CLICKED_SLOTS {
		true => Ok(()),
		false => unconvertible(format!("a click that changes {changed} slots")),
	}
}

fn player_slot(index: i32) -> Option<usize> {
	Some(match index {
		0..=8 => index as usize + 36,
		9..=35 => index as usize,
		36..=39 => (44 - index) as usize,
		40 => 45,
		_ => return None,
	})
}

fn track(cx: &mut Session, window: i32, slot: i32, item: a::slot::Ty) {
	let inv = cx.state::<Inventory>();
	if window == -1 && slot == -1 {
		inv.cursor = Some(item);
		return;
	}
	let window = if window == -2 { 0 } else { window };
	let Ok(slot) = usize::try_from(slot) else {
		return;
	};
	let slots = inv.window_mut(window);
	if slot >= slots.len().max(CLICKED_SLOTS) {
		return;
	}
	if slots.len() <= slot {
		slots.resize(slot + 1, a::slot::Ty::V0);
	}
	slots[slot] = item;
}

pub fn late_window_items_up_1_21_5(
	p: &a::play_to_client_packet_window_items::Ty,
	cx: &mut Session,
) -> Result<Vec<b::slot::Ty>> {
	let inv = cx.state::<Inventory>();
	*inv.window_mut(p.window_id) = p.items.clone();
	inv.cursor = Some(p.carried_item.clone());
	slots_up(p.items.clone())
}

pub fn late_set_slot_up_1_21_5(
	p: &a::play_to_client_packet_set_slot::Ty,
	cx: &mut Session,
) -> Result<b::slot::Ty> {
	track(cx, p.window_id, p.slot as i32, p.item.clone());
	slot_up(p.item.clone())
}

pub fn late_player_inventory_up_1_21_5(
	p: &a::play_to_client_packet_set_player_inventory::Ty,
	cx: &mut Session,
) -> Result<b::slot::Ty> {
	if let Some(slot) = player_slot(p.slot_id) {
		track(cx, 0, slot as i32, p.contents.clone());
	}
	slot_up(p.contents.clone())
}

pub fn late_cursor_up_1_21_5(
	v: a::slot::Ty,
	cx: &mut Session,
) -> Result<Vec<b::play_to_client_packet::Ty>> {
	cx.state::<Inventory>().cursor = Some(v.clone());
	Ok(vec![b::play_to_client_packet::Ty::SetCursorItem(slot_up(
		v,
	)?)])
}

fn item_of(s: &a::slot::Ty) -> Option<i32> {
	match s {
		a::slot::Ty::Default(_, d) => Some(d.item_id.0),
		a::slot::Ty::V0 => None,
	}
}

fn component_types(s: &a::slot::Ty) -> Vec<i32> {
	let Ok(b::slot::Ty::Default(_, d)) = slot_up(s.clone()) else {
		return Vec::new();
	};
	let mut types: Vec<i32> = d
		.components
		.iter()
		.map(b::slot_component::virtual_tag)
		.collect();
	types.sort();
	types
}

fn recover(inv: &Inventory, window: i32, slot: i16, h: &Option<b::hashed_slot::Ty>) -> a::slot::Ty {
	let Some(h) = h else { return a::slot::Ty::V0 };
	let id = remap::item(NEW, OLD, h.item_id.0).unwrap_or(0);
	let mut wanted: Vec<i32> = h
		.components
		.iter()
		.map(|c| b::slot_component_type::virtual_tag(&c.r#type))
		.collect();
	wanted.sort();
	let window_slots = inv.window(window);
	let mut candidates: Vec<&a::slot::Ty> = Vec::new();
	if let Some(s) = usize::try_from(slot).ok().and_then(|s| window_slots.get(s)) {
		candidates.push(s);
	}
	candidates.extend(inv.cursor.iter());
	candidates.extend(window_slots);
	if window != 0 {
		candidates.extend(&inv.player);
	}
	let same: Vec<&a::slot::Ty> = candidates
		.into_iter()
		.filter(|s| item_of(s) == Some(id))
		.collect();
	let best = same
		.iter()
		.find(|s| component_types(s) == wanted)
		.or(same.first());
	match best {
		Some(a::slot::Ty::Default(_, d)) => a::slot::Ty::Default(h.item_count, d.clone()),
		_ => a::slot::Ty::Default(
			h.item_count,
			Box::new(a::slot_default::Ty {
				item_id: ItemId(id),
				components: Vec::new(),
				remove_components: Vec::new(),
			}),
		),
	}
}

pub fn late_window_click_down_1_21_4(
	p: b::play_to_server_packet_window_click::Ty,
	cx: &mut Session,
) -> Result<a::play_to_server_packet_window_click::Ty> {
	check_click(p.changed_slots.len())?;
	let inv = cx.state::<Inventory>();
	let changed: Vec<(i16, a::slot::Ty)> = p
		.changed_slots
		.iter()
		.map(|c| (c.location, recover(inv, p.window_id, c.location, &c.item)))
		.collect();
	let cursor = recover(inv, p.window_id, -1, &p.cursor_item);
	for (slot, item) in &changed {
		track(cx, p.window_id, *slot as i32, item.clone());
	}
	cx.state::<Inventory>().cursor = Some(cursor.clone());
	Ok(a::play_to_server_packet_window_click::Ty {
		window_id: p.window_id,
		state_id: p.state_id,
		slot: p.slot,
		mouse_button: p.mouse_button,
		mode: p.mode,
		changed_slots: changed
			.into_iter()
			.map(
				|(location, item)| a::play_to_server_packet_window_click_changed_slots_items::Ty {
					location,
					item,
				},
			)
			.collect(),
		cursor_item: cursor,
	})
}

pub fn late_creative_slot_down_1_21_4(
	p: &b::play_to_server_packet_set_creative_slot::Ty,
	cx: &mut Session,
) -> Result<a::slot::Ty> {
	let item = slot_down(super::slots::late_to_slot_1_21_5(p.item.clone())?)?;
	track(cx, 0, p.slot as i32, item.clone());
	Ok(item)
}

pub fn late_creative_slot_up_1_21_5(
	p: &a::play_to_server_packet_set_creative_slot::Ty,
	_cx: &mut Session,
) -> Result<b::untrusted_slot::Ty> {
	super::slots::late_to_untrusted_1_21_5(slot_up(p.item.clone())?)
}

const ADDED: &[(&str, &[&str])] = &[
	("frog_variant", FROGS),
	("cat_variant", CATS),
	("pig_variant", &[]),
	("cow_variant", &[]),
	("chicken_variant", &[]),
	("wolf_sound_variant", &[]),
];

#[derive(Default)]
struct Registries {
	seen: Vec<String>,
}

const REMOVED_TRIM_FIELDS: &[(&str, &str)] = &[
	("trim_material", "ingredient"),
	("trim_pattern", "template_item"),
];

pub fn late_registry_data_up_1_21_5(
	mut p: a::configuration_to_client_packet_registry_data::Ty,
	cx: &mut Session,
) -> Result<Vec<b::configuration_to_client_packet::Ty>> {
	shared::learn(Version::V1_21_4, &p, cx);
	cx.state::<Registries>()
		.seen
		.push(p.id.strip_prefix("minecraft:").unwrap_or(&p.id).to_owned());
	shared::registry_entries(&mut p, "wolf_variant", |_, e| {
		let mut assets = Payload::Compound(vec![]);
		for (old, new) in [
			("wild_texture", "wild"),
			("tame_texture", "tame"),
			("angry_texture", "angry"),
		] {
			if let Some(v) = e.take(old) {
				assets.put(new, v);
			}
		}
		e.take("biomes");
		e.put("assets", assets);
	});
	for (registry, field) in REMOVED_TRIM_FIELDS {
		shared::registry_entries(&mut p, registry, |_, e| {
			e.take(field);
		});
	}
	for (registry, field) in [
		("trim_material", "description"),
		("trim_pattern", "description"),
		("enchantment", "description"),
		("jukebox_song", "description"),
		("instrument", "description"),
	] {
		shared::registry_entries(&mut p, registry, |_, e| {
			if let Some(d) = e.take(field) {
				e.put(field, text::payload(d));
			}
		});
	}
	Ok(vec![b::configuration_to_client_packet::Ty::RegistryData(p)])
}

pub fn late_finish_configuration_up_1_21_5(
	p: a::configuration_to_client_packet_finish_configuration::Ty,
	cx: &mut Session,
) -> Result<Vec<b::configuration_to_client_packet::Ty>> {
	let seen = std::mem::take(&mut cx.state::<Registries>().seen);
	let mut out = Vec::new();
	for (id, order) in ADDED {
		if seen.iter().any(|s| s == id) {
			continue;
		}
		let mut entries = super::registries::vanilla(NEW, &format!("minecraft:{id}"))?;
		entries.sort_by_key(|(key, _)| {
			let name = key.strip_prefix("minecraft:").unwrap_or(key);
			order.iter().position(|n| *n == name)
		});
		let p = shared::registry(id, entries);
		shared::learn(NEW, &p, cx);
		out.push(b::configuration_to_client_packet::Ty::RegistryData(p));
	}
	out.push(b::configuration_to_client_packet::Ty::FinishConfiguration(
		p,
	));
	Ok(out)
}

const HORSES: &[&str] = &[
	"horse",
	"donkey",
	"mule",
	"llama",
	"trader_llama",
	"camel",
	"skeleton_horse",
	"zombie_horse",
];
const MINECARTS: &[&str] = &[
	"minecart",
	"chest_minecart",
	"hopper_minecart",
	"furnace_minecart",
	"tnt_minecart",
	"spawner_minecart",
	"command_block_minecart",
];

fn particle_up(p: a::particle::Ty) -> Result<b::particle::Ty> {
	use a::particle::Ty as A;
	use b::particle::Ty as B;
	let state = |s: BlockState| remap::state(OLD, NEW, s.0).map(BlockState);
	Ok(match p {
		A::Block(s) => B::Block(state(s)?),
		A::BlockMarker(s) => B::BlockMarker(state(s)?),
		A::FallingDust(s) => B::FallingDust(state(s)?),
		A::DustPillar(s) => B::DustPillar(state(s)?),
		A::BlockCrumble(s) => B::BlockCrumble(state(s)?),
		A::Item(s) => B::Item(slot_up(s)?),
		other => super::util::retag(
			RegistryKey::ParticleType.remap_id(OLD, NEW, a::particle::virtual_tag(&other)),
			&other,
			a::particle::serialize,
			b::particle::deserialize,
		)?
		.ok_or(Error::Dropped)?,
	})
}

fn value_up(v: a::entity_metadata_entry_value::Ty) -> Result<b::entity_metadata_entry_value::Ty> {
	use a::entity_metadata_entry_value::Ty as A;
	use b::entity_metadata_entry_value::Ty as B;
	Ok(match v {
		A::Byte(x) => B::Byte(x),
		A::Int(x) => B::Int(x),
		A::Long(x) => B::Long(x),
		A::Float(x) => B::Float(x),
		A::String(x) => B::String(x),
		A::Component(x) => B::Component(text::up(x)),
		A::OptionalComponent(x) => B::OptionalComponent(x.map(text::up)),
		A::ItemStack(x) => B::ItemStack(slot_up(x)?),
		A::Boolean(x) => B::Boolean(x),
		A::Rotations(x) => B::Rotations(b::entity_metadata_entry_value_rotations::Ty {
			pitch: x.pitch,
			yaw: x.yaw,
			roll: x.roll,
		}),
		A::BlockPos(x) => B::BlockPos(x),
		A::OptionalBlockPos(x) => B::OptionalBlockPos(x),
		A::Direction(x) => B::Direction(x),
		A::OptionalUuid(x) => B::OptionalUuid(x),
		A::BlockState(x) => B::BlockState(BlockState(remap::state(OLD, NEW, x.0)?)),
		A::OptionalBlockState(x) => B::OptionalBlockState(BlockState(remap::state(OLD, NEW, x.0)?)),
		A::CompoundTag(x) => B::CompoundTag(x),
		A::Particle(x) => B::Particle(particle_up(x)?),
		A::Particles(x) => B::Particles(x.into_iter().map(particle_up).collect::<Result<_>>()?),
		A::VillagerData(x) => B::VillagerData(b::entity_metadata_entry_value_villager_data::Ty {
			villager_type: x.villager_type,
			villager_profession: x.villager_profession,
			level: x.level,
		}),
		A::OptionalUnsignedInt(x) => B::OptionalUnsignedInt(x),
		A::Pose(x) => B::Pose(x),
		A::CatVariant(x) => B::CatVariant(x),
		A::WolfVariant(x) => B::WolfVariant(match x {
			a::entity_metadata_entry_value_wolf_variant::Ty::Id(id) => id,
			a::entity_metadata_entry_value_wolf_variant::Ty::Inline(_) => 0,
		}),
		A::FrogVariant(x) => B::FrogVariant(x),
		A::OptionalGlobalPos(None) => B::OptionalGlobalPos(None),
		A::OptionalGlobalPos(Some(_)) => return Err(Error::Dropped),
		A::PaintingVariant(x) => B::PaintingVariant(recode(
			&x,
			a::entity_metadata_entry_value_painting_variant::serialize,
			b::entity_metadata_entry_value_painting_variant::deserialize,
		)?),
		A::SnifferState(x) => B::SnifferState(x),
		A::ArmadilloState(x) => B::ArmadilloState(x),
		A::Vector3(x) => B::Vector3(x),
		A::Quaternion(x) => B::Quaternion(x),
		A::Default(..) => return Err(Error::Dropped),
	})
}

fn saddle(entity: i32, on: bool) -> b::play_to_client_packet::Ty {
	let item = match RegistryKey::Item.id_of(NEW, "saddle") {
		Some(id) if on => b::slot::Ty::Default(
			1,
			Box::new(b::slot_default::Ty {
				item_id: ItemId(id),
				components: Vec::new(),
				remove_components: Vec::new(),
			}),
		),
		_ => b::slot::Ty::V0,
	};
	b::play_to_client_packet::Ty::EntityEquipment(b::play_to_client_packet_entity_equipment::Ty {
		entity_id: entity,
		equipments: vec![
			b::play_to_client_packet_entity_equipment_equipments_items::Ty { slot: 7, item },
		],
	})
}

pub fn late_metadata_up_1_21_5(
	p: a::play_to_client_packet_entity_metadata::Ty,
	cx: &mut Session,
) -> Result<Vec<b::play_to_client_packet::Ty>> {
	let kind = world::kind(cx, OLD, p.entity_id).unwrap_or_default();
	let kind = kind.as_str();
	let mut extra = Vec::new();
	let mut out = Vec::new();
	for e in p.metadata {
		use a::entity_metadata_entry_value::Ty as A;
		let mut key = e.key;
		let value = match (kind, key, e.value) {
			(k, 11, A::Int(state)) if MINECARTS.contains(&k) => {
				match remap::state(OLD, NEW, state)? {
					0 => continue,
					s => b::entity_metadata_entry_value::Ty::OptionalBlockState(BlockState(s)),
				}
			}
			(k, 13, _) if MINECARTS.contains(&k) => continue,
			(k, 14 | 15, v) if MINECARTS.contains(&k) => {
				key -= 1;
				value_up(v)?
			}
			("mooshroom", 17, A::String(s)) => {
				b::entity_metadata_entry_value::Ty::Int(if s == "red" { 0 } else { 1 })
			}
			("pig", 17, A::Boolean(on)) | ("strider", 19, A::Boolean(on)) => {
				extra.push(saddle(p.entity_id, on));
				continue;
			}
			("pig", 18, v) => {
				key = 17;
				value_up(v)?
			}
			(k, 17, A::Byte(flags)) if HORSES.contains(&k) => {
				extra.push(saddle(p.entity_id, flags & 0x04 != 0));
				b::entity_metadata_entry_value::Ty::Byte(flags)
			}
			("dolphin", 17, _) => continue,
			("dolphin", 18 | 19, v) => {
				key -= 1;
				value_up(v)?
			}
			("turtle", 17 | 20 | 21 | 22, _) => continue,
			("turtle", 18 | 19, v) => {
				key -= 1;
				value_up(v)?
			}
			(_, _, v) => match value_up(v) {
				Ok(v) => v,
				Err(Error::Dropped) => continue,
				Err(e) => return Err(e),
			},
		};
		out.push(b::entity_metadata_entry::Ty { key, value });
	}
	let mut packets = vec![b::play_to_client_packet::Ty::EntityMetadata(
		b::play_to_client_packet_entity_metadata::Ty {
			entity_id: p.entity_id,
			metadata: out,
		},
	)];
	packets.extend(extra);
	Ok(packets)
}

fn hashed(s: &a::slot::Ty, cx: &mut Session) -> Result<Option<b::hashed_slot::Ty>> {
	let a::slot::Ty::Default(count, d) = s else {
		return Ok(None);
	};
	let key = encode(&**d, a::slot_default::serialize)?;
	let slot = match cx.state::<Sent>().slots.get(&key) {
		Some(original) => b::slot::Ty::Default(*count, Box::new(original.clone())),
		None => slot_up(s.clone())?,
	};
	Ok(hash::slot(&slot, &cx.registries))
}

pub fn late_window_click_up_1_21_5(
	p: a::play_to_server_packet_window_click::Ty,
	cx: &mut Session,
) -> Result<b::play_to_server_packet_window_click::Ty> {
	check_click(p.changed_slots.len())?;
	let mut changed_slots = Vec::with_capacity(p.changed_slots.len());
	for c in &p.changed_slots {
		changed_slots.push(
			b::play_to_server_packet_window_click_changed_slots_items::Ty {
				location: c.location,
				item: hashed(&c.item, cx)?,
			},
		);
	}
	Ok(b::play_to_server_packet_window_click::Ty {
		window_id: p.window_id,
		state_id: p.state_id,
		slot: p.slot,
		mouse_button: p.mouse_button,
		mode: p.mode,
		changed_slots,
		cursor_item: hashed(&p.cursor_item, cx)?,
	})
}

const NEW_REGISTRIES: &[&str] = &[
	"pig_variant",
	"cow_variant",
	"frog_variant",
	"cat_variant",
	"chicken_variant",
	"wolf_sound_variant",
	"test_environment",
	"test_instance",
];

const TEXT_FIELDS: &[(&str, &str)] = &[
	("trim_material", "description"),
	("trim_pattern", "description"),
	("enchantment", "description"),
	("jukebox_song", "description"),
	("instrument", "description"),
	("painting_variant", "title"),
	("painting_variant", "author"),
];

pub fn late_registry_data_down_1_21_4(
	mut p: b::configuration_to_client_packet_registry_data::Ty,
	cx: &mut Session,
) -> Result<Vec<a::configuration_to_client_packet::Ty>> {
	shared::learn(Version::V1_21_5, &p, cx);
	shared::registry_sounds(Version::V1_21_5, Version::V1_21_4, &mut p);
	let id = p.id.strip_prefix("minecraft:").unwrap_or(&p.id).to_owned();
	if NEW_REGISTRIES.contains(&id.as_str()) {
		return Ok(Vec::new());
	}
	shared::registry_entries(&mut p, "wolf_variant", |_, e| {
		if let Some(assets) = e.take("assets") {
			for (new, old) in [
				("wild", "wild_texture"),
				("tame", "tame_texture"),
				("angry", "angry_texture"),
			] {
				if let Some(v) = assets.field(new) {
					e.put(old, v.clone());
				}
			}
		}
		e.take("spawn_conditions");
		e.put("biomes", List::new(ListItems::String(Vec::new())));
	});
	for (registry, field) in REMOVED_TRIM_FIELDS {
		shared::registry_entries(&mut p, registry, |key, e| {
			if e.field(field).is_none() {
				let item = shared::vanilla_entry(Version::V1_21_4, registry, key)
					.and_then(|v| v.field(field).cloned())
					.unwrap_or_else(|| Payload::from("minecraft:stone"));
				e.put(field, item);
			}
		});
	}
	shared::registry_entries(&mut p, "worldgen/biome", |_, e| {
		if let Some(effects) = e.field_mut("effects") {
			effects.take("dry_foliage_color");
		}
	});
	shared::registry_entries(&mut p, "enchantment", |_, e| {
		if let Some(Payload::List(bungeeoxide_nbt::List {
			items: ListItems::String(slots),
			..
		})) = e.take("slots")
		{
			e.put(
				"slots",
				List::new(ListItems::String(
					slots.into_iter().filter(|s| s != "saddle").collect(),
				)),
			);
		}
	});
	for (registry, field) in TEXT_FIELDS {
		shared::registry_entries(&mut p, registry, |_, e| {
			if let Some(d) = e.take(field) {
				e.put(field, text::payload_down(d));
			}
		});
	}
	Ok(vec![a::configuration_to_client_packet::Ty::RegistryData(p)])
}

const CATS: &[&str] = &[
	"tabby",
	"black",
	"red",
	"siamese",
	"british_shorthair",
	"calico",
	"persian",
	"ragdoll",
	"white",
	"jellie",
	"all_black",
];
const FROGS: &[&str] = &["temperate", "warm", "cold"];

fn static_variant(cx: &mut Session, registry: &str, names: &[&str], id: i32, fallback: i32) -> i32 {
	cx.registries
		.name(NEW, registry, id)
		.and_then(|k| names.iter().position(|n| *n == k))
		.map_or(fallback, |i| i as i32)
}

fn particle_down(p: b::particle::Ty) -> Result<a::particle::Ty> {
	use a::particle::Ty as A;
	use b::particle::Ty as B;
	let state = |s: BlockState| remap::state(NEW, OLD, s.0).map(BlockState);
	Ok(match p {
		B::Block(s) => A::Block(state(s)?),
		B::BlockMarker(s) => A::BlockMarker(state(s)?),
		B::FallingDust(s) => A::FallingDust(state(s)?),
		B::DustPillar(s) => A::DustPillar(state(s)?),
		B::BlockCrumble(s) => A::BlockCrumble(state(s)?),
		B::Item(s) => A::Item(slot_down(s)?),
		other => super::util::retag(
			RegistryKey::ParticleType.remap_id(NEW, OLD, b::particle::virtual_tag(&other)),
			&other,
			b::particle::serialize,
			a::particle::deserialize,
		)?
		.ok_or(Error::Dropped)?,
	})
}

fn value_down(
	v: b::entity_metadata_entry_value::Ty,
	cx: &mut Session,
) -> Result<a::entity_metadata_entry_value::Ty> {
	use a::entity_metadata_entry_value::Ty as A;
	use b::entity_metadata_entry_value::Ty as B;
	Ok(match v {
		B::Byte(x) => A::Byte(x),
		B::Int(x) => A::Int(x),
		B::Long(x) => A::Long(x),
		B::Float(x) => A::Float(x),
		B::String(x) => A::String(x),
		B::Component(x) => A::Component(text::down(x)),
		B::OptionalComponent(x) => A::OptionalComponent(x.map(text::down)),
		B::ItemStack(x) => A::ItemStack(slot_down(x)?),
		B::Boolean(x) => A::Boolean(x),
		B::Rotations(x) => A::Rotations(a::entity_metadata_entry_value_rotations::Ty {
			pitch: x.pitch,
			yaw: x.yaw,
			roll: x.roll,
		}),
		B::BlockPos(x) => A::BlockPos(x),
		B::OptionalBlockPos(x) => A::OptionalBlockPos(x),
		B::Direction(x) => A::Direction(x),
		B::OptionalUuid(x) => A::OptionalUuid(x),
		B::BlockState(x) => A::BlockState(BlockState(remap::state(NEW, OLD, x.0)?)),
		B::OptionalBlockState(x) => A::OptionalBlockState(BlockState(remap::state(NEW, OLD, x.0)?)),
		B::CompoundTag(x) => A::CompoundTag(x),
		B::Particle(x) => A::Particle(particle_down(x)?),
		B::Particles(x) => A::Particles(
			x.into_iter()
				.filter_map(|p| particle_down(p).ok())
				.collect(),
		),
		B::VillagerData(x) => A::VillagerData(a::entity_metadata_entry_value_villager_data::Ty {
			villager_type: x.villager_type,
			villager_profession: x.villager_profession,
			level: x.level,
		}),
		B::OptionalUnsignedInt(x) => A::OptionalUnsignedInt(x),
		B::Pose(x) => A::Pose(x),
		B::CatVariant(x) => A::CatVariant(static_variant(cx, "cat_variant", CATS, x, 1)),
		B::FrogVariant(x) => A::FrogVariant(static_variant(cx, "frog_variant", FROGS, x, 0)),
		B::WolfVariant(x) => A::WolfVariant(a::entity_metadata_entry_value_wolf_variant::Ty::Id(x)),
		B::OptionalGlobalPos(None) => A::OptionalGlobalPos(None),
		B::PaintingVariant(x) => A::PaintingVariant(recode(
			&x,
			b::entity_metadata_entry_value_painting_variant::serialize,
			a::entity_metadata_entry_value_painting_variant::deserialize,
		)?),
		B::SnifferState(x) => A::SnifferState(x),
		B::ArmadilloState(x) => A::ArmadilloState(x),
		B::Vector3(x) => A::Vector3(x),
		B::Quaternion(x) => A::Quaternion(x),
		B::OptionalGlobalPos(Some(_))
		| B::CowVariant(_)
		| B::WolfSoundVariant(_)
		| B::PigVariant(_)
		| B::ChickenVariant(_)
		| B::Default(..) => {
			return Err(Error::Dropped);
		}
	})
}

#[derive(Default)]
struct Horses(HashMap<i32, (i8, bool)>);

pub(super) fn forget(cx: &mut Session, id: i32) {
	cx.state::<Horses>().0.remove(&id);
}

fn entry(key: u8, value: a::entity_metadata_entry_value::Ty) -> a::entity_metadata_entry::Ty {
	a::entity_metadata_entry::Ty { key, value }
}

pub fn late_metadata_down_1_21_4(
	p: b::play_to_client_packet_entity_metadata::Ty,
	cx: &mut Session,
) -> Result<Vec<a::play_to_client_packet::Ty>> {
	use a::entity_metadata_entry_value::Ty as A;
	use b::entity_metadata_entry_value::Ty as B;
	let kind = world::kind(cx, NEW, p.entity_id).unwrap_or_default();
	let kind = kind.as_str();
	let mut out = Vec::new();
	for e in p.metadata {
		let mut key = e.key;
		let v = match (kind, key, e.value) {
			(k, 11, B::OptionalBlockState(BlockState(s))) if MINECARTS.contains(&k) => {
				if s != 0 {
					out.push(entry(11, A::Int(remap::state(NEW, OLD, s)?)));
					out.push(entry(13, A::Boolean(true)));
				}
				continue;
			}
			(k, 13 | 14, v) if MINECARTS.contains(&k) => {
				key += 1;
				v
			}
			("mooshroom", 17, B::Int(t)) => {
				out.push(entry(
					17,
					A::String(if t == 0 { "red" } else { "brown" }.to_owned()),
				));
				continue;
			}
			(k, 17, B::Byte(flags)) if HORSES.contains(&k) => {
				let horse = cx.state::<Horses>().0.entry(p.entity_id).or_default();
				horse.0 = flags;
				out.push(entry(
					17,
					A::Byte(if horse.1 { flags | 0x04 } else { flags }),
				));
				continue;
			}
			("pig", 17, v) | ("dolphin", 17 | 18, v) | ("turtle", 17 | 18, v) => {
				key += 1;
				v
			}
			("experience_orb", 8, _) => continue,
			(_, _, v) => v,
		};
		match value_down(v, cx) {
			Ok(value) => out.push(entry(key, value)),
			Err(Error::Dropped) => {}
			Err(e) => return Err(e),
		}
	}
	Ok(vec![a::play_to_client_packet::Ty::EntityMetadata(
		a::play_to_client_packet_entity_metadata::Ty {
			entity_id: p.entity_id,
			metadata: out,
		},
	)])
}

pub fn late_equipment_down_1_21_4(
	p: b::play_to_client_packet_entity_equipment::Ty,
	cx: &mut Session,
) -> Result<Vec<a::play_to_client_packet::Ty>> {
	use a::entity_metadata_entry_value::Ty as A;
	let kind = world::kind(cx, NEW, p.entity_id).unwrap_or_default();
	let mut equipments = Vec::new();
	let mut metadata = Vec::new();
	for e in p.equipments {
		if e.slot != 7 {
			equipments.push(
				a::play_to_client_packet_entity_equipment_equipments_items::Ty {
					slot: e.slot,
					item: slot_down(e.item)?,
				},
			);
			continue;
		}
		let on = !matches!(e.item, b::slot::Ty::V0);
		match kind.as_str() {
			"pig" => metadata.push(entry(17, A::Boolean(on))),
			"strider" => metadata.push(entry(19, A::Boolean(on))),
			k if HORSES.contains(&k) => {
				let horse = cx.state::<Horses>().0.entry(p.entity_id).or_default();
				horse.1 = on;
				metadata.push(entry(
					17,
					A::Byte(if on { horse.0 | 0x04 } else { horse.0 & !0x04 }),
				));
			}
			_ => {}
		}
	}
	let mut out = Vec::new();
	if !equipments.is_empty() {
		out.push(a::play_to_client_packet::Ty::EntityEquipment(
			a::play_to_client_packet_entity_equipment::Ty {
				entity_id: p.entity_id,
				equipments,
			},
		));
	}
	if !metadata.is_empty() {
		out.push(a::play_to_client_packet::Ty::EntityMetadata(
			a::play_to_client_packet_entity_metadata::Ty {
				entity_id: p.entity_id,
				metadata,
			},
		));
	}
	Ok(out)
}

pub fn late_spawn_entity_down_1_21_4(
	p: b::play_to_client_packet_spawn_entity::Ty,
	cx: &mut Session,
) -> Result<Vec<a::play_to_client_packet::Ty>> {
	let name = shared::spawned(cx, p.entity_id, NEW, p.r#type.0);
	if name == Some("experience_orb") {
		let mut out = vec![a::play_to_client_packet::Ty::SpawnEntityExperienceOrb(
			a::play_to_client_packet_spawn_entity_experience_orb::Ty {
				entity_id: p.entity_id,
				x: p.x,
				y: p.y,
				z: p.z,
				count: p.object_data.clamp(1, i16::MAX as i32) as i16,
			},
		)];
		let v = &p.velocity;
		if v.x != 0 || v.y != 0 || v.z != 0 {
			out.push(a::play_to_client_packet::Ty::EntityVelocity(
				a::play_to_client_packet_entity_velocity::Ty {
					entity_id: p.entity_id,
					velocity: p.velocity,
				},
			));
		}
		return Ok(out);
	}
	let object_data = if name == Some("falling_block") {
		remap::state(NEW, OLD, p.object_data)?
	} else {
		p.object_data
	};
	Ok(vec![a::play_to_client_packet::Ty::SpawnEntity(
		a::play_to_client_packet_spawn_entity::Ty {
			r#type: EntityType(remap::entity(NEW, OLD, p.r#type.0)?),
			object_data,
			..p
		},
	)])
}

fn block_entity_down(tag: Option<bungeeoxide_nbt::Tag>) -> Option<bungeeoxide_nbt::Tag> {
	let mut tag = tag?;
	for side in ["front_text", "back_text"] {
		if let Some(mut s) = tag.value.take(side) {
			for field in ["messages", "filtered_messages"] {
				if let Some(lines) = s.field(field).and_then(text::json_lines) {
					s.put(field, List::new(ListItems::String(lines)));
				}
			}
			tag.value.put(side, s);
		}
	}
	if let Some(name) = tag.value.take("CustomName") {
		tag.value
			.put("CustomName", Payload::String(text::to_json(name)));
	}
	Some(Tag::new(tag.value))
}

pub fn late_chunk_block_entity_down_1_21_4(
	v: &b::chunk_block_entity::Ty,
	_cx: &mut Session,
) -> Result<Option<bungeeoxide_nbt::Tag>> {
	Ok(block_entity_down(v.nbt_data.clone()))
}

pub fn late_tile_entity_down_1_21_4(
	v: &b::play_to_client_packet_tile_entity_data::Ty,
	_cx: &mut Session,
) -> Result<Option<bungeeoxide_nbt::Tag>> {
	Ok(block_entity_down(v.nbt_data.clone()))
}

#[cfg(test)]
mod tests {
	use super::*;

	fn stone(count: i32) -> a::slot::Ty {
		a::slot::Ty::Default(
			count,
			Box::new(a::slot_default::Ty {
				item_id: ItemId(1),
				components: vec![],
				remove_components: vec![],
			}),
		)
	}

	#[test]
	fn only_the_player_and_the_open_window_are_tracked() {
		let mut cx = Session::new();
		track(&mut cx, 0, 36, stone(1));
		for window in 1..1000 {
			track(&mut cx, window, i16::MAX as i32, stone(1));
			track(&mut cx, window, 5, stone(window));
		}
		let inv = cx.state::<Inventory>();
		assert_eq!(
			(inv.player.len(), inv.open.0, inv.open.1.len()),
			(37, 999, 6)
		);
		assert_eq!(inv.window(999)[5], stone(999));
		assert!(inv.window(998).is_empty());
		*inv.window_mut(7) = vec![a::slot::Ty::V0; 200];
		track(&mut cx, 7, 199, stone(2));
		track(&mut cx, 7, 200, stone(2));
		let inv = cx.state::<Inventory>();
		assert_eq!((inv.window(7).len(), &inv.window(7)[199]), (200, &stone(2)));
	}

	#[test]
	fn clicks_change_no_more_slots_than_vanilla_sends() {
		let click = |changed: i16| b::play_to_server_packet_window_click::Ty {
			window_id: 0,
			state_id: 0,
			slot: 0,
			mouse_button: 0,
			mode: 0,
			changed_slots: (0..changed)
				.map(
					|location| b::play_to_server_packet_window_click_changed_slots_items::Ty {
						location,
						item: None,
					},
				)
				.collect(),
			cursor_item: None,
		};
		let mut cx = Session::new();
		assert!(late_window_click_down_1_21_4(click(128), &mut cx).is_ok());
		assert!(late_window_click_down_1_21_4(click(129), &mut cx).is_err());
	}

	#[test]
	fn items_sent_to_old_clients_are_not_kept_without_limit() {
		let named = |name: String| {
			let name = b::slot_component::Ty::ItemModel(name);
			let item = b::slot_default::Ty {
				item_id: ItemId(1),
				components: vec![name],
				remove_components: vec![],
			};
			b::slot::Ty::Default(1, Box::new(item))
		};
		let mut cx = Session::new();
		let mut kept = |name| {
			late_slot_down_1_21_4(named(name), &mut cx).unwrap();
			let sent = cx.state::<Sent>();
			(sent.slots.len(), sent.bytes)
		};
		let counts = (0..=SENT_SLOTS).map(|n| kept(n.to_string()).0);
		assert_eq!(counts.max(), Some(SENT_SLOTS));
		let name = |n: usize| format!("{n}{}", "a".repeat(30_000));
		let bytes = (0..2 * SENT_BYTES / 30_000).map(|n| kept(name(n)).1);
		let most = bytes.max().unwrap();
		assert!((SENT_BYTES - 60_000..=SENT_BYTES).contains(&most), "{most}");
	}
}
