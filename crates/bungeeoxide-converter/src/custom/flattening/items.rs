use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use bungeeoxide_nbt::{CompoundExt, CompoundVecExt, Entry, List, ListItems, Payload};

use super::blocks::{
	OLD, flattening, item_earlier, item_later, legacy_of_block, new_items, state_of_raw, substitute,
};
use super::connect::block_name;
use super::entities::entity_wire_name;
use super::nbtx::{self, children, root};
use super::text::{json_to_legacy, legacy_to_json};
use super::wire::{Reader, put as put_value};
use crate::custom::ids::{ItemId, LegacyItem};
use crate::generated::convert::{
	RegistryKey, v1_12_2 as a, v1_13 as b, v1_13_1 as c, v1_13_2 as d,
};
use crate::pds::convert::Result;
use crate::session::Session;

const ORIGINAL: &str = "pds2|id";
const FLAT: &str = "pds2|item";
const LATER_FLAT: &str = "pds2|item_1_13_1";
const NAME: &str = "pds2|Name";
const NAME_ADDED: &str = "pds2|NameAdded";
const PLACE: &str = "pds2|CanPlaceOn";
const DESTROY: &str = "pds2|CanDestroy";
const ENCHANTS: &str = "pds2|Enchantments";
const STORED: &str = "pds2|StoredEnchantments";
const LORE: &str = "pds2|Lore";
const LORE_ADDED: &str = "pds2|LoreAdded";
const LEGACY_ENCHANTMENT: &str = "pds2:legacy_";

fn damageable(id: i16) -> bool {
	matches!(id, 256..=259 | 261 | 267..=279 | 283..=286 | 290..=294 | 298..=317 | 346 | 359 | 398 | 442 | 443)
}

fn strip(s: &str) -> &str {
	s.strip_prefix("minecraft:").unwrap_or(s)
}

pub(super) fn legacy_item(id: i16, damage: i16) -> Option<u32> {
	let key = (id as u16, damage as u16);
	let pairs = flattening(RegistryKey::Item).pairs;
	let at = pairs.binary_search_by_key(&key, |(id, meta, _)| (*id, *meta));
	Some(pairs[at.ok()?].2.into())
}

fn item_named(name: &str) -> Option<u32> {
	new_items().id(strip(name))
}

pub(super) fn legacy_of_item(id: u32) -> Option<(i16, i16)> {
	static TABLE: OnceLock<HashMap<u32, (i16, i16)>> = OnceLock::new();
	TABLE
		.get_or_init(|| {
			let pairs = flattening(RegistryKey::Item).pairs.iter().rev();
			pairs
				.map(|(old, meta, id)| (u32::from(*id), (*old as i16, *meta as i16)))
				.collect()
		})
		.get(&id)
		.copied()
}

fn substitute_of_item(id: u32) -> Option<(i16, i16)> {
	legacy_of_item(substitute(RegistryKey::Item, id)?)
}

fn pretty(name: &str) -> String {
	strip(name)
		.split('_')
		.map(|w| {
			let mut c = w.chars();
			c.next().map_or_else(String::new, |f| {
				f.to_ascii_uppercase().to_string() + c.as_str()
			})
		})
		.collect::<Vec<_>>()
		.join(" ")
}

fn spawn_egg(tag: &mut Vec<Entry>, damage: i16) -> u32 {
	let bat = || item_named("bat_spawn_egg").unwrap_or(0);
	let from_tag = tag.compound_mut("EntityTag").and_then(|e| {
		e.field("id")
			.and_then(Payload::as_str)
			.map(|s| strip(s).to_owned())
	});
	let entity = from_tag.clone().or_else(|| {
		RegistryKey::EntityType
			.name_of(OLD, damage.into())
			.map(str::to_owned)
	});
	let Some(egg) = entity
		.and_then(|e| entity_wire_name(OLD, super::blocks::FLAT, &e))
		.and_then(|egg| item_named(&format!("{egg}_spawn_egg")))
	else {
		return bat();
	};
	if from_tag.is_some() {
		if let Some(e) = tag.compound_mut("EntityTag") {
			e.take("id");
			if e.is_empty() {
				tag.take("EntityTag");
			}
		}
	}
	egg
}

