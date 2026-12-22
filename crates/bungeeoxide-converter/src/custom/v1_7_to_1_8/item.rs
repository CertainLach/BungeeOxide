use std::sync::OnceLock;

use bungeeoxide_nbt::{CompoundExt, CompoundVecExt, Entry, List, ListItems, Payload};

use super::text;
use crate::custom::ids::{LegacyItem, replaced_item};
use crate::generated::convert::{Version, v1_7, v1_8};
use crate::pds::convert::{Error, Result};
use crate::registry::{self, numeric};
use crate::session::Session;

type Slot7 = v1_7::slot::Ty;
type Slot8 = v1_8::slot::Ty;

const MARK: &str = "pds2|1.8";

pub(super) fn block_1_7(id: u16, meta: u8) -> (u16, u8) {
	match numeric::substitute("blocks", Version::V1_8, id, meta.into()) {
		Some((id, meta)) => (id, meta as u8),
		None if known_block_1_7(id) => (id, meta),
		None => (0, 0),
	}
}

fn known_block_1_7(id: u16) -> bool {
	static KNOWN: OnceLock<Vec<bool>> = OnceLock::new();
	let known = KNOWN.get_or_init(|| {
		let mut known = vec![false; 4096];
		for b in registry::blocks(Version::V1_7).map_or(&[][..], |b| b.list.as_slice()) {
			known[b.id as usize & 4095] = true;
		}
		known
	});
	known[id as usize & 4095]
}

pub(super) fn state_1_7(state: u16) -> u16 {
	static TABLE: OnceLock<Vec<u16>> = OnceLock::new();
	let table = TABLE.get_or_init(|| {
		(0..=u16::MAX)
			.map(|s| {
				let (id, meta) = block_1_7(s >> 4, (s & 15) as u8);
				id << 4 | meta as u16
			})
			.collect()
	});
	table[state as usize]
}

pub(in crate::custom) fn item_1_7(id: i16, damage: i16) -> Option<(i16, i16)> {
	if let Some((id, damage)) =
		numeric::substitute("items", Version::V1_8, id as u16, damage as u16)
	{
		return Some((id as i16, damage as i16));
	}
	registry::names(Version::V1_7, "items")
		.is_some_and(|n| n.name(id as u32).is_none())
		.then_some((1, 0))
}

fn encoding(e: impl std::fmt::Debug) -> Error {
	Error::Encoding(format!("{e:?}"))
}

pub(super) fn compress(tag: &Option<Entry>) -> Result<Option<Vec<u8>>> {
	tag.as_ref()
		.map(bungeeoxide_nbt::gzip::write)
		.transpose()
		.map_err(encoding)
}

pub(super) fn decompress(data: &Option<Vec<u8>>) -> Result<Option<Entry>> {
	data.as_deref()
		.map(bungeeoxide_nbt::gzip::read)
		.transpose()
		.map_err(encoding)
}

fn pretty(id: i16) -> String {
	let name = registry::names(Version::V1_8, "items")
		.and_then(|n| n.name(id as u32))
		.unwrap_or("item");
	name.split('_')
		.map(|w| {
			let mut c = w.chars();
			c.next()
				.map(|f| f.to_ascii_uppercase().to_string() + c.as_str())
				.unwrap_or_default()
		})
		.collect::<Vec<_>>()
		.join(" ")
}

pub(super) fn down(v: Slot8) -> Result<Slot7> {
	let s = match v {
		Slot8::_1 => return Ok(Slot7::_1),
		Slot8::Default(s) => s,
	};
	let LegacyItem { id, damage } = s.item;
	let mut tag = s.nbt_data;
	let mut mark = Vec::new();
	let older = replaced_item(s.item, Version::V1_7);
	if older.is_some() {
		mark.push(Entry::new("id", Payload::Short(id)));
		mark.push(Entry::new("Damage", Payload::Short(damage)));
		let c = Entry::root(&mut tag);
		let mut display = match c.take("display") {
			Some(Payload::Compound(d)) => d,
			_ => Vec::new(),
		};
		if display.field("Name").is_none() {
			display.push(Entry::new(
				"Name",
				Payload::String(format!("\u{a7}r1.8 {}", pretty(id))),
			));
			mark.push(Entry::new("Named", Payload::Byte(1)));
		}
		c.push(Entry::new("display", Payload::Compound(display)));
	}
	if id == 387 {
		if let Some(Entry {
			value: Payload::Compound(c),
			..
		}) = tag.as_mut()
		{
			if let Some(Payload::List(pages)) = c.take("pages") {
				if let Some(old) = pages.strings() {
					let legacy = old.iter().map(|p| text::to_legacy(p)).collect();
					c.push(Entry::new("pages", ListItems::String(legacy)));
					mark.push(Entry::new("pages", Payload::List(pages)));
				} else {
					c.push(Entry::new("pages", Payload::List(pages)));
				}
			}
		}
	}
	if !mark.is_empty() {
		Entry::root(&mut tag).push(Entry::new(MARK, Payload::Compound(mark)));
	}
	Ok(Slot7::Default(v1_7::slot_default::Ty {
		item_count: s.item_count,
		item: older.unwrap_or(s.item),
		nbt_data: compress(&tag)?,
	}))
}

