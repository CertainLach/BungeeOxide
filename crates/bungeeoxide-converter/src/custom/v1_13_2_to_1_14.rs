use std::collections::{HashMap, HashSet};
use std::sync::OnceLock;

use super::sections::{ids, light_arrays, present, remap, signed, states};
use crate::custom::ids::{EntityType, ItemId, SoundId};
use crate::custom::window::MAX_COLUMNS;
use crate::generated::convert::{
	EntityTypeName, MetadataKey, MetadataOf, RegistryKey, Version, down_v1_13_2_1_14_metadata,
	metadata_name, up_v1_13_2_1_14_metadata, v1_13_2, v1_14,
};
use crate::pds::convert::{Error, Result, unconvertible};
use crate::pds::{Input, Output};
use crate::pds_native::{pds_bool, pds_i32be, pds_u8, pds_varint};
use crate::registry;
use crate::session::Session;
use bungeeoxide_nbt::{CompoundExt, Entry as Nbt, Payload as Tag};
use bungeeoxide_pds_natives::{ChunkColumn, ColumnSection, SectionLight, pack};

type Client13 = v1_13_2::play_to_client_packet::Ty;
type Client14 = v1_14::play_to_client_packet::Ty;
type Server13 = v1_13_2::play_to_server_packet::Ty;
type Slot = v1_13_2::slot::Ty;
type M13 = v1_13_2::entity_metadata_item::Ty;
type M14 = v1_14::entity_metadata_item::Ty;
type E13 = v1_13_2::entity_metadata_items::Ty;
type E14 = v1_14::entity_metadata_items::Ty;
type P13 = v1_13_2::particle_data::Ty;
type P14 = v1_14::particle_data::Ty;

const OLD: Version = Version::V1_13_2;
const NEW: Version = Version::V1_14;
const CUSTOM_STATISTICS: i32 = 58;
pub(super) const VIEW_DISTANCE: i32 = 64;
const FULL_LIGHT: [u8; 2048] = [0xff; 2048];

pub(super) fn state(from: Version, to: Version, id: i32) -> i32 {
	registry::remap_state(from, to, id as u32) as i32
}

pub(super) fn entity_name(version: Version, id: i32) -> &'static str {
	RegistryKey::EntityType.name_of(version, id).unwrap_or("")
}

pub(super) fn item_name(version: Version, slot: &Slot) -> &'static str {
	match slot {
		Slot::True(s) => RegistryKey::Item
			.name_of(version, s.item_id.0)
			.unwrap_or(""),
		_ => "",
	}
}

pub(super) fn item(from: Version, to: Version, slot: Slot) -> Slot {
	match slot {
		Slot::True(mut s) => match RegistryKey::Item.remap_id(from, to, s.item_id.0) {
			Some(id) => {
				s.item_id = ItemId(id);
				Slot::True(s)
			}
			None => Slot::False,
		},
		empty => empty,
	}
}

fn lore(slot: &mut Slot, f: fn(&str) -> String) {
	let Slot::True(s) = slot else { return };
	let Some(Nbt {
		value: Tag::Compound(root),
		..
	}) = &mut s.nbt_data
	else {
		return;
	};
	let Some(display) = root.compound_mut("display") else {
		return;
	};
	if let Some(Tag::List(list)) = display.field_mut("Lore").as_deref_mut() {
		for line in list.strings_mut().into_iter().flatten() {
			*line = f(line);
		}
	}
}

fn lore_1_14(line: &str) -> String {
	serde_json::json!({ "text": line }).to_string()
}

#[derive(Clone, Default, PartialEq)]
struct Style {
	color: Option<char>,
	formats: [bool; 5],
}

const FORMATS: [(&str, char); 5] = [
	("obfuscated", 'k'),
	("bold", 'l'),
	("strikethrough", 'm'),
	("underlined", 'n'),
	("italic", 'o'),
];

const COLORS: [(&str, char); 16] = [
	("black", '0'),
	("dark_blue", '1'),
	("dark_green", '2'),
	("dark_aqua", '3'),
	("dark_red", '4'),
	("dark_purple", '5'),
	("gold", '6'),
	("gray", '7'),
	("dark_gray", '8'),
	("blue", '9'),
	("green", 'a'),
	("aqua", 'b'),
	("red", 'c'),
	("light_purple", 'd'),
	("yellow", 'e'),
	("white", 'f'),
];

fn legacy(value: &serde_json::Value, parent: &Style, last: &mut Style, out: &mut String) {
	use serde_json::Value;
	let mut style = parent.clone();
	let text = match value {
		Value::String(s) => s.clone(),
		Value::Array(parts) => {
			for p in parts {
				legacy(p, parent, last, out);
			}
			return;
		}
		Value::Object(o) => {
			if let Some(c) = o.get("color").and_then(Value::as_str) {
				style.color = COLORS.iter().find(|(n, _)| *n == c).map(|(_, code)| *code);
			}
			for (i, (name, _)) in FORMATS.iter().enumerate() {
				if let Some(on) = o.get(*name).and_then(Value::as_bool) {
					style.formats[i] = on;
				}
			}
			let own = match (
				o.get("text").and_then(Value::as_str),
				o.get("translate").and_then(Value::as_str),
			) {
				(Some(t), _) => t.to_owned(),
				(None, Some(key)) => key.to_owned(),
				_ => String::new(),
			};
			emit(&own, &style, last, out);
			for p in o
				.get("extra")
				.and_then(Value::as_array)
				.into_iter()
				.flatten()
			{
				legacy(p, &style, last, out);
			}
			return;
		}
		Value::Number(n) => n.to_string(),
		Value::Bool(b) => b.to_string(),
		Value::Null => return,
	};
	emit(&text, &style, last, out);
}

fn emit(text: &str, style: &Style, last: &mut Style, out: &mut String) {
	if text.is_empty() {
		return;
	}
	if style != last {
		let dropped = last
			.formats
			.iter()
			.zip(style.formats)
			.any(|(was, is)| *was && !is);
		if style.color != last.color || dropped {
			match style.color {
				Some(c) => out.extend(['\u{a7}', c]),
				None => out.push_str("\u{a7}r"),
			}
			last.formats = [false; 5];
		}
		for (i, (_, code)) in FORMATS.iter().enumerate() {
			if style.formats[i] && !last.formats[i] {
				out.extend(['\u{a7}', *code]);
			}
		}
		*last = style.clone();
	}
	out.push_str(text);
}

fn lore_1_13_2(line: &str) -> String {
	match serde_json::from_str::<serde_json::Value>(line) {
		Ok(value) => {
			let mut out = String::new();
			legacy(&value, &Style::default(), &mut Style::default(), &mut out);
			out
		}
		Err(_) => line.to_owned(),
	}
}

fn slot14(s: Slot) -> Slot {
	let mut s = item(OLD, NEW, s);
	lore(&mut s, lore_1_14);
	s
}

fn slot13(s: Slot) -> Slot {
	let mut s = item(NEW, OLD, s);
	lore(&mut s, lore_1_13_2);
	s
}

pub fn village_slot_1_14(v: Slot, _cx: &mut Session) -> Result<Slot> {
	Ok(slot14(v))
}

pub fn village_slot_1_13_2(v: Slot, _cx: &mut Session) -> Result<Slot> {
	Ok(slot13(v))
}

pub(super) fn put_varint(out: &mut Vec<u8>, v: i32) {
	let mut v = v as u32;
	while v >= 0x80 {
		out.push(v as u8 | 0x80);
		v >>= 7;
	}
	out.push(v as u8);
}

fn nibble(a: &[u8], i: usize) -> u8 {
	(a[i >> 1] >> ((i & 1) * 4)) & 15
}

fn set_nibble(a: &mut [u8], i: usize, v: u8) {
	let s = (i & 1) * 4;
	a[i >> 1] = (a[i >> 1] & !(15 << s)) | (v << s);
}

const SOLID: u8 = 1;
const MOTION: u8 = 2;
const NON_FULL: u8 = 4;

