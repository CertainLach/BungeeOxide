use std::collections::{HashMap, HashSet};

use bungeeoxide_nbt::{CompoundExt, CompoundVecExt, Entry, List, ListItems, Payload};

use super::chat_types;
use crate::custom::chunks::dimension_height;
use crate::custom::ids::{BlockEntityType, ItemId};
use crate::generated::convert::{RegistryKey, Version as V, v1_13_2, v1_17_1, v1_18};
use crate::pds::convert::{Error, Result, unconvertible};
use crate::pds::{Input, Output};
use crate::pds_native::pds_nbt;
use crate::registry;
use crate::session::Session;

mod meta;
mod new_tags;
mod s1_18;
mod s1_19;
mod s1_19_3;
mod s1_19_4;

pub use s1_18::*;
pub use s1_19::*;
pub use s1_19_3::*;
pub use s1_19_4::*;

type Slot = v1_13_2::slot::Ty;
type Light = v1_17_1::play_to_client_packet_update_light::Ty;
type Tags = Vec<v1_17_1::play_to_client_packet_tags_items::Ty>;
struct Painting {
	uuid: u128,
	position: (f64, f64, f64),
	direction: i32,
}

const BIOMES: &str = "minecraft:worldgen/biome";
const MAX_DIMENSION: usize = 4096;

#[derive(Default)]
struct World {
	min_y: i32,
	height: i32,
	biomes: usize,
	light: HashMap<(i32, i32), Light>,
	loaded: HashSet<(i32, i32)>,
	dimensions: Vec<(String, Vec<Entry>)>,
	ack: Option<(i32, bool)>,
	entities: HashMap<i32, String>,
	paintings: HashMap<i32, Painting>,
	player: i32,
	vehicle: Option<i32>,
	seed: u64,
	sequence: i32,
}

impl World {
	fn random(&mut self) -> i64 {
		self.seed = self.seed.wrapping_add(0x9e37_79b9_7f4a_7c15);
		let mut z = self.seed;
		z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
		z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
		(z ^ (z >> 31)) as i64
	}

	fn dimension_key(&self, dimension: &Entry) -> String {
		let Some(c) = dimension.value.as_compound() else {
			return "minecraft:overworld".into();
		};
		let known: HashMap<&str, &Payload> =
			c.iter().map(|x| (x.name.as_str(), &x.value)).collect();
		let score = |e: &[Entry]| {
			e.iter()
				.filter(|x| known.get(x.name.as_str()) == Some(&&x.value))
				.count()
		};
		self.dimensions
			.iter()
			.max_by_key(|(_, e)| (score(e), usize::MAX - e.len().abs_diff(c.len())))
			.map_or_else(|| "minecraft:overworld".into(), |(name, _)| name.clone())
	}

	fn dimension(&self, key: &str) -> Option<Entry> {
		let (_, e) = self.dimensions.iter().find(|(n, _)| n == key)?;
		Some(Entry::new("", Payload::Compound(e.clone())))
	}

	fn sections(&self) -> usize {
		self.known_sections().unwrap_or(16)
	}

	fn known_sections(&self) -> Option<usize> {
		(self.height > 0).then_some((self.height / 16) as usize)
	}

	fn track_dimension(&mut self, dimension: &Entry) {
		let Some(c) = dimension.value.as_compound() else {
			return;
		};
		if let (Some(min_y), Some(height)) = (
			c.field("min_y").and_then(Payload::as_i64),
			c.field("height").and_then(Payload::as_i64),
		) {
			(self.min_y, self.height) = dimension_height(min_y, height).unwrap_or_default();
		}
	}

