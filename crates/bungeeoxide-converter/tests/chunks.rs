use std::collections::HashMap;
use std::sync::{Mutex, OnceLock};

use bungeeoxide_converter::generated::convert::v1_13::block_state::BlockState;
use bungeeoxide_converter::generated::convert::v1_18::biome_id::BiomeId;
use bungeeoxide_converter::generated::convert::{
	Packet, RegistryKey, Root, convert, v1_8, v1_17_1, v1_18,
};
use bungeeoxide_converter::pds_native::Paletted;
use bungeeoxide_converter::{Session, Version, step};

const ROOT: Root = Root::PlayToClient;

fn dump() -> Vec<Vec<u8>> {
	let bytes = std::fs::read(concat!(
		env!("CARGO_MANIFEST_DIR"),
		"/tests/data/1.8-toClient.bin"
	))
	.unwrap();
	let mut out = Vec::new();
	let mut i = 0;
	while i + 4 <= bytes.len() {
		let len = u32::from_be_bytes(bytes[i..i + 4].try_into().unwrap()) as usize;
		out.push(bytes[i + 4..i + 4 + len].to_vec());
		i += 4 + len;
	}
	out
}

fn chain(
	from: Version,
	to: Version,
	data: &[u8],
	cx: &mut Session,
) -> Result<Vec<Vec<u8>>, String> {
	let mut current = vec![data.to_vec()];
	let mut v = from;
	while v != to {
		let next = if to > v { v.next() } else { v.prev() }.unwrap();
		let mut out = Vec::new();
		for p in &current {
			out.extend(step(ROOT, v, next, p, cx).map_err(|e| e.to_string())?);
		}
		current = out;
		v = next;
	}
	Ok(current)
}

fn traffic(version: Version) -> Vec<Vec<u8>> {
	static CACHE: OnceLock<HashMap<Version, Vec<Vec<u8>>>> = OnceLock::new();
	let cache = CACHE.get_or_init(|| {
		let mut stages = HashMap::from([(Version::V1_8, dump())]);
		for to in [Version::LATEST, Version::V1_7] {
			let mut cx = Session::new();
			let mut v = Version::V1_8;
			while v != to {
				let next = if to > v { v.next() } else { v.prev() }.unwrap();
				let out = stages[&v]
					.iter()
					.flat_map(|p| step(ROOT, v, next, p, &mut cx).unwrap_or_default())
					.collect();
				stages.insert(next, out);
				v = next;
			}
		}
		stages
	});
	cache[&version].clone()
}

fn kind(version: Version, bytes: &[u8]) -> String {
	let name = bungeeoxide_converter::inspect(ROOT, version, bytes);
	format!("{} of {} bytes", name.unwrap_or_else(|e| e), bytes.len())
}

#[derive(Default, Debug)]
struct Report {
	compared: usize,
	only_direct: usize,
	mismatches: Vec<String>,
}

fn compare(from: Version, to: Version, packets: &[Vec<u8>]) -> Report {
	compare_in(from, to, packets, None)
}

fn compare_in(
	from: Version,
	to: Version,
	packets: &[Vec<u8>],
	versions: Option<(Version, Version)>,
) -> Report {
	let (mut a, mut b) = (Session::new(), Session::new());
	if let Some((server, client)) = versions {
		a.set_versions(server, client);
		b.set_versions(server, client);
	}
	let mut report = Report::default();
	for (i, p) in packets.iter().enumerate() {
		let expected = chain(from, to, p, &mut a);
		let got = convert(ROOT, from, to, p, &mut b).map_err(|e| e.to_string());
		match (expected, got) {
			(Ok(e), Ok(g)) => {
				report.compared += 1;
				if e != g {
					let kinds = |list: &[Vec<u8>]| -> Vec<String> {
						list.iter().map(|x| kind(to, x)).collect()
					};
					report.mismatches.push(format!(
						"#{i} {from} -> {to}: {:?} vs {:?}",
						kinds(&e),
						kinds(&g)
					));
				}
			}
			(Err(_), Ok(_)) => report.only_direct += 1,
			(Ok(_), Err(e)) => report.mismatches.push(format!(
				"#{i} {} -> {}: converting directly failed: {e}",
				from, to
			)),
			(Err(_), Err(_)) => {}
		}
	}
	report
}

