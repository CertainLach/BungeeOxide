use std::io::Write;

use bungeeoxide_converter::generated::convert::v1_13::block_state::BlockState;
use bungeeoxide_converter::generated::convert::v1_18::biome_id::BiomeId;
use bungeeoxide_converter::generated::convert::{
	Packet, v1_7, v1_13, v1_14, v1_17, v1_18, v1_21_5, v26_4,
};
use bungeeoxide_converter::pds::convert::Result;
use bungeeoxide_converter::pds_native::{
	ChunkColumn, ColumnSection, MAX_SECTIONS, Paletted, SectionLight,
};
use bungeeoxide_converter::{Root, Session, Version, convert};
use bungeeoxide_nbt::Entry;

fn deflated(n: usize) -> Vec<u8> {
	let mut z = flate2::write::ZlibEncoder::new(Vec::new(), flate2::Compression::best());
	z.write_all(&vec![0; n]).unwrap();
	z.finish().unwrap()
}

fn down(
	from: Version,
	to: Version,
	packet: impl Into<Packet>,
	cx: &mut Session,
) -> Result<Vec<Vec<u8>>> {
	let data = packet.into().encode().unwrap();
	convert(Root::PlayToClient, from, to, &data, cx)
}

#[test]
fn old_chunks_inflate_to_no_more_than_their_columns_hold() {
	let single = |n: usize| {
		v1_7::play_to_client_packet::Ty::MapChunk(v1_7::play_to_client_packet_map_chunk::Ty {
			x: 0,
			z: 0,
			ground_up: true,
			bit_map: 1,
			add_bit_map: 0,
			compressed_chunk_data: deflated(n),
		})
	};
	let bulk = |columns: i32, n: usize| {
		v1_7::play_to_client_packet::Ty::MapChunkBulk(
			v1_7::play_to_client_packet_map_chunk_bulk::Ty {
				sky_light_sent: true,
				compressed_chunk_data: deflated(n),
				meta: (0..columns)
					.map(
						|x| v1_7::play_to_client_packet_map_chunk_bulk_meta_items::Ty {
							x,
							z: 0,
							bit_map: 1,
							add_bit_map: 0,
						},
					)
					.collect(),
			},
		)
	};
	for to in [Version::V1_6_4, Version::V1_8, Version::V1_12_2] {
		let run = |p| down(Version::V1_7, to, p, &mut Session::new());
		assert!(run(single(196_864)).is_ok(), "{to}");
		assert!(run(single(1 << 20)).is_err(), "{to}");
		assert!(run(bulk(5, 5 * 10_496)).is_ok(), "{to}");
		assert!(run(bulk(5, 1 << 21)).is_err(), "{to}");
		assert!(run(bulk(1000, (1 << 23) + 1)).is_err(), "{to}");
	}
}

type States = Paletted<BlockState>;
type Biomes = Paletted<BiomeId>;

fn section() -> v1_18::chunk_section::Ty {
	v1_18::chunk_section::Ty {
		block_count: 4096,
		states: States::filled(BlockState(1), 4096),
		biomes: Biomes::filled(BiomeId(0), 64),
	}
}

fn chunk_1_18(sections: usize) -> v1_18::play_to_client_packet::Ty {
	v1_18::play_to_client_packet::Ty::MapChunk(v1_18::play_to_client_packet_map_chunk::Ty {
		x: 0,
		z: 0,
		heightmaps: Entry::new("", Vec::<Entry>::new()),
		chunk_data: vec![section(); sections],
		block_entities: vec![],
		trust_edges: true,
		sky_light_mask: vec![],
		block_light_mask: vec![],
		empty_sky_light_mask: vec![],
		empty_block_light_mask: vec![],
		sky_light: vec![],
		block_light: vec![],
	})
}

fn update_light(longs: usize) -> v1_17::play_to_client_packet::Ty {
	v1_17::play_to_client_packet::Ty::UpdateLight(v1_17::play_to_client_packet_update_light::Ty {
		chunk_x: 1,
		chunk_z: 2,
		trust_edges: true,
		sky_light_mask: vec![],
		block_light_mask: vec![],
		empty_sky_light_mask: vec![-1; longs],
		empty_block_light_mask: vec![-1; longs],
		sky_light: vec![],
		block_light: vec![],
	})
}