const PASSABLE: &[&str] = &[
	"grass",
	"fern",
	"dead_bush",
	"tall_grass",
	"large_fern",
	"dandelion",
	"poppy",
	"blue_orchid",
	"allium",
	"azure_bluet",
	"oxeye_daisy",
	"cornflower",
	"lily_of_the_valley",
	"wither_rose",
	"sunflower",
	"lilac",
	"rose_bush",
	"peony",
	"brown_mushroom",
	"red_mushroom",
	"wheat",
	"carrots",
	"potatoes",
	"beetroots",
	"melon_stem",
	"pumpkin_stem",
	"attached_melon_stem",
	"attached_pumpkin_stem",
	"sugar_cane",
	"nether_wart",
	"vine",
	"lily_pad",
	"cocoa",
	"sweet_berry_bush",
	"bamboo_sapling",
	"chorus_plant",
	"chorus_flower",
	"snow",
	"cobweb",
	"fire",
	"nether_portal",
	"end_portal",
	"end_gateway",
	"tripwire",
	"tripwire_hook",
	"redstone_wire",
	"repeater",
	"comparator",
	"lever",
	"ladder",
	"end_rod",
	"flower_pot",
	"structure_void",
	"scaffolding",
	"torch",
	"wall_torch",
	"redstone_torch",
	"redstone_wall_torch",
	"rail",
	"powered_rail",
	"detector_rail",
	"activator_rail",
];

fn block_flags(name: &str, values: &[(&str, &str)]) -> u8 {
	if matches!(name, "air" | "cave_air" | "void_air") {
		return 0;
	}
	let wet = matches!(
		name,
		"water" | "lava" | "bubble_column" | "seagrass" | "tall_seagrass" | "kelp" | "kelp_plant"
	) || values.contains(&("waterlogged", "true"));
	let passable = PASSABLE.contains(&name)
		|| name.starts_with("potted_")
		|| [
			"_sapling", "_tulip", "_carpet", "_button", "_head", "_skull",
		]
		.iter()
		.any(|s| name.ends_with(s));
	let non_full = (name.ends_with("_slab") && !values.contains(&("type", "double")))
		|| name.ends_with("_stairs")
		|| matches!(name, "farmland" | "grass_path");
	SOLID | if wet || !passable { MOTION } else { 0 } | if non_full { NON_FULL } else { 0 }
}

fn flags_1_14() -> &'static [u8] {
	static FLAGS: OnceLock<Vec<u8>> = OnceLock::new();
	FLAGS.get_or_init(|| {
		let blocks = RegistryKey::Block;
		(0..blocks.states(NEW).map_or(0, |b| b.len()))
			.map(|s| {
				blocks.owner(NEW, s).map_or(SOLID | MOTION, |(name, b)| {
					block_flags(name, &b.values(s).collect::<Vec<_>>())
				})
			})
			.collect()
	})
}

fn flag(s: u32) -> u8 {
	flags_1_14()
		.get(s as usize)
		.copied()
		.unwrap_or(SOLID | MOTION)
}

struct VillageSection {
	y: usize,
	states: Vec<u32>,
	block: Vec<u8>,
	sky: Option<Vec<u8>>,
}

const FACES: [(i32, i32, i32); 6] = [
	(0, -1, 0),
	(0, 1, 0),
	(0, 0, -1),
	(0, 0, 1),
	(-1, 0, 0),
	(1, 0, 0),
];

fn fix_light(sections: &mut [VillageSection]) {
	let mut at = [usize::MAX; 16];
	for (i, s) in sections.iter().enumerate() {
		at[s.y] = i;
	}
	for si in 0..sections.len() {
		for idx in 0..4096 {
			if flag(sections[si].states[idx]) & NON_FULL == 0 {
				continue;
			}
			let (x, z, y) = ((idx & 15) as i32, (idx >> 4 & 15) as i32, (idx >> 8) as i32);
			let (mut sky, mut block) = (0u8, 0u8);
			for (dx, dy, dz) in FACES {
				let (nx, nz) = (x + dx, z + dz);
				if !(0..16).contains(&nx) || !(0..16).contains(&nz) {
					continue;
				}
				let sy = sections[si].y as i32;
				let (ns, ny) = match y + dy {
					-1 => (sy - 1, 15),
					16 => (sy + 1, 0),
					n => (sy, n),
				};
				let Some(&ni) = usize::try_from(ns)
					.ok()
					.and_then(|s| at.get(s))
					.filter(|i| **i != usize::MAX)
				else {
					continue;
				};
				let n_idx = (ny << 8 | nz << 4 | nx) as usize;
				let nb = nibble(&sections[ni].block, n_idx);
				if nb == 15 {
					block = 14;
				} else if nb > block {
					block = nb - 1;
				}
				if let Some(l) = &sections[ni].sky {
					let n = nibble(l, n_idx);
					if sky != 15 && n == 15 {
						sky = if dy == 1 { 15 } else { 14 };
					} else if sky != 15 && n > sky {
						sky = n - 1;
					}
				}
			}
			let sec = &mut sections[si];
			if block != 0 {
				set_nibble(&mut sec.block, idx, block);
			}
			if let (Some(l), true) = (&mut sec.sky, sky != 0) {
				set_nibble(l, idx, sky);
			}
		}
	}
}

fn open_sky(y: usize, surface: &[i64; 256]) -> Vec<u8> {
	let mut out = vec![0u8; 2048];
	for i in 0..4096 {
		if (y * 16 + i / 256) as i64 >= surface[i & 255] {
			set_nibble(&mut out, i, 15);
		}
	}
	out
}

fn light_1_14(
	x: i32,
	z: i32,
	full: bool,
	sections: &[VillageSection],
	surface: &[i64; 256],
) -> v1_14::play_to_client_packet_update_light::Ty {
	let mut sky_mask = if full { 0x3ffff } else { 0 };
	let mut block_mask = 0;
	for s in sections {
		if !full && s.sky.is_some() {
			sky_mask |= 1 << (s.y + 1);
		}
		block_mask |= 1 << (s.y + 1);
	}
	let mut data = Vec::new();
	let put = |data: &mut Vec<u8>, bytes: &[u8]| {
		put_varint(data, bytes.len() as i32);
		data.extend_from_slice(bytes);
	};
	if full {
		put(&mut data, &FULL_LIGHT);
		for y in 0..16 {
			match sections.iter().find(|s| s.y == y) {
				Some(VillageSection { sky: Some(l), .. }) => put(&mut data, l),
				Some(_) => put(&mut data, &FULL_LIGHT),
				None => put(&mut data, &open_sky(y, surface)),
			}
		}
		put(&mut data, &FULL_LIGHT);
	} else {
		for l in sections.iter().filter_map(|s| s.sky.as_ref()) {
			put(&mut data, l);
		}
	}
	for s in sections {
		put(&mut data, &s.block);
	}
	v1_14::play_to_client_packet_update_light::Ty {
		chunk_x: x,
		chunk_z: z,
		sky_light_mask: sky_mask,
		block_light_mask: block_mask,
		empty_sky_light_mask: 0,
		empty_block_light_mask: 0,
		data,
	}
}

pub(super) fn pack_heights(h: &[i64; 256]) -> Vec<i64> {
	signed(pack(h.iter().map(|v| *v as u32), 9, true))
}

fn heightmaps(full: bool, motion: &[i64; 256], surface: &[i64; 256]) -> Nbt {
	let maps = match full {
		true => vec![
			Nbt::new("MOTION_BLOCKING", Tag::LongArray(pack_heights(motion))),
			Nbt::new("WORLD_SURFACE", Tag::LongArray(pack_heights(surface))),
		],
		false => vec![],
	};
	Nbt::new("", Tag::Compound(maps))
}

#[derive(Default)]
struct Light13 {
	sky: Vec<Option<Vec<u8>>>,
	block: Vec<Option<Vec<u8>>>,
}

#[derive(Default)]
struct State14 {
	self_id: i32,
	no_sky: bool,
	center: Option<(i32, i32)>,
	pos: Option<(f64, f64)>,
	mob_flags: HashMap<i32, i8>,
	player_flags: HashMap<i32, i8>,
	sleeping: HashSet<i32>,
	riptide: HashSet<i32>,
	trade_window: u8,
	actions: i16,
	difficulty: u8,
	light: HashMap<(i32, i32), Light13>,
	positions: HashMap<i32, (f64, f64, f64)>,
}