fn roman(n: i32) -> String {
	match n {
		1..=10 => {
			["I", "II", "III", "IV", "V", "VI", "VII", "VIII", "IX", "X"][n as usize - 1].to_owned()
		}
		n => n.to_string(),
	}
}

fn enchantments_up(list: &mut Payload) {
	let Some(entries) = list.compounds_mut() else {
		return;
	};
	for e in entries.iter_mut() {
		let id = e.field("id").and_then(Payload::to_i32).unwrap_or(0);
		let name = RegistryKey::Enchantment
			.wire_name(OLD, id as u32)
			.map_or_else(
				|| format!("{LEGACY_ENCHANTMENT}{id}"),
				|n| format!("minecraft:{n}"),
			);
		e.put("id", Payload::String(name));
		let lvl = e.field("lvl").and_then(Payload::to_i32).unwrap_or(0);
		e.put("lvl", Payload::Short(lvl as i16));
	}
}

fn enchantments_down(list: &mut Payload) -> Vec<Vec<Entry>> {
	let Some(entries) = list.compounds_mut() else {
		return Vec::new();
	};
	let mut unknown = Vec::new();
	entries.retain_mut(|e| {
		let id = e
			.field("id")
			.and_then(Payload::as_str)
			.map(str::to_owned)
			.unwrap_or_default();
		let old = match id.strip_prefix(LEGACY_ENCHANTMENT) {
			Some(n) => n.parse().ok(),
			None => RegistryKey::Enchantment.wire_id(OLD, &id),
		};
		let Some(old) = old else {
			unknown.push(e.clone());
			return false;
		};
		e.put("id", Payload::Short(old as i16));
		let lvl = e.field("lvl").and_then(Payload::to_i32).unwrap_or(0);
		e.put("lvl", Payload::Short(lvl as i16));
		true
	});
	unknown
}

#[derive(Default)]
struct Names {
	list: Vec<String>,
	seen: HashSet<String>,
}

impl Names {
	fn push(&mut self, name: String) {
		if self.seen.insert(name.clone()) {
			self.list.push(name);
		}
	}
}

fn predicates_up(tag: &mut Vec<Entry>, key: &str, backup: &str) {
	let Some(list) = tag.field(key).cloned() else {
		return;
	};
	if let Some(original) = tag.take(backup) {
		tag.put(key, original);
		return;
	}
	tag.put(backup, list.clone());
	let mut out = Names::default();
	for old in nbtx::strings(&list) {
		let name = strip(&old).to_ascii_lowercase();
		let id = name
			.parse::<u32>()
			.ok()
			.or_else(|| RegistryKey::Block.id_of(OLD, &name).map(|id| id as u32));
		let Some(id) = id else {
			out.push(name);
			continue;
		};
		for meta in 0..16 {
			if let Some(block) = block_name(state_of_raw(id << 4 | meta)) {
				out.push(format!("minecraft:{block}"));
			}
		}
	}
	tag.put(key, ListItems::String(out.list));
}

fn predicates_down(tag: &mut Vec<Entry>, key: &str, backup: &str) {
	let Some(list) = tag.field(key).cloned() else {
		return;
	};
	if let Some(original) = tag.take(backup) {
		tag.put(key, original);
		return;
	}
	tag.put(backup, list.clone());
	let mut out = Names::default();
	for name in nbtx::strings(&list) {
		let old = RegistryKey::Block
			.id_of(super::blocks::FLAT, &name)
			.and_then(|id| RegistryKey::Block.name_of(OLD, legacy_of_block(id)))
			.map_or_else(|| name.clone(), |old| format!("minecraft:{old}"));
		out.push(old);
	}
	tag.put(key, ListItems::String(out.list));
}

fn name_up(tag: &mut Vec<Entry>) {
	if tag.take(NAME_ADDED).is_some() {
		if let Some(display) = tag.compound_mut("display") {
			display.take("Name");
			if display.is_empty() {
				tag.take("display");
			}
		}
		return;
	}
	if let Some(display) = tag.compound_mut("display") {
		let backup = display.take(NAME);
		if let Some(name) = display
			.field("Name")
			.and_then(Payload::as_str)
			.map(str::to_owned)
		{
			let json = backup
				.as_ref()
				.and_then(Payload::as_str)
				.map_or_else(|| legacy_to_json(&name, true), str::to_owned);
			if backup.is_none() {
				display.put(NAME, Payload::String(name));
			}
			display.put("Name", Payload::String(json));
		}
	}
}

