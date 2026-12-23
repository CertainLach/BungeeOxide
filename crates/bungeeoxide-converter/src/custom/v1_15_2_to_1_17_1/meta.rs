use ::bungeeoxide_nbt::{CompoundExt, CompoundVecExt, Entry, Payload, Payload as P};

use super::state;
use crate::custom::ids::ItemId;
use crate::generated::convert::{RegistryKey, Version, v1_15_2, v1_16, v1_17};

pub(super) type Slot = v1_16::slot::Ty;
pub(super) type Pos = v1_16::position::Ty;

pub(super) enum PData {
	None,
	Dust([f32; 4]),
	Transition([f32; 7]),
	State(i32),
	Item(Slot),
	Vibration(v1_17::particle_data_v37::Ty),
}

pub(super) struct Particle {
	pub(super) id: i32,
	pub(super) data: PData,
}

pub(super) fn item_name(version: Version, id: i32) -> &'static str {
	RegistryKey::Item.name_of(version, id).unwrap_or("")
}

fn title(name: &str) -> String {
	name.split('_')
		.map(|w| {
			let mut c = w.chars();
			c.next().map_or_else(String::new, |f| {
				f.to_ascii_uppercase().to_string() + c.as_str()
			})
		})
		.collect::<Vec<_>>()
		.join(" ")
}

fn restored(tag: &mut Vec<Entry>, to: Version) -> Option<String> {
	let key = format!("nether:{}", to.name());
	let original = tag.take(&key).and_then(|p| p.as_str().map(str::to_owned))?;
	if tag.take(&format!("{key}:named")).is_some() {
		if let Some(display) = tag.compound_mut("display") {
			display.take("Name");
		}
		if tag
			.field("display")
			.and_then(Payload::as_compound)
			.is_some_and(Vec::is_empty)
		{
			tag.take("display");
		}
	}
	Some(original)
}

fn tagged(s: &mut v1_16::slot_true::Ty, from: Version, original: &str) {
	let tag = s
		.nbt_data
		.get_or_insert_with(|| Entry::new("", P::Compound(vec![])));
	let Some(c) = tag.value.as_compound_mut() else {
		return;
	};
	let key = format!("nether:{}", from.name());
	c.put(&key, P::String(original.to_owned()));
	let display = c.compound_or_insert("display");
	if display.field("Name").is_none() {
		let name = serde_json::json!({"text": title(original), "italic": false}).to_string();
		display.put("Name", P::String(name));
		c.put(&format!("{key}:named"), P::Byte(1));
	}
}

pub(super) fn slot(
	v: Slot,
	from: Version,
	to: Version,
	fix: impl FnOnce(&str, &mut Vec<Entry>),
) -> Slot {
	let Slot::True(mut s) = v else { return v };
	let original = match &mut s.nbt_data {
		Some(Entry {
			value: P::Compound(c),
			..
		}) if from < to => restored(c, to),
		_ => None,
	};
	if s.nbt_data
		.as_ref()
		.is_some_and(|e| e.value.as_compound().is_some_and(Vec::is_empty))
		&& original.is_some()
	{
		s.nbt_data = None;
	}
	let id = match original
		.as_deref()
		.and_then(|name| RegistryKey::Item.id_of(to, name))
	{
		Some(id) => id,
		None => match RegistryKey::Item.exact(from, to, s.item_id.0 as u32) {
			Some(id) => id as i32,
			None => {
				let name = item_name(from, s.item_id.0);
				let Some(id) = RegistryKey::Item.remap_id(from, to, s.item_id.0) else {
					return Slot::False;
				};
				tagged(&mut s, from, name);
				id
			}
		},
	};
	s.item_id = ItemId(id);
	if let Some(Entry {
		value: P::Compound(c),
		..
	}) = &mut s.nbt_data
	{
		fix(item_name(to, id), c);
	}
	Slot::True(s)
}

fn adapt(name: &str, data: PData) -> Option<PData> {
	Some(match (name, data) {
		("dust", PData::Transition([r, g, b, scale, ..])) => PData::Dust([r, g, b, scale]),
		("dust", d @ PData::Dust(_)) | ("dust_color_transition", d @ PData::Transition(_)) => d,
		("block" | "falling_dust", d @ PData::State(_))
		| ("item", d @ PData::Item(_))
		| ("vibration", d @ PData::Vibration(_)) => d,
		("dust" | "dust_color_transition" | "block" | "falling_dust" | "item" | "vibration", _) => {
			return None;
		}
		_ => PData::None,
	})
}