fn assert_equivalent(from: Version, to: Version, packets: &[Vec<u8>]) {
	let r = compare(from, to, packets);
	assert!(
		r.mismatches.is_empty(),
		"{from} -> {to}: {} mismatches:\n{}",
		r.mismatches.len(),
		r.mismatches
			.iter()
			.take(8)
			.cloned()
			.collect::<Vec<_>>()
			.join("\n")
	);
}

fn netty() -> &'static [Version] {
	Version::span(Version::V1_7..)
}

#[test]
fn block_states_fit_their_palettes() {
	use bungeeoxide_converter::generated::convert::*;
	macro_rules! bits {
		($($version:ident $module:ident,)*) => {
			[$((Version::$version, $module::chunk_section_states::LAYOUT.bits),)*]
		};
	}
	for (version, bits) in bits![
		V1_15 v1_15, V1_15_2 v1_15_2, V1_16 v1_16, V1_16_2 v1_16_2, V1_17 v1_17, V1_17_1 v1_17_1,
		V1_18 v1_18, V1_19 v1_19, V1_19_3 v1_19_3, V1_19_4 v1_19_4, V1_20 v1_20, V1_20_3 v1_20_3,
		V1_21_4 v1_21_4, V1_21_5 v1_21_5, V1_21_9 v1_21_9, V26_1 v26_1, V26_2 v26_2, V26_3 v26_3,
		V26_4 v26_4,
	] {
		let states = RegistryKey::Block.states(version).unwrap().len();
		assert_eq!(bits, u32::BITS - (states - 1).leading_zeros(), "{version}");
	}
}

#[test]
fn recorded_traffic_up_from_1_8() {
	let packets = traffic(Version::V1_8);
	for to in [Version::V1_7, Version::V26_1] {
		assert_equivalent(Version::V1_8, to, &packets);
	}
}

#[test]
fn recorded_traffic_down_from_26_1() {
	assert_equivalent(Version::V26_1, Version::V1_9, &traffic(Version::V26_1));
}

#[test]
fn recorded_traffic_reaches_1_8() {
	let packets = traffic(Version::V26_1);
	let r = compare(Version::V26_1, Version::V1_8, &packets);
	assert!(r.mismatches.is_empty(), "{:?}", r.mismatches.first());
	let mut cx = Session::new();
	let mut columns = 0;
	for p in &packets {
		for out in convert(ROOT, Version::V26_1, Version::V1_8, p, &mut cx).unwrap_or_default() {
			let packet = Packet::decode(ROOT, Version::V1_8, &out).unwrap();
			if let Packet::PlayToClientV1_8(v1_8::play_to_client_packet::Ty::MapChunk(c)) = packet {
				columns += 1;
				let block = |y: usize| {
					let at = y << 9;
					u16::from_le_bytes([c.chunk_data[at], c.chunk_data[at + 1]])
				};
				assert_eq!((block(0), block(3), block(4)), (7 << 4, 2 << 4, 0));
			}
		}
	}
	assert_eq!(columns, 81);
}

#[test]
fn chunks_reach_pre_netty_clients() {
	assert_equivalent(Version::V26_1, Version::V1_0_1, &traffic(Version::V26_1));
	assert_equivalent(Version::V1_8, Version::V1_2_5, &traffic(Version::V1_8));
	for from in [Version::V1_12_2, Version::V26_1] {
		assert_equivalent(from, Version::V1_0_1, &synthetic(from));
	}
}

#[test]
#[ignore]
fn recorded_traffic_every_pair() {
	every_pair(traffic);
}

#[test]
#[ignore]
fn synthetic_every_pair() {
	every_pair(synthetic);
}