#[test]
fn chunks_have_no_more_sections_than_the_tallest_dimension() {
	assert_eq!(MAX_SECTIONS, 254);
	for from in [Version::V1_18, Version::V1_21_5, Version::V26_4] {
		let data = |n: usize| {
			let bytes = Packet::from(chunk_1_18(1)).encode().unwrap();
			let one = convert(
				Root::PlayToClient,
				Version::V1_18,
				from,
				&bytes,
				&mut Session::new(),
			);
			let bytes = if from == Version::V1_18 {
				bytes
			} else {
				one.unwrap().remove(0)
			};
			repeated(from, &bytes, n)
		};
		assert!(
			Packet::decode(Root::PlayToClient, from, &data(MAX_SECTIONS)).is_ok(),
			"{from}"
		);
		assert!(
			Packet::decode(Root::PlayToClient, from, &data(MAX_SECTIONS + 1)).is_err(),
			"{from}"
		);
	}
}

fn repeated(version: Version, chunk: &[u8], n: usize) -> Vec<u8> {
	macro_rules! repeat {
		($($packet:ident $module:ident,)*) => {
			match Packet::decode(Root::PlayToClient, version, chunk).unwrap() {
				$(Packet::$packet($module::play_to_client_packet::Ty::MapChunk(mut c)) => {
					c.chunk_data = vec![c.chunk_data[0].clone(); n];
					Packet::from($module::play_to_client_packet::Ty::MapChunk(c)).encode()
				})*
				_ => panic!(),
			}
		};
	}
	repeat![PlayToClientV1_18 v1_18, PlayToClientV1_21_5 v1_21_5, PlayToClientV26_4 v26_4,].unwrap()
}

#[test]
fn old_columns_have_sixteen_sections() {
	use v1_13::play_to_client_packet::Ty as P;
	let run = |sections: usize, bit_map: i32| {
		let packet = P::MapChunk(v1_13::play_to_client_packet_map_chunk::Ty {
			x: 0,
			z: 0,
			ground_up: true,
			bit_map,
			chunk_data: ChunkColumn {
				sections: vec![
					ColumnSection {
						count: 0,
						states: States::filled(BlockState(1), 4096),
						light: Some(SectionLight {
							block: vec![0; 2048],
							sky: Some(vec![0; 2048]),
						}),
					};
					sections
				],
				biomes: Some(vec![1; 256]),
			},
			block_entities: vec![],
		});
		down(Version::V1_13, Version::V1_14, packet, &mut Session::new())
	};
	assert!(run(16, 0xffff).is_ok());
	assert!(run(17, 0x1ffff).is_err());
	assert!(run(1, 1 << 16).is_err());
	assert!(run(2, 1).is_err());
}

#[test]
fn light_masks_end_above_the_tallest_dimension() {
	let mut cx = Session::new();
	let out = down(
		Version::V1_17,
		Version::V1_16_2,
		update_light(1 << 14),
		&mut cx,
	)
	.unwrap();
	assert_eq!(out.len(), 1);
	assert!(out[0].len() < 64);
}

#[test]
fn light_without_a_chunk_is_not_kept_forever() {
	let mut cx = Session::new();
	let mut kept = 0;
	for x in 0..200 {
		let light = v1_14::play_to_client_packet_update_light::Ty {
			chunk_x: x,
			chunk_z: 0,
			sky_light_mask: 0,
			block_light_mask: 0,
			empty_sky_light_mask: 0x3ffff,
			empty_block_light_mask: 0x3ffff,
			data: vec![],
		};
		let out = down(
			Version::V1_14,
			Version::V1_18,
			v1_14::play_to_client_packet::Ty::UpdateLight(light),
			&mut cx,
		)
		.unwrap();
		kept += usize::from(out.is_empty());
	}
	assert_eq!(kept, 64);
}