pub(super) fn particle(
	p: Particle,
	from: Version,
	to: Version,
	slot: impl FnOnce(Slot) -> Slot,
) -> Option<Particle> {
	let id = RegistryKey::ParticleType.remap_id(from, to, p.id)?;
	let data = match p.data {
		PData::State(s) => PData::State(state(from, to, s)),
		PData::Item(i) => PData::Item(slot(i)),
		d => d,
	};
	let name = RegistryKey::ParticleType.name_of(to, id)?;
	Some(Particle {
		id,
		data: adapt(name, data)?,
	})
}

pub(super) fn particle_15(id: i32, d: v1_15_2::particle_data::Ty) -> Particle {
	use v1_15_2::particle_data::Ty as D;
	let data = match d {
		D::V14(c) => PData::Dust([c.red, c.green, c.blue, c.scale]),
		D::V3(s) | D::V23(s) => PData::State(s),
		D::V32(i) => PData::Item(i),
		D::Default(_) => PData::None,
	};
	Particle { id, data }
}

pub(super) fn data_15(p: Particle) -> Option<v1_15_2::particle_data::Ty> {
	use v1_15_2::particle_data::Ty as D;
	Some(match (p.id, p.data) {
		(14, PData::Dust([red, green, blue, scale])) => D::V14(v1_15_2::particle_data_v14::Ty {
			red,
			green,
			blue,
			scale,
		}),
		(3, PData::State(s)) => D::V3(s),
		(23, PData::State(s)) => D::V23(s),
		(32, PData::Item(i)) => D::V32(i),
		(id, PData::None) => D::Default(id),
		_ => return None,
	})
}

pub(super) fn particle_16(id: i32, d: v1_16::particle_data::Ty) -> Particle {
	use v1_16::particle_data::Ty as D;
	let data = match d {
		D::V14(c) => PData::Dust([c.red, c.green, c.blue, c.scale]),
		D::V3(s) | D::V23(s) => PData::State(s),
		D::V34(i) => PData::Item(i),
		D::Default(_) => PData::None,
	};
	Particle { id, data }
}

pub(super) fn data_16(p: Particle) -> Option<v1_16::particle_data::Ty> {
	use v1_16::particle_data::Ty as D;
	Some(match (p.id, p.data) {
		(14, PData::Dust([red, green, blue, scale])) => D::V14(v1_16::particle_data_v14::Ty {
			red,
			green,
			blue,
			scale,
		}),
		(3, PData::State(s)) => D::V3(s),
		(23, PData::State(s)) => D::V23(s),
		(34, PData::Item(i)) => D::V34(i),
		(id, PData::None) => D::Default(id),
		_ => return None,
	})
}

pub(super) fn particle_17(id: i32, d: v1_17::particle_data::Ty) -> Particle {
	use v1_17::particle_data::Ty as D;
	let data = match d {
		D::V15(c) => PData::Dust([c.red, c.green, c.blue, c.scale]),
		D::V16(c) => PData::Transition([
			c.from_red,
			c.from_green,
			c.from_blue,
			c.scale,
			c.to_red,
			c.to_green,
			c.to_blue,
		]),
		D::V4(s) | D::V25(s) => PData::State(s),
		D::V36(i) => PData::Item(i),
		D::V37(v) => PData::Vibration(*v),
		D::Default(_) => PData::None,
	};
	Particle { id, data }
}

pub(super) fn data_17(p: Particle) -> Option<v1_17::particle_data::Ty> {
	use v1_17::particle_data::Ty as D;
	Some(match (p.id, p.data) {
		(15, PData::Dust([red, green, blue, scale])) => D::V15(v1_17::particle_data_v15::Ty {
			red,
			green,
			blue,
			scale,
		}),
		(
			16,
			PData::Transition(
				[
					from_red,
					from_green,
					from_blue,
					scale,
					to_red,
					to_green,
					to_blue,
				],
			),
		) => D::V16(v1_17::particle_data_v16::Ty {
			from_red,
			from_green,
			from_blue,
			scale,
			to_red,
			to_green,
			to_blue,
		}),
		(4, PData::State(s)) => D::V4(s),
		(25, PData::State(s)) => D::V25(s),
		(36, PData::Item(i)) => D::V36(i),
		(37, PData::Vibration(v)) => D::V37(Box::new(v)),
		(id, PData::None) => D::Default(id),
		_ => return None,
	})
}