fn every_pair(packets: impl Fn(Version) -> Vec<Vec<u8>> + Sync) {
	let pairs: Vec<(Version, Version)> = netty()
		.iter()
		.flat_map(|&a| {
			netty()
				.iter()
				.filter(move |&&b| a != b)
				.map(move |&b| (a, b))
		})
		.collect();
	let next = std::sync::atomic::AtomicUsize::new(0);
	let failures = Mutex::new(Vec::new());
	let threads = std::thread::available_parallelism().map_or(4, |n| n.get());
	std::thread::scope(|s| {
		for _ in 0..threads {
			s.spawn(|| {
				loop {
					let i = next.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
					let Some(&(from, to)) = pairs.get(i) else {
						break;
					};
					let r = compare(from, to, &packets(from));
					if !r.mismatches.is_empty() {
						failures.lock().unwrap().push(format!(
							"{} -> {}: {} mismatches, first: {}",
							from,
							to,
							r.mismatches.len(),
							r.mismatches[0]
						));
					}
				}
			});
		}
	});
	let failures = failures.into_inner().unwrap();
	assert!(
		failures.is_empty(),
		"{} pairs differ:\n{}",
		failures.len(),
		failures.join("\n")
	);
}

fn noise(seed: u64) -> impl FnMut() -> u64 {
	let mut s = seed;
	move || {
		s = s.wrapping_add(0x9e37_79b9_7f4a_7c15);
		let mut z = s;
		z = (z ^ (z >> 30)).wrapping_mul(0xbf58_476d_1ce4_e5b9);
		z = (z ^ (z >> 27)).wrapping_mul(0x94d0_49bb_1331_11eb);
		z ^ (z >> 31)
	}
}

fn synthetic(version: Version) -> Vec<Vec<u8>> {
	static CACHE: OnceLock<HashMap<Version, Vec<Vec<u8>>>> = OnceLock::new();
	let cache = CACHE.get_or_init(|| {
		let mut stages = HashMap::from([(Version::V1_18, synthetic_1_18())]);
		for to in [Version::LATEST, Version::V1_7] {
			let mut cx = Session::new();
			let mut v = Version::V1_18;
			while v != to {
				let next = if to > v { v.next() } else { v.prev() }.unwrap();
				let out = stages[&v]
					.iter()
					.flat_map(|p| step(ROOT, v, next, p, &mut cx).unwrap())
					.collect();
				stages.insert(next, out);
				v = next;
			}
		}
		stages
	});
	cache[&version].clone()
}

fn sections(version: Version, rng: &mut impl FnMut() -> u64) -> Vec<Paletted<BlockState>> {
	let states = RegistryKey::Block.states(version).unwrap().len() as u64;
	(0..24)
		.map(|s| {
			let kinds = [1, 3, 40, 400][s % 4];
			let palette: Vec<u32> = (0..kinds).map(|_| (rng() % states) as u32).collect();
			let ids: Vec<u32> = (0..4096)
				.map(|_| {
					if s == 5 {
						0
					} else {
						palette[(rng() % kinds) as usize]
					}
				})
				.collect();
			Paletted::from_ids(ids.into_iter(), |s| BlockState(s as i32))
		})
		.collect()
}

struct Arrays {
	mask: Vec<i64>,
	empty: Vec<i64>,
	data: Vec<Vec<u8>>,
}

fn arrays(period: u32, rng: &mut impl FnMut() -> u64) -> Arrays {
	let bits = |k: u32| {
		(0..26)
			.filter(|i| i % period == k)
			.fold(0i64, |m, i| m | 1 << i)
	};
	let mask = bits(0) | bits(2);
	Arrays {
		mask: vec![mask],
		empty: vec![bits(1)],
		data: (0..mask.count_ones())
			.map(|_| (0..2048).map(|_| rng() as u8).collect())
			.collect(),
	}
}

