use std::io::Read;

use flate2::read::ZlibDecoder;

use crate::pds::convert::{Error, Result, unconvertible};

pub(super) const COLUMN: usize = 16 * (4096 + 4 * 2048) + 256;
const PACKET: usize = 1 << 23;

pub(super) fn inflate(data: &[u8], limit: usize) -> Result<Vec<u8>> {
	let mut out = Vec::new();
	ZlibDecoder::new(data)
		.take(limit as u64 + 1)
		.read_to_end(&mut out)
		.map_err(|e| Error::Encoding(format!("bad chunk data: {e}")))?;
	if out.len() > limit {
		return unconvertible(format!("chunk data inflates past {limit} bytes"));
	}
	Ok(out)
}

pub(super) fn inflate_column(data: &[u8]) -> Result<Vec<u8>> {
	inflate(data, COLUMN)
}

pub(super) fn inflate_bulk(data: &[u8], columns: usize) -> Result<Vec<u8>> {
	inflate(data, columns.saturating_mul(COLUMN).min(PACKET))
}

#[cfg(test)]
mod tests {
	use super::*;
	use flate2::Compression;
	use flate2::write::ZlibEncoder;
	use std::io::Write;

	fn zeros(n: usize) -> Vec<u8> {
		let mut z = ZlibEncoder::new(Vec::new(), Compression::best());
		z.write_all(&vec![0; n]).unwrap();
		z.finish().unwrap()
	}

	#[test]
	fn data_inflates_up_to_what_the_columns_hold() {
		assert_eq!(COLUMN, 196_864);
		assert_eq!(inflate_column(&zeros(COLUMN)).unwrap().len(), COLUMN);
		assert!(inflate_column(&zeros(COLUMN + 1)).is_err());
		assert_eq!(
			inflate_bulk(&zeros(5 * COLUMN), 5).unwrap().len(),
			5 * COLUMN
		);
		assert!(inflate_bulk(&zeros(COLUMN + 1), 1).is_err());
		assert!(inflate_bulk(&zeros(PACKET + 1), 32767).is_err());
		assert!(inflate_bulk(&zeros(1), 0).is_err());
	}
}
