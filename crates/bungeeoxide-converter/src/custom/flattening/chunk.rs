use crate::custom::ids::DYES;
use crate::custom::ids::{BlockId, BlockState, LegacyBlock, packed_block, split_block};
use crate::generated::convert::v1_7::legacy_block_id::LegacyBlockId;
use std::collections::HashMap;
use std::sync::OnceLock;

use bungeeoxide_nbt::{CompoundExt, CompoundVecExt, Entry, Payload};

use super::blocks::{
	FLAT, OLD, block_of_legacy, legacy_of_block, new_states, raw_of_state, state_of_raw,
};
use super::connect::{self, Columns, block_name, prop};
use super::items::legacy_item;
use super::nbtx::{children, invert_colors, root};
use super::text::legacy_to_json;
use crate::custom::sections::{LegacyState, present, states};
use crate::generated::convert::{RegistryKey, v1_12_2 as a, v1_13 as b};
use crate::pds::convert::Result;
use crate::session::Session;
use bungeeoxide_pds_natives::{ChunkColumn, ColumnSection};

type Client12 = a::play_to_client_packet::Ty;
type Client13 = b::play_to_client_packet::Ty;
type Chunk = b::play_to_client_packet_map_chunk::Ty;
type Position = b::position::Ty;

struct Section {
	index: usize,
	states: Vec<u32>,
}

#[derive(Clone, Copy, PartialEq)]
enum Special {
	None,
	Pot,
	Bed,
	Banner,
	WallBanner,
	Skull,
	WallSkull,
}

fn special(state: u32) -> Special {
	static TABLE: OnceLock<Vec<Special>> = OnceLock::new();
	let table = TABLE.get_or_init(|| {
		(0..new_states().len())
			.map(|s| match block_name(s) {
				Some("flower_pot") => Special::Pot,
				Some(n) if n.starts_with("potted_") => Special::Pot,
				Some("red_bed") => Special::Bed,
				Some("white_banner") => Special::Banner,
				Some("white_wall_banner") => Special::WallBanner,
				Some("skeleton_skull") => Special::Skull,
				Some("skeleton_wall_skull") => Special::WallSkull,
				_ => Special::None,
			})
			.collect()
	});
	table.get(state as usize).copied().unwrap_or(Special::None)
}

const SKULLS: [(&str, &str); 6] = [
	("skeleton_skull", "skeleton_wall_skull"),
	("wither_skeleton_skull", "wither_skeleton_wall_skull"),
	("zombie_head", "zombie_wall_head"),
	("player_head", "player_wall_head"),
	("creeper_head", "creeper_wall_head"),
	("dragon_head", "dragon_wall_head"),
];

fn with_block(orig: u32, name: &str, overrides: &[(&str, String)]) -> Option<u32> {
	let (_, block) = RegistryKey::Block.owner(FLAT, orig)?;
	let target = RegistryKey::Block.entry(FLAT, name)?;
	let mut values: Vec<(&str, &str)> = block.values(orig).collect();
	for (k, v) in overrides {
		match values.iter_mut().find(|(n, _)| n == k) {
			Some(slot) => slot.1 = v,
			None => values.push((k, v)),
		}
	}
	Some(target.state(&values))
}

fn pot_content(te: &[Entry]) -> u32 {
	let default = |name: &str| RegistryKey::Block.default_state(FLAT, name);
	let empty = default("flower_pot").unwrap_or(0);
	let item = match te.field("Item") {
		Some(Payload::String(s)) => RegistryKey::Item.id_of(OLD, s),
		Some(p) => p.to_i32(),
		None => None,
	};
	let data = te.field("Data").and_then(Payload::to_i32).unwrap_or(0);
	let Some(item) = item.and_then(|i| u16::try_from(i).ok()) else {
		return empty;
	};
	let plant = i16::try_from(data)
		.ok()
		.and_then(|d| legacy_item(item as i16, d))
		.or_else(|| legacy_item(item as i16, 0));
	plant
		.and_then(|id| super::blocks::new_items().name(id))
		.and_then(|n| default(&format!("potted_{n}")))
		.unwrap_or(empty)
}

