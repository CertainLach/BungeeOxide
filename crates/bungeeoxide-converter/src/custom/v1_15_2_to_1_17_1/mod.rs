use crate::custom::ids::EntityType;
use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use crate::generated::convert::{RegistryKey, Version};
use crate::pds::convert::{Error, Result, unconvertible};
use crate::registry;
use crate::session::Session;

mod meta;
mod step_1_16;
mod step_1_16_2;
mod step_1_17;
mod step_1_17_1;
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

fn kind_of(cx: &Session, from: Version, to: Version, entity: i32) -> Kind {
	let name = cx.entity(to, entity);
	let Some(own) = cx.known.entities.get(entity, from) else {
		return Kind::default();
	};
	let back = own.next(from, to).and_then(|name| name.next(to, from));
	let substitute = back != Some(own);
	Kind {
		name,
		original: if substitute { own.name() } else { name },
		substitute,
	}
}

fn state(from: Version, to: Version, id: i32) -> i32 {
	match registry::changed_states(from, to) {
		Some(t) => t.get(id.max(0) as usize).copied().unwrap_or(0) as i32,
		None => id,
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
		Some(::bungeeoxide_nbt::Entry::new(
			"",
			registry::synced::codec(version)?,
		))
	});
	match codec {
		Some(c) => Ok(c.clone()),
		None => unconvertible(format!("no vanilla dimension codec for {}", version.name())),
	}
}

fn spawn_object(
	mut p: SpawnObject,
	from: Version,
	to: Version,
	cx: &Session,
) -> Result<SpawnObject> {
	if cx.entity(from, p.entity_id) == "falling_block" {
		p.object_data = state(from, to, p.object_data);
	}
	p.r#type = entity_type(p.r#type, from, to)?;
	Ok(p)
}

fn entity_type(ty: EntityType, from: Version, to: Version) -> Result<EntityType> {
	let id = RegistryKey::EntityType.remap_id(from, to, ty.0);
	id.map(EntityType).ok_or(Error::Dropped)
}

type SpawnObject = crate::generated::convert::v1_16::play_to_client_packet_spawn_entity::Ty;
type SpawnMob = crate::generated::convert::v1_16::play_to_client_packet_spawn_entity_living::Ty;
fn strip(name: &str) -> &str {
	name.strip_prefix("minecraft:").unwrap_or(name)
}

fn dropped<T>() -> Result<T> {
	Err(Error::Dropped)
}

fn kept<T>(value: Option<T>) -> Result<T> {
	value.ok_or(Error::Dropped)
}

pub fn nether_slot(
	v: meta::Slot,
	from: Version,
	to: Version,
	_cx: &mut Session,
) -> Result<meta::Slot> {
	Ok(meta::slot(v, from, to, |_, _| {}))
}