fn synthetic_1_18() -> Vec<Vec<u8>> {
	let positions = [(0, 0), (1, 0), (-1, 2), (5, -7)];
	let chunks = positions.into_iter().enumerate().map(|(i, (x, z))| {
		let mut rng = noise(11 + i as u64);
		let (sky, block) = (arrays(3, &mut rng), arrays(4, &mut rng));
		let chunk_data = sections(Version::V1_18, &mut rng)
			.into_iter()
			.map(|states| v1_18::chunk_section::Ty {
				block_count: states.count(|s| s.0 != 0) as i16,
				states,
				biomes: Paletted::from_ids((0..64).map(|i| i / 7 % 5 + rng() as u32 % 2), |b| {
					BiomeId(b as i32)
				}),
			})
			.collect();
		v1_18::play_to_client_packet_map_chunk::Ty {
			x,
			z,
			heightmaps: tag(vec![]).named(""),
			chunk_data,
			block_entities: TYPED
				.iter()
				.enumerate()
				.map(|(i, kind)| v1_18::chunk_block_entity::Ty {
					anon: v1_18::chunk_block_entity_anon::Ty {
						x: (i * 5 % 16) as u8,
						z: (i * 3 % 16) as u8,
					},
					y: 3 + i as i16 * 11,
					r#type: v1_18::block_entity_type::BlockEntityType(*kind),
					nbt_data: Some(tag(rich_fields()).named("")),
				})
				.collect(),
			trust_edges: true,
			sky_light_mask: sky.mask,
			block_light_mask: block.mask,
			empty_sky_light_mask: sky.empty,
			empty_block_light_mask: block.empty,
			sky_light: sky.data,
			block_light: block.data,
		}
	});
	chunks
		.map(|c| {
			let packet = v1_18::play_to_client_packet::Ty::MapChunk(c);
			Packet::from(packet).encode().unwrap()
		})
		.collect()
}

fn synthetic_1_17_1() -> Vec<Vec<u8>> {
	use v1_17_1::play_to_client_packet::Ty as P;
	let mut out = Vec::new();
	for (i, (x, z)) in [(0, 0), (1, 0), (-1, 2), (5, -7)].into_iter().enumerate() {
		let mut rng = noise(31 + i as u64);
		let (sky, block) = (arrays(3, &mut rng), arrays(4, &mut rng));
		let entity = |(i, id): (usize, &&str)| {
			let mut fields = rich_fields();
			fields.extend([
				entry("id", string(id)),
				entry(
					"x",
					bungeeoxide_nbt::Payload::Int(x * 16 + i as i32 * 5 % 16),
				),
				entry("y", bungeeoxide_nbt::Payload::Int(3 + i as i32 * 11)),
				entry(
					"z",
					bungeeoxide_nbt::Payload::Int(z * 16 + i as i32 * 3 % 16),
				),
			]);
			tag(fields).named("")
		};
		out.push(P::UpdateLight(
			v1_17_1::play_to_client_packet_update_light::Ty {
				chunk_x: x,
				chunk_z: z,
				trust_edges: true,
				sky_light_mask: sky.mask,
				block_light_mask: block.mask,
				empty_sky_light_mask: sky.empty,
				empty_block_light_mask: block.empty,
				sky_light: sky.data,
				block_light: block.data,
			},
		));
		out.push(P::MapChunk(v1_17_1::play_to_client_packet_map_chunk::Ty {
			x,
			z,
			bit_map: vec![0xff_ffff & !(1 << 5)],
			heightmaps: tag(vec![]).named(""),
			biomes: (0..24 * 64).map(|_| (rng() % 20) as i32).collect(),
			chunk_data: sections(Version::V1_17_1, &mut rng)
				.into_iter()
				.enumerate()
				.filter(|(y, _)| *y != 5)
				.map(|(_, states)| v1_17_1::chunk_section::Ty {
					block_count: states.count(|s| s.0 != 0) as i16,
					states,
				})
				.collect(),
			block_entities: NAMED.iter().enumerate().map(entity).collect(),
		}));
	}
	out.into_iter()
		.map(|p| Packet::from(p).encode().unwrap())
		.collect()
}

fn synthetic_tall(version: Version) -> Vec<Vec<u8>> {
	match version {
		Version::V1_18 => synthetic_1_18(),
		_ => synthetic_1_17_1(),
	}
}

