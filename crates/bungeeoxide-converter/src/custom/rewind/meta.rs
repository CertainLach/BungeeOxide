use super::items;
use crate::generated::convert::{RegistryKey, Version, v1_8, v1_9, v1_12};
use crate::session::Kind;

pub(super) type M9 = v1_9::entity_metadata_item::Ty;
pub(super) type E9 = v1_9::entity_metadata_items::Ty;
type M8 = v1_8::entity_metadata_item::Ty;
type E8 = v1_8::entity_metadata_items::Ty;
type M12 = v1_12::entity_metadata_item::Ty;
pub(super) type E12 = v1_12::entity_metadata_items::Ty;

const AGEABLE: &[u8] = &[90, 91, 92, 93, 95, 96, 98, 100, 101, 102, 120];

fn tag9(v: &M9) -> i32 {
	match v {
		M9::V0(_) => 0,
		M9::V1(_) => 1,
		M9::V2(_) => 2,
		M9::V3(_) => 3,
		M9::V4(_) => 4,
		M9::V5(_) => 5,
		M9::V6(_) => 6,
		M9::V7(_) => 7,
		M9::V8(_) => 8,
		M9::V9(_) => 9,
		M9::V10(_) => 10,
		M9::V11(_) => 11,
		M9::V12(_) => 12,
		M9::Default(t, _) => *t,
	}
}

pub(super) fn e9(key: u8, value: M9) -> E9 {
	E9 {
		key,
		r#type: tag9(&value),
		value,
	}
}

fn e8(key: u8, value: M8) -> E8 {
	let r#type = match &value {
		M8::V0(_) => 0,
		M8::V1(_) => 1,
		M8::V2(_) => 2,
		M8::V3(_) => 3,
		M8::V4(_) => 4,
		M8::V5(_) => 5,
		M8::V6(_) => 6,
		M8::V7(_) => 7,
		M8::Default(t) => *t,
	};
	E8 {
		anon: v1_8::entity_metadata_items_anon::Ty { r#type, key },
		value,
	}
}

pub(super) fn mob_back(from: Version, to: Version, ty: u32) -> u32 {
	RegistryKey::EntityType.remap(from, to, ty).unwrap_or(ty)
}

pub(super) fn mob_1_8(ty: u32) -> u32 {
	mob_back(Version::V1_9, Version::V1_8, ty)
}

fn byte(b: bool) -> M8 {
	M8::V0(b as i8)
}

fn uuid_string(u: Option<u128>) -> String {
	u.map(|u| {
		let h = format!("{u:032x}");
		format!(
			"{}-{}-{}-{}-{}",
			&h[..8],
			&h[8..12],
			&h[12..16],
			&h[16..20],
			&h[20..]
		)
	})
	.unwrap_or_default()
}

