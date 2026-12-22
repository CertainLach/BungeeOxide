use std::collections::HashMap;
use std::sync::LazyLock;

use crate::generated::convert::Version;

pub struct Substitute {
	pub into: Version,
	pub sound: &'static str,
	pub substitute: Option<&'static str>,
	pub origin: &'static str,
}

pub static SUBSTITUTES: LazyLock<Vec<Substitute>> = LazyLock::new(|| {
	include_str!("../../data/sound-substitutes.tsv")
		.lines()
		.map(|l| {
			let mut parts = l.split('\t');
			let mut next = || parts.next().expect("column of a sound substitute");
			Substitute {
				into: Version::of(next()).expect("version of a sound substitute"),
				sound: next(),
				substitute: Some(next()).filter(|s| *s != "-"),
				origin: next(),
			}
		})
		.collect()
});

static BY_SOUND: LazyLock<HashMap<(Version, &str), &str>> = LazyLock::new(|| {
	SUBSTITUTES
		.iter()
		.filter_map(|s| Some(((s.into, s.sound), s.substitute?)))
		.collect()
});

pub fn substitute(into: Version, sound: &str) -> Option<&'static str> {
	BY_SOUND.get(&(into, sound)).copied()
}
