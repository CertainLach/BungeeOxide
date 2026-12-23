use std::collections::HashMap;

pub const MAX_PAYLOAD: usize = 5120;

pub const MAX_STORED: usize = 1024 * MAX_PAYLOAD;

#[derive(Default)]
pub struct Jar {
	cookies: HashMap<String, Vec<u8>>,
	stored: usize,
}

pub fn identifier(key: &str) -> Option<String> {
	let (namespace, path) = key.split_once(':').unwrap_or(("minecraft", key));
	let namespace = if namespace.is_empty() {
		"minecraft"
	} else {
		namespace
	};
	let valid = |s: &str, slash: bool| {
		s.bytes().all(|b| {
			matches!(b, b'a'..=b'z' | b'0'..=b'9' | b'_' | b'-' | b'.') || (slash && b == b'/')
		})
	};
	(!path.is_empty() && valid(namespace, false) && valid(path, true))
		.then(|| format!("{namespace}:{path}"))
}

impl Jar {
	pub fn store(&mut self, key: &str, value: Vec<u8>) -> Result<(), String> {
		let id = identifier(key).ok_or_else(|| format!("{key:?} is not an identifier"))?;
		if value.len() > MAX_PAYLOAD {
			return Err(format!(
				"{id} holds {} bytes, more than {MAX_PAYLOAD}",
				value.len()
			));
		}
		let size = |value: &Vec<u8>| id.len() + value.len();
		let old = self.cookies.get(&id).map_or(0, size);
		let stored = self.stored - old + size(&value);
		if stored > MAX_STORED {
			return Err(format!(
				"no room for {id}, {} cookies are stored",
				self.len()
			));
		}
		self.stored = stored;
		self.cookies.insert(id, value);
		Ok(())
	}

	pub fn get(&self, key: &str) -> Option<Vec<u8>> {
		self.cookies.get(&identifier(key)?).cloned()
	}

	pub fn len(&self) -> usize {
		self.cookies.len()
	}

	pub fn is_empty(&self) -> bool {
		self.cookies.is_empty()
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn keys_are_identifiers() {
		assert_eq!(identifier("a"), Some("minecraft:a".to_owned()));
		assert_eq!(identifier("minecraft:a"), Some("minecraft:a".to_owned()));
		assert_eq!(
			identifier("my_pack:dir/x.y-z"),
			Some("my_pack:dir/x.y-z".to_owned())
		);
		assert_eq!(identifier(":a"), Some("minecraft:a".to_owned()));
		assert_eq!(identifier("Upper:a"), None);
		assert_eq!(identifier("a/b:c"), None);
		assert_eq!(identifier("a:"), None);
	}

	#[test]
	fn the_jar_has_a_bottom() {
		let mut jar = Jar::default();
		let refused =
			(0..2000).find(|i| jar.store(&format!("c{i}"), vec![0; MAX_PAYLOAD]).is_err());
		assert!(matches!(refused, Some(1000..1024)), "{refused:?}");
		jar.store("c0", vec![1; MAX_PAYLOAD]).unwrap();
		jar.store("c0", vec![]).unwrap();
		jar.store("new", vec![0; MAX_PAYLOAD / 2]).unwrap();
	}

	#[test]
	fn the_jar_keeps_vanilla_limits() {
		let mut jar = Jar::default();
		jar.store("a", vec![1]).unwrap();
		assert_eq!(jar.get("minecraft:a"), Some(vec![1]));
		jar.store("minecraft:a", vec![2]).unwrap();
		assert_eq!(jar.get("a"), Some(vec![2]));
		assert!(jar.store("big", vec![0; MAX_PAYLOAD + 1]).is_err());
		jar.store("full", vec![0; MAX_PAYLOAD]).unwrap();
		assert!(jar.store("Bad", vec![]).is_err());
		assert_eq!(jar.get("missing"), None);
		assert_eq!(jar.len(), 2);
	}
}