fn key_1_8(kind: Kind, key: u8, value: M9) -> Option<(u8, M8)> {
	use M9 as N;
	let living = matches!(kind, Kind::Player | Kind::Mob(_) | Kind::Object(78));
	let mob = |t: &[u8]| matches!(kind, Kind::Mob(m) if t.contains(&m));
	let object = |t: u8| kind == Kind::Object(t);
	let stand = matches!(kind, Kind::Object(78) | Kind::Mob(30));
	Some(match (key, value) {
		(0, N::V0(b)) => (0, M8::V0(b)),
		(1, N::V1(n)) => (1, M8::V1(n.clamp(i16::MIN as i32, i16::MAX as i32) as i16)),
		(2, N::V3(s)) => (2, M8::V4(s)),
		(3 | 4, N::V6(b)) => (key, byte(b)),
		(6, N::V2(f)) if living => (6, M8::V3(f)),
		(7, N::V1(n)) if living => (7, M8::V2(n)),
		(8, N::V6(b)) if living => (8, byte(b)),
		(9, N::V1(n)) if living => (9, M8::V0(n as i8)),
		(10, N::V2(f)) if kind == Kind::Player => (17, M8::V3(f)),
		(11, N::V1(n)) if kind == Kind::Player => (18, M8::V2(n)),
		(12, N::V0(b)) if kind == Kind::Player => (10, M8::V0(b)),
		(10, N::V0(b)) if stand => (10, M8::V0(b)),
		(11..=16, N::V7(r)) if stand => (
			key,
			M8::V7(v1_8::entity_metadata_item_v7::Ty {
				pitch: r.pitch,
				yaw: r.yaw,
				roll: r.roll,
			}),
		),
		(10, N::V0(b)) if matches!(kind, Kind::Mob(_)) => (15, M8::V0(b)),
		(11, N::V6(b)) if mob(AGEABLE) => (12, M8::V0(-(b as i8))),
		(12, N::V0(b)) if mob(&[100]) => (16, M8::V2(b as u8 as i32)),
		(13, N::V1(n)) if mob(&[100]) => (19, M8::V0(n as i8)),
		(14, N::V1(n)) if mob(&[100]) => (20, M8::V2(n)),
		(15, N::V11(u)) if mob(&[100]) => (21, M8::V4(uuid_string(u))),
		(16, N::V1(n)) if mob(&[100]) => (22, M8::V2(n)),
		(12, N::V6(b)) if mob(&[90]) => (16, byte(b)),
		(12, N::V1(n)) if mob(&[101]) => (18, M8::V0(n as i8)),
		(12, N::V0(b)) if mob(&[91]) => (16, M8::V0(b)),
		(12, N::V1(n)) if mob(&[120]) => (16, M8::V2(n)),
		(12, N::V0(b)) if mob(&[95, 98]) => (16, M8::V0(b)),
		(13, N::V11(u)) if mob(&[95, 98]) => (17, M8::V4(uuid_string(u))),
		(14, N::V1(n)) if mob(&[98]) => (18, M8::V0(n as i8)),
		(14, N::V2(f)) if mob(&[95]) => (18, M8::V3(f)),
		(15, N::V6(b)) if mob(&[95]) => (19, byte(b)),
		(16, N::V1(n)) if mob(&[95]) => (20, M8::V0(n as i8)),
		(11, N::V0(b)) if mob(&[65, 61, 52, 59, 99]) => (16, M8::V0(b)),
		(11, N::V12(s)) if mob(&[58]) => (16, M8::V1(items::state_back(Version::V1_8, s) as i16)),
		(12, N::V6(b)) if mob(&[58]) => (18, byte(b)),
		(11, N::V6(b)) if mob(&[54, 57]) => (12, byte(b)),
		(12, N::V1(n)) if mob(&[54, 57]) => (13, byte((1..=5).contains(&n))),
		(13, N::V6(b)) if mob(&[54, 57]) => (14, byte(b)),
		(11, N::V1(n)) if mob(&[50]) => (16, M8::V0(n as i8)),
		(12 | 13, N::V6(b)) if mob(&[50]) => (key + 5, byte(b)),
		(11, N::V6(b)) if mob(&[56]) => (16, byte(b)),
		(11, N::V1(n)) if mob(&[55, 62]) => (16, M8::V0(n as i8)),
		(11, N::V1(n)) if mob(&[51]) => (13, M8::V0((n == 1) as i8)),
		(11, N::V6(b)) if mob(&[66]) => (21, byte(b)),
		(11..=14, N::V1(n)) if mob(&[64]) => (key + 6, M8::V2(n)),
		(11, N::V0(b)) if mob(&[68]) => (16, M8::V2(b as u8 as i32)),
		(12, N::V1(n)) if mob(&[68]) => (17, M8::V2(n)),
		(5, N::V5(s)) if object(2) => (
			10,
			M8::V5(items::down(Version::V1_8, Version::V1_9, s, mob_1_8)),
		),
		(5, N::V0(b)) if object(60) => (16, M8::V0(b)),
		(5, N::V5(s)) if object(76) => (
			8,
			M8::V5(items::down(Version::V1_8, Version::V1_9, s, mob_1_8)),
		),
		(5, N::V5(s)) if object(71) => (
			8,
			M8::V5(items::down(Version::V1_8, Version::V1_9, s, mob_1_8)),
		),
		(6, N::V1(n)) if object(71) => (9, M8::V0(n as i8)),
		(5 | 6, N::V1(n)) if object(1) => (key + 12, M8::V2(n)),
		(7, N::V2(f)) if object(1) => (19, M8::V3(f)),
		(5 | 6, N::V1(n)) if object(10) => (key + 12, M8::V2(n)),
		(7, N::V2(f)) if object(10) => (19, M8::V3(f)),
		(8, N::V1(n)) if object(10) => (20, M8::V2(items::state_back(Version::V1_8, n))),
		(9, N::V1(n)) if object(10) => (21, M8::V2(n)),
		(10, N::V6(b)) if object(10) => (22, byte(b)),
		(11, N::V3(s)) if object(10) => (23, M8::V4(s)),
		(11, N::V6(b)) if object(10) => (16, byte(b)),
		(12, N::V4(s)) if object(10) => (24, M8::V4(s)),
		(5, N::V6(b)) if object(66) => (10, byte(b)),
		_ => return None,
	})
}

