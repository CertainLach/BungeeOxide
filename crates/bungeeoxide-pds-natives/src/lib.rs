#![allow(non_snake_case)]
use pds_bytes_runtime::{
	Input, IntegerOverflow, InvalidCharacter, InvalidLength, NoArmMatched, NonCanonicalBool,
	Output, Result, VarintTooLong,
};

pub use bungeeoxide_nbt::natives::*;

mod chunk;
mod classic;
mod extension;
pub use chunk::*;
pub use classic::*;
pub use extension::*;

pub mod pds_varint {
	use super::*;
	pub type Ty = i32;
	pub fn serialize(value: &Ty, output: &mut Output) -> Result<()> {
		let mut bits = *value as u32;
		loop {
			let mut b = (bits & 0x7f) as u8;
			bits >>= 7;
			if bits != 0 {
				b |= 0x80;
			}
			output.write(&[b]);
			if bits == 0 {
				return Ok(());
			}
		}
	}
	pub fn deserialize(input: &mut Input) -> Result<Ty> {
		let mut out = 0u32;
		let mut shift = 0;
		loop {
			if shift >= 35 {
				return Err(VarintTooLong {}.into());
			}
			let b = input.read()?;
			out |= ((b & 0x7f) as u32) << shift;
			shift += 7;
			if b & 0x80 == 0 {
				return Ok(out as i32);
			}
		}
	}
	pub fn size_of(value: &Ty) -> usize {
		let mut size = 1;
		let mut bits = (*value as u32) >> 7;
		while bits != 0 {
			size += 1;
			bits >>= 7;
		}
		size
	}
}

pub mod pds_varlong {
	use super::*;
	pub type Ty = i64;
	pub fn serialize(value: &Ty, output: &mut Output) -> Result<()> {
		let mut bits = *value as u64;
		loop {
			let mut b = (bits & 0x7f) as u8;
			bits >>= 7;
			if bits != 0 {
				b |= 0x80;
			}
			output.write(&[b]);
			if bits == 0 {
				return Ok(());
			}
		}
	}
	pub fn deserialize(input: &mut Input) -> Result<Ty> {
		let mut out = 0u64;
		let mut shift = 0;
		loop {
			if shift >= 70 {
				return Err(VarintTooLong {}.into());
			}
			let b = input.read()?;
			out |= ((b & 0x7f) as u64) << shift;
			shift += 7;
			if b & 0x80 == 0 {
				return Ok(out as i64);
			}
		}
	}
	pub fn size_of(value: &Ty) -> usize {
		let mut size = 1;
		let mut bits = (*value as u64) >> 7;
		while bits != 0 {
			size += 1;
			bits >>= 7;
		}
		size
	}
}

pub mod pds_UUID {
	use super::*;
	pub type Ty = u128;
	pub fn serialize(value: &Ty, output: &mut Output) -> Result<()> {
		output.write(&value.to_be_bytes());
		Ok(())
	}
	pub fn deserialize(input: &mut Input) -> Result<Ty> {
		Ok(u128::from_be_bytes(input.exact()?))
	}
	pub fn size_of(_value: &Ty) -> usize {
		16
	}
}

pub mod pds_restBuffer {
	use super::*;
	pub type Ty = Vec<u8>;
	pub fn serialize(value: &Ty, output: &mut Output) -> Result<()> {
		output.write(value);
		Ok(())
	}
	pub fn deserialize(input: &mut Input) -> Result<Ty> {
		Ok(input.rest().to_vec())
	}
	pub fn size_of(value: &Ty) -> usize {
		value.len()
	}
}

