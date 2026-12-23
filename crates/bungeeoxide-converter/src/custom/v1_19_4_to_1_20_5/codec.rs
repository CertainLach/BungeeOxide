use crate::generated::convert::Version;
use crate::pds::convert::{Result, unconvertible};
use crate::registry::synced;
use bungeeoxide_nbt::Tag;

pub fn vanilla(version: Version) -> Result<Tag> {
	match synced::codec(version) {
		Some(codec) => Ok(Tag::new(codec)),
		None => unconvertible(format!("no dimension codec for {}", version.name())),
	}
}