#[derive(Default, Clone, Copy)]
pub(super) struct Status {
	flags: i8,
	using: bool,
}

pub(super) fn down_1_8(kind: Kind, items: Vec<E9>, status: &mut Status) -> Vec<E8> {
	let mut out = Vec::with_capacity(items.len());
	let player = kind == Kind::Player;
	let mut flags = None;
	for e in items {
		match (e.key, e.value) {
			(0, M9::V0(b)) => {
				status.flags = b;
				flags = Some(b);
			}
			(5, M9::V0(hand)) if player => {
				status.using = hand & 1 != 0;
				flags = Some(status.flags);
			}
			(key, value) => {
				if let Some((key, value)) = key_1_8(kind, key, value) {
					out.push(e8(key, value));
				}
			}
		}
	}
	if let Some(f) = flags {
		let f = if player && status.using {
			f | 0x10
		} else {
			f & !0x10
		};
		out.insert(0, e8(0, M8::V0(f)));
	}
	out
}

pub(super) fn fix_1_10(kind: Kind, items: &mut Vec<E9>) {
	for e in items.iter_mut() {
		match (kind, e.key, &e.value) {
			(Kind::Mob(102), 13, M9::V6(standing)) => {
				*e = e9(13, M9::V0(if *standing { 14 } else { 0 }))
			}
			(Kind::Mob(54 | 57), 13, M9::V1(6)) => *e = e9(13, M9::V1(0)),
			(Kind::Mob(51), 12, M9::V1(2)) => *e = e9(12, M9::V1(0)),
			_ => {}
		}
	}
}

pub(super) fn mob_1_10(ty: u32) -> (u32, Option<(u8, i32)>) {
	let extra = match ty {
		5 => Some((12, 1)),
		6 => Some((12, 2)),
		23 => Some((13, 6)),
		27 => Some((13, 1)),
		100 => Some((14, 0)),
		31 | 103 => Some((14, 1)),
		32 => Some((14, 2)),
		29 => Some((14, 3)),
		28 => Some((14, 4)),
		36 => Some((13, 4)),
		_ => None,
	};
	(mob_back(Version::V1_11, Version::V1_10, ty), extra)
}

pub(super) fn split_1_11(ty: u8, items: &[E9]) -> u8 {
	let int = |key| {
		items.iter().find_map(|e| match e.value {
			M9::V1(n) if e.key == key => Some(n),
			_ => None,
		})
	};
	let elder = || {
		items
			.iter()
			.any(|e| e.key == 12 && matches!(e.value, M9::V0(b) if b & 4 != 0))
	};
	match ty {
		51 => match int(12) {
			Some(1) => 5,
			Some(2) => 6,
			_ => 51,
		},
		54 => match int(13) {
			Some(1..=5) => 27,
			Some(6) => 23,
			_ => 54,
		},
		68 if elder() => 4,
		100 => match int(14) {
			Some(1) => 31,
			Some(2) => 32,
			Some(3) => 29,
			Some(4) => 28,
			_ => 100,
		},
		ty => ty,
	}
}

pub(super) fn up_1_11(ty: u8, items: &[E9]) -> Vec<E9> {
	let mut out = Vec::with_capacity(items.len());
	for e in items {
		let mapped = match (ty, e.key, e.value.clone()) {
			(4 | 68, 12, M9::V0(b)) => Some((12, M9::V6(b & 2 != 0))),
			(5 | 6 | 51, 12, _) => None,
			(5 | 6 | 51, 13, v) => Some((12, v)),
			(27, 13, M9::V1(n)) => Some((16, M9::V1((n - 1).clamp(0, 4)))),
			(23 | 54 | 57, 13, _) => None,
			(27, 14, v) => Some((15, v)),
			(23 | 54 | 57, 14, _) => None,
			(23 | 27 | 54 | 57, 15, v) => Some((14, v)),
			(31 | 32, 13, M9::V0(b)) => {
				out.push(e9(15, M9::V6(b & 8 != 0)));
				Some((13, M9::V0(b)))
			}
			(28 | 29 | 31 | 32 | 100, 14, _) => None,
			(28 | 29 | 31 | 32 | 100, 16, v) => Some((14, v)),
			(100, 17, v) => Some((16, v)),
			(28 | 29 | 31 | 32, 15 | 17, _) => None,
			(_, key, v) => Some((key, v)),
		};
		out.extend(mapped.map(|(key, value)| e9(key, value)));
	}
	out
}

