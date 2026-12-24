use anyhow::{Result, anyhow, bail, ensure};
use pds2_core::ast::{Ident, Item, Value};

use super::functions::Functions;
use crate::entry_names::ENTITIES;

pub(super) const EFFECTS: &[&str] = &["sets", "forgets", "clears"];

pub struct State {
	pub name: String,
	pub key: Option<String>,
	pub value: Option<String>,
}

#[derive(Clone, Debug)]
pub enum Operation {
	Set(Value),
	Forget,
	Clear,
}

#[derive(Clone, Debug)]
pub struct Effect {
	pub state: String,
	pub key: Option<Value>,
	pub operation: Operation,
}

fn word(v: &Value) -> Result<&Ident> {
	match v {
		Value::Item(i) if i.args.is_empty() && i.block.is_empty() && i.name.path.is_empty() => {
			Ok(&i.name.item)
		}
		_ => bail!("expected a name"),
	}
}

impl State {
	pub(super) fn parse(item: &Item, chain: &[Value]) -> Result<Self> {
		let usage = || anyhow!("expected `state(name) => type;` or `state(name, key: type) => registry({ENTITIES});`");
		let ([name], [value]) = (item.args.positional(), chain) else {
			return Err(usage());
		};
		let mut key = None;
		for (name, value) in item.args.named_values() {
			ensure!(name.as_str() == "key", usage());
			key = Some(word(value)?.as_str().to_owned());
		}
		let entry = matches!(value, Value::Item(i) if i.head_name() == Some("registry")
			&& matches!(i.args.positional(), [v] if word(v).is_ok_and(|v| v.as_str() == ENTITIES)));
		ensure!(item.block.is_empty() && entry == key.is_some(), usage());
		Ok(Self {
			name: word(name)?.as_str().to_owned(),
			key,
			value: match entry {
				true => None,
				false => Some(word(value)?.as_str().to_owned()),
			},
		})
	}
}

impl Effect {
	pub(super) fn parse(op: &Item, fns: &Functions) -> Result<Self> {
		let args = op.args.positional();
		let count = if op.head_name() == Some("sets") { 2 } else { 1 };
		ensure!(
			args.len() == count && op.args.named_values().next().is_none() && op.block.is_empty(),
			"expected `sets(state, value)`, `sets(state(key), value)`, `forgets(state(key))` or `clears(state)`"
		);
		let Value::Item(state) = &args[0] else {
			bail!("expected the name of a state");
		};
		let key = match state.args.positional() {
			[] => None,
			[key] => Some(fns.expand(key)?),
			_ => bail!("a state has one key"),
		};
		let operation = match op.name.item.as_str() {
			"sets" => Operation::Set(fns.expand(&args[1])?),
			"forgets" => Operation::Forget,
			_ => Operation::Clear,
		};
		ensure!(
			key.is_some() == matches!(operation, Operation::Forget) || matches!(operation, Operation::Set(_)),
			"`forgets` takes a key and `clears` none"
		);
		Ok(Self {
			state: state.name.item.as_str().to_owned(),
			key,
			operation,
		})
	}
}