	fn track_codec(&mut self, codec: &Entry) {
		let Some(root) = codec.value.as_compound() else {
			return;
		};
		let list = |name: &str| match root.field(name) {
			Some(Payload::Compound(reg)) => match reg.field("value") {
				Some(Payload::List(List {
					items: ListItems::Compound(list),
					..
				})) => Some(list),
				_ => None,
			},
			_ => None,
		};
		if let Some(biomes) = list("minecraft:worldgen/biome") {
			self.biomes = biomes.len();
		}
		if let Some(dims) = list("minecraft:dimension_type") {
			self.dimensions = dims
				.iter()
				.filter_map(|d| {
					let name = d.field("name").and_then(Payload::as_str)?.to_owned();
					let Some(Payload::Compound(element)) = d.field("element") else {
						return None;
					};
					let size: usize = element.iter().map(pds_nbt::size_of).sum();
					(size <= MAX_DIMENSION).then(|| (name, element.clone()))
				})
				.collect();
		}
	}

	fn enter(&mut self, codec: &Entry, dimension: &str) {
		self.track_codec(codec);
		self.track_dimension_key(dimension);
	}

	fn track_dimension_key(&mut self, key: &str) {
		if let Some(d) = self.dimension(key) {
			self.track_dimension(&d);
		}
	}

	fn forget_chunks(&mut self) {
		self.light.clear();
		self.loaded.clear();
	}

	fn spawned(&mut self, entity: i32, version: V, ty: i32) {
		if let Some(name) = RegistryKey::EntityType.name_of(version, ty) {
			self.entities.insert(entity, name.to_owned());
		}
	}

	fn is(&self, entity: i32, names: &[&str]) -> bool {
		self.entities
			.get(&entity)
			.is_some_and(|n| names.contains(&n.as_str()))
	}

	fn name(&self, entity: i32) -> Option<&str> {
		self.entities.get(&entity).map(String::as_str)
	}
}

fn world(cx: &mut Session) -> &mut World {
	cx.state::<World>()
}

pub(super) fn forget(cx: &mut Session, id: i32) {
	let w = world(cx);
	w.entities.remove(&id);
	w.paintings.remove(&id);
}

pub fn caves_known_sections(cx: &Session) -> Option<usize> {
	cx.peek::<World>()?.known_sections()
}

pub fn caves_known_biomes(cx: &Session) -> Option<usize> {
	Some(cx.peek::<World>()?.biomes).filter(|n| *n > 0)
}

pub fn caves_track_codec(codec: &mut Entry, _from: V, _to: V, cx: &mut Session) -> Result<()> {
	world(cx).track_codec(codec);
	Ok(())
}

pub fn caves_track_dimension(
	dimension: &mut Entry,
	_from: V,
	_to: V,
	cx: &mut Session,
) -> Result<()> {
	world(cx).track_dimension(dimension);
	Ok(())
}

pub fn caves_track_dimension_key(
	key: &mut String,
	_from: V,
	_to: V,
	cx: &mut Session,
) -> Result<()> {
	world(cx).track_dimension_key(key);
	Ok(())
}

fn encoding(e: impl std::fmt::Debug) -> Error {
	Error::Encoding(format!("{e:?}"))
}

fn encode<A, E: std::fmt::Debug>(
	v: &A,
	ser: fn(&A, &mut Output) -> crate::pds::Result<(), E>,
) -> Result<Vec<u8>> {
	let mut o = Output::new();
	ser(v, &mut o).map_err(encoding)?;
	Ok(o.into_inner())
}

fn decode<'i, B, E: std::fmt::Debug>(
	bytes: &'i [u8],
	de: fn(&mut Input<'i>) -> crate::pds::Result<B, E>,
) -> Result<B> {
	let mut input = Input::new(bytes);
	let v = de(&mut input).map_err(encoding)?;
	match input.remaining() {
		0 => Ok(v),
		n => unconvertible(format!("{n} bytes left after re-decoding")),
	}
}

fn read_varint(data: &[u8], at: &mut usize) -> Result<i32> {
	let mut v: u32 = 0;
	for shift in (0..35).step_by(7) {
		let Some(&b) = data.get(*at) else {
			return unconvertible("truncated varint");
		};
		*at += 1;
		v |= ((b & 0x7f) as u32) << shift;
		if b & 0x80 == 0 {
			return Ok(v as i32);
		}
	}
	unconvertible("varint is too long")
}