fn name_down(tag: &mut Vec<Entry>) {
	if let Some(display) = tag.compound_mut("display") {
		let backup = display.take(NAME);
		if let Some(name) = display
			.field("Name")
			.and_then(Payload::as_str)
			.map(str::to_owned)
		{
			let legacy = backup
				.as_ref()
				.and_then(Payload::as_str)
				.map_or_else(|| json_to_legacy(&name), str::to_owned);
			if backup.is_none() {
				display.put(NAME, Payload::String(name));
			}
			display.put("Name", Payload::String(legacy));
		}
	}
}

fn lore_down(tag: &mut Vec<Entry>, lines: Vec<String>) {
	if lines.is_empty() {
		return;
	}
	let display = match tag.compound_mut("display") {
		Some(d) => d,
		None => {
			tag.put("display", Payload::Compound(Vec::new()));
			tag.compound_mut("display").expect("display was just added")
		}
	};
	let old = display.field("Lore").cloned();
	let mut lore = lines;
	lore.extend(old.as_ref().map(nbtx::strings).unwrap_or_default());
	display.put("Lore", ListItems::String(lore));
	match old {
		Some(old) => tag.put(LORE, old),
		None => tag.put(LORE_ADDED, Payload::Byte(1)),
	}
}

fn lore_up(tag: &mut Vec<Entry>) {
	let old = tag.take(LORE);
	let added = tag.take(LORE_ADDED).is_some();
	if old.is_none() && !added {
		return;
	}
	let Some(display) = tag.compound_mut("display") else {
		return;
	};
	match old {
		Some(old) => display.put("Lore", old),
		None => {
			display.take("Lore");
		}
	}
	if display.is_empty() {
		tag.take("display");
	}
}

fn unknown_back(tag: &mut Vec<Entry>, key: &str, side: &str) {
	let Some(Payload::List(List {
		items: ListItems::Compound(extra),
		..
	})) = tag.take(side)
	else {
		return;
	};
	match tag.compounds_mut(key) {
		Some(list) => list.extend(extra),
		None => tag.put(key, ListItems::Compound(extra)),
	}
}

pub(super) fn item_up(id: i16, damage: i16, nbt: Option<Entry>) -> (i16, Option<Entry>) {
	if id == 0 {
		return (0, nbt);
	}
	let mut tag = children(nbt);
	let flat = tag
		.take(FLAT)
		.as_ref()
		.and_then(Payload::as_str)
		.and_then(item_named);
	let original = (id as i32) << 16 | damage as u16 as i32;
	if damageable(id) {
		tag.put("Damage", Payload::Int(damage as i32));
	}
	if id == 358 {
		tag.put("map", Payload::Int(damage as i32));
	}
	let mut key = (id, damage);
	if id == 425 || id == 442 {
		if let Some(entity) = tag.compound_mut("BlockEntityTag") {
			if let (425, Some(base)) = (id, entity.field("Base").and_then(Payload::to_i32)) {
				key = (425, base as i16);
			}
			nbtx::invert_colors(entity);
		}
	}
	name_up(&mut tag);
	lore_up(&mut tag);
	if let Some(mut ench) = tag.take("ench") {
		enchantments_up(&mut ench);
		tag.put("Enchantments", ench);
	}
	unknown_back(&mut tag, "Enchantments", ENCHANTS);
	if let Some(mut stored) = tag.field_mut("StoredEnchantments") {
		enchantments_up(&mut stored);
	}
	unknown_back(&mut tag, "StoredEnchantments", STORED);
	predicates_up(&mut tag, "CanPlaceOn", PLACE);
	predicates_up(&mut tag, "CanDestroy", DESTROY);
	let mapped = match (flat, id) {
		(Some(flat), _) => Some(flat),
		(None, 383) => Some(spawn_egg(&mut tag, damage)),
		(None, _) => legacy_item(key.0, key.1),
	};
	let new = match mapped {
		Some(n) => n,
		None => {
			if !damageable(id) && id != 358 {
				tag.put(ORIGINAL, Payload::Int(original));
			}
			match (id, damage) {
				(31, 0) => legacy_item(32, 0),
				_ => legacy_item(id, 0),
			}
			.or_else(|| item_named("stone"))
			.unwrap_or(1)
		}
	};
	(new as i16, root(tag))
}