fn tag(entries: Vec<bungeeoxide_nbt::Entry>) -> bungeeoxide_nbt::Tag {
	bungeeoxide_nbt::Tag::new(entries)
}

fn entry(name: &str, value: bungeeoxide_nbt::Payload) -> bungeeoxide_nbt::Entry {
	bungeeoxide_nbt::Entry::new(name, value)
}

fn string(s: &str) -> bungeeoxide_nbt::Payload {
	bungeeoxide_nbt::Payload::String(s.to_owned())
}

fn compound(entries: Vec<bungeeoxide_nbt::Entry>) -> bungeeoxide_nbt::Payload {
	bungeeoxide_nbt::Payload::Compound(entries)
}

fn rich_fields() -> Vec<bungeeoxide_nbt::Entry> {
	let text = |s: &str| string(&format!("{{\"text\":\"{s}\"}}"));
	let lines = |s: &str| {
		bungeeoxide_nbt::Payload::List(bungeeoxide_nbt::List::new(
			bungeeoxide_nbt::ListItems::String(vec![
				format!("\"{s}\""),
				"\"\"".into(),
				"\"\"".into(),
				"\"\"".into(),
			]),
		))
	};
	let pattern = vec![
		entry("Color", bungeeoxide_nbt::Payload::Int(3)),
		entry("Pattern", string("bs")),
	];
	vec![
		entry("Text1", text("one")),
		entry("Text2", text("two")),
		entry("Text3", text("")),
		entry("Text4", text("")),
		entry(
			"front_text",
			compound(vec![
				entry("messages", lines("front")),
				entry("color", string("black")),
			]),
		),
		entry("CustomName", string("Chest of things")),
		entry("Base", bungeeoxide_nbt::Payload::Int(4)),
		entry(
			"Patterns",
			bungeeoxide_nbt::Payload::List(bungeeoxide_nbt::List::new(
				bungeeoxide_nbt::ListItems::Compound(vec![pattern]),
			)),
		),
		entry(
			"Owner",
			compound(vec![
				entry("Id", bungeeoxide_nbt::Payload::IntArray(vec![1, 2, 3, 4])),
				entry("Name", string("Notch")),
			]),
		),
		entry(
			"SkullOwner",
			compound(vec![
				entry("Id", string("069a79f4-44e9-4726-a5be-fca90e38aaf5")),
				entry("Name", string("Notch")),
			]),
		),
		entry(
			"SpawnData",
			compound(vec![entry("id", string("minecraft:zombie_pigman"))]),
		),
		entry(
			"target_uuid",
			string("069a79f4-44e9-4726-a5be-fca90e38aaf5"),
		),
		entry("Item", string("minecraft:red_flower")),
		entry("Data", bungeeoxide_nbt::Payload::Int(2)),
		entry("color", bungeeoxide_nbt::Payload::Int(14)),
		entry("SkullType", bungeeoxide_nbt::Payload::Int(3)),
		entry("Rot", bungeeoxide_nbt::Payload::Int(5)),
	]
}

const NAMED: &[&str] = &[
	"minecraft:sign",
	"minecraft:skull",
	"minecraft:mob_spawner",
	"minecraft:banner",
	"minecraft:conduit",
	"minecraft:chest",
	"minecraft:bed",
	"minecraft:flower_pot",
	"minecraft:noteblock",
	"Chest",
	"minecraft:beehive",
];
const TYPED: &[i32] = &[0, 1, 7, 8, 9, 14, 15, 18, 19, 23, 24, 33, 38, 40, 44];

fn set_height(dimension: &mut bungeeoxide_nbt::Entry, min_y: i32, height: i32) {
	if let bungeeoxide_nbt::Payload::Compound(c) = &mut dimension.value {
		c.retain(|e| e.name != "min_y" && e.name != "height");
		c.push(entry("min_y", bungeeoxide_nbt::Payload::Int(min_y)));
		c.push(entry("height", bungeeoxide_nbt::Payload::Int(height)));
	}
}

