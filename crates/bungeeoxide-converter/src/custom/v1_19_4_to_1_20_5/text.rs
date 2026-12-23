use bungeeoxide_nbt::Tag;
use bungeeoxide_nbt::json::{parse_text, text_from_nbt, text_to_nbt};

pub fn to_nbt(json: &str) -> Tag {
	let mut text = text_to_nbt(&parse_text(json));
	super::hover::entity_names(&mut text);
	Tag::new(text)
}

pub fn from_nbt(t: &Tag) -> String {
	text_from_nbt(&t.value).to_string()
}
