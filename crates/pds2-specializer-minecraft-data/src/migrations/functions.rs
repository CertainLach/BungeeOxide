use std::collections::BTreeMap;

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use pds2_core::ast::{BaseFieldRef, BinOp, Block, FieldRef, FieldRefSegment, Ident, Item, ItemArgs, Statement, Value};

#[derive(Clone, Default, Debug)]
pub struct Functions(BTreeMap<String, (Vec<String>, Value)>);

pub(super) const RESTORED: &str = "restored";

pub(super) fn word(v: &Value) -> Option<&str> {
	match v {
		Value::Item(i) if i.args.is_empty() && i.block.is_empty() => Some(i.name.item.as_str()),
		_ => None,
	}
}

fn arms(block: &Block) -> impl Iterator<Item = (&Value, &Value)> {
	block.statements.iter().filter_map(|s| match s.items.as_slice() {
		[pattern, value] => Some((pattern, value)),
		_ => None,
	})
}

impl Functions {
	pub fn define(&mut self, item: &Item, chain: &[Value]) -> Result<()> {
		let mut names = item
			.args
			.positional()
			.iter()
			.map(|v| {
				word(v)
					.map(str::to_owned)
					.ok_or_else(|| anyhow!("`fn(name, params...) => value;` takes plain names"))
			})
			.collect::<Result<Vec<_>>>()?;
		ensure!(!names.is_empty(), "`fn` needs a name");
		let name = names.remove(0);
		let [body] = chain else {
			bail!("fn({name}) needs `=> value`");
		};
		let body = self.expand(body).with_context(|| format!("fn({name})"))?;
		ensure!(
			self.0.insert(name.clone(), (names, body)).is_none(),
			"fn({name}) is given twice"
		);
		Ok(())
	}

	pub fn expand(&self, v: &Value) -> Result<Value> {
		if let Value::Item(i) = v
			&& i.block.is_empty()
			&& i.name.path.is_empty()
			&& let Some((params, body)) = self.0.get(i.name.item.as_str())
		{
			let args = i.args.positional();
			ensure!(
				args.len() == params.len() && i.args.named_values().next().is_none(),
				"{}(...) takes {} values, got {}",
				i.name.item.as_str(),
				params.len(),
				args.len()
			);
			let args = args
				.iter()
				.map(|a| self.expand(a))
				.collect::<Result<Vec<_>>>()?;
			let given: BTreeMap<&str, Value> = params.iter().map(String::as_str).zip(args).collect();
			return map(body, &|v| Ok(word(v).and_then(|n| given.get(n).cloned())));
		}
		map_parts(v, &|v| self.expand(v))
	}
}

fn map(v: &Value, f: &dyn Fn(&Value) -> Result<Option<Value>>) -> Result<Value> {
	match f(v)? {
		Some(v) => Ok(v),
		None => map_parts(v, &|v| map(v, f)),
	}
}

fn map_parts(v: &Value, f: &dyn Fn(&Value) -> Result<Value>) -> Result<Value> {
	let all = |items: &[Value]| items.iter().map(f).collect::<Result<Vec<_>>>();
	let named = |fields: &[(Ident, Value)]| {
		fields
			.iter()
			.map(|(n, v)| Ok((n.clone(), f(v)?)))
			.collect::<Result<Vec<_>>>()
	};
	Ok(match v {
		Value::List(items) => Value::List(all(items)?),
		Value::Concat(items) => Value::Concat(all(items)?),
		Value::Record(fields) => Value::Record(named(fields)?),
		Value::Binary(op, a, b) => Value::Binary(*op, Box::new(f(a)?), Box::new(f(b)?)),
		Value::Item(i) if !i.args.is_empty() || !i.block.is_empty() => {
			let mut args = ItemArgs::builder();
			for a in all(i.args.positional())? {
				args = args.arg(a);
			}
			for (name, v) in i.args.named_values() {
				args = args.named(name.as_str(), f(v)?);
			}
			let mut i = Item {
				args: args.build(),
				..i.clone()
			};
			for s in &mut i.block.statements {
				if let [_, value] = s.items.as_mut_slice() {
					*value = f(value)?;
				}
			}
			Value::Item(i)
		}
		v => v.clone(),
	})
}

pub(super) fn field(name: &str) -> Value {
	Value::FieldRef(FieldRef {
		up: 0,
		path: BaseFieldRef(vec![FieldRefSegment::Down {
			to: Ident::new(name),
			ignore_delegation: false,
		}]),
	})
}

pub(super) fn casts(v: &Value, found: &mut Vec<String>) {
	each_part(v, &mut |v| casts(v, found));
	if let Value::Item(i) = v
		&& i.block.is_empty()
		&& i.args.positional().len() == 1
	{
		found.push(i.name.readable_name());
	}
}

pub(super) fn converted_types(v: &Value, found: &mut Vec<String>) {
	if let Value::Item(i) = v
		&& i.head_name() == Some("converted")
		&& let [Value::Item(cast)] = i.args.positional()
		&& cast.block.is_empty()
		&& cast.args.positional().len() == 1
		&& !matches!(cast.name.item.as_str(), "converted" | "custom")
	{
		found.push(cast.name.readable_name());
	}
	each_part(v, &mut |v| converted_types(v, found));
}