fn tall_login(version: Version, min_y: i32, height: i32) -> Vec<u8> {
	use bungeeoxide_converter::generated::convert::{v1_17_1, v1_18};
	use bungeeoxide_converter::pds::{Input, Output};
	let login = traffic(version)
		.into_iter()
		.find(|p| bungeeoxide_converter::inspect(ROOT, version, p).is_ok_and(|n| n == "login"))
		.unwrap();
	let mut o = Output::new();
	match version {
		Version::V1_18 => {
			let v1_18::play_to_client_packet::Ty::Login(mut p) =
				v1_18::play_to_client_packet::deserialize(&mut Input::new(&login)).unwrap()
			else {
				panic!()
			};
			set_height(&mut p.dimension, min_y, height);
			v1_18::play_to_client_packet::serialize(
				&v1_18::play_to_client_packet::Ty::Login(p),
				&mut o,
			)
			.unwrap();
		}
		_ => {
			let v1_17_1::play_to_client_packet::Ty::Login(mut p) =
				v1_17_1::play_to_client_packet::deserialize(&mut Input::new(&login)).unwrap()
			else {
				panic!()
			};
			set_height(&mut p.dimension, min_y, height);
			v1_17_1::play_to_client_packet::serialize(
				&v1_17_1::play_to_client_packet::Ty::Login(p),
				&mut o,
			)
			.unwrap();
		}
	}
	o.into_inner()
}

#[test]
fn tall_worlds_with_block_entities() {
	for (from, targets) in [
		(Version::V1_18, [Version::V1_16_2, Version::V1_12_2]),
		(Version::V1_17_1, [Version::V1_20_2, Version::V1_15_2]),
	] {
		let mut packets = vec![tall_login(from, -64, 384)];
		packets.extend(synthetic_tall(from));
		for to in targets {
			assert_equivalent(from, to, &packets);
		}
	}
}

macro_rules! switches {
	($m:ident, $version:expr_2021, $section:ty) => {{
		use bungeeoxide_converter::generated::convert::$m as m;
		let ser = |p: m::play_to_client_packet::Ty| {
			let mut o = bungeeoxide_converter::pds::Output::new();
			m::play_to_client_packet::serialize(&p, &mut o).unwrap();
			o.into_inner()
		};

		let state = |name: &str| RegistryKey::Block.default_state($version, name).unwrap() as i64;
		let position = |y: f64, flags: i8, id: i32| {
			ser(m::play_to_client_packet::Ty::Position(
				m::play_to_client_packet_position::Ty {
					x: 8.5,
					y,
					z: 8.5,
					yaw: 0.0,
					pitch: 0.0,
					flags,
					teleport_id: id,
					dismount_vehicle: false,
				},
			))
		};
		let block = |x: i32, y: i16, z: i32, s: i64| {
			ser(m::play_to_client_packet::Ty::BlockChange(
				m::play_to_client_packet_block_change::Ty {
					location: m::position::Ty { x, z, y },
					r#type: BlockState(s as i32),
				},
			))
		};
		let multi = |cx: i32, sy: i32, cz: i32, records: Vec<i64>| {
			ser(m::play_to_client_packet::Ty::MultiBlockChange(
				m::play_to_client_packet_multi_block_change::Ty {
					chunk_coordinates:
						m::play_to_client_packet_multi_block_change_chunk_coordinates::Ty {
							x: cx,
							z: cz,
							y: sy as $section,
						},
					not_trust_edges: false,
					records,
				},
			))
		};
		let layer = |y: i64, s: i64| {
			(0..256i64)
				.map(move |i| s << 12 | (i & 15) << 8 | (i >> 4) << 4 | y)
				.collect::<Vec<i64>>()
		};
		let (air, stone) = (state("air"), state("stone"));
		let mut packets = vec![tall_login($version, -64, 384)];
		packets.extend(synthetic_tall($version));
		packets.extend([
			position(100.0, 0, 1),
			multi(0, 4, 0, layer(0, air)),
			block(3, 64, 4, stone),
			block(3, -50, 4, stone),
			position(300.0, 0, 2),
			block(5, 63, 5, air),
			block(5, 62, 5, air),
			multi(0, -1, 0, layer(15, stone)),
			multi(1, 4, 0, layer(0, air)),
			position(-40.0, 0, 3),
			block(6, -60, 6, air),
			position(100.0, 0, 4),
			position(200.0, 2, 5),
			position(-130.0, 2, 6),
		]);
		packets
	}};
}

