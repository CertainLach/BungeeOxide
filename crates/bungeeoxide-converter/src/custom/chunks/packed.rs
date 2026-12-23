use bungeeoxide_pds_natives::{bits_for, distinct, pack, unpack};

use super::{BLOCKS, Section};

const LIMIT: usize = 256;

pub(crate) struct Packed {
	palette: Option<Vec<u32>>,
	bits: u32,
	data: Vec<u64>,
}

impl Packed {
	pub(crate) fn new(states: &[u32]) -> Self {
		let (palette, indices) = distinct(states.iter().copied());
		match palette.len() <= LIMIT {
			true => {
				let bits = bits_for(palette.len());
				let data = match bits {
					0 => Vec::new(),
					_ => pack(indices.into_iter().map(u32::from), bits, false),
				};
				Self {
					palette: Some(palette),
					bits,
					data,
				}
			}
			false => Self {
				palette: None,
				bits: 32,
				data: pack(states.iter().copied(), 32, false),
			},
		}
	}

	pub(crate) fn filled(state: u32) -> Self {
		Self {
			palette: Some(vec![state]),
			bits: 0,
			data: Vec::new(),
		}
	}

	fn place(&self, i: usize) -> (usize, u32) {
		let per = (64 / self.bits) as usize;
		(i / per, (i % per) as u32 * self.bits)
	}

	fn raw(&self, i: usize) -> u32 {
		if self.bits == 0 {
			return 0;
		}
		let (word, shift) = self.place(i);
		((self.data[word] >> shift) & ((1 << self.bits) - 1)) as u32
	}

	pub(crate) fn get(&self, i: usize) -> u32 {
		let raw = self.raw(i);
		self.palette.as_ref().map_or(raw, |p| p[raw as usize])
	}

	pub(crate) fn set(&mut self, i: usize, state: u32) {
		if self.get(i) == state {
			return;
		}
		let raw = match &mut self.palette {
			None => state,
			Some(p) => match p.iter().position(|v| *v == state) {
				Some(at) => at as u32,
				None if p.len() < LIMIT && p.len() < 1 << self.bits => {
					p.push(state);
					p.len() as u32 - 1
				}
				None => {
					let mut states = self.states();
					states[i] = state;
					*self = Self::new(&states);
					return;
				}
			},
		};
		let (word, shift) = self.place(i);
		let mask = ((1u64 << self.bits) - 1) << shift;
		self.data[word] = self.data[word] & !mask | (raw as u64) << shift;
	}

	pub(crate) fn states(&self) -> Section {
		let raw = match self.bits {
			0 => vec![0; BLOCKS],
			bits => unpack(&self.data, bits, BLOCKS, false).collect(),
		};
		match &self.palette {
			Some(p) => raw.into_iter().map(|i| p[i as usize]).collect(),
			None => raw,
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn packed_sections_keep_every_block() {
		for distinct in [1, 2, 3, 16, 17, 255, 256, 257, 4096] {
			let mut states: Vec<u32> = (0..BLOCKS as u32).map(|i| i % distinct * 7).collect();
			let mut packed = Packed::new(&states);
			assert_eq!(packed.states(), states, "{distinct}");
			for (k, i) in (0..BLOCKS).step_by(13).enumerate() {
				states[i] = k as u32 * 11;
				packed.set(i, states[i]);
				assert_eq!(packed.get(i), states[i]);
			}
			assert_eq!(packed.states(), states, "{distinct}");
		}
	}

	#[test]
	fn uniform_sections_take_no_block_storage() {
		let mut packed = Packed::filled(5);
		assert!(packed.data.is_empty());
		assert_eq!(packed.states(), vec![5; BLOCKS]);
		packed.set(9, 6);
		assert_eq!(packed.data.len(), 64);
		assert!(Packed::new(&[7; BLOCKS]).data.is_empty());
	}
}