fn replacement(orig: u32, te: &[Entry]) -> Option<u32> {
	let color = |key: &str, invert: bool| {
		let c = te
			.field(key)
			.and_then(Payload::to_i32)
			.unwrap_or(0)
			.clamp(0, 15);
		DYES[if invert { 15 - c } else { c } as usize]
	};
	match special(orig) {
		Special::None => None,
		Special::Pot => Some(pot_content(te)),
		Special::Bed => with_block(orig, &format!("{}_bed", color("color", false)), &[]),
		Special::Banner => with_block(orig, &format!("{}_banner", color("Base", true)), &[]),
		Special::WallBanner => {
			with_block(orig, &format!("{}_wall_banner", color("Base", true)), &[])
		}
		Special::Skull | Special::WallSkull => {
			let kind = te
				.field("SkullType")
				.and_then(Payload::to_i32)
				.unwrap_or(0)
				.clamp(0, 5) as usize;
			let (floor, wall) = SKULLS[kind];
			if special(orig) == Special::WallSkull {
				with_block(orig, wall, &[])
			} else {
				let rot = te.field("Rot").and_then(Payload::to_i32).unwrap_or(0) & 15;
				with_block(orig, floor, &[("rotation", rot.to_string())])
			}
		}
	}
}

fn te_id(te: &[Entry]) -> String {
	let id = te.field("id").and_then(Payload::as_str).unwrap_or_default();
	let id = id
		.strip_prefix("minecraft:")
		.unwrap_or(id)
		.to_ascii_lowercase();
	match id.as_str() {
		"flowerpot" => "flower_pot",
		"mobspawner" => "mob_spawner",
		"control" => "command_block",
		"enchanttable" => "enchanting_table",
		"trap" => "dispenser",
		"musicbox" => "noteblock",
		_ => return id,
	}
	.to_owned()
}

fn fix_te(te: &mut Vec<Entry>) {
	let id = te_id(te);
	let named =
		matches!(
			id.as_str(),
			"chest"
				| "dispenser"
				| "dropper" | "enchanting_table"
				| "furnace" | "hopper"
				| "shulker_box"
				| "banner" | "command_block"
		);
	if named {
		if let Some(name) = te
			.field("CustomName")
			.and_then(Payload::as_str)
			.map(str::to_owned)
		{
			te.put("CustomName", Payload::String(legacy_to_json(&name, false)));
		}
	}
	if id == "banner" {
		invert_colors(te);
	}
	if id == "mob_spawner" {
		if let Some(spawn) = te.compound_mut("SpawnData") {
			if let Some(name) = spawn
				.field("id")
				.and_then(Payload::as_str)
				.map(str::to_owned)
			{
				spawn.put(
					"id",
					Payload::String(super::entities::flat_entity_name(&name)),
				);
			}
		}
	}
}

#[derive(Clone, Copy)]
struct Stored {
	original: u32,
	replaced: Option<u32>,
}

#[derive(Default)]
pub(super) struct World {
	stored: HashMap<(i32, i32), HashMap<(i32, i32, i32), Stored>>,
	columns: Columns,
}

impl World {
	pub fn clear(&mut self) {
		self.stored.clear();
		self.columns.clear();
	}

	fn check(&mut self, (x, y, z): (i32, i32, i32), state: u32) -> u32 {
		let chunk = self.stored.entry((x >> 4, z >> 4)).or_default();
		if let Some(s) = chunk.get(&(x, y, z)).copied() {
			if s.original == state {
				return s.replaced.unwrap_or(state);
			}
			chunk.remove(&(x, y, z));
		}
		if special(state) != Special::None {
			chunk.insert(
				(x, y, z),
				Stored {
					original: state,
					replaced: None,
				},
			);
		}
		state
	}
}

fn position(p: &Position) -> (i32, i32, i32) {
	(p.x, p.y as i32, p.z)
}

