use std::cell::RefCell;

use pds_bytes_runtime::{Backing, Input, IntegerOverflow, InvalidLength, Output, Result};

use crate::{WithExtensions, pds_varint};

pub trait ChunkContext {
	fn sections(&self) -> Option<usize> {
		None
	}
	fn biomes(&self) -> Option<usize> {
		None
	}
}

impl ChunkContext for &[u8] {}
impl ChunkContext for () {}

impl<E> ChunkContext for WithExtensions<'_, E> {}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd)]
pub enum PaletteFormat {
	Listed,
	Spanning,
	Counted,
	Packed,
	Single,
	Bare,
}

#[derive(Debug, Clone, Copy)]
pub struct PaletteLayout {
	pub entries: u16,
	pub bits: u32,
	pub min: u32,
	pub format: PaletteFormat,
}

impl PaletteLayout {
	pub fn synced(self, context: &impl ChunkContext) -> Self {
		Self {
			bits: context.biomes().map_or(0, bits_for),
			..self
		}
	}
	fn indirect(&self) -> u32 {
		if self.entries == 64 { 3 } else { 8 }
	}
	fn spanning(&self) -> bool {
		self.format < PaletteFormat::Packed
	}
	fn single(&self) -> bool {
		self.format >= PaletteFormat::Single
	}
	fn longs(&self, bits: u32) -> usize {
		let (entries, bits) = (self.entries as usize, bits as usize);
		match self.spanning() {
			_ if bits == 0 => 0,
			true => (entries * bits).div_ceil(64),
			false => entries.div_ceil(64 / bits),
		}
	}
	fn bits_of(&self, distinct: usize) -> Option<u32> {
		if distinct == 1 && self.single() {
			return Some(0);
		}
		(distinct <= 1 << self.indirect()).then(|| bits_for(distinct).max(self.min))
	}
	fn direct(&self, ids: &[u32]) -> u32 {
		let bits = match self.bits {
			0 => bits_for(ids.iter().max().map_or(1, |id| *id as usize + 1)),
			bits => bits,
		};
		bits.max(self.indirect() + 1)
	}
}

pub fn bits_for(n: usize) -> u32 {
	usize::BITS - n.saturating_sub(1).leading_zeros()
}

const MAX_ID: u32 = 1 << 20;
pub const MAX_SECTIONS: usize = 254;
const COLUMN_SECTIONS: usize = 16;

thread_local! {
	static SLOTS: RefCell<(u32, Vec<(u32, u16)>)> = const { RefCell::new((0, Vec::new())) };
}

pub fn distinct(ids: impl ExactSizeIterator<Item = u32>) -> (Vec<u32>, Vec<u16>) {
	SLOTS.with(|slots| {
		let (generation, table) = &mut *slots.borrow_mut();
		*generation = generation.wrapping_add(1);
		if *generation == 0 {
			table.fill((0, 0));
			*generation = 1;
		}
		let mut values = Vec::new();
		let indices = ids
			.map(|id| {
				let id = id.min(MAX_ID);
				let at = id as usize;
				if at >= table.len() {
					table.resize((at + 1).next_power_of_two().max(1 << 16), (0, 0));
				}
				let slot = &mut table[at];
				if slot.0 != *generation {
					*slot = (*generation, values.len() as u16);
					values.push(id);
				}
				slot.1
			})
			.collect();
		(values, indices)
	})
}

fn id(id: u32) -> Result<u32> {
	match id < MAX_ID {
		true => Ok(id),
		false => Err(IntegerOverflow {}.into()),
	}
}

pub fn unpack(
	longs: &[u64],
	bits: u32,
	count: usize,
	spanning: bool,
) -> impl ExactSizeIterator<Item = u32> {
	let bits = bits.clamp(1, 32) as usize;
	let mask = (1u64 << bits) - 1;
	let per = 64 / bits;
	let word = move |i: usize| longs.get(i).copied().unwrap_or(0);
	(0..count).map(move |i| {
		if !spanning {
			return (word(i / per) >> ((i % per) * bits) & mask) as u32;
		}
		let (at, off) = (i * bits / 64, i * bits % 64);
		let mut v = word(at) >> off;
		if off + bits > 64 {
			v |= word(at + 1) << (64 - off);
		}
		(v & mask) as u32
	})
}