pub(super) fn item_down(id: i16, nbt: Option<Entry>) -> (i16, i16, Option<Entry>) {
	if id == 0 {
		return (0, 0, nbt);
	}
	let mut tag = children(nbt);
	let stored = tag.take(ORIGINAL).as_ref().and_then(Payload::to_i32);
	let (old, mut damage) = match stored {
		Some(raw) => ((raw >> 16) as i16, raw as u16 as i16),
		None => {
			let name = new_items().name(id.max(0) as u32).unwrap_or("stone");
			match name.strip_suffix("_spawn_egg") {
				Some(egg) => {
					let entity = entity_wire_name(super::blocks::FLAT, OLD, egg).unwrap_or(egg);
					let mut entity_tag = match tag.take("EntityTag") {
						Some(Payload::Compound(c)) => c,
						_ => Vec::new(),
					};
					if entity_tag.field("id").is_none() {
						entity_tag.put("id", Payload::String(format!("minecraft:{entity}")));
					}
					tag.put("EntityTag", Payload::Compound(entity_tag));
					(383, 0)
				}
				None => match legacy_of_item(id.max(0) as u32) {
					Some(found) => found,
					None => {
						tag.put(FLAT, Payload::String(format!("minecraft:{name}")));
						if tag
							.compound_mut("display")
							.and_then(|d| d.field("Name").cloned())
							.is_none()
						{
							let display =
								format!("{{\"text\":\"1.13 {}\",\"italic\":false}}", pretty(name));
							match tag.compound_mut("display") {
								Some(d) => d.put("Name", Payload::String(display.clone())),
								None => tag.put(
									"display",
									Payload::Compound(vec![Entry::new(
										"Name",
										Payload::String(display.clone()),
									)]),
								),
							}
							tag.put(NAME_ADDED, Payload::Byte(1));
						}
						substitute_of_item(id.max(0) as u32).unwrap_or((1, 0))
					}
				},
			}
		}
	};
	if damageable(old) {
		if let Some(d) = tag.take("Damage").as_ref().and_then(Payload::to_i32) {
			if stored.is_none() {
				damage = d as i16;
			}
		}
	}
	if old == 358 {
		if let Some(m) = tag.take("map").as_ref().and_then(Payload::to_i32) {
			if stored.is_none() {
				damage = (m & 0x7fff) as i16;
			}
			if m > i16::MAX as i32 {
				tag.put("map", Payload::Int(m));
			}
		}
	}
	if old == 425 || old == 442 {
		if let Some(entity) = tag.compound_mut("BlockEntityTag") {
			nbtx::invert_colors(entity);
		}
	}
	name_down(&mut tag);
	let mut lore = Vec::new();
	if let Some(mut ench) = tag.take("Enchantments") {
		let unknown = enchantments_down(&mut ench);
		for e in &unknown {
			let id = e.field("id").and_then(Payload::as_str).unwrap_or_default();
			lore.push(format!(
				"\u{a7}7{} {}",
				pretty(id),
				roman(e.field("lvl").and_then(Payload::to_i32).unwrap_or(1))
			));
		}
		if !unknown.is_empty() {
			tag.put(ENCHANTS, ListItems::Compound(unknown));
		}
		tag.put("ench", ench);
	}
	let unknown = tag
		.field_mut("StoredEnchantments")
		.map(|mut s| enchantments_down(&mut s))
		.unwrap_or_default();
	if !unknown.is_empty() {
		tag.put(STORED, ListItems::Compound(unknown));
	}
	lore_down(&mut tag, lore);
	predicates_down(&mut tag, "CanPlaceOn", PLACE);
	predicates_down(&mut tag, "CanDestroy", DESTROY);
	(old, damage, root(tag))
}

pub(super) fn slot_up(v: a::slot::Ty) -> b::slot::Ty {
	match v {
		a::slot::Ty::Default(s) => {
			let (id, nbt_data) = item_up(s.item.id, s.item.damage, s.nbt_data);
			b::slot::Ty::Default(Box::new(b::slot_default::Ty {
				item_id: ItemId(id.into()),
				item_count: s.item_count,
				nbt_data,
			}))
		}
		_ => b::slot::Ty::_1,
	}
}

