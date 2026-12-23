use std::sync::OnceLock;

use bungeeoxide_nbt::{Entry, Payload};
use bungeeoxide_pds_natives::{MAX_SECTIONS, bits_for, pack, pds_varint, unpack};

use super::meta::Pos;
use crate::custom::chunks::{Biomes, BlockEntity, Column, Heightmap, Light, Nibbles};
use crate::custom::ids::BlockState;
use crate::custom::sections::{self, Section16, ids, signed, states};
use crate::custom::window::{Dialect, Emit, Window};
use crate::generated::convert::{RegistryKey, Root, Version, v1_16_2, v1_17};
use crate::pds::Output;
use crate::pds::convert::{Result, unconvertible};
use crate::registry::changed_states;
use crate::session::Session;

const OLD: Version = Version::V1_16_2;
const NEW: Version = Version::V1_17;
const LAYER: usize = 256;

pub(super) type Out = v1_16_2::play_to_client_packet::Ty;
pub(super) type Painting = v1_16_2::play_to_client_packet_spawn_entity_painting::Ty;
pub(super) type Tall = Window<Modern>;
type NewChunk = v1_17::play_to_client_packet_map_chunk::Ty;
type OldChunk = v1_16_2::play_to_client_packet_map_chunk::Ty;
type NewLight = v1_17::play_to_client_packet_update_light::Ty;
type OldLight = v1_16_2::play_to_client_packet_update_light::Ty;

pub(super) struct Modern;

fn airs() -> &'static [u32] {
	static AIRS: OnceLock<Vec<u32>> = OnceLock::new();
	AIRS.get_or_init(|| {
		["air", "cave_air", "void_air"]
			.iter()
			.filter_map(|n| RegistryKey::Block.default_state(OLD, n))
			.collect()
	})
}

impl Dialect for Modern {
	type Painting = Painting;

	fn air() -> u32 {
		airs().first().copied().unwrap_or(0)
	}

	fn is_air(state: u32) -> bool {
		airs().contains(&state)
	}

	fn heightmaps(
		maps: &[Heightmap],
		shift: i32,
		height: i32,
		window: i32,
		floor: &[bool],
	) -> Vec<Heightmap> {
		let (from, to) = (bits_for(height as usize + 1), bits_for(257));
		maps.iter()
			.map(|h| {
				let data = sections::longs(&h.data);
				let values = unpack(&data, from, LAYER, false).enumerate().map(|(i, v)| {
					let v = (v as i32 - shift).clamp(0, window);
					(if floor[i] { v.max(1) } else { v }) as u32
				});
				Heightmap {
					kind: h.kind.clone(),
					data: signed(pack(values, to, false)),
				}
			})
			.collect()
	}
}

pub(super) fn window_for(cx: &Session) -> i32 {
	match cx.client_version() {
		Some(c) if c <= Version::V1_1 => 128,
		_ => 256,
	}
}

pub(super) fn shifted_painting(mut p: Painting, view: i32) -> Painting {
	p.location.y = (p.location.y as i32 - view) as i16;
	p
}

pub(super) fn typed_emits(emits: Vec<Emit<Painting>>, view: i32) -> Vec<Out> {
	emits.into_iter().flat_map(|e| packets(e, view)).collect()
}

pub(super) fn send(cx: &mut Session, emits: Vec<Emit<Painting>>, view: i32) -> Result<()> {
	for p in typed_emits(emits, view) {
		cx.send(Root::PlayToClient, OLD, p)?;
	}
	Ok(())
}

fn shown(mask: &[i64], i: usize) -> bool {
	mask.get(i / 64).is_some_and(|w| w >> (i % 64) & 1 != 0)
}

fn column(p: NewChunk) -> Result<Column> {
	let height = p.biomes.len() / 64;
	if height > MAX_SECTIONS {
		return unconvertible(format!("a chunk of {height} sections"));
	}
	let table = changed_states(NEW, OLD);
	let state = |s: BlockState| match table {
		Some(t) => BlockState(t.get(s.0 as usize).map_or(Modern::air(), |s| *s) as i32),
		None => s,
	};
	let mut read = p.chunk_data.into_iter();
	let at = |c: &[Entry], k: &str| {
		let e = c.iter().find(|e| e.name == k);
		e.and_then(|e| e.value.as_i64()).unwrap_or(0) as i32
	};
	Ok(Column {
		x: p.x,
		z: p.z,
		full: true,
		sections: (0..height)
			.map(|y| shown(&p.bit_map, y).then(|| read.next()).flatten())
			.map(|s| s.map(|s| ids(&s.states.map(state))))
			.collect(),
		light: None,
		biomes: Biomes::Cells(p.biomes),
		heightmaps: match p.heightmaps.value {
			Payload::Compound(maps) => maps
				.into_iter()
				.filter_map(|e| match e.value {
					Payload::LongArray(data) => Some(Heightmap { kind: e.name, data }),
					_ => None,
				})
				.collect(),
			_ => Vec::new(),
		},
		entities: p
			.block_entities
			.into_iter()
			.map(|nbt| {
				let c = nbt.value.as_compound().map_or(&[][..], |c| &c[..]);
				let (x, y, z) = (at(c, "x"), at(c, "y"), at(c, "z"));
				BlockEntity { x, y, z, nbt }
			})
			.collect(),
	})
}