pub mod pds_string16 {
	use super::*;
	pub type Ty = String;
	pub fn serialize(value: &Ty, output: &mut Output) -> Result<()> {
		let len = i16::try_from(value.encode_utf16().count()).map_err(|_| IntegerOverflow {})?;
		output.write(&len.to_be_bytes());
		for unit in value.encode_utf16() {
			output.write(&unit.to_be_bytes());
		}
		Ok(())
	}
	pub fn deserialize(input: &mut Input) -> Result<Ty> {
		let len = i16::from_be_bytes(input.exact()?);
		let len = usize::try_from(len).map_err(|_| InvalidLength {})?;
		let units: Vec<u16> = input
			.u8_slice(len * 2)?
			.as_chunks::<2>()
			.0
			.iter()
			.map(|c| u16::from_be_bytes([c[0], c[1]]))
			.collect();
		Ok(String::from_utf16(&units).map_err(|_| InvalidCharacter {})?)
	}
	pub fn size_of(value: &Ty) -> usize {
		2 + 2 * value.encode_utf16().count()
	}
}

pub mod pds_legacySlot {
	use super::*;
	#[derive(Debug, Clone, PartialEq)]
	pub struct Item {
		pub id: i16,
		pub itemCount: i8,
		pub itemDamage: i16,
		pub nbtData: Option<Vec<u8>>,
	}
	pub type Ty = Option<Item>;
	pub fn has_nbt(id: i16) -> bool {
		matches!(id, 256..=259 | 261 | 267..=279 | 283..=286 | 290..=294 | 298..=317 | 346 | 359)
	}
	pub fn serialize(value: &Ty, output: &mut Output) -> Result<()> {
		let Some(item) = value else {
			output.write(&(-1i16).to_be_bytes());
			return Ok(());
		};
		if item.id < 0 || (item.nbtData.is_some() && !has_nbt(item.id)) {
			return Err(NoArmMatched {}.into());
		}
		output.write(&item.id.to_be_bytes());
		output.write(&item.itemCount.to_be_bytes());
		output.write(&item.itemDamage.to_be_bytes());
		if has_nbt(item.id) {
			pds_compressedNbt::serialize(&item.nbtData, output)?;
		}
		Ok(())
	}
	pub fn deserialize(input: &mut Input) -> Result<Ty> {
		let id = i16::from_be_bytes(input.exact()?);
		if id < 0 {
			return Ok(None);
		}
		let itemCount = i8::from_be_bytes(input.exact()?);
		let itemDamage = i16::from_be_bytes(input.exact()?);
		let nbtData = if has_nbt(id) {
			pds_compressedNbt::deserialize(input)?
		} else {
			None
		};
		Ok(Some(Item {
			id,
			itemCount,
			itemDamage,
			nbtData,
		}))
	}
	pub fn size_of(value: &Ty) -> usize {
		match value {
			None => 2,
			Some(item) if has_nbt(item.id) => 5 + pds_compressedNbt::size_of(&item.nbtData),
			Some(_) => 5,
		}
	}
}

pub mod pds_lpVec3 {
	use super::*;
	pub type Ty = Vec<u8>;
	pub fn serialize(value: &Ty, output: &mut Output) -> Result<()> {
		output.write(value);
		Ok(())
	}
	pub fn deserialize(input: &mut Input) -> Result<Ty> {
		let first = input.read()?;
		let mut out = vec![first];
		if first == 0 {
			return Ok(out);
		}
		out.extend(input.exact::<5>()?);
		if first & 4 != 0 {
			let scale = pds_varint::deserialize(input)?;
			let mut o = Output::new();
			pds_varint::serialize(&scale, &mut o)?;
			out.extend(o.into_inner());
		}
		Ok(out)
	}
	pub fn size_of(value: &Ty) -> usize {
		value.len()
	}
}