fn flatten(
	cx: &mut Session,
	(x, z): (i32, i32),
	full: bool,
	sections: &mut [Section],
	biomes: Option<&mut Vec<i32>>,
	block_entities: Vec<Entry>,
) -> (Vec<Entry>, Vec<Client13>) {
	let world = cx.state::<World>();
	let key = (x, z);
	if full {
		world.stored.remove(&key);
	}
	let stored = world.stored.entry(key).or_default();
	for section in sections.iter_mut() {
		let y0 = section.index as i32 * 16;
		stored.retain(|(_, y, _), _| *y < y0 || *y >= y0 + 16);
		for (i, s) in section.states.iter_mut().enumerate() {
			*s = state_of_raw(*s);
			if special(*s) != Special::None {
				let pos = (
					x * 16 + (i & 15) as i32,
					y0 + (i >> 8) as i32,
					z * 16 + (i >> 4 & 15) as i32,
				);
				stored.insert(
					pos,
					Stored {
						original: *s,
						replaced: None,
					},
				);
			}
		}
	}
	if let Some(biomes) = biomes {
		for b in biomes.iter_mut() {
			if !super::blocks::biome_valid(*b as u8) {
				*b = 1;
			}
		}
	}
	let mut entities = Vec::with_capacity(block_entities.len());
	for te in block_entities {
		let mut tag = children(Some(te));
		let at = (
			tag.field("x").and_then(Payload::to_i32),
			tag.field("y").and_then(Payload::to_i32),
			tag.field("z").and_then(Payload::to_i32),
		);
		if let (Some(x), Some(y), Some(z)) = at {
			let section = sections.iter_mut().find(|s| s.index as i32 == y >> 4);
			if let Some(section) = section {
				let i = ((y & 15) << 8 | (z & 15) << 4 | (x & 15)) as usize;
				let original = section.states[i];
				if let Some(new) = replacement(original, &tag) {
					section.states[i] = new;
					stored.insert(
						(x, y, z),
						Stored {
							original,
							replaced: Some(new),
						},
					);
				}
			}
		}
		let id = te_id(&tag);
		if id == "flower_pot" || id == "noteblock" {
			continue;
		}
		fix_te(&mut tag);
		entities.extend(root(tag));
	}
	let neighbors = world.connect_column(x, z, full, sections);
	(entities, neighbors)
}

pub fn flattening_map_chunk_1_13(
	p: a::play_to_client_packet_map_chunk::Ty,
	cx: &mut Session,
) -> Result<Vec<Client13>> {
	let mut biomes = p.chunk_data.biomes;
	let mut lights = Vec::with_capacity(p.chunk_data.sections.len());
	let mut sections: Vec<Section> = present(p.bit_map, p.chunk_data.sections.len())?
		.zip(p.chunk_data.sections)
		.map(|(index, s)| {
			lights.push(s.light);
			Section {
				index,
				states: s.states.iter().map(|s| s.0 as u32).collect(),
			}
		})
		.collect();
	let (block_entities, neighbors) = flatten(
		cx,
		(p.x, p.z),
		p.ground_up,
		&mut sections,
		biomes.as_mut(),
		p.block_entities,
	);
	let sections = sections
		.into_iter()
		.zip(lights)
		.map(|(s, light)| ColumnSection {
			count: 0,
			states: states(s.states.into_iter()),
			light,
		})
		.collect();
	let mut out = vec![Client13::MapChunk(Chunk {
		x: p.x,
		z: p.z,
		ground_up: p.ground_up,
		bit_map: p.bit_map,
		chunk_data: ChunkColumn { sections, biomes },
		block_entities,
	})];
	out.extend(neighbors);
	Ok(out)
}

fn changes(updates: Vec<((i32, i32, i32), u32)>) -> Vec<Client13> {
	let mut chunks: Vec<b::play_to_client_packet_multi_block_change::Ty> = Vec::new();
	for ((x, y, z), state) in updates {
		let record = b::play_to_client_packet_multi_block_change_records_items::Ty {
			horizontal_pos: ((x & 15) << 4 | (z & 15)) as u8,
			y: y as u8,
			block_id: BlockState(state as i32),
		};
		match chunks
			.iter_mut()
			.find(|c| (c.chunk_x, c.chunk_z) == (x >> 4, z >> 4))
		{
			Some(c) => c.records.push(record),
			None => chunks.push(b::play_to_client_packet_multi_block_change::Ty {
				chunk_x: x >> 4,
				chunk_z: z >> 4,
				records: vec![record],
			}),
		}
	}
	chunks.into_iter().map(Client13::MultiBlockChange).collect()
}

