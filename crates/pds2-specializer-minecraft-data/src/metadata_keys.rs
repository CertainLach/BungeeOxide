use std::collections::BTreeMap;

use anyhow::{Context as _, Result, bail, ensure};
use pds2_core::ast::{self, Ident, Value};

use crate::registries::entry_name;

const EXTENDS: &str = "extends";

#[derive(Clone)]
struct Key {
	name: String,
	ty: String,
	index: Option<u16>,
}

#[derive(Clone)]
struct Entity {
	parent: Option<String>,
	keys: Vec<Key>,
}

pub(crate) struct Changes(BTreeMap<String, Entity>);

#[derive(Clone, Default)]
pub(crate) struct MetadataKeys(BTreeMap<String, Entity>);

impl Key {
	fn parse(name: &Ident, value: &Value) -> Result<Self> {
		let ty = match value {
			Value::Item(ty) if ty.block.is_empty() && ty.name.path.is_empty() => ty,
			v => bail!("{name}: expected a type, got {}", ast::format_value(v)),
		};
		let index = match (ty.args.positional(), ty.args.named_values().next()) {
			([], None) => None,
			([Value::Int(index)], None) => Some(u16::try_from(*index)?),
			_ => bail!("{name}: a type takes only the index of the key"),
		};
		Ok(Self {
			name: name.as_str().to_owned(),
			ty: ty.name.item.as_str().to_owned(),
			index,
		})
	}
}

impl Entity {
	fn parse(value: &Value) -> Result<Self> {
		let Value::Record(fields) = value else {
			return Ok(Self {
				parent: Some(entry_name(value)?),
				keys: Vec::new(),
			});
		};
		let (parent, keys) = match fields.split_first() {
			Some(((k, parent), keys)) if k.as_str() == EXTENDS => (Some(entry_name(parent)?), keys),
			_ => (None, fields.as_slice()),
		};
		let keys = keys.iter().map(|(k, v)| Key::parse(k, v)).collect::<Result<_>>()?;
		Ok(Self { parent, keys })
	}
}

impl Changes {
	pub(crate) fn parse(fields: &[(Ident, Value)]) -> Result<Self> {
		let mut out = BTreeMap::new();
		for (name, value) in fields {
			let entity = Entity::parse(value).with_context(|| name.as_str().to_owned())?;
			ensure!(
				out.insert(name.as_str().to_owned(), entity).is_none(),
				"{name} is listed twice"
			);
		}
		Ok(Self(out))
	}
}

impl MetadataKeys {
	pub(crate) fn update(&mut self, changes: &Changes) {
		self.0.extend(changes.0.clone());
	}

	pub(crate) fn names(&self) -> impl Iterator<Item = &str> {
		self.0.keys().map(String::as_str)
	}

	pub(crate) fn root(&self) -> Option<&str> {
		let mut roots = self.0.iter().filter(|(_, e)| e.parent.is_none());
		roots.next().map(|(name, _)| name.as_str()).filter(|_| roots.next().is_none())
	}

	fn line(&self, name: &str) -> Result<Vec<(&str, &Entity)>> {
		let mut line = Vec::new();
		let mut next = Some(name);
		while let Some(name) = next {
			let known = self.0.get_key_value(name);
			let (name, entity) = known.with_context(|| format!("{name} has no metadata keys"))?;
			line.push((name.as_str(), entity));
			ensure!(line.len() <= self.0.len(), "{name} is its own parent");
			next = entity.parent.as_deref();
		}
		Ok(line)
	}

	pub(crate) fn classes(&self, name: &str) -> Vec<&str> {
		let line = self.line(name).unwrap_or_default();
		line.into_iter().map(|(name, _)| name).collect()
	}

	pub(crate) fn of(&self, name: &str) -> Result<BTreeMap<u16, (&str, &str)>> {
		let line = self.line(name)?;
		let mut out = BTreeMap::new();
		let mut index = 0;
		for key in line.iter().rev().flat_map(|(_, e)| &e.keys) {
			index = key.index.unwrap_or(index);
			ensure!(
				out.values().all(|(name, _)| *name != key.name),
				"{name} has two keys {}",
				key.name
			);
			if let Some((other, _)) = out.insert(index, (key.name.as_str(), key.ty.as_str())) {
				bail!("{name}: {other} and {} both have the key {index}", key.name);
			}
			index += 1;
		}
		Ok(out)
	}
}