fn map_chunk(col: Column) -> OldChunk {
	use v1_16_2::play_to_client_packet_map_chunk_biomes::Ty as B;
	let mut bit_map = 0;
	let mut chunk_data = Vec::new();
	for (y, s) in col.sections.into_iter().enumerate() {
		let Some(s) = s else { continue };
		bit_map |= 1 << y;
		let states = states(s.into_iter());
		chunk_data.push(Section16 {
			block_count: states.count(|s| !Modern::is_air(s.0 as u32)) as i16,
			states,
		});
	}
	OldChunk {
		x: col.x,
		z: col.z,
		bit_map,
		heightmaps: Entry::new(
			"",
			Payload::Compound(
				col.heightmaps
					.into_iter()
					.map(|h| Entry::new(h.kind, Payload::LongArray(h.data)))
					.collect(),
			),
		),
		biomes: match col.biomes {
			Biomes::Cells(cells) if col.full => B::True(cells),
			_ => B::False,
		},
		chunk_data,
		block_entities: col.entities.into_iter().map(|e| e.nbt).collect(),
	}
}

fn arrays(mask: &[i64], empty: &[i64], data: Vec<Vec<u8>>) -> Vec<Nibbles> {
	let mut data = data.into_iter();
	(0..(mask.len().max(empty.len()) * 64).min(MAX_SECTIONS + 2))
		.map(|i| match (shown(mask, i), shown(empty, i)) {
			(true, _) => data.next().map_or(Nibbles::Missing, Nibbles::Data),
			(_, true) => Nibbles::Empty,
			_ => Nibbles::Missing,
		})
		.collect()
}

fn light(p: NewLight) -> Light {
	Light {
		sky: arrays(&p.sky_light_mask, &p.empty_sky_light_mask, p.sky_light),
		block: arrays(
			&p.block_light_mask,
			&p.empty_block_light_mask,
			p.block_light,
		),
		trust: p.trust_edges,
	}
}

fn update_light(x: i32, z: i32, light: &Light) -> OldLight {
	let mut out = Output::new();
	let mut masks = |arrays: &[Nibbles]| {
		let (mut mask, mut empty) = (0, 0);
		for (i, n) in arrays.iter().enumerate() {
			match n {
				Nibbles::Data(data) => {
					mask |= 1 << i;
					pds_varint::serialize(&(data.len() as i32), &mut out)
						.expect("a varint always fits");
					out.write(data);
				}
				Nibbles::Empty => empty |= 1 << i,
				Nibbles::Missing => {}
			}
		}
		(mask, empty)
	};
	let (sky_light_mask, empty_sky_light_mask) = masks(&light.sky);
	let (block_light_mask, empty_block_light_mask) = masks(&light.block);
	OldLight {
		chunk_x: x,
		chunk_z: z,
		trust_edges: light.trust,
		sky_light_mask,
		block_light_mask,
		empty_sky_light_mask,
		empty_block_light_mask,
		data: out.into_inner(),
	}
}

fn packets(e: Emit<Painting>, view: i32) -> Vec<Out> {
	match e {
		Emit::Column(mut col) => {
			let light = col.light.take();
			let light = light.map(|l| Out::UpdateLight(update_light(col.x, col.z, &l)));
			light
				.into_iter()
				.chain([Out::MapChunk(map_chunk(col))])
				.collect()
		}
		Emit::Teleport(t) => vec![Out::Position(v1_16_2::play_to_client_packet_position::Ty {
			x: t.x,
			y: t.y,
			z: t.z,
			yaw: t.yaw,
			pitch: t.pitch,
			flags: t.flags,
			teleport_id: t.id,
		})],
		Emit::Vehicle {
			x,
			y,
			z,
			yaw,
			pitch,
		} => vec![Out::VehicleMove(
			v1_16_2::play_to_client_packet_vehicle_move::Ty {
				x,
				y,
				z,
				yaw,
				pitch,
			},
		)],
		Emit::Entity(m) => vec![Out::EntityTeleport(
			v1_16_2::play_to_client_packet_entity_teleport::Ty {
				entity_id: m.id,
				x: m.x,
				y: m.y,
				z: m.z,
				yaw: m.yaw,
				pitch: m.pitch,
				on_ground: m.ground,
			},
		)],
		Emit::Painting(id, p) => vec![
			Out::EntityDestroy(vec![id]),
			Out::SpawnEntityPainting(shifted_painting(p, view)),
		],
		Emit::Spawn(x, y, z) => vec![Out::SpawnPosition(Pos { x, y: y as i16, z })],
	}
}

pub(super) fn shift_chunk(p: NewChunk, t: &mut Tall) -> Result<Vec<Out>> {
	let col = t.column(column(p)?);
	Ok(typed_emits(
		col.map(Emit::Column).into_iter().collect(),
		t.view(),
	))
}

pub(super) fn shift_light(p: NewLight, t: &mut Tall) -> OldLight {
	let (x, z) = (p.chunk_x, p.chunk_z);
	update_light(x, z, &t.light(x, z, &light(p)))
}