impl World {
	fn connect_column(
		&mut self,
		cx: i32,
		cz: i32,
		full: bool,
		sections: &mut [Section],
	) -> Vec<Client13> {
		if full {
			self.columns.unload(cx, cz);
		}
		for s in sections.iter() {
			self.columns.load(cx, cz, s.index, &s.states);
		}
		for s in sections.iter_mut() {
			let y0 = s.index as i32 * 16;
			for (i, state) in s.states.iter_mut().enumerate() {
				if !connect::handled(*state) {
					continue;
				}
				let pos = (
					cx * 16 + (i & 15) as i32,
					y0 + (i >> 8) as i32,
					cz * 16 + (i >> 4 & 15) as i32,
				);
				let new = connect::connect(&self.columns, pos, *state);
				if new != *state {
					*state = new;
					self.columns.set(pos.0, pos.1, pos.2, new);
				}
			}
		}
		let mut updates = Vec::new();
		for s in sections.iter() {
			let y0 = s.index as i32 * 16;
			for y in y0..y0 + 16 {
				for i in 0..16 {
					for (x, z) in [(-1, i), (16, i), (i, -1), (i, 16)] {
						let pos = (cx * 16 + x, y, cz * 16 + z);
						let state = self.columns.get(pos.0, pos.1, pos.2);
						if !connect::handled(state) {
							continue;
						}
						let new = connect::connect(&self.columns, pos, state);
						if new != state {
							self.columns.set(pos.0, pos.1, pos.2, new);
							updates.push((pos, new));
						}
					}
				}
			}
		}
		changes(updates)
	}

	fn place(&mut self, pos: (i32, i32, i32), state: u32) -> u32 {
		self.columns.set(pos.0, pos.1, pos.2, state);
		let new = connect::connect(&self.columns, pos, state);
		if new != state {
			self.columns.set(pos.0, pos.1, pos.2, new);
		}
		new
	}

	fn around(&mut self, positions: &[(i32, i32, i32)]) -> Vec<Client13> {
		let mut updates = Vec::new();
		for pos in positions {
			connect::update_around(&mut self.columns, *pos, &mut updates);
		}
		updates.retain(|(p, _)| !positions.contains(p));
		changes(updates)
	}
}

pub fn flattening_explosion_1_13(
	p: a::play_to_client_packet_explosion::Ty,
	cx: &mut Session,
) -> Result<Vec<Client13>> {
	let world = cx.state::<World>();
	let (x, y, z) = (p.x.floor() as i32, p.y.floor() as i32, p.z.floor() as i32);
	let positions: Vec<(i32, i32, i32)> = p
		.affected_block_offsets
		.iter()
		.map(|o| (x + o.x as i32, y + o.y as i32, z + o.z as i32))
		.collect();
	for pos in &positions {
		world.columns.set(pos.0, pos.1, pos.2, 0);
	}
	let mut out = vec![Client13::Explosion(p)];
	out.extend(world.around(&positions));
	Ok(out)
}

pub fn flattening_map_chunk_1_12_2(p: Chunk, _cx: &mut Session) -> Result<Vec<Client12>> {
	Ok(vec![Client12::MapChunk(
		a::play_to_client_packet_map_chunk::Ty {
			x: p.x,
			z: p.z,
			ground_up: p.ground_up,
			bit_map: p.bit_map,
			chunk_data: p
				.chunk_data
				.map(|s| LegacyState(raw_of_state(s.0 as u32) as i32)),
			block_entities: p.block_entities,
		},
	)])
}

pub fn flattening_unload_chunk_1_13(
	p: a::play_to_client_packet_unload_chunk::Ty,
	cx: &mut Session,
) -> Result<Vec<Client13>> {
	let world = cx.state::<World>();
	world.stored.remove(&(p.chunk_x, p.chunk_z));
	world.columns.unload(p.chunk_x, p.chunk_z);
	Ok(vec![Client13::UnloadChunk(p)])
}

pub fn flattening_block_change_1_13(
	p: a::play_to_client_packet_block_change::Ty,
	cx: &mut Session,
) -> Result<Vec<Client13>> {
	let world = cx.state::<World>();
	let pos = position(&p.location);
	let state = world.check(pos, state_of_raw(packed_block(p.block)));
	let state = world.place(pos, state);
	let mut out = vec![Client13::BlockChange(
		b::play_to_client_packet_block_change::Ty {
			location: p.location,
			r#type: BlockState(state as i32),
		},
	)];
	out.extend(world.around(&[pos]));
	Ok(out)
}

#[derive(Default)]
pub(super) struct Backwards {
	blocks: HashMap<(i32, i32, i32), u32>,
}

impl Backwards {
	pub fn clear(&mut self) {
		self.blocks.clear();
	}