pub fn pack(values: impl ExactSizeIterator<Item = u32>, bits: u32, spanning: bool) -> Vec<u64> {
	let bits = bits.clamp(1, 32) as usize;
	let mut out = Vec::with_capacity(values.len().div_ceil(64 / bits));
	let (mut word, mut used) = (0u64, 0);
	for v in values {
		let v = v as u64 & ((1u64 << bits) - 1);
		if used + bits > 64 && !spanning {
			out.push(word);
			(word, used) = (0, 0);
		}
		word |= v << used;
		used += bits;
		if used >= 64 {
			out.push(word);
			used -= 64;
			word = if used == 0 { 0 } else { v >> (bits - used) };
		}
	}
	if used > 0 {
		out.push(word);
	}
	out
}

#[derive(Debug, Clone)]
pub struct Paletted<T> {
	palette: Vec<T>,
	indices: Vec<u16>,
	entries: u16,
}

impl<T: PartialEq> PartialEq for Paletted<T> {
	fn eq(&self, other: &Self) -> bool {
		self.entries == other.entries && self.iter().eq(other.iter())
	}
}

impl<T> Paletted<T> {
	pub fn filled(value: T, entries: u16) -> Self {
		Self {
			palette: vec![value],
			indices: Vec::new(),
			entries,
		}
	}
	pub fn from_ids(ids: impl ExactSizeIterator<Item = u32>, new: impl Fn(u32) -> T) -> Self {
		let entries = ids.len() as u16;
		let (palette, indices) = distinct(ids);
		Self {
			indices: if palette.len() == 1 {
				Vec::new()
			} else {
				indices
			},
			palette: palette.into_iter().map(new).collect(),
			entries,
		}
	}
	pub fn len(&self) -> usize {
		self.entries as usize
	}
	pub fn is_empty(&self) -> bool {
		self.entries == 0
	}
	pub fn palette(&self) -> &[T] {
		&self.palette
	}
	pub fn index(&self, at: usize) -> u16 {
		let at = match self.indices.len() {
			CELLS if self.entries != CELLS as u16 => {
				(at >> 10) << 4 | (at >> 6 & 3) << 2 | (at >> 2 & 3)
			}
			_ => at,
		};
		self.indices.get(at).copied().unwrap_or(0)
	}
	pub fn expand(self) -> Self {
		Self {
			entries: BLOCKS,
			..self
		}
	}
	pub fn sample(self, entries: u16, index: impl Fn(&Self, usize) -> u16) -> Self {
		let indices = match self.palette.len() {
			1 => Vec::new(),
			_ => (0..entries as usize).map(|i| index(&self, i)).collect(),
		};
		Self {
			palette: self.palette,
			indices,
			entries,
		}
	}
	pub fn get(&self, at: usize) -> &T {
		&self.palette[self.index(at) as usize]
	}
	pub fn iter(&self) -> impl ExactSizeIterator<Item = &T> {
		(0..self.len()).map(|i| self.get(i))
	}
	pub fn try_map<U, E>(self, f: impl FnMut(T) -> Result<U, E>) -> Result<Paletted<U>, E> {
		Ok(Paletted {
			palette: self.palette.into_iter().map(f).collect::<Result<_, E>>()?,
			indices: self.indices,
			entries: self.entries,
		})
	}
	pub fn map<U>(self, f: impl FnMut(T) -> U) -> Paletted<U> {
		Paletted {
			palette: self.palette.into_iter().map(f).collect(),
			indices: self.indices,
			entries: self.entries,
		}
	}
	pub fn count(&self, mut f: impl FnMut(&T) -> bool) -> usize {
		let picked: Vec<bool> = self.palette.iter().map(&mut f).collect();
		match picked.iter().all(|p| *p == picked[0]) {
			true if picked[0] => self.len(),
			true => 0,
			false => (0..self.len())
				.filter(|i| picked[self.index(*i) as usize])
				.count(),
		}
	}

