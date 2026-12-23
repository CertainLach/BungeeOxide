pub use pds_bytes_runtime::natives::{
	pds_f32be, pds_f64be, pds_i8, pds_i16be, pds_i32be, pds_i64be, pds_u8, pds_void,
};

pub mod pds_string {
	use crate::pds::{Input, IntegerOverflow, InvalidUtf8, Output, Result};

	pub type Ty = String;

	pub fn serialize(_0: &Ty, output: &mut Output) -> Result<()> {
		write(_0, output)
	}

	pub fn write(s: &str, output: &mut Output) -> Result<()> {
		let size = encoded_len(s);
		let len = u16::try_from(size).map_err(|_| IntegerOverflow {})?;
		output.reserve(2 + size);
		output.write(&len.to_be_bytes());
		if size == s.len() {
			output.write(s.as_bytes());
			return Ok(());
		}
		let mut rest = s;
		while let Some(at) = rest.find(|c| c == '\0' || c > '\u{ffff}') {
			let (plain, special) = rest.split_at(at);
			output.write(plain.as_bytes());
			let mut chars = special.chars();
			match chars.next() {
				Some('\0') | None => output.write(&[0xc0, 0x80]),
				Some(c) => {
					for unit in c.encode_utf16(&mut [0; 2]) {
						output.write(&[
							0xe0 | (*unit >> 12) as u8,
							0x80 | ((*unit >> 6) & 0x3f) as u8,
							0x80 | (*unit & 0x3f) as u8,
						]);
					}
				}
			}
			rest = chars.as_str();
		}
		output.write(rest.as_bytes());
		Ok(())
	}

	pub fn deserialize(input: &mut Input) -> Result<Ty> {
		let len = u16::from_be_bytes(input.exact()?) as usize;
		decode(input.u8_slice(len)?)
	}

	pub fn size_of(_0: &Ty) -> usize {
		2 + encoded_len(_0)
	}

	pub fn encoded_len(s: &str) -> usize {
		s.len()
			+ s.bytes()
				.map(|b| match b {
					0 => 1,
					0xf0.. => 2,
					_ => 0,
				})
				.sum::<usize>()
	}

	pub fn decode(b: &[u8]) -> Result<String> {
		let cont = |i: usize| {
			b.get(i)
				.filter(|x| *x & 0xc0 == 0x80)
				.map(|x| (*x & 0x3f) as u16)
				.ok_or(InvalidUtf8 {})
		};
		let mut units = Vec::with_capacity(b.len());
		let mut i = 0;
		while i < b.len() {
			let c = b[i] as u16;
			if c & 0x80 == 0 {
				units.push(c);
				i += 1;
			} else if c & 0xe0 == 0xc0 {
				units.push(((c & 0x1f) << 6) | cont(i + 1)?);
				i += 2;
			} else if c & 0xf0 == 0xe0 {
				units.push(((c & 0x0f) << 12) | (cont(i + 1)? << 6) | cont(i + 2)?);
				i += 3;
			} else {
				return Err(InvalidUtf8 {}.into());
			}
		}
		Ok(String::from_utf16(&units).map_err(|_| InvalidUtf8 {})?)
	}
}

pub mod view {
	pub mod pds_string {
		use std::borrow::Cow;

		use crate::pds::{Input, Output, Result};
		use crate::pds_native::pds_string::{decode, encoded_len, write};

		pub type Ty<'i> = Cow<'i, str>;

		pub fn serialize(_0: &Ty, output: &mut Output) -> Result<()> {
			write(_0, output)
		}

		pub fn deserialize<'i>(input: &mut Input<'i>) -> Result<Ty<'i>> {
			let len = u16::from_be_bytes(input.exact()?) as usize;
			let bytes = input.u8_slice(len)?;
			match std::str::from_utf8(bytes) {
				Ok(s) if bytes.iter().all(|b| *b < 0xf0) => Ok(Cow::Borrowed(s)),
				_ => decode(bytes).map(Cow::Owned),
			}
		}

		pub fn size_of(_0: &Ty) -> usize {
			2 + encoded_len(_0)
		}

		pub fn view(_0: &String) -> Ty<'_> {
			Cow::Borrowed(_0)
		}
	}
}