	fn store(&mut self, pos: (i32, i32, i32), state: u32) {
		let keep = block_name(state).is_some_and(|n| {
			n == "flower_pot"
				|| n == "note_block"
				|| n == "spawner"
				|| n.starts_with("potted_")
				|| n.ends_with("_bed")
				|| n.ends_with("_banner")
				|| n.ends_with("_skull")
				|| n.ends_with("_head")
		});
		if keep {
			self.blocks.insert(pos, state);
		} else {
			self.blocks.remove(&pos);
		}
	}
}

fn pot_te(pos: (i32, i32, i32), state: u32) -> Option<bungeeoxide_nbt::Entry> {
	let name = block_name(state)?;
	let (item, data) = match name.strip_prefix("potted_") {
		Some(plant) => {
			let id = RegistryKey::Block
				.default_state(FLAT, plant)
				.map_or(0, raw_of_state);
			let old = RegistryKey::Block
				.name_of(OLD, (id >> 4) as i32)
				.unwrap_or("air");
			(format!("minecraft:{old}"), (id & 15) as i32)
		}
		None if name == "flower_pot" => ("minecraft:air".to_owned(), 0),
		None => return None,
	};
	root(vec![
		Entry::new("id", Payload::String("minecraft:flower_pot".to_owned())),
		Entry::new("x", Payload::Int(pos.0)),
		Entry::new("y", Payload::Int(pos.1)),
		Entry::new("z", Payload::Int(pos.2)),
		Entry::new("Item", Payload::String(item)),
		Entry::new("Data", Payload::Int(data)),
	])
}

fn legacy_block_packets(
	location: &Position,
	state: u32,
	backwards: &mut Backwards,
) -> Vec<Client12> {
	let pos = position(location);
	backwards.store(pos, state);
	let block = split_block(raw_of_state(state));
	let change = |block: LegacyBlock| {
		Client12::BlockChange(a::play_to_client_packet_block_change::Ty {
			location: location.clone(),
			block,
		})
	};
	match pot_te(pos, state) {
		Some(te) => vec![
			change(split_block(0)),
			change(block),
			Client12::TileEntityData(a::play_to_client_packet_tile_entity_data::Ty {
				location: location.clone(),
				action: 5,
				nbt_data: Some(te),
			}),
		],
		None => vec![change(block)],
	}
}

pub fn flattening_block_change_1_12_2(
	p: b::play_to_client_packet_block_change::Ty,
	cx: &mut Session,
) -> Result<Vec<Client12>> {
	Ok(legacy_block_packets(
		&p.location,
		p.r#type.0.max(0) as u32,
		cx.state::<Backwards>(),
	))
}

pub fn flattening_unload_chunk_1_12_2(
	p: b::play_to_client_packet_unload_chunk::Ty,
	cx: &mut Session,
) -> Result<Vec<Client12>> {
	cx.state::<Backwards>()
		.blocks
		.retain(|(x, _, z), _| (x >> 4, z >> 4) != (p.chunk_x, p.chunk_z));
	Ok(vec![Client12::UnloadChunk(p)])
}

const SKULL_TYPES: [&str; 6] = [
	"skeleton",
	"wither_skeleton",
	"zombie",
	"player",
	"creeper",
	"dragon",
];

