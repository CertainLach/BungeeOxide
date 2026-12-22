use crate::custom::ids::{EntityType, ItemId};
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use crate::generated::convert::{RegistryKey, Version};
use crate::pds::convert::{Error, Result, unconvertible};
use crate::registry;
use crate::session::Session;

mod chunk;
mod meta;
mod step_1_16;
mod step_1_16_2;
mod step_1_17;
mod step_1_17_1;
mod tag_data;
mod tall;
mod text;

pub use step_1_16::*;
pub use step_1_16_2::*;
pub use step_1_17::*;
pub use step_1_17_1::*;

#[derive(Clone, Copy, Default)]
struct Kind {
	name: &'static str,
	original: &'static str,
	substitute: bool,
}

#[derive(Default)]
struct Entities {
	kinds: HashMap<i32, [Option<Kind>; 3]>,
}

fn step(v: Version) -> usize {
	match v {
		Version::V1_16 => 0,
		Version::V1_16_2 => 1,
		_ => 2,
	}
}

fn track(cx: &mut Session, at: Version, entity: i32, kind: Option<Kind>) {
	cx.state::<Entities>().kinds.entry(entity).or_default()[step(at)] = kind;
}

fn player(cx: &mut Session, at: Version, entity: i32) {
	track(
		cx,
		at,
		entity,
		Some(Kind {
			name: "player",
			original: "player",
			substitute: false,
		}),
	);
}

fn kind_of(cx: &mut Session, at: Version, entity: i32) -> Kind {
	cx.state::<Entities>()
		.kinds
		.get(&entity)
		.and_then(|k| k[step(at)])
		.unwrap_or_default()
}

fn untrack(cx: &mut Session, entities: &[i32]) {
	let kinds = &mut cx.state::<Entities>().kinds;
	for e in entities {
		kinds.remove(e);
	}
}

fn states(from: Version, to: Version) -> Option<&'static [u32]> {
	if registry::folder(from, "blocks") == registry::folder(to, "blocks") {
		return None;
	}
	registry::state_table(from, to)
}

fn state(from: Version, to: Version, id: i32) -> i32 {
	match states(from, to) {
		Some(t) => t.get(id.max(0) as usize).copied().unwrap_or(0) as i32,
		None => id,
	}
}

fn custom_stat(from: Version, to: Version, id: i32) -> Option<i32> {
	match (from, to) {
		(Version::V1_15_2, Version::V1_16) => Some(if id >= 19 { id + 1 } else { id }),
		(Version::V1_16, Version::V1_15_2) => match id {
			19 | 72.. => None,
			i if i > 19 => Some(i - 1),
			i => Some(i),
		},
		(Version::V1_16_2, Version::V1_17) => Some(if id >= 2 { id + 1 } else { id }),
		(Version::V1_17, Version::V1_16_2) => match id {
			2 => None,
			i if i > 2 => Some(i - 1),
			i => Some(i),
		},
		_ => Some(id),
	}
}

fn codec(version: Version) -> Result<::bungeeoxide_nbt::Entry> {
	static CACHE: OnceLock<Mutex<HashMap<Version, Option<::bungeeoxide_nbt::Entry>>>> =
		OnceLock::new();
	let mut cache = CACHE
		.get_or_init(Default::default)
		.lock()
		.expect("codec cache poisoned");
	let codec = cache.entry(version).or_insert_with(|| {
		let json: serde_json::Value =
			serde_json::from_str(registry::login_packet(version)?).ok()?;
		::bungeeoxide_nbt::json::typed::entry(json.get("dimensionCodec")?)
	});
	match codec {
		Some(c) => Ok(c.clone()),
		None => unconvertible(format!("no vanilla dimension codec for {}", version.name())),
	}
}

type Tag = crate::generated::convert::v1_16::play_to_client_packet_tags_block_tags_items::Ty;
type SpawnObject = crate::generated::convert::v1_16::play_to_client_packet_spawn_entity::Ty;
type SpawnMob = crate::generated::convert::v1_16::play_to_client_packet_spawn_entity_living::Ty;
type Stat = crate::generated::convert::v1_16::play_to_client_packet_statistics_items::Ty;

fn strip(name: &str) -> &str {
	name.strip_prefix("minecraft:").unwrap_or(name)
}