	pub fn read<'i, B: Backing<'i, Slice = &'i [u8]>>(
		layout: PaletteLayout,
		new: impl Fn(u32) -> T,
		input: &mut Input<'i, B>,
	) -> Result<Self> {
		input.plain(|input| Self::read_plain(layout, new, input))
	}
	fn read_plain(
		layout: PaletteLayout,
		new: impl Fn(u32) -> T,
		input: &mut Input,
	) -> Result<Self> {
		let count = |input: &mut Input| -> Result<usize> {
			Ok(pds_varint::deserialize(input)?.max(0) as usize)
		};
		let value = |input: &mut Input| id(pds_varint::deserialize(input)? as u32);
		let bits = input.read()? as u32;
		if bits == 0 && layout.single() {
			let filled = Self::filled(new(value(input)?), layout.entries);
			if layout.format == PaletteFormat::Single {
				let longs = count(input)?;
				input.u8_slice(longs.saturating_mul(8))?;
			}
			return Ok(filled);
		}
		if bits == 0 || bits > 32 {
			return Err(InvalidLength {}.into());
		}
		let indirect = bits <= layout.indirect();
		let palette = if indirect || layout.format == PaletteFormat::Listed {
			let n = count(input)?;
			(0..n).map(|_| value(input)).collect::<Result<Vec<_>>>()?
		} else {
			Vec::new()
		};
		let mut storage = match layout.single() && indirect {
			true => bits.max(layout.min),
			false => bits,
		};
		let longs = match layout.format {
			PaletteFormat::Bare => layout.longs(storage),
			_ => {
				let n = count(input)?;
				if n != layout.longs(storage) && n == layout.longs(bits) {
					storage = bits;
				}
				n
			}
		};
		if longs < layout.longs(storage) {
			return Err(InvalidLength {}.into());
		}
		let longs: Vec<u64> = input.read_be_vec(longs)?;
		let values = unpack(&longs, storage, layout.entries as usize, layout.spanning());
		if !indirect {
			let (palette, indices) = distinct(values);
			let palette = palette
				.into_iter()
				.map(|v| id(v).map(&new))
				.collect::<Result<_>>()?;
			return Ok(Self {
				palette,
				indices,
				entries: layout.entries,
			});
		}
		let indices: Vec<u16> = values.map(|i| i as u16).collect();
		if indices.iter().any(|i| *i as usize >= palette.len()) {
			return Err(InvalidLength {}.into());
		}
		Ok(Self {
			palette: palette.into_iter().map(new).collect(),
			indices,
			entries: layout.entries,
		})
	}

	pub fn write<S>(
		&self,
		layout: PaletteLayout,
		id: impl Fn(&T) -> u32,
		output: &mut Output<S>,
	) -> Result<()> {
		output.plain(|output| {
			let varint = |v: usize, output: &mut Output| pds_varint::serialize(&(v as i32), output);
			let (palette, moved) = distinct(self.palette.iter().map(id));
			let indirect = layout.bits_of(palette.len());
			let bits = indirect.unwrap_or_else(|| layout.direct(&palette));
			output.write(&[bits as u8]);
			if bits == 0 {
				varint(palette[0] as usize, output)?;
				if layout.format == PaletteFormat::Single {
					varint(0, output)?;
				}
				return Ok(());
			}
			match indirect {
				Some(_) => {
					varint(palette.len(), output)?;
					for v in &palette {
						varint(*v as usize, output)?;
					}
				}
				None if layout.format == PaletteFormat::Listed => varint(0, output)?,
				None => {}
			}
			let values = (0..self.len()).map(|i| {
				let at = moved[self.index(i) as usize];
				match indirect {
					Some(_) => at as u32,
					None => palette[at as usize],
				}
			});
			let longs = pack(values, bits, layout.spanning());
			if layout.format != PaletteFormat::Bare {
				varint(longs.len(), output)?;
			}
			output.reserve(longs.len() * 8);
			for l in longs {
				output.write(&l.to_be_bytes());
			}
			Ok(())
		})
	}
	pub fn size(&self, layout: PaletteLayout, id: impl Fn(&T) -> u32) -> usize {
		let mut output = Output::new();
		match self.write(layout, id, &mut output) {
			Ok(()) => output.len(),
			Err(_) => 0,
		}
	}
}