fn switch_packets(version: Version) -> Vec<Vec<u8>> {
	match version {
		Version::V1_18 => switches!(v1_18, version, i32),
		_ => switches!(v1_17_1, version, u32),
	}
}

#[test]
fn tall_world_switches_and_floors() {
	for (from, targets) in [
		(
			Version::V1_18,
			[
				Version::V1_16_2,
				Version::V1_13,
				Version::V1_8,
				Version::V1_0_1,
			],
		),
		(
			Version::V1_17_1,
			[
				Version::V1_16_2,
				Version::V1_12_2,
				Version::V1_8,
				Version::V1_2_5,
			],
		),
	] {
		let packets = switch_packets(from);
		for to in targets {
			assert_equivalent(from, to, &packets);
			let r = compare_in(from, to, &packets, Some((from, Version::V1_1)));
			assert!(
				r.mismatches.is_empty(),
				"{from} -> {to} in 128-high windows: {:?}",
				r.mismatches.first()
			);
		}
	}
}

#[test]
#[ignore]
fn tall_worlds_every_target() {
	for from in [Version::V1_17_1, Version::V1_18] {
		let mut packets = vec![tall_login(from, -64, 384)];
		packets.extend(synthetic_tall(from));
		for &to in netty().iter().filter(|to| **to != from) {
			let r = compare(from, to, &packets);
			assert!(
				r.mismatches.is_empty(),
				"{} -> {}: {:?}",
				from,
				to,
				r.mismatches.first()
			);
		}
	}
}

macro_rules! vanilla_login {
	($m:ident, $version:expr_2021 $(, $zero:ident)*) => {{
		use bungeeoxide_converter::generated::convert::$m as m;
		let login = m::play_to_client_packet::Ty::Login(m::play_to_client_packet_login::Ty {
			entity_id: 1,
			is_hardcore: false,
			game_mode: 0,
			previous_game_mode: -1,
			world_names: vec!["minecraft:overworld".into()],
			dimension_codec: bungeeoxide_nbt::Entry::new(
				"",
				bungeeoxide_converter::registry::synced::codec($version).unwrap(),
			),
			world_type: "minecraft:overworld".into(),
			world_name: "minecraft:overworld".into(),
			hashed_seed: 0,
			max_players: 20,
			view_distance: 8,
			simulation_distance: 6,
			reduced_debug_info: false,
			enable_respawn_screen: true,
			is_debug: false,
			is_flat: false,
			death: None,
			$($zero: 0,)*
		});
		let mut o = bungeeoxide_converter::pds::Output::new();
		m::play_to_client_packet::serialize(&login, &mut o).unwrap();
		o.into_inner()
	}};
}

fn captured(name: &str) -> Vec<u8> {
	let gz = std::fs::read(format!("{}/tests/data/{name}", env!("CARGO_MANIFEST_DIR"))).unwrap();
	bungeeoxide_nbt::gzip::decompress(&gz).unwrap()
}

#[test]
fn padded_server_chunks_convert() {
	for (from, login, chunk) in [
		(
			Version::V1_19_2,
			vanilla_login!(v1_19_2, Version::V1_19_2),
			"1.19.2-map_chunk.bin.gz",
		),
		(
			Version::V1_19_2,
			vanilla_login!(v1_19_2, Version::V1_19_2),
			"1.19.2-map_chunk-16.bin.gz",
		),
		(
			Version::V1_19_4,
			vanilla_login!(v1_19_4, Version::V1_19_4),
			"1.19.4-map_chunk.bin.gz",
		),
		(
			Version::V1_20,
			vanilla_login!(v1_20, Version::V1_20, portal_cooldown),
			"1.20.1-map_chunk.bin.gz",
		),
	] {
		let chunk = captured(chunk);
		let packets = vec![login, chunk];
		for to in [
			Version::V1_8,
			Version::V1_12_2,
			Version::V1_16_2,
			Version::V1_18_2,
			Version::V1_19_3,
			Version::V1_20_2,
			Version::V26_1,
		] {
			let r = compare(from, to, &packets);
			assert!(
				r.mismatches.is_empty() && r.only_direct == 0 && r.compared == 2,
				"{from} -> {to}: {r:?}"
			);
		}
	}
}