#[derive(Default, Clone, Copy)]
pub(super) struct Horse {
	chested: bool,
}

pub(super) fn fix_1_11(ty: u32, items: Vec<E9>, horse: &mut Horse) -> Vec<E9> {
	let horses = [100, 31, 32, 28, 29, 103];
	let mut out = Vec::with_capacity(items.len());
	for e in items {
		let (key, value) = (e.key, e.value);
		let mapped = match (ty, key, value) {
			(68 | 4, 12, M9::V6(b)) => Some((
				12,
				M9::V0(if b { 2 } else { 0 } | if ty == 4 { 4 } else { 0 }),
			)),
			(51 | 5 | 6, 12, v) => Some((13, v)),
			(54 | 23 | 27 | 57, 13, _) => None,
			(54 | 23 | 27 | 57, 14, v) => Some((15, v)),
			(54 | 23 | 27 | 57, 15, v) => Some((14, v)),
			(54 | 23 | 27 | 57, 16, M9::V1(n)) => Some((13, M9::V1(n + 1))),
			(34, 12, M9::V0(b)) => Some((13, M9::V1(b as i32))),
			(35, 12, _) => Some((12, M9::V0(0))),
			(36, 12, M9::V0(b)) => Some((13, M9::V1(if b == 1 { 2 } else { 4 }))),
			(t, 13, M9::V0(b)) if horses.contains(&t) => {
				Some((13, M9::V0(if horse.chested { b | 8 } else { b })))
			}
			(t, 14, v) if horses.contains(&t) => Some((16, v)),
			(100, 16, v) => Some((17, v)),
			(31 | 32 | 103, 15, M9::V6(b)) => {
				horse.chested = b;
				None
			}
			(103, 16..=18, _) => None,
			(120, 13, M9::V1(5)) => Some((13, M9::V1(0))),
			(69, 15, _) => None,
			(_, key, v) => Some((key, v)),
		};
		if let Some((key, value)) = mapped {
			out.push(e9(key, value));
		}
	}
	out
}

pub(super) fn mob_1_11(ty: u32) -> (u32, Option<(u8, i32)>) {
	let extra = (ty == 105).then_some((12, 0));
	(mob_back(Version::V1_12, Version::V1_11, ty), extra)
}

fn meta_9(v: M12) -> Option<M9> {
	Some(match v {
		M12::V0(n) => M9::V0(n),
		M12::V1(n) => M9::V1(n),
		M12::V2(f) => M9::V2(f),
		M12::V3(s) => M9::V3(s),
		M12::V4(s) => M9::V4(s),
		M12::V5(s) => M9::V5(s),
		M12::V6(b) => M9::V6(b),
		M12::V7(r) => M9::V7(v1_9::entity_metadata_item_v7::Ty {
			pitch: r.pitch,
			yaw: r.yaw,
			roll: r.roll,
		}),
		M12::V8(p) => M9::V8(p),
		M12::V9(p) => M9::V9(p),
		M12::V10(n) => M9::V10(n),
		M12::V11(u) => M9::V11(u),
		M12::V12(n) => M9::V12(n),
		M12::V13(_) | M12::Default(..) => return None,
	})
}

pub(super) fn fix_1_12(ty: Option<u32>, items: Vec<E12>) -> Vec<E9> {
	let mut out = Vec::with_capacity(items.len());
	for e in items {
		let Some(value) = meta_9(e.value) else {
			continue;
		};
		let mapped = match (ty, e.key, value) {
			(Some(34 | 37), 12, _) => None,
			(Some(34 | 37), k, v) if k > 12 => Some((k - 1, v)),
			(Some(37), 0, M9::V0(b)) => Some((0, M9::V0(b & !0x20))),
			(Some(105), 12 | 14 | 15, _) => None,
			(Some(105), 13, M9::V0(b)) => Some((12, M9::V0(b & 1))),
			(_, k, v) => Some((k, v)),
		};
		if let Some((key, value)) = mapped {
			out.push(e9(key, value));
		}
	}
	out
}

#[cfg(test)]
mod tests {
	use super::*;

	fn keys(v: &[E8]) -> Vec<(u8, M8)> {
		v.iter().map(|e| (e.anon.key, e.value.clone())).collect()
	}

