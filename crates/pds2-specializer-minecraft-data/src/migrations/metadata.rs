use std::collections::BTreeSet;

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use pds2_core::ast::{Item, Value};

use super::functions::Functions;
use super::rules::{Action, Change, change, named};
use crate::registries::entry_name;

#[derive(Clone, Debug)]
pub struct MetadataUse {
	pub state: String,
	pub key: Value,
	pub first: bool,
}

impl MetadataUse {
	pub(super) fn parse(item: &Item, fns: &Functions) -> Result<Self> {
		let usage = || anyhow!("expected `metadata(state(key))`, with `first: true` in a packet that brings the key");
		let [Value::Item(of)] = item.args.positional() else {
			return Err(usage());
		};
		let [key] = of.args.positional() else {
			return Err(usage());
		};
		let mut out = Self {
			state: of.name.item.as_str().to_owned(),
			key: fns.expand(key)?,
			first: false,
		};
		for (name, value) in item.args.named_values() {
			match (name.as_str(), entry_name(value)?.as_str()) {
				("first", "true") => out.first = true,
				_ => return Err(usage()),
			}
		}
		Ok(out)
	}
}

pub struct MetadataRules {
	pub path: String,
	pub of: Vec<String>,
	pub whole: Change,
	pub renamed: Vec<(String, String)>,
	pub converted: Vec<(String, Change)>,
	pub added: Vec<(String, Change)>,
	pub removed: Vec<(String, Change)>,
}

impl MetadataRules {
	pub(super) fn parse(head: &Item, fns: &Functions, all: &mut BTreeSet<String>) -> Result<Self> {
		let of = head.args.positional().iter().map(entry_name).collect::<Result<Vec<_>>>()?;
		ensure!(!of.is_empty(), "`metadata` needs the names of entities or their classes");
		let path = format!("metadata({})", of.join(", "));
		let mut out = Self {
			whole: change(head, None, fns).with_context(|| path.clone())?,
			path,
			of,
			renamed: Vec::new(),
			converted: Vec::new(),
			added: Vec::new(),
			removed: Vec::new(),
		};
		let given: Vec<_> = [&out.whole.up, &out.whole.down].into_iter().flatten().collect();
		ensure!(
			given.iter().all(|a| matches!(a, Action::Custom(_))),
			"{}: all the keys take `up: custom(...)` or `down: custom(...)`, which adds entries",
			out.path
		);
		if !given.is_empty() {
			all.insert(out.path.clone());
		}
		for stmt in &head.block.statements {
			let Some(Value::Item(op)) = stmt.items.first() else {
				bail!("{}: expected a rule", out.path);
			};
			let [key] = op.args.positional() else {
				bail!("{}: `{:?}` needs one key", out.path, op.name);
			};
			let key = entry_name(key)?;
			let kind = op.name.item.as_str();
			let at = format!("{}/{kind}({key})", out.path);
			ensure!(all.insert(at.clone()), "{at} is given twice");
			let list = match kind {
				"renamed" => {
					let to = entry_name(named(op, "to", &at)?).with_context(|| at.clone())?;
					out.renamed.push((key, to));
					continue;
				}
				"converted" => &mut out.converted,
				"added" => &mut out.added,
				"removed" => &mut out.removed,
				k => bail!("{}: unknown rule `{k}`, expected renamed, converted, added or removed", out.path),
			};
			let change = change(op, None, fns).with_context(|| at.clone())?;
			let own = |a: &Option<Action>| {
				matches!(a, None | Some(Action::Expr(_) | Action::Custom(_) | Action::Both(_) | Action::Drop))
			};
			ensure!(own(&change.up) && own(&change.down), "{at}: expected an expression, `custom(...)` or `drop`");
			list.push((key, change));
		}
		Ok(out)
	}
}