pub(super) fn up(v: Slot7) -> Result<Slot8> {
	let s = match v {
		Slot7::_1 => return Ok(Slot8::_1),
		Slot7::Default(s) => s,
	};
	let mut tag = decompress(&s.nbt_data)?;
	let mut item = s.item;
	if let Some(Entry {
		value: Payload::Compound(c),
		..
	}) = tag.as_mut()
	{
		if let Some(Payload::Compound(mut mark)) = c.take(MARK) {
			if let Some(Payload::Short(i)) = mark.field("id") {
				item.id = *i;
			}
			if let Some(Payload::Short(d)) = mark.field("Damage") {
				item.damage = *d;
			}
			if mark.field("Named").is_some() {
				if let Some(Payload::Compound(mut display)) = c.take("display") {
					display.take("Name");
					if !display.is_empty() {
						c.push(Entry::new("display", Payload::Compound(display)));
					}
				}
			}
			if let Some(pages) = mark.take("pages") {
				c.put_last("pages", pages);
			}
		}
		if c.is_empty() {
			tag = None;
		}
	}
	Ok(Slot8::Default(v1_8::slot_default::Ty {
		item_count: s.item_count,
		item,
		nbt_data: tag,
	}))
}

pub(super) fn book_pages_1_8(slot: &mut Slot8) {
	let Slot8::Default(s) = slot else { return };
	let Some(Entry {
		value: Payload::Compound(c),
		..
	}) = s.nbt_data.as_mut()
	else {
		return;
	};
	let Some(Payload::List(pages)) = c.take("pages") else {
		return;
	};
	let pages = match pages.strings() {
		Some(p) => List::new(ListItems::String(
			p.iter().map(|p| text::from_legacy(p)).collect(),
		)),
		None => pages,
	};
	c.push(Entry::new("pages", Payload::List(pages)));
}

pub fn slot_1_7(v: Slot8, _cx: &mut Session) -> Result<Slot7> {
	down(v)
}

pub fn legacy_slot_1_8(v: Slot7, _cx: &mut Session) -> Result<Slot8> {
	up(v)
}

pub(super) fn flower_pot_1_7(tag: &mut Option<Entry>) {
	let Some(Entry {
		value: Payload::Compound(c),
		..
	}) = tag.as_mut()
	else {
		return;
	};
	if let Some(Payload::String(name)) = c.field("Item") {
		let id = registry::names(Version::V1_8, "items")
			.and_then(|n| n.id(name))
			.unwrap_or(0);
		let id = item_1_7(id as i16, 0).map_or(id as i32, |(i, _)| i as i32);
		c.put_last("Item", Payload::Int(id));
	}
}

pub(super) fn flower_pot_1_8(tag: &mut Option<Entry>) {
	let Some(Entry {
		value: Payload::Compound(c),
		..
	}) = tag.as_mut()
	else {
		return;
	};
	if let Some(Payload::Int(id)) = c.field("Item") {
		let name = registry::names(Version::V1_8, "items")
			.and_then(|n| n.name(*id as u32))
			.unwrap_or("air");
		c.put_last("Item", Payload::String(format!("minecraft:{name}")));
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn item(id: i16, damage: i16, tag: Option<Entry>) -> Slot8 {
		Slot8::Default(v1_8::slot_default::Ty {
			item_count: 3,
			item: LegacyItem { id, damage },
			nbt_data: tag,
		})
	}

	#[test]
	fn new_items_are_replaced_and_restored() {
		let original = item(409, 0, None);
		let old = down(original.clone()).unwrap();
		let Slot7::Default(s) = &old else {
			panic!("{old:?}")
		};
		assert_eq!((s.item.id, s.item.damage, s.item_count), (406, 0, 3));
		let tag = decompress(&s.nbt_data).unwrap().unwrap();
		let Payload::Compound(c) = &tag.value else {
			panic!("{tag:?}")
		};
		let Some(Payload::Compound(display)) = c.field("display") else {
			panic!("{c:?}")
		};
		assert_eq!(
			display.field("Name"),
			Some(&Payload::String("\u{a7}r1.8 Prismarine Shard".to_owned()))
		);
		assert_eq!(up(old).unwrap(), original);
	}

	#[test]
	fn plain_items_keep_their_nbt() {
		let tag = Entry::new(
			"",
			vec![Entry::new(
				"ench",
				ListItems::Compound(vec![vec![
					Entry::new("id", Payload::Short(16)),
					Entry::new("lvl", Payload::Short(2)),
				]]),
			)],
		);
		let original = item(276, 5, Some(tag));
		let old = down(original.clone()).unwrap();
		assert!(
			matches!(&old, Slot7::Default(s) if (s.item.id, s.item.damage) == (276, 5) && s.nbt_data.as_ref().is_some_and(|g| g.starts_with(&[0x1f, 0x8b])))
		);
		assert_eq!(up(old).unwrap(), original);
		assert_eq!(down(Slot8::_1).unwrap(), Slot7::_1);
	}

	#[test]
	fn blocks_without_1_7_ids_are_replaced() {
		assert_eq!(state_1_7(1 << 4 | 3), 1 << 4);
		assert_eq!(state_1_7(169 << 4), 89 << 4);
		assert_eq!(state_1_7(193 << 4 | 9), 64 << 4 | 9);
		assert_eq!(state_1_7(54 << 4 | 2), 54 << 4 | 2);
		assert_eq!(state_1_7(182 << 4 | 8), 44 << 4 | 9);
		assert_eq!(state_1_7(198 << 4 | 5), 0);
	}

	#[test]
	fn items_without_1_7_ids_are_replaced() {
		assert_eq!(item_1_7(165, 0), Some((95, 5)));
		assert_eq!(item_1_7(168, 2), Some((98, 1)));
		assert_eq!(item_1_7(182, 8), Some((44, 1)));
		assert_eq!(item_1_7(383, 101), Some((383, 0)));
		assert_eq!(item_1_7(383, 100), None);
		assert_eq!(item_1_7(3000, 7), Some((1, 0)));
	}
}