fn write_varint(out: &mut Vec<u8>, v: i32) {
	let mut v = v as u32;
	loop {
		if v & !0x7f == 0 {
			out.push(v as u8);
			return;
		}
		out.push((v as u8 & 0x7f) | 0x80);
		v >>= 7;
	}
}

fn take<'a>(data: &'a [u8], at: &mut usize, n: usize) -> Result<&'a [u8]> {
	let Some(s) = data.get(*at..*at + n) else {
		return unconvertible("truncated data");
	};
	*at += n;
	Ok(s)
}

fn slot(from: V, to: V, v: Slot) -> Slot {
	match v {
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

fn state(from: V, to: V, id: i32) -> i32 {
	registry::remap_state(from, to, id as u32) as i32
}

#[derive(Clone, Copy)]
enum Source {
	Block([u8; 8]),
	Entity(i32, f32),
}

enum Data {
	None,
	State(i32),
	Raw(Vec<u8>),
	Item(Slot),
	Vibration(Option<[u8; 8]>, Option<Source>, i32),
}

fn vibration_has_origin(version: V) -> bool {
	version < V::V1_19
}

fn unpatched(version: V) -> bool {
	version >= V::V1_19_4
}

fn read_data(version: V, name: &str, data: &[u8]) -> Result<Data> {
	let mut at = 0;
	Ok(match name {
		"block" | "block_marker" | "falling_dust" => Data::State(read_varint(data, &mut at)?),
		"item" => Data::Item(decode(data, v1_13_2::slot::deserialize)?),
		"vibration" => {
			let origin = match vibration_has_origin(version) {
				true => Some(take(data, &mut at, 8)?.try_into().expect("8 bytes")),
				false => None,
			};
			let n = read_varint(data, &mut at)? as usize;
			let kind = std::str::from_utf8(take(data, &mut at, n)?)
				.unwrap_or_default()
				.trim_start_matches("minecraft:")
				.to_owned();
			let source = match kind.as_str() {
				"block" => Some(Source::Block(
					take(data, &mut at, 8)?.try_into().expect("8 bytes"),
				)),
				"entity" if vibration_has_origin(version) => {
					Some(Source::Entity(read_varint(data, &mut at)?, 0.0))
				}
				"entity" if unpatched(version) => {
					let id = read_varint(data, &mut at)?;
					read_varint(data, &mut at)?;
					read_varint(data, &mut at)?;
					Some(Source::Entity(id, 0.0))
				}
				"entity" => {
					let id = read_varint(data, &mut at)?;
					Some(Source::Entity(
						id,
						f32::from_be_bytes(take(data, &mut at, 4)?.try_into().expect("4 bytes")),
					))
				}
				_ => None,
			};
			Data::Vibration(origin, source, read_varint(data, &mut at)?)
		}
		"dust" | "dust_color_transition" | "sculk_charge" | "shriek" => Data::Raw(data.to_vec()),
		_ => Data::None,
	})
}

fn write_data(from: V, to: V, name: &str, data: Data) -> Result<Option<Vec<u8>>> {
	let mut out = Vec::new();
	match (name, data) {
		("block" | "block_marker" | "falling_dust", Data::State(s)) => {
			write_varint(&mut out, state(from, to, s))
		}
		("item", Data::Item(s)) => out = encode(&slot(from, to, s), v1_13_2::slot::serialize)?,
		("vibration", Data::Vibration(origin, Some(source), ticks)) => {
			if vibration_has_origin(to) {
				let Some(origin) = origin else {
					return Ok(None);
				};
				out.extend_from_slice(&origin);
			}
			let (kind, body) = match source {
				Source::Block(pos) => ("minecraft:block", pos.to_vec()),
				Source::Entity(_, _) if unpatched(to) => return Ok(None),
				Source::Entity(id, eye) => {
					let mut b = Vec::new();
					write_varint(&mut b, id);
					if !vibration_has_origin(to) {
						b.extend_from_slice(&eye.to_be_bytes());
					}
					("minecraft:entity", b)
				}
			};
			write_varint(&mut out, kind.len() as i32);
			out.extend_from_slice(kind.as_bytes());
			out.extend(body);
			write_varint(&mut out, ticks);
		}
		("dust" | "dust_color_transition" | "sculk_charge" | "shriek", Data::Raw(raw)) => out = raw,
		(
			"block"
			| "block_marker"
			| "falling_dust"
			| "item"
			| "vibration"
			| "dust"
			| "dust_color_transition"
			| "sculk_charge"
			| "shriek",
			_,
		) => return Ok(None),
		_ => {}
	}
	Ok(Some(out))
}

fn particle_data(from: V, to: V, id: i32, data: &[u8]) -> Result<Option<(i32, Vec<u8>)>> {
	let Some(name) = RegistryKey::ParticleType.name_of(from, id) else {
		return Ok(None);
	};
	let source = read_data(from, name, data)?;
	let target = match (name, &source) {
		("barrier" | "light", _) if RegistryKey::ParticleType.id_of(to, name).is_none() => {
			let Some(marker) = RegistryKey::ParticleType.id_of(to, "block_marker") else {
				return Ok(None);
			};
			let state = RegistryKey::Block.default_state(to, name).unwrap_or(0);
			let mut out = Vec::new();
			write_varint(&mut out, state as i32);
			return Ok(Some((marker, out)));
		}
		("block_marker", Data::State(s)) if RegistryKey::ParticleType.id_of(to, name).is_none() => {
			let light = RegistryKey::Block
				.owner(from, *s as u32)
				.is_some_and(|(name, _)| name == "light");
			RegistryKey::ParticleType.id_of(to, if light { "light" } else { "barrier" })
		}
		_ => RegistryKey::ParticleType.remap_id(from, to, id),
	};
	let Some(target) = target else {
		return Ok(None);
	};
	let Some(target_name) = RegistryKey::ParticleType.name_of(to, target) else {
		return Ok(None);
	};
	Ok(write_data(from, to, target_name, source)?.map(|d| (target, d)))
}

fn particle<A, B, E: std::fmt::Debug, F: std::fmt::Debug>(
	from: V,
	to: V,
	v: &A,
	ser: fn(&A, &mut Output) -> crate::pds::Result<(), E>,
	de: fn(&mut Input) -> crate::pds::Result<B, F>,
) -> Result<B> {
	let bytes = encode(v, ser)?;
	let mut at = 0;
	let id = read_varint(&bytes, &mut at)?;
	let Some((id, data)) = particle_data(from, to, id, &bytes[at..])? else {
		return Err(Error::Dropped);
	};
	let mut out = Vec::new();
	write_varint(&mut out, id);
	out.extend(data);
	decode(&out, de)
}

fn sound(from: V, to: V, id: i32) -> Result<i32> {
	RegistryKey::SoundEvent
		.remap_id(from, to, id)
		.ok_or(Error::Dropped)
}

fn tag_entries(version: V, kind: &str, names: &[&str]) -> Vec<i32> {
	names
		.iter()
		.filter_map(|n| match kind.trim_start_matches("minecraft:") {
			"block" => RegistryKey::Block.id_of(version, n),
			"item" => RegistryKey::Item.id_of(version, n),
			"entity_type" => RegistryKey::EntityType.id_of(version, n),
			_ => None,
		})
		.collect()
}

fn has_tags(version: V, registry: &str) -> bool {
	let since = match registry.trim_start_matches("minecraft:") {
		"damage_type" | "trim_material" | "trim_pattern" => V::V1_19_4,
		"banner_pattern" | "cat_variant" | "frog_variant" | "instrument" | "painting_variant" => {
			V::V1_19
		}
		_ => return true,
	};
	version >= since
}

fn tags(
	from: V,
	to: V,
	list: Tags,
	renamed: &[(&str, &str)],
	added: &[(&str, &str, &[&str])],
) -> Tags {
	use v1_17_1::play_to_client_packet_tags_items_tags_items::Ty as Tag;
	let mut list: Tags = list
		.into_iter()
		.filter(|kind| has_tags(to, &kind.tag_type))
		.map(|mut kind| {
			let map = |id: i32| -> Option<i32> {
				match kind.tag_type.trim_start_matches("minecraft:") {
					"item" => RegistryKey::Item.remap_id(from, to, id),
					"block" => RegistryKey::Block.remap_id(from, to, id),
					"entity_type" => RegistryKey::EntityType.remap_id(from, to, id),
					_ => Some(id),
				}
			};
			kind.tags = std::mem::take(&mut kind.tags)
				.into_iter()
				.map(|mut t| {
					let mut entries: Vec<i32> = t.entries.iter().filter_map(|e| map(*e)).collect();
					entries.dedup();
					t.entries = entries;
					if let Some((_, new)) = renamed.iter().find(|(old, _)| *old == t.tag_name) {
						t.tag_name = (*new).to_owned();
					}
					t
				})
				.collect();
			kind
		})
		.collect();
	for (kind, name, values) in added {
		if let Some(k) = list.iter_mut().find(|k| k.tag_type == *kind) {
			if !k.tags.iter().any(|t| t.tag_name == *name) {
				k.tags.push(Tag {
					tag_name: (*name).to_owned(),
					entries: tag_entries(to, kind, values),
				});
			}
		}
	}
	list
}

fn registry_entries<'a>(codec: &'a mut Entry, name: &str) -> Option<&'a mut Vec<Vec<Entry>>> {
	codec
		.value
		.as_compound_mut()?
		.compound_mut(name)?
		.compounds_mut("value")
}

