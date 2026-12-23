use super::localize::{Text, localize, names_translation};
use super::v1_21_4_to_26_1::component_names;
use crate::Session;
use crate::generated::convert::{RegistryKey, Version, v1_13_2};
use crate::pds::convert::{Error, Result};
use bungeeoxide_nbt::{CompoundExt, Entry, List, ListItems, Payload, Tag};
use std::sync::OnceLock;

type Statistic = v1_13_2::play_to_client_packet_statistics_items::Ty;

#[derive(Clone, Copy)]
struct Step {
	from: Version,
	to: Version,
}

impl Step {
	fn rename(self, registry: RegistryKey, name: &mut String) -> bool {
		if registry.id_of(self.from, name).is_none() {
			return true;
		}
		match registry.translate(self.from, self.to, name) {
			Some(new) => {
				if name.strip_prefix("minecraft:").unwrap_or(name) != new {
					*name = format!("minecraft:{new}");
				}
				true
			}
			None => false,
		}
	}

	fn knows_component(self, key: &str) -> bool {
		let key = key.strip_prefix('!').unwrap_or(key);
		let name = key
			.strip_prefix("minecraft:")
			.unwrap_or(key)
			.replace('/', "_");
		let has = |version| components(version).contains(&name.as_str());
		has(self.to) || !has(self.from)
	}
}

fn components(version: Version) -> &'static [&'static str] {
	static CACHE: OnceLock<Vec<OnceLock<Vec<&'static str>>>> = OnceLock::new();
	CACHE.get_or_init(|| Version::ALL.iter().map(|_| OnceLock::new()).collect())[version.index()]
		.get_or_init(|| component_names(version))
}

pub trait Texts {
	fn each(&mut self, f: &mut impl FnMut(&mut Payload));
}

impl Texts for Tag {
	fn each(&mut self, f: &mut impl FnMut(&mut Payload)) {
		f(&mut self.value_mut());
	}
}

impl<T: Texts> Texts for Option<T> {
	fn each(&mut self, f: &mut impl FnMut(&mut Payload)) {
		if let Some(t) = self {
			t.each(f);
		}
	}
}

impl<T: Texts> Texts for Vec<T> {
	fn each(&mut self, f: &mut impl FnMut(&mut Payload)) {
		self.iter_mut().for_each(|t| t.each(f));
	}
}

fn contains(data: &[u8], name: &[u8]) -> bool {
	(0..data.len())
		.filter(|i| data[*i] == name[0])
		.any(|i| data[i..].starts_with(name))
}

pub fn names_hover(data: &[u8]) -> bool {
	contains(data, b"hover")
}

pub fn remap_hovers<T: Texts>(
	value: &mut T,
	from: Version,
	to: Version,
	_cx: &mut Session,
) -> Result<()> {
	value.each(&mut |p| hovers(p, Step { from, to }));
	Ok(())
}

pub fn names_text(data: &[u8]) -> bool {
	names_translation(data) || names_hover(data)
}

pub fn localize_hovers<T: Text + Texts>(
	value: &mut T,
	from: Version,
	to: Version,
	cx: &mut Session,
) -> Result<()> {
	remap_hovers(value, from, to, cx)?;
	localize(value, from, to, cx)
}

fn compounds(l: &mut List, f: &mut impl FnMut(&mut Vec<Entry>)) {
	match &mut l.items {
		ListItems::Compound(cs) => cs.iter_mut().for_each(f),
		ListItems::List(ls) => ls.iter_mut().for_each(|l| compounds(l, f)),
		_ => {}
	}
}

fn hovers(p: &mut Payload, step: Step) {
	match p {
		Payload::Compound(c) => text(c, step),
		Payload::List(l) => compounds(l, &mut |c| text(c, step)),
		_ => {}
	}
}

fn text(c: &mut Vec<Entry>, step: Step) {
	c.retain_mut(|e| match e.name.as_str() {
		"hoverEvent" | "hover_event" => hover(&mut e.value, step),
		"extra" | "with" | "separator" | "" => {
			hovers(&mut e.value, step);
			true
		}
		_ => true,
	});
}

fn hover(p: &mut Payload, step: Step) -> bool {
	let Payload::Compound(event) = p else {
		return true;
	};
	let action = event.field("action").and_then(Payload::as_str);
	let action = action.map(|a| a.strip_prefix("minecraft:").unwrap_or(a).to_owned());
	match action.as_deref() {
		Some("show_text") => {
			for e in event.iter_mut() {
				if matches!(e.name.as_str(), "value" | "contents") {
					hovers(&mut e.value, step);
				}
			}
			true
		}
		Some("show_entity") => match event.field_mut("contents").as_deref_mut() {
			Some(Payload::Compound(contents)) => entity(contents, "type", step),
			_ => entity(event, "id", step),
		},
		Some("show_item") => match event.field_mut("contents").as_deref_mut() {
			Some(Payload::Compound(contents)) => item(contents, step),
			Some(Payload::String(id)) => step.rename(RegistryKey::Item, id),
			_ => item(event, step),
		},
		_ => true,
	}
}

fn entity(c: &mut Vec<Entry>, key: &str, step: Step) -> bool {
	if let Some(name) = c.field_mut("name").as_deref_mut() {
		hovers(name, step);
	}
	rename(c, key, RegistryKey::EntityType, step)
}

fn item(c: &mut Vec<Entry>, step: Step) -> bool {
	if step.from >= Version::V1_20_5
		&& step.to >= Version::V1_20_5
		&& let Some(Payload::Compound(patch)) = c.field_mut("components").as_deref_mut()
	{
		patch.retain(|e| step.knows_component(&e.name));
		for e in patch.iter_mut() {
			match e.name.strip_prefix("minecraft:").unwrap_or(&e.name) {
				"custom_name" | "item_name" | "lore" => hovers(&mut e.value, step),
				_ => {}
			}
		}
	}
	rename(c, "id", RegistryKey::Item, step)
}

fn rename(c: &mut Vec<Entry>, key: &str, registry: RegistryKey, step: Step) -> bool {
	match c.field_mut(key).as_deref_mut() {
		Some(Payload::String(id)) => step.rename(registry, id),
		_ => true,
	}
}

pub fn own_statistic_value(
	s: &Statistic,
	from: Version,
	to: Version,
	_cx: &mut Session,
) -> Result<i32> {
	let registry = match s.category_id {
		0 => RegistryKey::Block,
		1..=5 => RegistryKey::Item,
		6 | 7 => RegistryKey::EntityType,
		_ => return Ok(s.value),
	};
	registry
		.exact(from, to, s.statistic_id as u32)
		.map(|_| s.value)
		.ok_or(Error::Dropped)
}