fn each_part(v: &Value, f: &mut dyn FnMut(&Value)) {
	match v {
		Value::List(items) | Value::Concat(items) => items.iter().for_each(f),
		Value::Record(fields) => fields.iter().for_each(|(_, v)| f(v)),
		Value::Binary(_, a, b) => [&**a, &**b].into_iter().for_each(f),
		Value::Item(i) => {
			i.args.positional().iter().for_each(&mut *f);
			i.args.named_values().for_each(|(_, v)| f(v));
			arms(&i.block).for_each(|(_, v)| f(v));
		}
		_ => {}
	}
}

pub(super) fn unchanged(v: &Value, same: &dyn Fn(&Value) -> bool, quiet: &dyn Fn(&str) -> bool) -> bool {
	if same(v) {
		return true;
	}
	let Value::Item(i) = v else {
		return false;
	};
	if !i.block.is_empty() {
		return i.head_name() == Some("match") && arms(&i.block).all(|(_, v)| unchanged(v, same, quiet));
	}
	let ("converted", [Value::Item(cast)]) = (i.name.item.as_str(), i.args.positional()) else {
		return false;
	};
	matches!(cast.args.positional(), [inner] if cast.block.is_empty() && same(inner) && quiet(&cast.name.readable_name()))
}

pub(super) fn whole(v: &Value) -> bool {
	match v {
		Value::Item(i) => word(v) == Some("self") || i.args.positional().iter().any(whole),
		Value::Binary(_, a, b) => whole(a) || whole(b),
		_ => false,
	}
}

pub(super) fn is_field(v: &Value, name: &str) -> bool {
	matches!(v, Value::FieldRef(r) if r.up == 0 && matches!(
		r.path.0.as_slice(),
		[FieldRefSegment::Down { to, .. }] if to.as_str() == name
	))
}

pub(super) fn reads(v: &Value, name: &str) -> bool {
	is_field(v, name) || word(v) == Some("self")
}

fn constant(v: &Value) -> bool {
	match v {
		Value::Int(_) | Value::Float(_) | Value::String { .. } => true,
		v => word(v).is_some_and(|n| !matches!(n, "_" | "self" | "drop" | "default" | "unsupported")),
	}
}

pub(super) fn inverse(v: &Value, name: &str, read: &Value) -> Result<Value> {
	undone(v, name, read.clone())
}

fn undone(v: &Value, name: &str, given: Value) -> Result<Value> {
	if reads(v, name) {
		return Ok(given);
	}
	let binary = |op, a: Value, b: &Value| Value::Binary(op, Box::new(a), Box::new(b.clone()));
	match v {
		Value::Binary(op, a, b) if constant(b) => {
			let back = match op {
				BinOp::Add => BinOp::Sub,
				BinOp::Sub => BinOp::Add,
				BinOp::Mul => BinOp::Div,
				BinOp::Div if matches!(**b, Value::Float(_)) => BinOp::Mul,
				_ => bail!("`{}` can't be inverted", op.symbol()),
			};
			undone(a, name, binary(back, given, b))
		}
		Value::Binary(op @ (BinOp::Add | BinOp::Mul), a, b) if constant(a) => undone(
			&Value::Binary(*op, b.clone(), a.clone()),
			name,
			given,
		),
		Value::Item(i) if i.block.is_empty() && i.args.positional().len() == 1 => {
			let [inner] = i.args.positional() else {
				unreachable!("checked");
			};
			ensure!(reads(inner, name), "only a cast of the value itself can be inverted");
			Ok(Item::simple_builder(RESTORED)
				.argsb(ItemArgs::builder().arg(given))
				.build()
				.into())
		}
		Value::Item(i) if i.head_name() == Some("match") => {
			let [scrutinee] = i.args.positional() else {
				bail!("match takes one value");
			};
			ensure!(
				reads(scrutinee, name),
				"only a match on the value itself can be inverted"
			);
			let mut seen = Vec::new();
			let mut statements = Vec::new();
			for (pattern, value) in arms(&i.block) {
				if let Value::Bind(bound) = pattern {
					let same = matches!(value, Value::FieldRef(r) if matches!(
						r.path.0.as_slice(),
						[FieldRefSegment::Arg(n)] if n == bound
					));
					ensure!(same, "a bound value has to stay itself to be inverted");
					statements.push((pattern.clone(), value.clone()));
					continue;
				}
				ensure!(
					constant(pattern) && constant(value),
					"a match with other than constant arms can't be inverted"
				);
				let key = format!("{value:?}");
				ensure!(!seen.contains(&key), "two arms give the same value");
				seen.push(key);
				statements.push((value.clone(), pattern.clone()));
			}
			let mut out = Item::simple_builder("match")
				.argsb(ItemArgs::builder().arg(given))
				.build();
			out.block = Block {
				statements: statements
					.into_iter()
					.map(|(pattern, value)| Statement::simple(vec![pattern, value]))
					.collect(),
				..Default::default()
			};
			Ok(out.into())
		}
		_ => bail!("this expression can't be inverted, write `down: ...`"),
	}
}