pub(super) fn slot_down(v: b::slot::Ty) -> a::slot::Ty {
	match v {
		b::slot::Ty::Default(s) => {
			let (id, damage, nbt_data) = item_down(s.item_id.0 as i16, s.nbt_data);
			a::slot::Ty::Default(Box::new(a::slot_default::Ty {
				item_count: s.item_count,
				item: LegacyItem { id, damage },
				nbt_data,
			}))
		}
		_ => a::slot::Ty::_1,
	}
}

pub fn flattening_slot_1_13(v: a::slot::Ty, _cx: &mut Session) -> Result<b::slot::Ty> {
	Ok(slot_up(v))
}

pub fn flattening_slot_1_12_2(v: b::slot::Ty, _cx: &mut Session) -> Result<a::slot::Ty> {
	Ok(slot_down(v))
}

pub(super) fn slot_later(v: b::slot::Ty) -> c::slot::Ty {
	let b::slot::Ty::Default(s) = v else {
		return c::slot::Ty::_1;
	};
	let mut tag = children(s.nbt_data);
	let restored = tag
		.take(LATER_FLAT)
		.as_ref()
		.and_then(Payload::as_str)
		.and_then(|n| RegistryKey::Item.id_of(super::blocks::LATER, n));
	match restored.or_else(|| item_later(s.item_id.0)) {
		Some(id) => c::slot::Ty::Default(Box::new(c::slot_default::Ty {
			item_id: ItemId(id),
			item_count: s.item_count,
			nbt_data: root(tag),
		})),
		None => c::slot::Ty::_1,
	}
}

pub(super) fn slot_earlier(v: c::slot::Ty) -> b::slot::Ty {
	let c::slot::Ty::Default(mut s) = v else {
		return b::slot::Ty::_1;
	};
	let name = RegistryKey::Item
		.name_of(super::blocks::LATER, s.item_id.0.max(0))
		.unwrap_or("stone");
	if let Some(same) = item_named(name) {
		s.item_id = ItemId(same as i32);
		return b::slot::Ty::Default(s);
	}
	let substitute = item_earlier(s.item_id.0)
		.map(|i| i as u32)
		.or_else(|| item_named("stone"))
		.unwrap_or(1);
	let mut tag = children(s.nbt_data);
	tag.put(LATER_FLAT, Payload::String(format!("minecraft:{name}")));
	b::slot::Ty::Default(Box::new(b::slot_default::Ty {
		item_id: ItemId(substitute as i32),
		item_count: s.item_count,
		nbt_data: root(tag),
	}))
}

pub fn flattening_item_ids_1_13_1(v: b::slot::Ty, _cx: &mut Session) -> Result<c::slot::Ty> {
	Ok(slot_later(v))
}

pub fn flattening_item_ids_1_13(v: c::slot::Ty, _cx: &mut Session) -> Result<b::slot::Ty> {
	Ok(slot_earlier(v))
}

fn present(v: c::slot::Ty) -> d::slot::Ty {
	match v {
		c::slot::Ty::Default(s) if s.item_id.0 >= 0 => {
			d::slot::Ty::True(Box::new(d::slot_true::Ty {
				item_id: s.item_id,
				item_count: s.item_count,
				nbt_data: s.nbt_data,
			}))
		}
		_ => d::slot::Ty::False,
	}
}

fn absent(v: d::slot::Ty) -> c::slot::Ty {
	match v {
		d::slot::Ty::True(s) => c::slot::Ty::Default(Box::new(c::slot_default::Ty {
			item_id: s.item_id,
			item_count: s.item_count,
			nbt_data: s.nbt_data,
		})),
		d::slot::Ty::False => c::slot::Ty::_1,
	}
}

pub fn flattening_slot_1_13_2(v: c::slot::Ty, _cx: &mut Session) -> Result<d::slot::Ty> {
	Ok(present(v))
}

pub fn flattening_slot_1_13_1(v: d::slot::Ty, _cx: &mut Session) -> Result<c::slot::Ty> {
	Ok(absent(v))
}