pub struct Sections<'i, B: Backing<'i>> {
	input: Input<'i, B>,
	padding: Option<usize>,
	read: usize,
	single: usize,
}

impl<'i, B: Backing<'i, Slice = &'i [u8]> + ChunkContext> Sections<'i, B> {
	pub fn new(input: Input<'i, B>, padded: bool) -> Self {
		let last = || input.backing().bytes().iter().rposition(|b| *b != 0);
		Self {
			padding: padded.then(|| last().map_or(0, |at| at + 1)),
			input,
			read: 0,
			single: 0,
		}
	}
	pub fn next(&mut self) -> Result<Option<&mut Input<'i, B>>> {
		let backing = self.input.backing();
		let rest = &backing.bytes()[self.input.offset()..];
		if rest.is_empty() {
			return Ok(None);
		}
		if self.padding.is_some_and(|at| self.input.offset() >= at) {
			let complete = match backing.sections() {
				Some(n) => self.read >= n,
				None => rest.len() == self.single,
			};
			if complete {
				return Ok(None);
			}
		}
		if self.read == MAX_SECTIONS {
			return Err(InvalidLength {}.into());
		}
		self.single += usize::from(rest.get(2) == Some(&0));
		self.read += 1;
		Ok(Some(&mut self.input))
	}
}

const CELLS: usize = 64;
const BLOCKS: u16 = 4096;
const LIGHT: usize = 2048;
const BIOMES: usize = 256;

#[derive(Debug, Clone, PartialEq)]
pub struct SectionLight {
	pub block: Vec<u8>,
	pub sky: Option<Vec<u8>>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ColumnSection<T> {
	pub count: i16,
	pub states: Paletted<T>,
	pub light: Option<SectionLight>,
}

#[derive(Debug, Clone, PartialEq)]
pub struct ChunkColumn<T> {
	pub sections: Vec<ColumnSection<T>>,
	pub biomes: Option<Vec<i32>>,
}

impl<T> ChunkColumn<T> {
	pub fn map<U>(self, mut f: impl FnMut(T) -> U) -> ChunkColumn<U> {
		let Ok(column) = self.try_map(|v| Ok::<_, std::convert::Infallible>(f(v)));
		column
	}
	pub fn try_map<U, E>(self, mut f: impl FnMut(T) -> Result<U, E>) -> Result<ChunkColumn<U>, E> {
		let sections = self.sections.into_iter().map(|s| {
			Ok(ColumnSection {
				count: s.count,
				states: s.states.try_map(&mut f)?,
				light: s.light,
			})
		});
		Ok(ChunkColumn {
			sections: sections.collect::<Result<_, E>>()?,
			biomes: self.biomes,
		})
	}

	pub fn read(layout: PaletteLayout, new: impl Fn(u32) -> T, input: &mut Input) -> Result<Self> {
		let size = pds_varint::deserialize(input)?.max(0) as usize;
		let data = input.u8_slice(size)?;
		let read = |sky| Self::read_with(layout, &new, sky, &mut Input::new(data));
		read(true).or_else(|e| match layout.format {
			PaletteFormat::Counted => Err(e),
			_ => read(false).map_err(|_| e),
		})
	}
	fn read_with(
		layout: PaletteLayout,
		new: impl Fn(u32) -> T,
		sky: bool,
		input: &mut Input,
	) -> Result<Self> {
		let bytes = layout.format == PaletteFormat::Listed;
		let size = if bytes { BIOMES } else { BIOMES * 4 };
		let mut sections = Vec::new();
		while input.remaining() > size {
			if sections.len() == COLUMN_SECTIONS {
				return Err(InvalidLength {}.into());
			}
			let counted = layout.format == PaletteFormat::Counted;
			let count = if counted {
				i16::from_be_bytes(input.exact()?)
			} else {
				0
			};
			let states = Paletted::read(layout, &new, input)?;
			let light = match counted {
				true => None,
				false => Some(SectionLight {
					block: input.u8_slice(LIGHT)?.to_vec(),
					sky: if sky {
						Some(input.u8_slice(LIGHT)?.to_vec())
					} else {
						None
					},
				}),
			};
			sections.push(ColumnSection {
				count,
				states,
				light,
			});
		}
		let biomes = match input.remaining() {
			0 => None,
			n if n < size => return Err(InvalidLength {}.into()),
			_ if bytes => Some(input.rest().iter().map(|b| *b as i32).collect()),
			_ => Some(input.read_be_vec(BIOMES)?),
		};
		Ok(Self { sections, biomes })
	}