fn chunk_of(x: f64, z: f64) -> (i32, i32) {
	((x / 16.0).floor() as i32, (z / 16.0).floor() as i32)
}

impl State14 {
	fn recenter(&mut self, chunk: Option<(i32, i32)>, out: &mut Vec<Client14>) {
		let far = |(a, b): (i32, i32), (c, d): (i32, i32)| {
			(a - c).abs() >= VIEW_DISTANCE || (b - d).abs() >= VIEW_DISTANCE
		};
		let player = self.pos.map(|(x, z)| chunk_of(x, z));
		let target = match (chunk, player) {
			(Some(c), Some(p)) if !far(c, p) => p,
			(Some(c), _) if self.center.is_some_and(|cur| !far(c, cur)) => return,
			(Some(c), _) => c,
			(None, Some(p)) => p,
			(None, None) => return,
		};
		if self.center != Some(target) {
			self.center = Some(target);
			out.push(Client14::UpdateViewPosition(
				v1_14::play_to_client_packet_update_view_position::Ty {
					chunk_x: target.0,
					chunk_z: target.1,
				},
			));
		}
	}

	fn forget(&mut self, id: i32) {
		self.mob_flags.remove(&id);
		self.player_flags.remove(&id);
		self.sleeping.remove(&id);
		self.riptide.remove(&id);
		self.positions.remove(&id);
	}

	fn reset(&mut self, self_id: i32, dimension: i32) {
		self.mob_flags.clear();
		self.player_flags.clear();
		self.sleeping.clear();
		self.riptide.clear();
		self.light.clear();
		self.positions.clear();
		self.self_id = self_id;
		self.no_sky = dimension != 0;
		self.center = None;
		self.pos = None;
	}

	fn pose(&self, id: i32) -> i32 {
		let f = self.player_flags.get(&id).copied().unwrap_or(0) as u8;
		match () {
			_ if f & 0x80 != 0 => 1,
			_ if self.sleeping.contains(&id) => 2,
			_ if f & 0x10 != 0 => 3,
			_ if self.riptide.contains(&id) => 4,
			_ if f & 0x02 != 0 => 5,
			_ => 0,
		}
	}
}

fn of(cx: &Session, id: i32, (from, to): (Version, Version)) -> MetadataOf {
	MetadataOf::new(&cx.known.entities, id, from, to, true)
}

pub fn village_mob_flags_1_14(
	entries: &[E13],
	of: &MetadataOf,
	cx: &mut Session,
) -> Result<Vec<E14>> {
	let flags = cx.state::<State14>().mob_flags.entry(of.key).or_default();
	let old = *flags;
	let mut given = false;
	for e in entries {
		let aggressive = match (metadata_name(OLD, of.from, e.key), &e.value) {
			(Some(MetadataKey::MobFlags), M13::Byte(b)) => {
				*flags = b & !4 | *flags & 4;
				given = true;
				continue;
			}
			(Some(MetadataKey::HandsUp | MetadataKey::SwingingArms), M13::Boolean(on)) => *on,
			(Some(MetadataKey::Flags), M13::Byte(b)) if is_illager(of.from) => *b != 0,
			_ => continue,
		};
		*flags = if aggressive { *flags | 4 } else { *flags & !4 };
		given = true;
	}
	let mut out = Vec::new();
	if given {
		of.push(&mut out, NEW, MetadataKey::MobFlags, M14::Byte(*flags));
	}
	if *flags == 0 && old == 0 {
		cx.state::<State14>().mob_flags.remove(&of.key);
	}
	Ok(out)
}

fn is_illager(entity: EntityTypeName) -> bool {
	matches!(entity.name(), "evoker" | "illusioner" | "vindicator")
}

pub fn village_mob_flags_1_13_2(
	entries: &[E14],
	of: &MetadataOf,
	_cx: &mut Session,
) -> Result<Vec<E13>> {
	let mut out = Vec::new();
	for e in entries {
		if let (Some(MetadataKey::MobFlags), M14::Byte(flags)) =
			(metadata_name(NEW, of.from, e.key), &e.value)
		{
			let on = flags & 4 != 0;
			of.push(&mut out, OLD, MetadataKey::MobFlags, M13::Byte(flags & !4));
			of.push(&mut out, OLD, MetadataKey::HandsUp, M13::Boolean(on));
			of.push(&mut out, OLD, MetadataKey::SwingingArms, M13::Boolean(on));
			if is_illager(of.from) {
				of.push(&mut out, OLD, MetadataKey::Flags, M13::Byte(on as i8));
			}
		}
	}
	Ok(out)
}

pub fn village_pose_1_14(entries: &[E13], of: &MetadataOf, cx: &mut Session) -> Result<Vec<E14>> {
	let own = cx.known.player.get(OLD) == Some(of.key);
	let st = cx.state::<State14>();
	let mut given = false;
	for e in entries {
		match (metadata_name(OLD, of.from, e.key), &e.value) {
			(Some(MetadataKey::SharedFlags), M13::Byte(b)) => {
				st.player_flags.insert(of.key, *b);
			}
			(Some(MetadataKey::LivingEntityFlags), M13::Byte(b)) => {
				match b & 4 != 0 {
					true => st.riptide.insert(of.key),
					false => st.riptide.remove(&of.key),
				};
			}
			_ => continue,
		}
		given = true;
	}
	let mut out = Vec::new();
	if given && !own {
		of.push(&mut out, NEW, MetadataKey::Pose, M14::Pose(st.pose(of.key)));
	}
	Ok(out)
}

fn armor_1_14(id: i32, entries: &[E13], cx: &Session) -> Option<Client14> {
	let horse = cx.known.entities.get(id, OLD)?;
	let armor =
		entries
			.iter()
			.find_map(|e| match (metadata_name(OLD, horse, e.key)?, &e.value) {
				(MetadataKey::Armor, M13::Int(armor)) => Some(*armor),
				_ => None,
			})?;
	let name = match armor {
		1 => "iron_horse_armor",
		2 => "golden_horse_armor",
		3 => "diamond_horse_armor",
		_ => "",
	};
	let item = RegistryKey::Item
		.id_of(NEW, name)
		.map_or(Slot::False, |item_id| {
			Slot::True(Box::new(v1_14::slot_true::Ty {
				item_id: ItemId(item_id),
				item_count: 1,
				nbt_data: None,
			}))
		});
	Some(Client14::EntityEquipment(
		v1_14::play_to_client_packet_entity_equipment::Ty {
			entity_id: id,
			slot: 4,
			item,
		},
	))
}

pub fn village_horse_armor_1_14(
	p: &v1_13_2::play_to_client_packet_entity_metadata::Ty,
	cx: &mut Session,
) -> Result<Vec<Client14>> {
	Ok(armor_1_14(p.entity_id, &p.metadata, cx)
		.into_iter()
		.collect())
}

fn bed_1_13_2(id: i32, entries: &[E14], cx: &Session) -> Option<Client13> {
	let player = cx
		.known
		.entities
		.get(id, NEW)
		.filter(|e| e.name() == "player")?;
	entries
		.iter()
		.find_map(|e| match (metadata_name(NEW, player, e.key)?, &e.value) {
			(MetadataKey::SleepingPos, M14::OptionalBlockPos(Some(at))) => {
				Some(Client13::Bed(v1_13_2::play_to_client_packet_bed::Ty {
					entity_id: id,
					location: pos13(at.clone()),
				}))
			}
			_ => None,
		})
}

pub fn village_bed_1_13_2(
	p: &v1_14::play_to_client_packet_entity_metadata::Ty,
	cx: &mut Session,
) -> Result<Vec<Client13>> {
	Ok(bed_1_13_2(p.entity_id, &p.metadata, cx)
		.into_iter()
		.collect())
}

const REPLACED: &[(&str, &str)] = &[
	("fox", "Fox"),
	("panda", "Panda"),
	("trader_llama", "Trader Llama"),
	("pillager", "Pillager"),
	("wandering_trader", "Wandering Trader"),
	("ravager", "Ravager"),
];

