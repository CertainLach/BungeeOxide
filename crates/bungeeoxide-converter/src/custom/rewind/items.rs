use bungeeoxide_nbt::{CompoundExt, CompoundVecExt, Entry, Payload};

use crate::custom::flattening::{flattening, substitute};
use crate::custom::ids::{LegacyItem, replaced_item};
use crate::generated::convert::{RegistryKey, Version, v1_8};
use crate::registry::numeric;

pub(super) type Slot = v1_8::slot::Ty;

pub(super) fn block_back(target: Version, id: u16, meta: u8) -> (u16, u8) {
	numeric::older_block(Version::V1_12_2, target, id, meta).unwrap_or((id, meta))
}

pub(super) fn state_back(target: Version, state: i32) -> i32 {
	let (id, meta) = block_back(target, (state & 0xfff) as u16, (state >> 12 & 15) as u8);
	id as i32 | (meta as i32) << 12
}

pub(super) fn packed_back(target: Version, state: i32) -> i32 {
	let (id, meta) = block_back(target, (state >> 4 & 0xfff) as u16, (state & 15) as u8);
	(id as i32) << 4 | meta as i32
}

pub(in crate::custom) fn item_back(target: Version, id: i16, damage: i16) -> Option<(i16, i16)> {
	numeric::older_item(Version::V1_12_2, target, id, damage).filter(|older| *older != (id, damage))
}

pub(super) fn item_pair_back(target: Version, [id, damage]: [i32; 2]) -> [i32; 2] {
	let (id, damage) = (id as i16, damage as i16);
	let (id, damage) = item_back(target, id, damage).unwrap_or((id, damage));
	[id as i32, damage as i32]
}

fn potion_damage(name: &str) -> i16 {
	let Some(id) = RegistryKey::Potion.id_of(Version::V1_9, name) else {
		return 0;
	};
	let id = substitute(RegistryKey::Potion, id as u32).unwrap_or(id as u32);
	let mut pairs = flattening(RegistryKey::Potion).pairs.iter().rev();
	pairs
		.find(|(_, _, to)| u32::from(*to) == id)
		.map_or(0, |(_, damage, _)| *damage as i16)
}

fn potion_name(damage: i16) -> &'static str {
	const BREWED: i16 = 8192;
	const MUNDANE: i16 = 64;
	let (effect, stronger, longer) = (damage & 15, damage & 0x2f, damage & 0x4f);
	let candidates = match (effect, damage & 0x3f) {
		_ if damage == 0 => [0; 3],
		(0, 0) => [MUNDANE; 3],
		(0, base) => [base; 3],
		_ if stronger != effect => [stronger, longer, effect].map(|d| BREWED | d),
		_ => [longer, effect, effect].map(|d| BREWED | d),
	};
	let pairs = flattening(RegistryKey::Potion).pairs;
	candidates
		.into_iter()
		.find_map(|damage| pairs.iter().find(|(_, d, _)| *d == damage as u16))
		.and_then(|(_, _, id)| RegistryKey::Potion.name_of(Version::V1_9, (*id).into()))
		.unwrap_or("empty")
}

pub(super) fn mob_name(version: Version, id: u32) -> Option<&'static str> {
	RegistryKey::EntityType.wire_name(version, id)
}

pub(super) fn mob_id(version: Version, name: &str) -> Option<u32> {
	RegistryKey::EntityType.wire_id(version, name)
}

fn mark_key(newer: Version) -> String {
	format!("pds2|{newer}")
}

