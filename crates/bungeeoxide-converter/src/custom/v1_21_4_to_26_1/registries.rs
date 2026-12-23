use crate::generated::convert::Version;
use crate::pds::convert::Result;
use crate::registry::synced;
use bungeeoxide_nbt::Tag;

pub fn vanilla(version: Version, id: &str) -> Result<Vec<(String, Option<Tag>)>> {
	match synced::vanilla(version).iter().find(|r| r.id == id) {
		Some(registry) => Ok(registry
			.entries
			.iter()
			.map(|(key, value)| (key.clone(), Some(value.clone())))
			.collect()),
		None => crate::pds::convert::unconvertible(format!(
			"no vanilla {id} registry for {}",
			version.name()
		)),
	}
}