pub fn flattening_tile_entity_data_1_12_2(
	p: b::play_to_client_packet_tile_entity_data::Ty,
	cx: &mut Session,
) -> Result<Vec<Client12>> {
	if p.action == 5 {
		return Ok(vec![]);
	}
	let mut tag = children(p.nbt_data);
	let state = cx
		.state::<Backwards>()
		.blocks
		.get(&position(&p.location))
		.copied();
	let name = state.and_then(block_name).unwrap_or_default();
	let color = DYES.iter().position(|c| {
		[
			format!("{c}_bed"),
			format!("{c}_banner"),
			format!("{c}_wall_banner"),
		]
		.iter()
		.any(|n| n == name)
	});
	match te_id(&tag).as_str() {
		"bed" => {
			if let Some(c) = color {
				tag.put("color", Payload::Int(c as i32));
			}
		}
		"banner" => {
			if let Some(c) = color {
				tag.put("Base", Payload::Int(15 - c as i32));
			}
			if let Some(patterns) = tag.compounds_mut("Patterns") {
				for pat in patterns {
					if let Some(c) = pat.field("Color").and_then(Payload::to_i32) {
						pat.put("Color", Payload::Int(15 - c));
					}
				}
			}
			unname(&mut tag);
		}
		"skull" => {
			let kind = SKULL_TYPES
				.iter()
				.position(|k| name.starts_with(&format!("{k}_")))
				.unwrap_or(0);
			tag.put("SkullType", Payload::Byte(kind as i8));
			if let Some(rot) = state
				.and_then(|s| prop(s, "rotation"))
				.and_then(|r| r.parse::<i8>().ok())
			{
				tag.put("Rot", Payload::Byte(rot));
			}
		}
		"mob_spawner" => {
			if let Some(spawn) = tag.compound_mut("SpawnData") {
				if let Some(id) = spawn
					.field("id")
					.and_then(Payload::as_str)
					.map(str::to_owned)
				{
					spawn.put(
						"id",
						Payload::String(super::entities::legacy_entity_name(&id)),
					);
				}
			}
		}
		"piston" => {
			let block = tag.compound_mut("blockState").map(|s| piston_state(s));
			if let Some(raw) = block.flatten() {
				tag.put("blockId", Payload::Int((raw >> 4) as i32));
				tag.put("blockData", Payload::Int((raw & 15) as i32));
			}
		}
		_ => unname(&mut tag),
	}
	Ok(vec![Client12::TileEntityData(
		a::play_to_client_packet_tile_entity_data::Ty {
			location: p.location,
			action: p.action,
			nbt_data: root(tag),
		},
	)])
}

fn unname(tag: &mut Vec<bungeeoxide_nbt::Entry>) {
	if let Some(name) = tag
		.field("CustomName")
		.and_then(Payload::as_str)
		.map(str::to_owned)
	{
		tag.put(
			"CustomName",
			Payload::String(super::text::json_to_legacy(&name)),
		);
	}
}

fn piston_state(state: &[bungeeoxide_nbt::Entry]) -> Option<u32> {
	let name = state.field("Name").and_then(Payload::as_str)?;
	let props: Vec<String> = match state.field("Properties") {
		Some(Payload::Compound(p)) => p
			.iter()
			.filter_map(|e| Some(format!("{}={}", e.name, e.value.as_str()?)))
			.collect(),
		_ => Vec::new(),
	};
	let text = if props.is_empty() {
		name.to_owned()
	} else {
		format!("{name}[{}]", props.join(","))
	};
	Some(raw_of_state(RegistryKey::Block.parse_state(FLAT, &text)?))
}

pub fn flattening_multi_block_change_1_13(
	p: a::play_to_client_packet_multi_block_change::Ty,
	cx: &mut Session,
) -> Result<Vec<Client13>> {
	let world = cx.state::<World>();
	let mut positions = Vec::with_capacity(p.records.len());
	let mut states = Vec::with_capacity(p.records.len());
	for r in &p.records {
		let pos = (
			p.chunk_x * 16 + (r.horizontal_pos >> 4) as i32,
			r.y as i32,
			p.chunk_z * 16 + (r.horizontal_pos & 15) as i32,
		);
		let state = world.check(pos, state_of_raw(packed_block(r.block)));
		world.columns.set(pos.0, pos.1, pos.2, state);
		states.push(state);
		positions.push(pos);
	}
	let records = p
		.records
		.iter()
		.zip(positions.iter().zip(states))
		.map(
			|(r, (pos, state))| b::play_to_client_packet_multi_block_change_records_items::Ty {
				horizontal_pos: r.horizontal_pos,
				y: r.y,
				block_id: BlockState(world.place(*pos, state) as i32),
			},
		)
		.collect();
	let mut out = vec![Client13::MultiBlockChange(
		b::play_to_client_packet_multi_block_change::Ty {
			chunk_x: p.chunk_x,
			chunk_z: p.chunk_z,
			records,
		},
	)];
	out.extend(world.around(&positions));
	Ok(out)
}

