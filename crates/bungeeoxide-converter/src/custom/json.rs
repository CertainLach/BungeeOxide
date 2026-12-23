#[derive(Clone, Debug, PartialEq)]
pub(crate) enum Json {
	Null,
	Bool(bool),
	Num(String),
	Str(String),
	Arr(Vec<Json>),
	Obj(Vec<(String, Json)>),
}

impl Json {
	pub(crate) fn get(&self, key: &str) -> Option<&Json> {
		match self {
			Json::Obj(m) => m.iter().find(|(k, _)| k == key).map(|(_, v)| v),
			_ => None,
		}
	}

	pub(crate) fn str(&self) -> Option<&str> {
		match self {
			Json::Str(s) => Some(s),
			_ => None,
		}
	}
}

const MAX_DEPTH: usize = 128;

struct Parser<'a> {
	s: &'a [u8],
	at: usize,
}

impl Parser<'_> {
	fn ws(&mut self) {
		while matches!(self.s.get(self.at), Some(b' ' | b'\t' | b'\n' | b'\r')) {
			self.at += 1;
		}
	}

	fn eat(&mut self, c: u8) -> bool {
		let hit = self.s.get(self.at) == Some(&c);
		self.at += hit as usize;
		hit
	}

	fn hex(&mut self) -> Option<u32> {
		let digits = std::str::from_utf8(self.s.get(self.at..self.at + 4)?).ok()?;
		self.at += 4;
		u32::from_str_radix(digits, 16).ok()
	}

	fn string(&mut self) -> Option<String> {
		if !self.eat(b'"') {
			return None;
		}
		let mut out = String::new();
		loop {
			let start = self.at;
			while !matches!(self.s.get(self.at), None | Some(b'"' | b'\\')) {
				self.at += 1;
			}
			out.push_str(std::str::from_utf8(&self.s[start..self.at]).ok()?);
			if self.eat(b'"') {
				return Some(out);
			}
			self.at += 1;
			let e = *self.s.get(self.at)?;
			self.at += 1;
			out.push(match e {
				b'"' => '"',
				b'\'' => '\'',
				b'\\' => '\\',
				b'/' => '/',
				b'b' => '\u{8}',
				b'f' => '\u{c}',
				b'n' => '\n',
				b'r' => '\r',
				b't' => '\t',
				b'u' => {
					let hi = self.hex()?;
					let code = if (0xd800..0xdc00).contains(&hi)
						&& self.s.get(self.at..self.at + 2) == Some(b"\\u")
					{
						self.at += 2;
						let lo = self.hex()?;
						match lo {
							0xdc00..0xe000 => 0x10000 + ((hi - 0xd800) << 10) + (lo - 0xdc00),
							_ => 0xfffd,
						}
					} else {
						hi
					};
					char::from_u32(code).unwrap_or('\u{fffd}')
				}
				_ => return None,
			});
		}
	}

	fn value(&mut self, depth: usize) -> Option<Json> {
		if depth > MAX_DEPTH {
			return None;
		}
		self.ws();
		match *self.s.get(self.at)? {
			b'{' => {
				self.at += 1;
				let mut m = Vec::new();
				self.ws();
				if self.eat(b'}') {
					return Some(Json::Obj(m));
				}
				loop {
					self.ws();
					let k = self.string()?;
					self.ws();
					if !self.eat(b':') {
						return None;
					}
					m.push((k, self.value(depth + 1)?));
					self.ws();
					if self.eat(b'}') {
						return Some(Json::Obj(m));
					}
					if !self.eat(b',') {
						return None;
					}
				}
			}
			b'[' => {
				self.at += 1;
				let mut items = Vec::new();
				self.ws();
				if self.eat(b']') {
					return Some(Json::Arr(items));
				}
				loop {
					items.push(self.value(depth + 1)?);
					self.ws();
					if self.eat(b']') {
						return Some(Json::Arr(items));
					}
					if !self.eat(b',') {
						return None;
					}
				}
			}
			b'"' => self.string().map(Json::Str),
			_ => {
				let start = self.at;
				while matches!(self.s.get(self.at), Some(c) if c.is_ascii_alphanumeric() || matches!(c, b'-' | b'+' | b'.'))
				{
					self.at += 1;
				}
				match std::str::from_utf8(&self.s[start..self.at]).ok()? {
					"true" => Some(Json::Bool(true)),
					"false" => Some(Json::Bool(false)),
					"null" => Some(Json::Null),
					n if n.parse::<f64>().is_ok() => Some(Json::Num(n.to_owned())),
					_ => None,
				}
			}
		}
	}
}

pub(crate) fn parse(s: &str) -> Option<Json> {
	let mut p = Parser {
		s: s.as_bytes(),
		at: 0,
	};
	let v = p.value(0)?;
	p.ws();
	(p.at == s.len()).then_some(v)
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn nesting_is_limited() {
		let nested = |n: usize| format!("{}{}", "[".repeat(n), "]".repeat(n));
		assert!(parse(&nested(MAX_DEPTH)).is_some());
		assert!(parse(&nested(MAX_DEPTH + 2)).is_none());
		assert!(parse(&"[".repeat(1 << 20)).is_none());
		assert!(parse(&"{\"extra\":".repeat(1 << 20)).is_none());
	}
}
