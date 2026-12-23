#![allow(unused_macros, unused_imports)]

macro_rules! chunk_data {
	($version:ident, $bytes:expr) => {{
		let bytes: Vec<u8> = $bytes;
		let mut out = bungeeoxide_converter::pds::Output::new();
		bungeeoxide_converter::pds_native::pds_varint::serialize(&(bytes.len() as i32), &mut out)
			.unwrap();
		out.write(&bytes);
		let bytes = out.into_inner();
		$version::play_to_client_packet_map_chunk_chunk_data::deserialize(
			&mut bungeeoxide_converter::pds::Input::new(&bytes),
		)
		.unwrap()
	}};
}

macro_rules! chunk_bytes {
	($version:ident, $data:expr) => {{
		let mut out = bungeeoxide_converter::pds::Output::new();
		$version::play_to_client_packet_map_chunk_chunk_data::serialize($data, &mut out).unwrap();
		let bytes = out.into_inner();
		let mut input = bungeeoxide_converter::pds::Input::new(&bytes);
		bungeeoxide_converter::pds_native::pds_varint::deserialize(&mut input).unwrap();
		input.rest().to_vec()
	}};
}

pub(crate) use {chunk_bytes, chunk_data};