fn pretty(version: Version, id: i16) -> String {
	let name = RegistryKey::Item
		.wire_name(version, id as u32)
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

fn compound(tag: &mut Option<Entry>) -> Option<&mut Vec<Entry>> {
	tag.as_mut()?.value.as_compound_mut()
}

fn entity_tag_id(tag: &Option<Entry>) -> Option<String> {
	let Some(Entry {
		value: Payload::Compound(c),
		..
	}) = tag.as_ref()
	else {
		return None;
	};
	let Some(Payload::Compound(e)) = c.field("EntityTag") else {
		return None;
	};
	match e.field("id") {
		Some(Payload::String(s)) => Some(s.clone()),
		_ => None,
	}
}

fn set_entity_tag_id(tag: &mut Option<Entry>, id: String) {
	let c = Entry::root(tag);
	let mut e = match c.take("EntityTag") {
		Some(Payload::Compound(e)) => e,
		_ => Vec::new(),
	};
	e.put_last("id", Payload::String(id));
	c.push(Entry::new("EntityTag", Payload::Compound(e)));
}

pub(super) fn down(target: Version, newer: Version, slot: Slot, mob: impl Fn(u32) -> u32) -> Slot {
	let Slot::Default(mut s) = slot else {
		return slot;
	};
	let original = s.item;
	let LegacyItem { id, damage } = original;
	let mut named = None;
	if let Some(older) = replaced_item(original, target) {
		s.item = older;
		named = Some(format!("\u{a7}r{} {}", newer, pretty(newer, id)));
	}
	if target == Version::V1_8 {
		if matches!(id, 373 | 438 | 441) {
			let potion = match compound(&mut s.nbt_data).and_then(|c| c.field("Potion").cloned()) {
				Some(Payload::String(n)) => potion_damage(&n),
				_ => 0,
			};
			s.item = LegacyItem {
				id: 373,
				damage: if id == 373 { potion } else { potion + 8192 },
			};
		}
		if id == 383 && damage == 0 {
			let egg = entity_tag_id(&s.nbt_data).and_then(|n| {
				mob_id(Version::V1_8, &n).or_else(|| mob_id(Version::V1_9, &n).map(&mob))
			});
			s.item.damage = egg.unwrap_or(0) as i16;
		}
	}
	if target == Version::V1_10 && id == 383 {
		if let Some(name) = entity_tag_id(&s.nbt_data) {
			let old = mob_id(Version::V1_11, &name)
				.map(&mob)
				.and_then(|m| mob_name(Version::V1_10, m));
			if let Some(old) = old {
				set_entity_tag_id(&mut s.nbt_data, old.to_owned());
			}
		}
	}
	if s.item == original && named.is_none() {
		return Slot::Default(s);
	}
	let c = Entry::root(&mut s.nbt_data);
	let mut mark = vec![
		Entry::new("id", Payload::Short(id)),
		Entry::new("Damage", Payload::Short(damage)),
	];
	if let Some(name) = named {
		if !c
			.iter()
			.any(|e| e.name == "display" && matches!(e.value, Payload::Compound(_)))
		{
			c.put_last("display", Payload::Compound(Vec::new()));
		}
		if let Some(display) = c.compound_mut("display") {
			if display.field("Name").is_none() {
				display.push(Entry::new("Name", Payload::String(name)));
				mark.push(Entry::new("Named", Payload::Byte(1)));
			}
		}
	}
	c.put_last(&mark_key(newer), Payload::Compound(mark));
	Slot::Default(s)
}

pub(super) fn up(target: Version, older: Version, slot: Slot) -> Slot {
	let Slot::Default(mut s) = slot else {
		return slot;
	};
	let mut restored = false;
	if let Some(c) = compound(&mut s.nbt_data) {
		if let Some(Payload::Compound(mark)) = c.take(&mark_key(target)) {
			restored = true;
			if let Some(Payload::Short(i)) = mark.field("id") {
				s.item.id = *i;
			}
			if let Some(Payload::Short(d)) = mark.field("Damage") {
				s.item.damage = *d;
			}
			if mark.field("Named").is_some() {
				if let Some(display) = c.compound_mut("display") {
					display.take("Name");
				}
				c.retain(|e| {
					!(e.name == "display"
						&& matches!(&e.value, Payload::Compound(d) if d.is_empty()))
				});
			}
		}
		if c.is_empty() {
			s.nbt_data = None;
		}
	}
	if restored {
		return Slot::Default(s);
	}
	if older == Version::V1_8 {
		if s.item.id == 373 {
			let splash = s.item.damage >= 16384;
			let name = potion_name(if splash {
				s.item.damage - 8192
			} else {
				s.item.damage
			});
			Entry::root(&mut s.nbt_data)
				.put_last("Potion", Payload::String(format!("minecraft:{name}")));
			s.item = LegacyItem {
				id: if splash { 438 } else { 373 },
				damage: 0,
			};
		}
		if s.item.id == 383 && s.item.damage != 0 {
			if entity_tag_id(&s.nbt_data).is_none() {
				if let Some(name) = mob_name(Version::V1_8, s.item.damage as u32) {
					set_entity_tag_id(&mut s.nbt_data, name.to_owned());
				}
			}
			s.item.damage = 0;
		}
	}
	if older == Version::V1_10 && s.item.id == 383 {
		if let Some(name) = entity_tag_id(&s.nbt_data) {
			if let Some(new) =
				mob_id(Version::V1_10, &name).and_then(|m| mob_name(Version::V1_11, m))
			{
				set_entity_tag_id(&mut s.nbt_data, format!("minecraft:{new}"));
			}
		}
	}
	Slot::Default(s)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn item(id: i16, damage: i16, tag: Option<Entry>) -> Slot {
		Slot::Default(v1_8::slot_default::Ty {
			item_count: 1,
			item: LegacyItem { id, damage },
			nbt_data: tag,
		})
	}

	#[test]
	fn new_items_round_trip_through_every_step() {
		let original = item(450, 0, None);
		let at11 = down(Version::V1_10, Version::V1_11, original.clone(), |m| m);
		assert!(matches!(&at11, Slot::Default(s) if s.item.id == 433));
		let at8 = down(Version::V1_8, Version::V1_9, at11.clone(), |m| m);
		assert!(matches!(&at8, Slot::Default(s) if s.item.id == 393));
		assert_eq!(up(Version::V1_9, Version::V1_8, at8), at11);
		assert_eq!(up(Version::V1_11, Version::V1_10, at11), original);
	}

	#[test]
	fn potions_and_eggs_use_damage_values_on_1_8() {
		let potion = |id| {
			item(
				id,
				0,
				Some(Entry::new(
					"",
					Payload::Compound(vec![Entry::new(
						"Potion",
						Payload::String("minecraft:strong_healing".into()),
					)]),
				)),
			)
		};
		assert!(
			matches!(down(Version::V1_8, Version::V1_9, potion(373), |m| m), Slot::Default(s) if (s.item.id, s.item.damage) == (373, 8229))
		);
		assert!(
			matches!(down(Version::V1_8, Version::V1_9, potion(438), |m| m), Slot::Default(s) if (s.item.id, s.item.damage) == (373, 16421))
		);
		let created = up(Version::V1_9, Version::V1_8, item(373, 16421, None));
		let Slot::Default(s) = &created else {
			panic!("{created:?}")
		};
		assert_eq!(s.item.id, 438);
		let Some(Entry {
			value: Payload::Compound(c),
			..
		}) = &s.nbt_data
		else {
			panic!()
		};
		assert_eq!(
			c.field("Potion"),
			Some(&Payload::String("minecraft:strong_healing".into()))
		);
		let egg = item(
			383,
			0,
			Some(Entry::new(
				"",
				Payload::Compound(vec![Entry::new(
					"EntityTag",
					Payload::Compound(vec![Entry::new("id", Payload::String("Creeper".into()))]),
				)]),
			)),
		);
		assert!(
			matches!(down(Version::V1_8, Version::V1_9, egg, |m| m), Slot::Default(s) if (s.item.id, s.item.damage) == (383, 50))
		);
		let back = up(Version::V1_9, Version::V1_8, item(383, 54, None));
		assert_eq!(
			entity_tag_id(match &back {
				Slot::Default(s) => &s.nbt_data,
				_ => panic!(),
			})
			.as_deref(),
			Some("Zombie")
		);
	}

	#[test]
	fn every_potion_damage_has_a_name() {
		for damage in i16::MIN..=i16::MAX {
			let name = potion_name(damage);
			assert!(RegistryKey::Potion.id_of(Version::V1_9, name).is_some());
		}
		assert_eq!(
			[0, 64, 8192, 16].map(potion_name),
			["water", "mundane", "mundane", "awkward"]
		);
		assert_eq!([7, 15, 48].map(potion_name), ["empty"; 3]);
		assert_eq!(
			[8197, 8261, 8229].map(potion_name),
			["healing", "healing", "strong_healing"]
		);
		assert_eq!(
			[8225, 8257, 8289].map(potion_name),
			[
				"strong_regeneration",
				"long_regeneration",
				"strong_regeneration"
			]
		);
		for (_, name) in RegistryKey::Potion.list(Version::V1_9).unwrap().iter() {
			let back = potion_name(potion_damage(name));
			let expected = match name {
				"luck" => "leaping",
				"empty" => "water",
				name => name,
			};
			assert_eq!(back, expected);
		}
		assert_eq!(potion_damage("minecraft:healing"), 8261);
		assert_eq!(potion_damage("turtle_master"), 0);
	}

	#[test]
	fn blocks_fall_back_per_target() {
		assert_eq!(block_back(Version::V1_8, 251, 3), (159, 3));
		assert_eq!(block_back(Version::V1_11, 251, 3), (159, 3));
		assert_eq!(block_back(Version::V1_12, 251, 3), (251, 3));
		assert_eq!(block_back(Version::V1_9_4, 201, 0), (201, 0));
		assert_eq!(state_back(Version::V1_8, 205 | 8 << 12), 44 | 15 << 12);
		assert_eq!(block_back(Version::V1_8, 137, 3), (137, 0));
		assert_eq!(block_back(Version::V1_9, 137, 3), (137, 3));
	}

	#[test]
	fn items_fall_back_per_target() {
		assert_eq!(item_back(Version::V1_10, 229, 0), Some((158, 0)));
		assert_eq!(item_back(Version::V1_11, 243, 0), Some((159, 8)));
		assert_eq!(item_back(Version::V1_11, 355, 14), Some((355, 0)));
		assert_eq!(item_back(Version::V1_12, 355, 14), None);
		assert_eq!(item_back(Version::V1_8, 397, 5), Some((397, 0)));
		assert_eq!(item_back(Version::V1_8, 427, 0), None);
		assert_eq!(item_back(Version::V1_8, 450, 0), Some((393, 0)));
	}
}