pub mod pds_entityDelta {
	use super::*;
	#[derive(Debug, Clone, Copy, PartialEq, Eq)]
	pub struct Step {
		pub ticks: i32,
		pub dX: i16,
		pub dY: i16,
		pub dZ: i16,
	}
	#[derive(Debug, Clone, PartialEq, Eq)]
	pub enum Delta {
		Linear { dX: i16, dY: i16, dZ: i16 },
		Stepped(Vec<Step>),
	}
	#[derive(Debug, Clone, PartialEq, Eq)]
	pub struct Ty {
		pub onGround: bool,
		pub delta: Delta,
	}
	fn properties(value: &Ty) -> Result<i32> {
		let steps = match &value.delta {
			Delta::Linear { .. } => 0,
			Delta::Stepped(steps) if steps.is_empty() => return Err(InvalidLength {}.into()),
			Delta::Stepped(steps) => u32::try_from(steps.len())
				.ok()
				.filter(|n| *n <= u32::MAX >> 1)
				.ok_or(IntegerOverflow {})?,
		};
		Ok((steps << 1 | value.onGround as u32) as i32)
	}
	fn write_xyz(dX: i16, dY: i16, dZ: i16, output: &mut Output) {
		output.write(&dX.to_be_bytes());
		output.write(&dY.to_be_bytes());
		output.write(&dZ.to_be_bytes());
	}
	pub fn serialize(value: &Ty, output: &mut Output) -> Result<()> {
		pds_varint::serialize(&properties(value)?, output)?;
		match &value.delta {
			Delta::Linear { dX, dY, dZ } => write_xyz(*dX, *dY, *dZ, output),
			Delta::Stepped(steps) => {
				for s in steps {
					pds_varint::serialize(&s.ticks, output)?;
					write_xyz(s.dX, s.dY, s.dZ, output);
				}
			}
		}
		Ok(())
	}
	fn read_xyz(input: &mut Input) -> Result<(i16, i16, i16)> {
		Ok((
			i16::from_be_bytes(input.exact()?),
			i16::from_be_bytes(input.exact()?),
			i16::from_be_bytes(input.exact()?),
		))
	}
	pub fn deserialize(input: &mut Input) -> Result<Ty> {
		let properties = pds_varint::deserialize(input)? as u32;
		let onGround = properties & 1 != 0;
		let count = properties >> 1;
		if count == 0 {
			let (dX, dY, dZ) = read_xyz(input)?;
			return Ok(Ty {
				onGround,
				delta: Delta::Linear { dX, dY, dZ },
			});
		}
		let mut steps = Vec::new();
		for _ in 0..count {
			let ticks = pds_varint::deserialize(input)?;
			let (dX, dY, dZ) = read_xyz(input)?;
			steps.push(Step { ticks, dX, dY, dZ });
		}
		Ok(Ty {
			onGround,
			delta: Delta::Stepped(steps),
		})
	}
	pub fn size_of(value: &Ty) -> usize {
		let head = pds_varint::size_of(&properties(value).unwrap_or(0));
		match &value.delta {
			Delta::Linear { .. } => head + 6,
			Delta::Stepped(steps) => {
				head + steps
					.iter()
					.map(|s| pds_varint::size_of(&s.ticks) + 6)
					.sum::<usize>()
			}
		}
	}
}