pub fn flattening_multi_block_change_1_12_2(
	p: b::play_to_client_packet_multi_block_change::Ty,
	cx: &mut Session,
) -> Result<Vec<Client12>> {
	let backwards = cx.state::<Backwards>();
	let mut extra = Vec::new();
	let mut records = Vec::with_capacity(p.records.len());
	for r in p.records {
		let location = Position {
			x: p.chunk_x * 16 + (r.horizontal_pos >> 4) as i32,
			y: r.y as i16,
			z: p.chunk_z * 16 + (r.horizontal_pos & 15) as i32,
		};
		let state = r.block_id.0.max(0) as u32;
		records.push(
			a::play_to_client_packet_multi_block_change_records_items::Ty {
				horizontal_pos: r.horizontal_pos,
				y: r.y,
				block: split_block(raw_of_state(state)),
			},
		);
		let mut packets = legacy_block_packets(&location, state, backwards);
		if packets.len() > 1 {
			extra.append(&mut packets);
		}
	}
	let mut out = vec![Client12::MultiBlockChange(
		a::play_to_client_packet_multi_block_change::Ty {
			chunk_x: p.chunk_x,
			chunk_z: p.chunk_z,
			records,
		},
	)];
	out.extend(extra);
	Ok(out)
}

const INSTRUMENTS: [&str; 10] = [
	"harp",
	"basedrum",
	"snare",
	"hat",
	"bass",
	"flute",
	"bell",
	"guitar",
	"chime",
	"xylophone",
];

pub fn flattening_block_action_1_13(
	p: a::play_to_client_packet_block_action::Ty,
	_cx: &mut Session,
) -> Result<Vec<Client13>> {
	let block = block_of_legacy(p.block_id.0);
	let mut out = Vec::new();
	if p.block_id.0 == 25 {
		let note = RegistryKey::Block.entry(FLAT, "note_block").map(|n| {
			n.state(&[
				(
					"instrument",
					INSTRUMENTS.get(p.byte1 as usize).copied().unwrap_or("harp"),
				),
				("note", &(p.byte2 as u32 % 25).to_string()),
				("powered", "false"),
			])
		});
		if let Some(state) = note {
			out.push(Client13::BlockChange(
				b::play_to_client_packet_block_change::Ty {
					location: p.location.clone(),
					r#type: BlockState(state as i32),
				},
			));
		}
	}
	out.push(Client13::BlockAction(
		b::play_to_client_packet_block_action::Ty {
			location: p.location,
			byte1: p.byte1,
			byte2: p.byte2,
			block_id: BlockId(block),
		},
	));
	Ok(out)
}

pub fn flattening_block_action_1_12_2(
	p: b::play_to_client_packet_block_action::Ty,
	cx: &mut Session,
) -> Result<Vec<Client12>> {
	let block_id = LegacyBlockId(legacy_of_block(p.block_id.0));
	let state = cx
		.state::<Backwards>()
		.blocks
		.get(&position(&p.location))
		.copied();
	let (byte1, byte2) = match state.filter(|s| block_name(*s) == Some("note_block")) {
		Some(s) => (
			prop(s, "instrument")
				.and_then(|i| INSTRUMENTS.iter().position(|n| *n == i))
				.unwrap_or(0) as u8,
			prop(s, "note")
				.and_then(|n| n.parse().ok())
				.unwrap_or(p.byte2),
		),
		None => (p.byte1, p.byte2),
	};
	Ok(vec![Client12::BlockAction(
		a::play_to_client_packet_block_action::Ty {
			location: p.location,
			byte1,
			byte2,
			block_id,
		},
	)])
}

pub fn flattening_tile_entity_data_1_13(
	p: a::play_to_client_packet_tile_entity_data::Ty,
	cx: &mut Session,
) -> Result<Vec<Client13>> {
	let mut tag = children(p.nbt_data);
	let pos = position(&p.location);
	let world = cx.state::<World>();
	let mut out = Vec::new();
	let stored = world
		.stored
		.get_mut(&(pos.0 >> 4, pos.2 >> 4))
		.and_then(|c| c.get_mut(&pos));
	if let Some(stored) = stored {
		if let Some(new) = replacement(stored.original, &tag) {
			stored.replaced = Some(new);
			out.push(Client13::BlockChange(
				b::play_to_client_packet_block_change::Ty {
					location: p.location.clone(),
					r#type: BlockState(new as i32),
				},
			));
		}
	}
	if p.action == 5 || te_id(&tag) == "flower_pot" {
		return Ok(out);
	}
	fix_te(&mut tag);
	out.push(Client13::TileEntityData(
		b::play_to_client_packet_tile_entity_data::Ty {
			location: p.location,
			action: p.action,
			nbt_data: root(tag),
		},
	));
	Ok(out)
}

pub(super) fn reset_world(cx: &mut Session) {
	let world = cx.state::<World>();
	world.clear();
	cx.state::<Backwards>().clear();
}