	#[test]
	fn mobs_and_players_map_to_1_8_indices() {
		let mut st = Status::default();
		let cow = down_1_8(
			Kind::Mob(92),
			vec![
				e9(0, M9::V0(0)),
				e9(2, M9::V3("Bessie".into())),
				e9(6, M9::V2(10.0)),
				e9(10, M9::V0(1)),
				e9(11, M9::V6(true)),
				e9(12, M9::V1(3)),
			],
			&mut st,
		);
		assert_eq!(
			keys(&cow),
			vec![
				(0, M8::V0(0)),
				(2, M8::V4("Bessie".into())),
				(6, M8::V3(10.0)),
				(15, M8::V0(1)),
				(12, M8::V0(-1))
			]
		);
		let mut st = Status::default();
		let eating = down_1_8(
			Kind::Player,
			vec![
				e9(0, M9::V0(2)),
				e9(5, M9::V0(1)),
				e9(12, M9::V0(0x7f)),
				e9(10, M9::V2(4.0)),
			],
			&mut st,
		);
		assert_eq!(
			keys(&eating),
			vec![(0, M8::V0(0x12)), (10, M8::V0(0x7f)), (17, M8::V3(4.0))]
		);
		let wrong = down_1_8(
			Kind::Mob(51),
			vec![e9(11, M9::V6(true))],
			&mut Status::default(),
		);
		assert!(wrong.is_empty());
	}

	#[test]
	fn armor_stands_spawned_as_mobs_keep_the_armor_stand_layout() {
		let rot = |pitch| {
			M9::V7(v1_9::entity_metadata_item_v7::Ty {
				pitch,
				yaw: 0.0,
				roll: 0.0,
			})
		};
		let stand = down_1_8(
			Kind::Mob(30),
			vec![
				e9(0, M9::V0(0x20)),
				e9(10, M9::V0(0x19)),
				e9(11, rot(10.0)),
				e9(15, rot(20.0)),
			],
			&mut Status::default(),
		);
		let keys: Vec<(u8, u8)> = stand.iter().map(|e| (e.anon.key, e.anon.r#type)).collect();
		assert_eq!(keys, vec![(0, 0), (10, 0), (11, 7), (15, 7)]);
	}

	#[test]
	fn new_mobs_become_old_mobs() {
		assert_eq!(mob_1_10(5), (51, Some((12, 1))));
		let mut horse = Horse::default();
		let donkey = fix_1_11(
			31,
			vec![
				e9(15, M9::V6(true)),
				e9(13, M9::V0(4)),
				e9(14, M9::V11(None)),
			],
			&mut horse,
		);
		assert_eq!(
			donkey
				.iter()
				.map(|e| (e.key, e.value.clone()))
				.collect::<Vec<_>>(),
			vec![(13, M9::V0(12)), (16, M9::V11(None))]
		);
	}

	#[test]
	fn mobs_split_in_1_11_come_back() {
		let int = |key, n| e9(key, M9::V1(n));
		let flag = |key, b| e9(key, M9::V6(b));
		let byte = |key, b| e9(key, M9::V0(b));
		let owner = |key| e9(key, M9::V11(Some(7)));
		for (old, new, items, expected) in [
			(
				68,
				4,
				vec![byte(12, 6), int(13, 9)],
				vec![flag(12, true), int(13, 9)],
			),
			(68, 68, vec![byte(12, 0)], vec![flag(12, false)]),
			(
				51,
				5,
				vec![int(12, 1), flag(13, true)],
				vec![flag(12, true)],
			),
			(
				54,
				23,
				vec![int(13, 6), flag(15, true)],
				vec![flag(14, true)],
			),
			(
				54,
				27,
				vec![int(13, 3), flag(14, true)],
				vec![int(16, 2), flag(15, true)],
			),
			(
				100,
				100,
				vec![byte(13, 2), int(14, 0), int(15, 5), owner(16), int(17, 1)],
				vec![byte(13, 2), int(15, 5), owner(14), int(16, 1)],
			),
			(
				100,
				31,
				vec![byte(13, 8), int(14, 1), int(15, 0), int(17, 0)],
				vec![flag(15, true), byte(13, 8)],
			),
			(90, 90, vec![flag(13, true)], vec![flag(13, true)]),
		] {
			let ty = split_1_11(old, &items);
			assert_eq!((ty, up_1_11(ty, &items)), (new, expected));
			assert_eq!(mob_1_10(ty.into()).0, u32::from(old));
		}
	}
}