fn tags(
	list: Vec<Tag>,
	kind: &str,
	from: Version,
	to: Version,
	added: &[(&str, &str, &[&str])],
	removed: &[&str],
) -> Vec<Tag> {
	let key = RegistryKey::of(kind);
	let mut out: Vec<Tag> = list
		.into_iter()
		.filter(|t| !removed.contains(&strip(&t.tag_name)))
		.map(|mut t| {
			t.entries.retain_mut(|id| {
				let Some(key) = key else { return true };
				let new = key.exact(from, to, *id as u32);
				new.map(|new| *id = new as i32).is_some()
			});
			t
		})
		.collect();
	for (_, name, members) in added.iter().filter(|(k, ..)| *k == kind) {
		if out.iter().any(|t| strip(&t.tag_name) == *name) {
			continue;
		}
		let entries = members.iter().filter_map(|m| key?.id_of(to, m)).collect();
		out.push(Tag {
			tag_name: format!("minecraft:{name}"),
			entries,
		});
	}
	out
}

fn spawned(from: Version, to: Version, id: i32) -> Option<(i32, Kind)> {
	let original = RegistryKey::EntityType.name_of(from, id)?;
	let ty = RegistryKey::EntityType.remap_id(from, to, id)?;
	let name = RegistryKey::EntityType.name_of(to, ty)?;
	let substitute = RegistryKey::EntityType.exact(from, to, id as u32).is_none();
	Some((
		ty,
		Kind {
			name,
			original: if substitute { original } else { name },
			substitute,
		},
	))
}

fn spawn_object(
	mut p: SpawnObject,
	from: Version,
	to: Version,
	cx: &mut Session,
) -> Result<SpawnObject> {
	let at = from.max(to);
	let Some((ty, kind)) = spawned(from, to, p.r#type.0) else {
		track(cx, at, p.entity_id, None);
		return dropped();
	};
	if kind.name == "falling_block" {
		p.object_data = state(from, to, p.object_data);
	}
	p.r#type = EntityType(ty);
	track(cx, at, p.entity_id, Some(kind));
	Ok(p)
}

fn spawn_mob(mut p: SpawnMob, from: Version, to: Version, cx: &mut Session) -> Result<SpawnMob> {
	let at = from.max(to);
	let Some((ty, kind)) = spawned(from, to, p.r#type.0) else {
		track(cx, at, p.entity_id, None);
		return dropped();
	};
	p.r#type = EntityType(ty);
	track(cx, at, p.entity_id, Some(kind));
	Ok(p)
}

fn statistics(list: Vec<Stat>, from: Version, to: Version) -> Vec<Stat> {
	list.into_iter()
		.filter_map(|mut s| {
			s.statistic_id = match s.category_id {
				0 => RegistryKey::Block.remap_id(from, to, s.statistic_id)?,
				1..=5 => RegistryKey::Item.remap_id(from, to, s.statistic_id)?,
				6 | 7 => RegistryKey::EntityType.remap_id(from, to, s.statistic_id)?,
				_ => custom_stat(from, to, s.statistic_id)?,
			};
			Some(s)
		})
		.collect()
}

type WorldEvent = crate::generated::convert::v1_16::play_to_client_packet_world_event::Ty;
type Cooldown = crate::generated::convert::v1_16::play_to_client_packet_set_cooldown::Ty;
type Tags = crate::generated::convert::v1_16::play_to_client_packet_tags::Ty;

fn world_event(mut v: WorldEvent, from: Version, to: Version) -> Result<WorldEvent> {
	match v.effect_id {
		2001 => v.data = state(from, to, v.data),
		1010 if v.data != 0 => v.data = kept(RegistryKey::Item.remap_id(from, to, v.data))?,
		_ => {}
	}
	Ok(v)
}

fn cooldown(mut v: Cooldown, from: Version, to: Version) -> Result<Cooldown> {
	v.item_id = ItemId(kept(RegistryKey::Item.remap_id(from, to, v.item_id.0))?);
	Ok(v)
}

fn all_tags(
	v: Tags,
	from: Version,
	to: Version,
	added: &[(&str, &str, &[&str])],
	removed: &[&str],
) -> Tags {
	Tags {
		block_tags: tags(v.block_tags, "block", from, to, added, &[]),
		item_tags: tags(v.item_tags, "item", from, to, added, removed),
		fluid_tags: tags(v.fluid_tags, "fluid", from, to, added, &[]),
		entity_tags: tags(v.entity_tags, "entity_type", from, to, added, &[]),
	}
}

fn dropped<T>() -> Result<T> {
	Err(Error::Dropped)
}

fn kept<T>(value: Option<T>) -> Result<T> {
	value.ok_or(Error::Dropped)
}