fn name_replacement(name: &str, metadata: &mut Vec<E13>, of: &MetadataOf) {
	if let Some((_, display)) = REPLACED.iter().find(|(n, _)| *n == name) {
		let text = serde_json::json!({ "text": display }).to_string();
		let text = M13::OptionalComponent(Some(text));
		of.fill(metadata, OLD, MetadataKey::CustomName, text);
	}
}

fn pos13(p: v1_14::position::Ty) -> v1_13_2::position::Ty {
	v1_13_2::position::Ty {
		x: p.x,
		y: p.y,
		z: p.z,
	}
}

fn particle_data_1_14(id: i32, data: P13) -> Result<(i32, P14)> {
	let id = RegistryKey::ParticleType
		.remap_id(OLD, NEW, id)
		.ok_or(Error::Dropped)?;
	let data = match data {
		P13::V3(s) => P14::V3(state(OLD, NEW, s)),
		P13::V11(d) => P14::V14(v1_14::particle_data_v14::Ty {
			red: d.red,
			green: d.green,
			blue: d.blue,
			scale: d.scale,
		}),
		P13::V20(s) => P14::V23(state(OLD, NEW, s)),
		P13::V27(s) => P14::V32(slot14(s)),
		P13::Default(_) => P14::Default(id),
	};
	Ok((id, data))
}

fn particle_data_1_13_2(id: i32, data: P14) -> Result<(i32, P13)> {
	let id = RegistryKey::ParticleType
		.remap_id(NEW, OLD, id)
		.ok_or(Error::Dropped)?;
	let data = match data {
		P14::V3(s) => P13::V3(state(NEW, OLD, s)),
		P14::V14(d) => P13::V11(v1_13_2::particle_data_v11::Ty {
			red: d.red,
			green: d.green,
			blue: d.blue,
			scale: d.scale,
		}),
		P14::V23(s) => P13::V20(state(NEW, OLD, s)),
		P14::V32(s) => P13::V27(slot13(s)),
		P14::Default(_) => P13::Default(id),
	};
	Ok((id, data))
}

fn particle_1_14(p: v1_13_2::particle::Ty) -> Result<v1_14::particle::Ty> {
	let (particle_id, data) = particle_data_1_14(p.particle_id, p.data)?;
	Ok(v1_14::particle::Ty { particle_id, data })
}

fn particle_1_13_2(p: v1_14::particle::Ty) -> Result<v1_13_2::particle::Ty> {
	let (particle_id, data) = particle_data_1_13_2(p.particle_id, p.data)?;
	Ok(v1_13_2::particle::Ty { particle_id, data })
}

pub fn village_particle_1_14(
	p: v1_13_2::particle::Ty,
	_cx: &mut Session,
) -> Result<v1_14::particle::Ty> {
	particle_1_14(p)
}

pub fn village_particle_1_13_2(
	p: v1_14::particle::Ty,
	_cx: &mut Session,
) -> Result<v1_13_2::particle::Ty> {
	particle_1_13_2(p)
}

pub fn village_world_particles_1_14(
	p: v1_13_2::play_to_client_packet_world_particles::Ty,
	_cx: &mut Session,
) -> Result<v1_14::play_to_client_packet_world_particles::Ty> {
	let (particle_id, data) = particle_data_1_14(p.particle_id, p.data)?;
	Ok(v1_14::play_to_client_packet_world_particles::Ty {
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
		data,
	})
}

pub fn village_world_particles_1_13_2(
	p: v1_14::play_to_client_packet_world_particles::Ty,
	_cx: &mut Session,
) -> Result<v1_13_2::play_to_client_packet_world_particles::Ty> {
	let (particle_id, data) = particle_data_1_13_2(p.particle_id, p.data)?;
	Ok(v1_13_2::play_to_client_packet_world_particles::Ty {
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
		data,
	})
}

fn difficulty_14(d: u8) -> v1_14::play_to_client_packet_difficulty_difficulty::Ty {
	use v1_14::play_to_client_packet_difficulty_difficulty::Ty as D;
	match d {
		0 => D::Peaceful,
		1 => D::Easy,
		2 => D::Normal,
		3 => D::Hard,
		n => D::Default(n),
	}
}

fn difficulty_packet_14(d: u8) -> Client14 {
	Client14::Difficulty(v1_14::play_to_client_packet_difficulty::Ty {
		difficulty: difficulty_14(d),
		difficulty_locked: false,
	})
}

pub fn village_difficulty_1_13_2(
	d: v1_14::play_to_client_packet_difficulty::Ty,
	cx: &mut Session,
) -> Result<v1_13_2::play_to_client_packet_difficulty::Ty> {
	use v1_13_2::play_to_client_packet_difficulty::Ty as D;
	let value = v1_14::play_to_client_packet_difficulty_difficulty::virtual_tag(&d.difficulty);
	cx.state::<State14>().difficulty = value;
	Ok(match value {
		0 => D::Peaceful,
		1 => D::Easy,
		2 => D::Normal,
		3 => D::Hard,
		n => D::Default(n),
	})
}

pub fn village_login_1_14(
	p: v1_13_2::play_to_client_packet_login::Ty,
	cx: &mut Session,
) -> Result<Vec<Client14>> {
	cx.state::<State14>().reset(p.entity_id, p.dimension);
	Ok(vec![
		Client14::Login(v1_14::play_to_client_packet_login::Ty {
			entity_id: p.entity_id,
			game_mode: p.game_mode,
			dimension: p.dimension,
			max_players: p.max_players,
			level_type: p.level_type,
			view_distance: VIEW_DISTANCE,
			reduced_debug_info: p.reduced_debug_info,
		}),
		Client14::UpdateViewDistance(VIEW_DISTANCE),
		difficulty_packet_14(p.difficulty),
	])
}

pub fn village_login_1_13_2(
	p: v1_14::play_to_client_packet_login::Ty,
	cx: &mut Session,
) -> Result<Vec<Client13>> {
	let st = cx.state::<State14>();
	st.reset(p.entity_id, p.dimension);
	Ok(vec![Client13::Login(
		v1_13_2::play_to_client_packet_login::Ty {
			entity_id: p.entity_id,
			game_mode: p.game_mode,
			dimension: p.dimension,
			difficulty: st.difficulty,
			max_players: p.max_players,
			level_type: p.level_type,
			reduced_debug_info: p.reduced_debug_info,
		},
	)])
}

pub fn village_respawn_1_14(
	p: v1_13_2::play_to_client_packet_respawn::Ty,
	cx: &mut Session,
) -> Result<Vec<Client14>> {
	let st = cx.state::<State14>();
	let id = st.self_id;
	st.reset(id, p.dimension);
	Ok(vec![
		Client14::Respawn(v1_14::play_to_client_packet_respawn::Ty {
			dimension: p.dimension,
			gamemode: p.gamemode,
			level_type: p.level_type,
		}),
		difficulty_packet_14(p.difficulty),
		Client14::UpdateViewDistance(VIEW_DISTANCE),
	])
}

pub fn village_respawn_1_13_2(
	p: v1_14::play_to_client_packet_respawn::Ty,
	cx: &mut Session,
) -> Result<Vec<Client13>> {
	let st = cx.state::<State14>();
	let id = st.self_id;
	st.reset(id, p.dimension);
	Ok(vec![Client13::Respawn(
		v1_13_2::play_to_client_packet_respawn::Ty {
			dimension: p.dimension,
			difficulty: st.difficulty,
			gamemode: p.gamemode,
			level_type: p.level_type,
		},
	)])
}

pub fn village_position_1_14(
	p: v1_13_2::play_to_client_packet_position::Ty,
	cx: &mut Session,
) -> Result<Vec<Client14>> {
	let st = cx.state::<State14>();
	let (ox, oz) = st.pos.unwrap_or((0.0, 0.0));
	let x = if p.flags & 0x01 != 0 { ox + p.x } else { p.x };
	let z = if p.flags & 0x04 != 0 { oz + p.z } else { p.z };
	st.pos = Some((x, z));
	let mut out = Vec::new();
	st.recenter(None, &mut out);
	out.push(Client14::Position(p));
	Ok(out)
}