pub mod pds_vecDelta {
	pub use super::pds_entityDelta::Step;
	use super::*;
	#[derive(Debug, Clone, PartialEq, Eq)]
	pub enum Delta {
		Linear {
			dX: i16,
			dY: i16,
			dZ: i16,
		},
		Stepped {
			startImmediately: bool,
			steps: Vec<Step>,
		},
	}
	#[derive(Debug, Clone, PartialEq, Eq)]
	pub struct Ty {
		pub onGround: bool,
		pub delta: Delta,
	}
	fn properties(value: &Ty) -> Result<i32> {
		let steps = match &value.delta {
			Delta::Linear { .. } => 0,
			Delta::Stepped { steps, .. } if steps.is_empty() => return Err(InvalidLength {}.into()),
			Delta::Stepped { steps, .. } => u32::try_from(steps.len())
				.ok()
				.filter(|n| *n <= u32::MAX >> 1)
				.ok_or(IntegerOverflow {})?,
		};
		Ok((steps << 1 | value.onGround as u32) as i32)
	}
	fn write_xyz(dX: i16, dY: i16, dZ: i16, output: &mut Output) {
		output.write(&dX.to_be_bytes());
		output.write(&dY.to_be_bytes());
		output.write(&dZ.to_be_bytes());
	}
	fn read_xyz(input: &mut Input) -> Result<(i16, i16, i16)> {
		Ok((
			i16::from_be_bytes(input.exact()?),
			i16::from_be_bytes(input.exact()?),
			i16::from_be_bytes(input.exact()?),
		))
	}
	pub fn serialize(value: &Ty, output: &mut Output) -> Result<()> {
		pds_varint::serialize(&properties(value)?, output)?;
		match &value.delta {
			Delta::Linear { dX, dY, dZ } => write_xyz(*dX, *dY, *dZ, output),
			Delta::Stepped {
				startImmediately,
				steps,
			} => {
				output.write(&[*startImmediately as u8]);
				for s in steps {
					pds_varint::serialize(&s.ticks, output)?;
					write_xyz(s.dX, s.dY, s.dZ, output);
				}
			}
		}
		Ok(())
	}
	pub fn deserialize(input: &mut Input) -> Result<Ty> {
		let properties = pds_varint::deserialize(input)? as u32;
		let onGround = properties & 1 != 0;
		let count = properties >> 1;
		if count == 0 {
			let (dX, dY, dZ) = read_xyz(input)?;
			return Ok(Ty {
				onGround,
				delta: Delta::Linear { dX, dY, dZ },
			});
		}
		let startImmediately = match input.read()? {
			0 => false,
			1 => true,
			_ => return Err(NonCanonicalBool {}.into()),
		};
		let mut steps = Vec::new();
		for _ in 0..count {
			let ticks = pds_varint::deserialize(input)?;
			let (dX, dY, dZ) = read_xyz(input)?;
			steps.push(Step { ticks, dX, dY, dZ });
		}
		Ok(Ty {
			onGround,
			delta: Delta::Stepped {
				startImmediately,
				steps,
			},
		})
	}
	pub fn size_of(value: &Ty) -> usize {
		let head = pds_varint::size_of(&properties(value).unwrap_or(0));
		match &value.delta {
			Delta::Linear { .. } => head + 6,
			Delta::Stepped { steps, .. } => {
				head + 1
					+ steps
						.iter()
						.map(|s| pds_varint::size_of(&s.ticks) + 6)
						.sum::<usize>()
			}
		}
	}
}

pub mod view {
	use pds_bytes_runtime::{Input, Output, Result};

	pub use bungeeoxide_nbt::natives::view::*;