	pub fn write(
		&self,
		layout: PaletteLayout,
		id: impl Fn(&T) -> u32,
		output: &mut Output,
	) -> Result<()> {
		let start = output.len();
		for s in &self.sections {
			if layout.format == PaletteFormat::Counted {
				output.write(&s.count.to_be_bytes());
			}
			s.states.write(layout, &id, output)?;
			if let Some(light) = &s.light {
				output.write(&light.block);
				output.write(light.sky.as_deref().unwrap_or_default());
			}
		}
		for b in self.biomes.iter().flatten() {
			match layout.format {
				PaletteFormat::Listed => output.write(&[*b as u8]),
				_ => output.write(&b.to_be_bytes()),
			}
		}
		let mut size = Output::new();
		pds_varint::serialize(&((output.len() - start) as i32), &mut size)?;
		output.insert(start, size.as_slice());
		Ok(())
	}
	pub fn size(&self, layout: PaletteLayout, id: impl Fn(&T) -> u32) -> usize {
		let mut output = Output::new();
		match self.write(layout, id, &mut output) {
			Ok(()) => output.len(),
			Err(_) => 0,
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn containers_need_all_their_longs() {
		for format in [
			PaletteFormat::Listed,
			PaletteFormat::Spanning,
			PaletteFormat::Counted,
			PaletteFormat::Packed,
			PaletteFormat::Single,
			PaletteFormat::Bare,
		] {
			let layout = PaletteLayout {
				entries: 4096,
				bits: 15,
				min: 4,
				format,
			};
			for bits in [4u8, 15] {
				let mut data = vec![bits];
				if bits == 4 || format == PaletteFormat::Listed {
					data.extend([1, 7]);
				}
				if format != PaletteFormat::Bare {
					data.push(0);
				}
				let read = Paletted::read(layout, |s| s, &mut Input::new(&data));
				assert!(read.is_err(), "{format:?} {bits}");
			}
		}
	}

	#[test]
	fn zeros_before_the_last_section_are_no_padding() {
		let empty = [0u8; 8];
		let last = [0, 0, 0, 0, 0, 0, 1, 0];
		let read = |data: &[u8]| {
			let mut sections = Sections::new(Input::new(data), true);
			let padding = sections.padding;
			let mut n = 0;
			while let Some(input) = sections.next().unwrap() {
				input.u8_slice(8).unwrap();
				n += 1;
			}
			(n, padding)
		};
		let data = [empty.repeat(200), last.to_vec()].concat();
		assert_eq!(read(&data), (201, Some(1607)));
		let padded = [last.repeat(24), vec![0; 24]].concat();
		assert_eq!(read(&padded), (24, Some(191)));
		assert_eq!(read(&[]), (0, Some(0)));
	}

	#[test]
	fn block_biomes_of_cells_take_no_block_storage() {
		let cells = Paletted::from_ids(0..64, |b| b);
		let blocks = cells.expand();
		assert_eq!((blocks.len(), blocks.indices.len()), (4096, 64));
		assert_eq!(blocks.count(|b| *b == 63), 64);
		assert_eq!(
			(*blocks.get(4095), *blocks.get(3), *blocks.get(4)),
			(63, 0, 1)
		);
	}
}