pub fn village_position_1_13_2(
	p: v1_14::play_to_server_packet_position::Ty,
	cx: &mut Session,
) -> Result<v1_13_2::play_to_server_packet_position::Ty> {
	cx.state::<State14>().pos = Some((p.x, p.z));
	Ok(p)
}

pub fn village_position_look_1_13_2(
	p: v1_14::play_to_server_packet_position_look::Ty,
	cx: &mut Session,
) -> Result<v1_13_2::play_to_server_packet_position_look::Ty> {
	cx.state::<State14>().pos = Some((p.x, p.z));
	Ok(p)
}

pub fn village_vehicle_move_1_13_2(
	p: v1_14::play_to_server_packet_vehicle_move::Ty,
	cx: &mut Session,
) -> Result<v1_13_2::play_to_server_packet_vehicle_move::Ty> {
	cx.state::<State14>().pos = Some((p.x, p.z));
	Ok(p)
}

pub fn village_map_chunk_1_14(
	p: v1_13_2::play_to_client_packet_map_chunk::Ty,
	cx: &mut Session,
) -> Result<Vec<Client14>> {
	let (mut surface, mut motion) = ([0i64; 256], [0i64; 256]);
	let mut counts = Vec::with_capacity(p.chunk_data.sections.len());
	let mut sections: Vec<VillageSection> = present(p.bit_map, p.chunk_data.sections.len())?
		.zip(p.chunk_data.sections)
		.map(|(y, s)| {
			let light = s.light.unwrap_or_else(|| SectionLight {
				block: vec![0; 2048],
				sky: None,
			});
			VillageSection {
				y,
				states: ids(&remap(OLD, NEW, s.states)),
				block: light.block,
				sky: light.sky,
			}
		})
		.collect();
	for sec in &sections {
		let mut count = 0i16;
		for (i, s) in sec.states.iter().enumerate() {
			let f = flag(*s);
			let top = (sec.y * 16 + i / 256 + 1) as i64;
			if f & SOLID != 0 {
				count += 1;
				surface[i & 255] = top;
			}
			if f & MOTION != 0 {
				motion[i & 255] = top;
			}
		}
		counts.push(count);
	}
	fix_light(&mut sections);
	let light = light_1_14(p.x, p.z, p.ground_up, &sections, &surface);
	let mut out = Vec::new();
	cx.state::<State14>().recenter(Some((p.x, p.z)), &mut out);
	out.push(Client14::UpdateLight(light));
	out.push(Client14::MapChunk(
		v1_14::play_to_client_packet_map_chunk::Ty {
			x: p.x,
			z: p.z,
			ground_up: p.ground_up,
			bit_map: p.bit_map,
			heightmaps: heightmaps(p.ground_up, &motion, &surface),
			chunk_data: ChunkColumn {
				sections: sections
					.into_iter()
					.zip(counts)
					.map(|(s, count)| ColumnSection {
						count,
						states: states(s.states.into_iter()),
						light: None,
					})
					.collect(),
				biomes: p.chunk_data.biomes,
			},
			block_entities: p.block_entities,
		},
	));
	Ok(out)
}

pub fn village_update_light_1_13_2(
	p: v1_14::play_to_client_packet_update_light::Ty,
	cx: &mut Session,
) -> Result<Vec<Client13>> {
	let light = &mut cx.state::<State14>().light;
	let at = (p.chunk_x, p.chunk_z);
	if light.len() >= MAX_COLUMNS && !light.contains_key(&at) {
		return unconvertible("light for more chunks than a client can see");
	}
	let entry = light.entry(at).or_default();
	entry.sky.resize(18, None);
	entry.block.resize(18, None);
	let mut data = Input::new(&p.data);
	for (mask, empty, arrays) in [
		(p.sky_light_mask, p.empty_sky_light_mask, &mut entry.sky),
		(
			p.block_light_mask,
			p.empty_block_light_mask,
			&mut entry.block,
		),
	] {
		for (i, a) in arrays.iter_mut().enumerate() {
			if empty & 1 << i != 0 {
				*a = Some(Vec::new());
			}
		}
		for (i, light) in light_arrays(&mut data, mask)? {
			if let Some(a) = arrays.get_mut(i) {
				*a = Some(light);
			}
		}
	}
	Ok(vec![])
}

pub fn village_unload_chunk_1_13_2(
	p: v1_14::play_to_client_packet_unload_chunk::Ty,
	cx: &mut Session,
) -> Result<Vec<Client13>> {
	cx.state::<State14>().light.remove(&(p.chunk_x, p.chunk_z));
	Ok(vec![Client13::UnloadChunk(p)])
}

pub fn village_map_chunk_1_13_2(
	p: v1_14::play_to_client_packet_map_chunk::Ty,
	cx: &mut Session,
) -> Result<Vec<Client13>> {
	let st = cx.state::<State14>();
	let light = st.light.remove(&(p.x, p.z)).unwrap_or_default();
	let array =
		|arrays: &[Option<Vec<u8>>], y: usize, fill: u8| match arrays.get(y + 1).cloned().flatten()
		{
			None => vec![fill; 2048],
			Some(a) if a.is_empty() => vec![0; 2048],
			Some(a) => a,
		};
	let sections = present(p.bit_map, p.chunk_data.sections.len())?
		.zip(p.chunk_data.sections)
		.map(|(y, s)| ColumnSection {
			count: 0,
			states: remap(NEW, OLD, s.states),
			light: Some(SectionLight {
				block: array(&light.block, y, 0),
				sky: (!st.no_sky).then(|| array(&light.sky, y, 0xff)),
			}),
		})
		.collect();
	Ok(vec![Client13::MapChunk(
		v1_13_2::play_to_client_packet_map_chunk::Ty {
			x: p.x,
			z: p.z,
			ground_up: p.ground_up,
			bit_map: p.bit_map,
			chunk_data: ChunkColumn {
				sections,
				biomes: p.chunk_data.biomes,
			},
			block_entities: p.block_entities,
		},
	)])
}

const MINECARTS: [&str; 7] = [
	"minecart",
	"chest_minecart",
	"furnace_minecart",
	"tnt_minecart",
	"spawner_minecart",
	"hopper_minecart",
	"command_block_minecart",
];

fn object_1_14(ty: i8, data: i32) -> Option<&'static str> {
	match RegistryKey::Object.name_of(OLD, (ty as u8).into())? {
		"minecart" => Some(
			usize::try_from(data)
				.ok()
				.and_then(|d| MINECARTS.get(d))
				.copied()
				.unwrap_or("minecart"),
		),
		name => Some(name),
	}
}

fn object_1_13_2(name: &str) -> Option<(i8, Option<i32>)> {
	let objects = RegistryKey::Object.list(OLD)?;
	match MINECARTS.iter().position(|m| *m == name) {
		Some(variant) => Some((objects.id("minecart")? as i8, Some(variant as i32))),
		None => Some((objects.id(name)? as i8, None)),
	}
}

fn is_arrow(name: &str) -> bool {
	matches!(name, "arrow" | "spectral_arrow" | "trident")
}

pub fn village_spawn_entity_1_14(
	p: v1_13_2::play_to_client_packet_spawn_entity::Ty,
	_cx: &mut Session,
) -> Result<Vec<Client14>> {
	let Some(name) = object_1_14(p.r#type, p.object_data) else {
		return Ok(vec![]);
	};
	let Some(ty) = RegistryKey::EntityType.id_of(NEW, name) else {
		return Ok(vec![]);
	};
	let data = match name {
		"falling_block" => state(OLD, NEW, p.object_data),
		n if is_arrow(n) => p.object_data - 1,
		_ => p.object_data,
	};
	let velocity = (is_arrow(name) || name == "item" && p.object_data > 0).then(|| {
		Client14::EntityVelocity(v1_14::play_to_client_packet_entity_velocity::Ty {
			entity_id: p.entity_id,
			velocity: p.velocity.clone(),
		})
	});
	let mut out = vec![Client14::SpawnEntity(
		v1_14::play_to_client_packet_spawn_entity::Ty {
			entity_id: p.entity_id,
			object_uuid: p.object_uuid,
			r#type: EntityType(ty),
			x: p.x,
			y: p.y,
			z: p.z,
			pitch: p.pitch,
			yaw: p.yaw,
			object_data: data,
			velocity: p.velocity,
		},
	)];
	out.extend(velocity);
	Ok(out)
}