#[test]
fn synthetic_chunks_both_directions() {
	for (from, targets) in [
		(
			Version::V1_8,
			[Version::V1_7, Version::V1_13, Version::V1_21_5],
		),
		(
			Version::V1_12_2,
			[Version::V1_9, Version::V1_14, Version::V26_1],
		),
		(
			Version::V1_15_2,
			[Version::V1_12_2, Version::V1_17_1, Version::V1_20],
		),
		(
			Version::V1_18,
			[Version::V1_16_2, Version::V1_13_2, Version::V1_21_3],
		),
		(
			Version::V26_1,
			[Version::V1_20_2, Version::V1_17_1, Version::V1_12_2],
		),
	] {
		let packets = synthetic(from);
		for to in targets {
			assert_equivalent(from, to, &packets);
		}
	}
}

#[test]
fn chunks_have_no_blocks_newer_than_the_client() {
	use bungeeoxide_converter::generated::convert::v1_9::legacy_state::LegacyState;
	use bungeeoxide_converter::generated::convert::{v1_9, v1_12};
	use bungeeoxide_converter::pds_native::{ChunkColumn, ColumnSection, SectionLight};
	const CONCRETE: i32 = 251;
	const BONE_BLOCK: i32 = 216;
	const STAINED_CLAY: i32 = 159;
	const QUARTZ: i32 = 155;
	let states = [CONCRETE << 4 | 14, BONE_BLOCK << 4, 1 << 4 | 3];
	let packet =
		v1_12::play_to_client_packet::Ty::MapChunk(v1_12::play_to_client_packet_map_chunk::Ty {
			x: 0,
			z: 0,
			ground_up: true,
			bit_map: 1,
			chunk_data: ChunkColumn {
				sections: vec![ColumnSection {
					count: 0,
					states: Paletted::from_ids((0..4096).map(|i| states[i % 3] as u32), |s| {
						LegacyState(s as i32)
					}),
					light: Some(SectionLight {
						block: vec![0; 2048],
						sky: Some(vec![0; 2048]),
					}),
				}],
				biomes: Some(vec![1; 256]),
			},
			block_entities: vec![],
		});
	let bytes = Packet::from(packet).encode().unwrap();
	let down = |to| convert(ROOT, Version::V1_12, to, &bytes, &mut Session::new()).unwrap();
	let palette = |bytes: &[u8]| {
		let Packet::PlayToClientV1_9(v1_9::play_to_client_packet::Ty::MapChunk(c)) =
			Packet::decode(ROOT, Version::V1_9, bytes).unwrap()
		else {
			panic!()
		};
		let states = &c.chunk_data.sections[0].states;
		[states.get(0).0, states.get(1).0, states.get(2).0]
	};
	assert_eq!(
		palette(&down(Version::V1_9)[0]),
		[STAINED_CLAY << 4 | 14, QUARTZ << 4, 1 << 4 | 3]
	);
	let up = convert(
		ROOT,
		Version::V1_9,
		Version::V1_12,
		&down(Version::V1_9)[0],
		&mut Session::new(),
	);
	let Packet::PlayToClientV1_12(v1_12::play_to_client_packet::Ty::MapChunk(c)) =
		Packet::decode(ROOT, Version::V1_12, &up.unwrap()[0]).unwrap()
	else {
		panic!()
	};
	assert_eq!(
		c.chunk_data.sections[0].states.get(0).0,
		STAINED_CLAY << 4 | 14
	);
}