pub(super) fn trader_list(
	data: &[u8],
	slot: &dyn Fn(&mut Reader, &mut Vec<u8>) -> Result<()>,
) -> Result<Vec<u8>> {
	let mut r = Reader::new(data);
	let mut out = Vec::with_capacity(data.len());
	out.extend(r.i32()?.to_be_bytes());
	let count = r.u8()?;
	out.push(count);
	for _ in 0..count {
		slot(&mut r, &mut out)?;
		slot(&mut r, &mut out)?;
		let second = r.u8()?;
		out.push(second);
		if second != 0 {
			slot(&mut r, &mut out)?;
		}
		out.push(r.u8()?);
		out.extend(r.i32()?.to_be_bytes());
		out.extend(r.i32()?.to_be_bytes());
	}
	out.extend(r.rest()?);
	Ok(out)
}

pub(super) fn trader_up(data: &[u8]) -> Result<Vec<u8>> {
	trader_list(data, &|r, out| {
		put_value(
			out,
			&slot_up(r.with(a::slot::deserialize)?),
			b::slot::serialize,
		)
	})
}

pub(super) fn trader_down(data: &[u8]) -> Result<Vec<u8>> {
	trader_list(data, &|r, out| {
		put_value(
			out,
			&slot_down(r.with(b::slot::deserialize)?),
			a::slot::serialize,
		)
	})
}

type Plugin = b::play_to_client_packet_custom_payload::Ty;

fn trader(mut p: Plugin, f: &dyn Fn(&mut Reader, &mut Vec<u8>) -> Result<()>) -> Result<Plugin> {
	if p.channel == "minecraft:trader_list" {
		p.data = trader_list(&p.data, f)?;
	}
	Ok(p)
}

pub fn flattening_trader_ids_1_13_1(
	p: Plugin,
	_cx: &mut Session,
) -> Result<c::play_to_client_packet_custom_payload::Ty> {
	trader(p, &|r, out| {
		put_value(
			out,
			&slot_later(r.with(b::slot::deserialize)?),
			c::slot::serialize,
		)
	})
}

pub fn flattening_trader_ids_1_13(
	p: c::play_to_client_packet_custom_payload::Ty,
	_cx: &mut Session,
) -> Result<Plugin> {
	trader(p, &|r, out| {
		put_value(
			out,
			&slot_earlier(r.with(c::slot::deserialize)?),
			b::slot::serialize,
		)
	})
}

pub fn flattening_trader_slots_1_13_2(
	p: c::play_to_client_packet_custom_payload::Ty,
	_cx: &mut Session,
) -> Result<d::play_to_client_packet_custom_payload::Ty> {
	trader(p, &|r, out| {
		put_value(
			out,
			&present(r.with(c::slot::deserialize)?),
			d::slot::serialize,
		)
	})
}

pub fn flattening_trader_slots_1_13_1(
	p: d::play_to_client_packet_custom_payload::Ty,
	_cx: &mut Session,
) -> Result<c::play_to_client_packet_custom_payload::Ty> {
	trader(p, &|r, out| {
		put_value(
			out,
			&absent(r.with(d::slot::deserialize)?),
			c::slot::serialize,
		)
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	fn converted(convert: fn(&mut Vec<Entry>, &str, &str), names: &[&str]) -> Vec<String> {
		let names = names.iter().map(|n| (*n).to_owned()).collect();
		let mut tag = Vec::new();
		tag.put("CanPlaceOn", ListItems::String(names));
		convert(&mut tag, "CanPlaceOn", PLACE);
		nbtx::strings(tag.field("CanPlaceOn").unwrap())
	}

	#[test]
	fn block_predicates_are_listed_once() {
		assert_eq!(
			converted(predicates_up, &["planks", "Mod:x", "5", "mod:x", "stone"])[..8],
			[
				"minecraft:oak_planks",
				"minecraft:spruce_planks",
				"minecraft:birch_planks",
				"minecraft:jungle_planks",
				"minecraft:acacia_planks",
				"minecraft:dark_oak_planks",
				"mod:x",
				"minecraft:stone",
			]
		);
		assert_eq!(
			converted(
				predicates_down,
				&["oak_planks", "mod:x", "birch_planks", "mod:x", "stone"]
			),
			["minecraft:planks", "mod:x", "minecraft:stone"]
		);
	}

	#[test]
	fn a_packet_full_of_block_predicates_converts() {
		let names: Vec<String> = (0..200_000).map(|i| format!("m:{i}")).collect();
		let names: Vec<&str> = names.iter().map(String::as_str).collect();
		assert_eq!(converted(predicates_up, &names), names);
		assert_eq!(converted(predicates_down, &names), names);
	}
}