	pub mod pds_restBuffer {
		use super::*;
		pub type Ty<'i> = &'i [u8];
		pub fn serialize(value: &Ty, output: &mut Output) -> Result<()> {
			output.write(value);
			Ok(())
		}
		pub fn deserialize<'i>(input: &mut Input<'i>) -> Result<Ty<'i>> {
			Ok(input.rest())
		}
		pub fn size_of(value: &Ty) -> usize {
			value.len()
		}
		pub fn view(value: &Vec<u8>) -> Ty<'_> {
			value
		}
	}

	pub mod pds_lpVec3 {
		use super::*;
		pub type Ty<'i> = &'i [u8];
		pub fn serialize(value: &Ty, output: &mut Output) -> Result<()> {
			output.write(value);
			Ok(())
		}
		pub fn deserialize<'i>(input: &mut Input<'i>) -> Result<Ty<'i>> {
			let start = input.offset();
			let first = input.read()?;
			if first != 0 {
				input.u8_slice(5)?;
				if first & 4 != 0 {
					crate::pds_varint::deserialize(input)?;
				}
			}
			let end = input.offset();
			input.rewind(start);
			input.u8_slice(end - start)
		}
		pub fn size_of(value: &Ty) -> usize {
			value.len()
		}
		pub fn view(value: &Vec<u8>) -> Ty<'_> {
			value
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;
	use pds_bytes_runtime::Error;

	fn encode<T>(value: &T, serialize: fn(&T, &mut Output) -> Result<()>) -> Vec<u8> {
		let mut out = Output::new();
		serialize(value, &mut out).unwrap();
		out.into_inner()
	}

	fn decode<T>(bytes: &[u8], deserialize: fn(&mut Input) -> Result<T>) -> Result<T> {
		let mut input = Input::new(bytes);
		let value = deserialize(&mut input)?;
		assert_eq!(input.remaining(), 0);
		Ok(value)
	}

	#[test]
	fn string16_round_trips_utf16_code_units() {
		use pds_string16::*;
		for (text, bytes) in [
			("", vec![0, 0]),
			("Hi", vec![0, 2, 0, b'H', 0, b'i']),
			("\u{a7}a", vec![0, 2, 0, 0xa7, 0, b'a']),
			("\u{1f600}", vec![0, 2, 0xd8, 0x3d, 0xde, 0x00]),
		] {
			let text = text.to_owned();
			assert_eq!(encode(&text, serialize), bytes);
			assert_eq!(size_of(&text), bytes.len());
			assert_eq!(decode(&bytes, deserialize).unwrap(), text);
		}
	}

	#[test]
	fn string16_rejects_bad_input() {
		use pds_string16::*;
		assert!(matches!(
			decode(&[0xff, 0xff], deserialize),
			Err(Error::InvalidLength(_))
		));
		assert!(matches!(
			decode(&[0, 1, 0xd8, 0x3d], deserialize),
			Err(Error::InvalidCharacter(_))
		));
		assert!(matches!(
			decode(&[0, 2, 0, b'a'], deserialize),
			Err(Error::NotEnoughData(_))
		));
		let mut out = Output::new();
		assert!(matches!(
			serialize(&"a".repeat(0x8000), &mut out),
			Err(Error::IntegerOverflow(_))
		));
	}

	#[test]
	fn legacy_slot_reads_nbt_only_for_damageable_items() {
		use pds_legacySlot::*;
		let cases: [(Ty, Vec<u8>); 4] = [
			(None, vec![0xff, 0xff]),
			(
				Some(Item {
					id: 1,
					itemCount: 64,
					itemDamage: 0,
					nbtData: None,
				}),
				vec![0, 1, 64, 0, 0],
			),
			(
				Some(Item {
					id: 276,
					itemCount: 1,
					itemDamage: 12,
					nbtData: None,
				}),
				vec![0x01, 0x14, 1, 0, 12, 0xff, 0xff],
			),
			(
				Some(Item {
					id: 359,
					itemCount: 1,
					itemDamage: 0,
					nbtData: Some(vec![0x1f, 0x8b, 0x08]),
				}),
				vec![0x01, 0x67, 1, 0, 0, 0, 3, 0x1f, 0x8b, 0x08],
			),
		];
		for (item, bytes) in cases {
			assert_eq!(encode(&item, serialize), bytes);
			assert_eq!(size_of(&item), bytes.len());
			assert_eq!(decode(&bytes, deserialize).unwrap(), item);
		}
		assert_eq!(decode(&[0xff, 0xfe], deserialize).unwrap(), None);
		assert!(has_nbt(261) && has_nbt(298) && has_nbt(317) && has_nbt(346));
		assert!(!has_nbt(260) && !has_nbt(280) && !has_nbt(318) && !has_nbt(2256));
	}

	#[test]
	fn entity_delta_keeps_linear_and_stepped_apart() {
		use pds_entityDelta::*;
		let cases = [
			(
				Ty {
					onGround: true,
					delta: Delta::Linear {
						dX: 769,
						dY: -145,
						dZ: 0,
					},
				},
				vec![0x01, 0x03, 0x01, 0xff, 0x6f, 0x00, 0x00],
			),
			(
				Ty {
					onGround: true,
					delta: Delta::Stepped(vec![
						Step {
							ticks: 200,
							dX: -1,
							dY: 2,
							dZ: -32768,
						},
						Step {
							ticks: 3,
							dX: 32767,
							dY: 0,
							dZ: -300,
						},
					]),
				},
				vec![
					0x05, 0xc8, 0x01, 0xff, 0xff, 0x00, 0x02, 0x80, 0x00, 0x03, 0x7f, 0xff, 0x00,
					0x00, 0xfe, 0xd4,
				],
			),
			(
				Ty {
					onGround: false,
					delta: Delta::Stepped(vec![Step {
						ticks: 0,
						dX: 0,
						dY: 0,
						dZ: 0,
					}]),
				},
				vec![0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
			),
		];
		for (delta, bytes) in cases {
			assert_eq!(encode(&delta, serialize), bytes);
			assert_eq!(size_of(&delta), bytes.len());
			assert_eq!(decode(&bytes, deserialize).unwrap(), delta);
		}
	}

	#[test]
	fn entity_delta_rejects_bad_input() {
		use pds_entityDelta::*;
		let empty = Ty {
			onGround: false,
			delta: Delta::Stepped(Vec::new()),
		};
		assert!(matches!(
			serialize(&empty, &mut Output::new()),
			Err(Error::InvalidLength(_))
		));
		assert!(matches!(
			decode(&[0x04, 0x00, 0, 1, 0, 2, 0, 3, 0x00, 0, 1], deserialize),
			Err(Error::NotEnoughData(_))
		));
		assert!(matches!(
			decode(&[0xff, 0xff, 0xff, 0xff, 0x0f], deserialize),
			Err(Error::NotEnoughData(_))
		));
		assert!(matches!(
			decode(&[0x01, 0x00, 0x01], deserialize),
			Err(Error::NotEnoughData(_))
		));
	}

	#[test]
	fn vec_delta_writes_start_immediately_before_steps() {
		use pds_vecDelta::*;
		let cases = [
			(
				Ty {
					onGround: true,
					delta: Delta::Linear {
						dX: 769,
						dY: -145,
						dZ: 0,
					},
				},
				vec![0x01, 0x03, 0x01, 0xff, 0x6f, 0x00, 0x00],
			),
			(
				Ty {
					onGround: true,
					delta: Delta::Stepped {
						startImmediately: true,
						steps: vec![
							Step {
								ticks: 200,
								dX: -1,
								dY: 2,
								dZ: -32768,
							},
							Step {
								ticks: 3,
								dX: 32767,
								dY: 0,
								dZ: -300,
							},
						],
					},
				},
				vec![
					0x05, 0x01, 0xc8, 0x01, 0xff, 0xff, 0x00, 0x02, 0x80, 0x00, 0x03, 0x7f, 0xff,
					0x00, 0x00, 0xfe, 0xd4,
				],
			),
			(
				Ty {
					onGround: false,
					delta: Delta::Stepped {
						startImmediately: false,
						steps: vec![Step {
							ticks: 0,
							dX: 0,
							dY: 0,
							dZ: 0,
						}],
					},
				},
				vec![0x02, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00, 0x00],
			),
		];
		for (delta, bytes) in cases {
			assert_eq!(encode(&delta, serialize), bytes);
			assert_eq!(size_of(&delta), bytes.len());
			assert_eq!(decode(&bytes, deserialize).unwrap(), delta);
		}
	}

	#[test]
	fn vec_delta_rejects_bad_input() {
		use pds_vecDelta::*;
		let empty = Ty {
			onGround: false,
			delta: Delta::Stepped {
				startImmediately: true,
				steps: Vec::new(),
			},
		};
		assert!(matches!(
			serialize(&empty, &mut Output::new()),
			Err(Error::InvalidLength(_))
		));
		assert!(matches!(
			decode(&[0x02, 0x02, 0x00, 0, 0, 0, 0, 0, 0], deserialize),
			Err(Error::NonCanonicalBool(_))
		));
		assert!(matches!(
			decode(&[0x04, 0x00, 0x00, 0, 1, 0, 2, 0, 3], deserialize),
			Err(Error::NotEnoughData(_))
		));
		assert!(matches!(
			decode(&[0xff, 0xff, 0xff, 0xff, 0x0f, 0x00], deserialize),
			Err(Error::NotEnoughData(_))
		));
	}

	#[test]
	fn legacy_slot_refuses_nbt_it_cannot_write() {
		use pds_legacySlot::*;
		let item = Some(Item {
			id: 264,
			itemCount: 1,
			itemDamage: 0,
			nbtData: Some(vec![1]),
		});
		assert!(matches!(
			serialize(&item, &mut Output::new()),
			Err(Error::NoArmMatched(_))
		));
	}
}