fn restore_biome_fields(codec: &mut Entry, version: V, fields: &[(&str, Payload)]) {
	let mut vanilla = Entry::new(
		"",
		registry::synced::codec(version).unwrap_or(Payload::Compound(Vec::new())),
	);
	let known: HashMap<&str, &[Entry]> = registry_entries(&mut vanilla, BIOMES)
		.into_iter()
		.flatten()
		.filter_map(|b| {
			let name = b.field("name").and_then(Payload::as_str)?;
			Some((name, b.field("element")?.as_compound()?.as_slice()))
		})
		.collect();
	for b in registry_entries(codec, BIOMES).into_iter().flatten() {
		let old = b
			.field("name")
			.and_then(Payload::as_str)
			.and_then(|name| known.get(name).copied());
		let Some(element) = b.compound_mut("element") else {
			continue;
		};
		for (name, default) in fields {
			if element.field(name).is_none() {
				let value = old.and_then(|o| o.field(name)).unwrap_or(default);
				element.put(name, value.clone());
			}
		}
	}
}

fn put_registry(codec: &mut Entry, version: V, name: &str) -> Result<()> {
	let reg = RegistryKey::of(name.trim_start_matches("minecraft:"))
		.and_then(|key| registry::synced::registry(version, key));
	let Some(reg) = reg else {
		return unconvertible(format!("no vanilla {name} registry for {}", version.name()));
	};
	let Payload::Compound(root) = &mut codec.value else {
		return unconvertible("the registry codec is not a compound");
	};
	root.put(name, reg);
	Ok(())
}

fn chat_text(text: &str) -> String {
	serde_json::json!({ "text": text }).to_string()
}

pub fn caves_slot(v: Slot, from: V, to: V, _cx: &mut Session) -> Result<Slot> {
	Ok(slot(from, to, v))
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn dimensions_repeated_in_respawns_are_small() {
		let element = |name: usize| {
			vec![
				Entry::new("min_y", 0i32),
				Entry::new("height", 256i32),
				Entry::new("infiniburn", "a".repeat(name)),
			]
		};
		let named = |name: &str, size| {
			vec![
				Entry::new("name", name),
				Entry::new("element", element(size)),
			]
		};
		let list = ListItems::Compound(vec![named("small", 100), named("large", MAX_DIMENSION)]);
		let types = vec![Entry::new("value", List::new(list))];
		let codec = vec![Entry::new("minecraft:dimension_type", types)];
		let mut world = World::default();
		world.track_codec(&Entry::new("", codec));
		assert!(world.dimension("small").is_some());
		assert!(world.dimension("large").is_none());
	}
}