pub fn village_spawn_entity_1_13_2(
	p: v1_14::play_to_client_packet_spawn_entity::Ty,
	cx: &mut Session,
) -> Result<Vec<Client13>> {
	let name = entity_name(NEW, p.r#type.0);
	let Some((ty, fixed)) = object_1_13_2(name) else {
		return Ok(vec![]);
	};
	let st = cx.state::<State14>();
	st.positions.insert(p.entity_id, (p.x, p.y, p.z));
	let data = match name {
		"falling_block" => state(NEW, OLD, p.object_data),
		n if is_arrow(n) => p.object_data + 1,
		_ => fixed.unwrap_or(p.object_data),
	};
	Ok(vec![Client13::SpawnEntity(
		v1_13_2::play_to_client_packet_spawn_entity::Ty {
			entity_id: p.entity_id,
			object_uuid: p.object_uuid,
			r#type: ty,
			x: p.x,
			y: p.y,
			z: p.z,
			pitch: p.pitch,
			yaw: p.yaw,
			object_data: data,
			velocity: p.velocity,
		},
	)])
}

pub fn village_spawn_entity_living_1_14(
	p: v1_13_2::play_to_client_packet_spawn_entity_living::Ty,
	cx: &mut Session,
) -> Result<Vec<Client14>> {
	let Some(mut ty) = RegistryKey::EntityType.remap_id(OLD, NEW, p.r#type) else {
		return Ok(vec![]);
	};
	let name = entity_name(NEW, ty);
	let tamed = p
		.metadata
		.iter()
		.filter(|e| metadata_name(OLD, EntityTypeName::Ocelot, e.key) == Some(MetadataKey::Type))
		.any(|e| matches!(e.value, M13::Int(v) if v != 0));
	if let (true, Some(cat)) = (
		name == "ocelot" && tamed,
		RegistryKey::EntityType.id_of(NEW, "cat"),
	) {
		ty = cat;
		let cat = EntityTypeName::Cat;
		cx.known.entities.became(p.entity_id, OLD, NEW, cat);
	}
	cx.state::<State14>().forget(p.entity_id);
	let extra = armor_1_14(p.entity_id, &p.metadata, cx);
	let of = of(cx, p.entity_id, (OLD, NEW));
	let metadata = up_v1_13_2_1_14_metadata(p.metadata, of, cx)?;
	let mut out = vec![Client14::SpawnEntityLiving(
		v1_14::play_to_client_packet_spawn_entity_living::Ty {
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
	)];
	out.extend(extra);
	Ok(out)
}

pub fn village_spawn_entity_living_1_13_2(
	p: v1_14::play_to_client_packet_spawn_entity_living::Ty,
	cx: &mut Session,
) -> Result<Vec<Client13>> {
	let Some(ty) = RegistryKey::EntityType.remap_id(NEW, OLD, p.r#type.0) else {
		return Ok(vec![]);
	};
	let name = entity_name(NEW, p.r#type.0);
	let st = cx.state::<State14>();
	st.forget(p.entity_id);
	st.positions.insert(p.entity_id, (p.x, p.y, p.z));
	let of = of(cx, p.entity_id, (NEW, OLD));
	let mut metadata = down_v1_13_2_1_14_metadata(p.metadata, of, cx)?;
	let of = self::of(cx, p.entity_id, (NEW, OLD));
	name_replacement(name, &mut metadata, &of);
	Ok(vec![Client13::SpawnEntityLiving(
		v1_13_2::play_to_client_packet_spawn_entity_living::Ty {
			entity_id: p.entity_id,
			entity_uuid: p.entity_uuid,
			r#type: ty,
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

pub fn village_named_entity_spawn_1_14(
	p: v1_13_2::play_to_client_packet_named_entity_spawn::Ty,
	cx: &mut Session,
) -> Result<Vec<Client14>> {
	cx.state::<State14>().forget(p.entity_id);
	let of = of(cx, p.entity_id, (OLD, NEW));
	let metadata = up_v1_13_2_1_14_metadata(p.metadata, of, cx)?;
	Ok(vec![Client14::NamedEntitySpawn(
		v1_14::play_to_client_packet_named_entity_spawn::Ty {
			entity_id: p.entity_id,
			player_uuid: p.player_uuid,
			x: p.x,
			y: p.y,
			z: p.z,
			yaw: p.yaw,
			pitch: p.pitch,
			metadata,
		},
	)])
}

pub fn village_named_entity_spawn_1_13_2(
	p: v1_14::play_to_client_packet_named_entity_spawn::Ty,
	cx: &mut Session,
) -> Result<Vec<Client13>> {
	let st = cx.state::<State14>();
	st.forget(p.entity_id);
	st.positions.insert(p.entity_id, (p.x, p.y, p.z));
	let extra = bed_1_13_2(p.entity_id, &p.metadata, cx);
	let of = of(cx, p.entity_id, (NEW, OLD));
	let metadata = down_v1_13_2_1_14_metadata(p.metadata, of, cx)?;
	let mut out = vec![Client13::NamedEntitySpawn(
		v1_13_2::play_to_client_packet_named_entity_spawn::Ty {
			entity_id: p.entity_id,
			player_uuid: p.player_uuid,
			x: p.x,
			y: p.y,
			z: p.z,
			yaw: p.yaw,
			pitch: p.pitch,
			metadata,
		},
	)];
	out.extend(extra);
	Ok(out)
}

pub fn village_entity_equipment_1_13_2(
	p: v1_14::play_to_client_packet_entity_equipment::Ty,
	cx: &mut Session,
) -> Result<Vec<Client13>> {
	let item = slot13(p.item);
	let horse = cx.entity(NEW, p.entity_id) == "horse";
	if !horse {
		return Ok(vec![Client13::EntityEquipment(
			v1_13_2::play_to_client_packet_entity_equipment::Ty {
				entity_id: p.entity_id,
				slot: p.slot,
				item,
			},
		)]);
	}
	let armor = match item_name(OLD, &item) {
		"" => 0,
		"iron_horse_armor" => 1,
		"golden_horse_armor" => 2,
		"diamond_horse_armor" => 3,
		_ => return Ok(vec![]),
	};
	let mut metadata = Vec::new();
	let of = of(cx, p.entity_id, (NEW, OLD));
	of.push(&mut metadata, OLD, MetadataKey::Armor, M13::Int(armor));
	Ok(vec![Client13::EntityMetadata(
		v1_13_2::play_to_client_packet_entity_metadata::Ty {
			entity_id: p.entity_id,
			metadata,
		},
	)])
}

pub fn village_entity_status_1_13_2(
	p: v1_14::play_to_client_packet_entity_status::Ty,
	cx: &mut Session,
) -> Result<Vec<Client13>> {
	if p.entity_status != 3 {
		return Ok(vec![Client13::EntityStatus(p)]);
	}
	if Some(p.entity_id) == cx.known.player.get(NEW) {
		return Ok(vec![]);
	}
	let player = cx.entity(NEW, p.entity_id) == "player";
	let id = p.entity_id;
	let mut out = vec![Client13::EntityStatus(p)];
	if player {
		out.extend((0..6).map(|slot| {
			Client13::EntityEquipment(v1_13_2::play_to_client_packet_entity_equipment::Ty {
				entity_id: id,
				slot,
				item: Slot::False,
			})
		}));
	}
	Ok(out)
}

fn moved(cx: &mut Session, id: i32, to: impl FnOnce((f64, f64, f64)) -> (f64, f64, f64)) {
	let positions = &mut cx.state::<State14>().positions;
	if let Some(at) = positions.get_mut(&id) {
		*at = to(*at);
	}
}

fn relative(d: i16) -> f64 {
	d as f64 / 4096.0
}

pub fn village_entity_teleport_1_13_2(
	p: v1_14::play_to_client_packet_entity_teleport::Ty,
	cx: &mut Session,
) -> Result<Vec<Client13>> {
	cx.state::<State14>()
		.positions
		.insert(p.entity_id, (p.x, p.y, p.z));
	Ok(vec![Client13::EntityTeleport(p)])
}

pub fn village_rel_entity_move_1_13_2(
	p: v1_14::play_to_client_packet_rel_entity_move::Ty,
	cx: &mut Session,
) -> Result<Vec<Client13>> {
	moved(cx, p.entity_id, |(x, y, z)| {
		(
			x + relative(p.d_x),
			y + relative(p.d_y),
			z + relative(p.d_z),
		)
	});
	Ok(vec![Client13::RelEntityMove(p)])
}

pub fn village_entity_move_look_1_13_2(
	p: v1_14::play_to_client_packet_entity_move_look::Ty,
	cx: &mut Session,
) -> Result<Vec<Client13>> {
	moved(cx, p.entity_id, |(x, y, z)| {
		(
			x + relative(p.d_x),
			y + relative(p.d_y),
			z + relative(p.d_z),
		)
	});
	Ok(vec![Client13::EntityMoveLook(p)])
}

pub fn village_entity_sound_effect_1_13_2(
	p: v1_14::play_to_client_packet_entity_sound_effect::Ty,
	cx: &mut Session,
) -> Result<Vec<Client13>> {
	let Some(sound_id) = RegistryKey::SoundEvent.remap_id(NEW, OLD, p.sound_id.0) else {
		return Ok(vec![]);
	};
	let Some((x, y, z)) = cx.state::<State14>().positions.get(&p.entity_id).copied() else {
		return Ok(vec![]);
	};
	Ok(vec![Client13::SoundEffect(
		v1_13_2::play_to_client_packet_sound_effect::Ty {
			sound_id: SoundId(sound_id),
			sound_category: p.sound_category,
			x: (x * 8.0) as i32,
			y: (y * 8.0) as i32,
			z: (z * 8.0) as i32,
			volume: p.volume,
			pitch: p.pitch,
		},
	)])
}

fn self_moved(cx: &mut Session, x: f64, y: f64, z: f64) {
	let st = cx.state::<State14>();
	let id = st.self_id;
	st.positions.insert(id, (x, y, z));
}

pub fn village_player_position_1_14(
	p: v1_13_2::play_to_server_packet_position::Ty,
	cx: &mut Session,
) -> Result<v1_14::play_to_server_packet_position::Ty> {
	self_moved(cx, p.x, p.y, p.z);
	Ok(p)
}

pub fn village_player_position_look_1_14(
	p: v1_13_2::play_to_server_packet_position_look::Ty,
	cx: &mut Session,
) -> Result<v1_14::play_to_server_packet_position_look::Ty> {
	self_moved(cx, p.x, p.y, p.z);
	Ok(p)
}

pub fn village_teleport_1_13_2(
	p: v1_14::play_to_client_packet_position::Ty,
	cx: &mut Session,
) -> Result<Vec<Client13>> {
	let st = cx.state::<State14>();
	let id = st.self_id;
	let (ox, oy, oz) = st.positions.get(&id).copied().unwrap_or_default();
	let axis = |bit: i8, old: f64, new: f64| if p.flags & bit != 0 { old + new } else { new };
	st.positions
		.insert(id, (axis(1, ox, p.x), axis(2, oy, p.y), axis(4, oz, p.z)));
	Ok(vec![Client13::Position(p)])
}

fn forget_all(ids: &[i32], cx: &mut Session) {
	let st = cx.state::<State14>();
	for id in ids {
		st.forget(*id);
	}
}

pub fn village_entity_destroy_1_14(
	ids: &mut Vec<i32>,
	_from: Version,
	_to: Version,
	cx: &mut Session,
) -> Result<()> {
	forget_all(ids, cx);
	Ok(())
}

fn sleeping_1_14(
	id: i32,
	bed: Option<v1_14::position::Ty>,
	pose: Option<i32>,
	cx: &Session,
) -> Vec<E14> {
	let of = of(cx, id, (OLD, NEW));
	let mut out = Vec::new();
	let bed = M14::OptionalBlockPos(bed);
	of.push(&mut out, NEW, MetadataKey::SleepingPos, bed);
	if let Some(pose) = pose {
		of.push(&mut out, NEW, MetadataKey::Pose, M14::Pose(pose));
	}
	out
}

pub fn village_bed_1_14(
	p: v1_13_2::play_to_client_packet_bed::Ty,
	cx: &mut Session,
) -> Result<Vec<Client14>> {
	let st = cx.state::<State14>();
	st.sleeping.insert(p.entity_id);
	let location = v1_14::position::Ty {
		x: p.location.x,
		y: p.location.y,
		z: p.location.z,
	};
	let pose = (p.entity_id != st.self_id).then(|| st.pose(p.entity_id));
	let metadata = sleeping_1_14(p.entity_id, Some(location), pose, cx);
	Ok(vec![Client14::EntityMetadata(
		v1_14::play_to_client_packet_entity_metadata::Ty {
			entity_id: p.entity_id,
			metadata,
		},
	)])
}

pub fn village_animation_1_14(
	p: v1_13_2::play_to_client_packet_animation::Ty,
	cx: &mut Session,
) -> Result<Vec<Client14>> {
	let id = p.entity_id;
	let wake = p.animation == 2;
	let mut out = vec![Client14::Animation(p)];
	if wake {
		let st = cx.state::<State14>();
		st.sleeping.remove(&id);
		let pose = (id != st.self_id).then(|| st.pose(id));
		let metadata = sleeping_1_14(id, None, pose, cx);
		out.push(Client14::EntityMetadata(
			v1_14::play_to_client_packet_entity_metadata::Ty {
				entity_id: id,
				metadata,
			},
		));
	}
	Ok(out)
}

fn window_type_1_14(kind: &str, slots: u8) -> Option<i32> {
	Some(match kind.strip_prefix("minecraft:").unwrap_or(kind) {
		"crafting_table" => 11,
		"furnace" => 13,
		"dropper" | "dispenser" => 6,
		"enchanting_table" => 12,
		"brewing_stand" => 10,
		"villager" => 18,
		"beacon" => 8,
		"anvil" => 7,
		"hopper" => 15,
		"shulker_box" => 19,
		_ if (9..=54).contains(&slots) && slots % 9 == 0 => slots as i32 / 9 - 1,
		_ => return None,
	})
}

fn window_type_1_13_2(id: i32) -> Option<(&'static str, u8, Option<&'static str>)> {
	Some(match id {
		0..=5 => ("minecraft:container", (id as u8 + 1) * 9, None),
		6 => ("minecraft:dropper", 9, None),
		7 => ("minecraft:anvil", 0, None),
		8 => ("minecraft:beacon", 1, None),
		9 => ("minecraft:furnace", 3, Some("Blast Furnace")),
		10 => ("minecraft:brewing_stand", 5, None),
		11 => ("minecraft:crafting_table", 0, None),
		12 => ("minecraft:enchanting_table", 0, None),
		13 => ("minecraft:furnace", 3, None),
		14 => ("minecraft:furnace", 3, Some("Grindstone")),
		15 => ("minecraft:hopper", 5, None),
		18 => ("minecraft:villager", 0, None),
		19 => ("minecraft:shulker_box", 27, None),
		20 => ("minecraft:furnace", 3, Some("Smoker")),
		21 => ("minecraft:anvil", 0, Some("Cartography Table")),
		_ => return None,
	})
}

fn window_title_1_13_2(id: i32, title: String, fallback: Option<&str>) -> String {
	let translated = serde_json::from_str::<serde_json::Value>(&title)
		.ok()
		.and_then(|v| {
			v.get("translate")
				.and_then(|t| t.as_str())
				.map(str::to_owned)
		});
	match (id, translated, fallback) {
		(2, Some(key), _) if key == "container.barrel" => {
			serde_json::json!({ "text": "Barrel" }).to_string()
		}
		(_, Some(_), Some(name)) => serde_json::json!({ "text": name }).to_string(),
		_ => title,
	}
}

pub fn village_open_window_1_14(
	p: v1_13_2::play_to_client_packet_open_window::Ty,
	cx: &mut Session,
) -> Result<Vec<Client14>> {
	use v1_13_2::play_to_client_packet_open_window_entity_id::Ty as Horse;
	if let Horse::EntityHorse(entity_id) = p.entity_id {
		return Ok(vec![Client14::OpenHorseWindow(
			v1_14::play_to_client_packet_open_horse_window::Ty {
				window_id: p.window_id,
				nb_slots: p.slot_count as i32,
				entity_id,
			},
		)]);
	}
	let Some(ty) = window_type_1_14(&p.inventory_type, p.slot_count) else {
		return unconvertible(format!(
			"no 1.14 window for {} with {} slots",
			p.inventory_type, p.slot_count
		));
	};
	if ty == 18 {
		cx.state::<State14>().trade_window = p.window_id;
	}
	Ok(vec![Client14::OpenWindow(
		v1_14::play_to_client_packet_open_window::Ty {
			window_id: p.window_id as i32,
			inventory_type: ty,
			window_title: p.window_title,
		},
	)])
}

pub fn village_open_window_1_13_2(
	p: v1_14::play_to_client_packet_open_window::Ty,
	cx: &mut Session,
) -> Result<Vec<Client13>> {
	let Some((kind, slots, fallback)) = window_type_1_13_2(p.inventory_type) else {
		return Ok(vec![]);
	};
	if kind == "minecraft:villager" {
		cx.state::<State14>().trade_window = p.window_id as u8;
	}
	Ok(vec![Client13::OpenWindow(
		v1_13_2::play_to_client_packet_open_window::Ty {
			window_id: p.window_id as u8,
			entity_id: v1_13_2::play_to_client_packet_open_window_entity_id::Ty::Default(
				kind.to_owned(),
			),
			inventory_type: kind.to_owned(),
			window_title: window_title_1_13_2(p.inventory_type, p.window_title, fallback),
			slot_count: slots,
		},
	)])
}

fn bad(e: impl std::fmt::Debug) -> Error {
	Error::Unconvertible(format!("malformed payload: {e:?}"))
}

fn trade_list_1_14(
	data: &[u8],
	cx: &mut Session,
) -> Result<v1_14::play_to_client_packet_trade_list::Ty> {
	let mut input = Input::new(data);
	let window_id = pds_i32be::deserialize(&mut input).map_err(bad)?;
	let count = pds_u8::deserialize(&mut input).map_err(bad)?;
	let slot = |input: &mut Input| v1_13_2::slot::deserialize(input).map(slot14).map_err(bad);
	let trades = (0..count)
		.map(|_| {
			let input_item1 = slot(&mut input)?;
			let output_item = slot(&mut input)?;
			let input_item2 = match pds_bool::deserialize(&mut input).map_err(bad)? {
				true => Some(slot(&mut input)?),
				false => None,
			};
			Ok(v1_14::play_to_client_packet_trade_list_trades_items::Ty {
				input_item1,
				output_item,
				input_item2,
				trade_disabled: pds_bool::deserialize(&mut input).map_err(bad)?,
				nb_trade_uses: pds_i32be::deserialize(&mut input).map_err(bad)?,
				maximum_nb_trade_uses: pds_i32be::deserialize(&mut input).map_err(bad)?,
				xp: 0,
				special_price: 0,
				price_multiplier: 0.0,
			})
		})
		.collect::<Result<Vec<_>>>()?;
	cx.state::<State14>().trade_window = window_id as u8;
	Ok(v1_14::play_to_client_packet_trade_list::Ty {
		window_id,
		trades,
		villager_level: 0,
		experience: 0,
		is_regular_villager: false,
	})
}

pub fn village_custom_payload_1_14(
	p: v1_13_2::play_to_client_packet_custom_payload::Ty,
	cx: &mut Session,
) -> Result<Vec<Client14>> {
	Ok(vec![
		match p.channel.strip_prefix("minecraft:").unwrap_or(&p.channel) {
			"trader_list" => Client14::TradeList(trade_list_1_14(&p.data, cx)?),
			"book_open" => {
				Client14::OpenBook(pds_varint::deserialize(&mut Input::new(&p.data)).map_err(bad)?)
			}
			_ => Client14::CustomPayload(p),
		},
	])
}

fn payload_13(channel: &str, data: Vec<u8>) -> Client13 {
	Client13::CustomPayload(v1_13_2::play_to_client_packet_custom_payload::Ty {
		channel: channel.to_owned(),
		data,
	})
}

pub fn village_open_book_1_13_2(hand: i32, _cx: &mut Session) -> Result<Vec<Client13>> {
	let mut o = Output::new();
	pds_varint::serialize(&hand, &mut o).map_err(bad)?;
	Ok(vec![payload_13("minecraft:book_open", o.into_inner())])
}

pub fn village_trade_list_1_13_2(
	p: v1_14::play_to_client_packet_trade_list::Ty,
	_cx: &mut Session,
) -> Result<Vec<Client13>> {
	let mut o = Output::new();
	pds_i32be::serialize(&p.window_id, &mut o).map_err(bad)?;
	pds_u8::serialize(&(p.trades.len() as u8), &mut o).map_err(bad)?;
	for t in p.trades {
		v1_13_2::slot::serialize(&slot13(t.input_item1), &mut o).map_err(bad)?;
		v1_13_2::slot::serialize(&slot13(t.output_item), &mut o).map_err(bad)?;
		pds_bool::serialize(&t.input_item2.is_some(), &mut o).map_err(bad)?;
		if let Some(s) = t.input_item2 {
			v1_13_2::slot::serialize(&slot13(s), &mut o).map_err(bad)?;
		}
		pds_bool::serialize(&t.trade_disabled, &mut o).map_err(bad)?;
		pds_i32be::serialize(&t.nb_trade_uses, &mut o).map_err(bad)?;
		pds_i32be::serialize(&t.maximum_nb_trade_uses, &mut o).map_err(bad)?;
	}
	Ok(vec![payload_13("minecraft:trader_list", o.into_inner())])
}

pub fn village_select_trade_1_13_2(slot: i32, cx: &mut Session) -> Result<Vec<Server13>> {
	let st = cx.state::<State14>();
	st.actions = st.actions.wrapping_add(1);
	let stone = RegistryKey::Item.id_of(OLD, "stone").unwrap_or(1);
	let resync = Nbt::new(
		"",
		Tag::Compound(vec![Nbt::new("force_resync", Tag::Double(f64::NAN))]),
	);
	Ok(vec![
		Server13::SelectTrade(slot),
		Server13::WindowClick(v1_13_2::play_to_server_packet_window_click::Ty {
			window_id: st.trade_window,
			slot: -999,
			mouse_button: 2,
			action: i16::MIN.wrapping_add(st.actions),
			mode: 5,
			item: Slot::True(Box::new(v1_13_2::slot_true::Ty {
				item_id: ItemId(stone),
				item_count: 1,
				nbt_data: Some(resync),
			})),
		}),
	])
}

type Statistic = v1_13_2::play_to_client_packet_statistics_items::Ty;

pub(super) fn statistic(
	s: Statistic,
	from: Version,
	to: Version,
	custom: i32,
) -> Result<Statistic> {
	let id = match s.category_id {
		0 => RegistryKey::Block.remap_id(from, to, s.statistic_id),
		1..=5 => RegistryKey::Item.remap_id(from, to, s.statistic_id),
		6 | 7 => RegistryKey::EntityType.remap_id(from, to, s.statistic_id),
		_ => (0..custom)
			.contains(&s.statistic_id)
			.then_some(s.statistic_id),
	};
	Ok(Statistic {
		statistic_id: id.ok_or(Error::Dropped)?,
		..s
	})
}

pub fn village_statistic(
	s: Statistic,
	from: Version,
	to: Version,
	_cx: &mut Session,
) -> Result<Statistic> {
	statistic(s, from, to, CUSTOM_STATISTICS)
}
