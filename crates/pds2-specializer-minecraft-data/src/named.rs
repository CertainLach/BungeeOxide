use std::cell::Cell;
use std::collections::BTreeMap;

use anyhow::{Context as _, Result, bail, ensure};
use pds2_core::ast::{self, Block, Ident, Item, ItemArgs, Statement, Value};

const NUMBERS: &[&str] = &["i8", "u8", "i16", "u16", "i32", "varint"];

struct Pattern {
	text: String,
	used: Cell<bool>,
}

impl Pattern {
	fn matches(&self, path: &[String]) -> bool {
		let mut segments = self.text.split('/');
		let matched = path
			.iter()
			.all(|p| segments.next().is_some_and(|s| s == "*" || s == p))
			&& segments.next().is_none();
		if matched {
			self.used.set(true);
		}
		matched
	}
}

pub struct NamedTypes(Vec<(Ident, Vec<Pattern>)>);

impl NamedTypes {
	pub fn parse(text: &str) -> Result<Self> {
		let types = ast::parse(text)?
			.statements
			.into_iter()
			.map(|s| {
				let (_, head, values) = s.pop_item()?;
				ensure!(
					head.head_name() == Some("type"),
					"expected `type(Name) => [\"path\", ...];`"
				);
				let name: Ident = head.args.arg(0, "type name")?;
				let [Value::List(paths)] = values.as_slice() else {
					bail!("{name:?}: expected a list of paths");
				};
				let paths = paths
					.iter()
					.map(|p| {
						let text = p
							.string()
							.with_context(|| format!("{name:?}: expected a path, got {p:?}"))?;
						Ok(Pattern {
							text: text.to_owned(),
							used: Cell::new(false),
						})
					})
					.collect::<Result<_>>()?;
				Ok((name, paths))
			})
			.collect::<Result<_>>()?;
		Ok(Self(types))
	}

	pub fn unused(&self) -> impl Iterator<Item = String> {
		self.0.iter().flat_map(|(name, paths)| {
			paths
				.iter()
				.filter(|p| !p.used.get())
				.map(move |p| format!("{}: {}", name.as_str(), p.text))
		})
	}

	pub fn apply(&self, schema: &mut Block) -> Result<()> {
		let mut encodings = BTreeMap::new();
		for s in &schema.statements {
			if let Some(name) = defined(s)
				&& let Some((name, _)) = self.0.iter().find(|(n, _)| n.as_str() == name)
				&& let Some(encoding) = s.items.last().and_then(plain)
			{
				encodings.insert(name.clone(), (encoding.to_owned(), true));
			}
		}
		self.walk(schema, &mut Vec::new(), &mut Vec::new(), &mut encodings)?;
		let at = schema
			.statements
			.iter()
			.position(|s| defined(s).is_some())
			.unwrap_or(schema.statements.len());
		let added = self.0.iter().filter_map(|(name, _)| {
			let (encoding, defined) = encodings.get(name)?;
			(!defined).then(|| definition(name, encoding))
		});
		schema.statements.splice(at..at, added.collect::<Vec<_>>());
		Ok(())
	}

	fn walk(
		&self,
		block: &mut Block,
		namespace: &mut Vec<String>,
		path: &mut Vec<String>,
		encodings: &mut BTreeMap<Ident, (String, bool)>,
	) -> Result<()> {
		for s in &mut block.statements {
			let Some(Value::Item(head)) = s.items.first_mut() else {
				continue;
			};
			let name = head.first_name().map(str::to_owned);
			let depth = path.len();
			match (head.head_name(), name) {
				(Some("namespace"), Some(name)) => {
					namespace.push(name);
					self.walk(&mut head.block, namespace, path, encodings)?;
					namespace.pop();
					continue;
				}
				(Some("def"), Some(name)) => {
					let full = namespace.iter().chain([&name]).cloned();
					path.push(full.collect::<Vec<_>>().join("::"));
				}
				(Some("field" | "variant"), Some(name)) => path.push(name),
				(Some("default"), None) => path.push("default".to_owned()),
				_ => continue,
			}
			if let Some((last, wrappers)) = s.items[1..].split_last_mut() {
				for w in wrappers.iter() {
					match w.item().and_then(Item::head_name) {
						Some("option") => path.push("value".to_owned()),
						Some(
							"array"
							| "entityMetadataLoop"
							| "topBitSetTerminatedArray"
							| "terminated",
						) => path.push("items".to_owned()),
						_ => {}
					}
				}
				self.name(last, path, encodings)?;
				if let Value::Item(item) = last {
					self.walk(&mut item.block, namespace, path, encodings)?;
				}
			}
			path.truncate(depth);
		}
		Ok(())
	}

	fn name(
		&self,
		value: &mut Value,
		path: &[String],
		encodings: &mut BTreeMap<Ident, (String, bool)>,
	) -> Result<()> {
		let mut names = self
			.0
			.iter()
			.filter(|(_, paths)| paths.iter().filter(|p| p.matches(path)).count() > 0)
			.map(|(name, _)| name);
		let Some(name) = names.next() else {
			return Ok(());
		};
		let at = path.join("/");
		if let Some(other) = names.next() {
			bail!("{at} is both {name:?} and {other:?}");
		}
		let Some(encoding) = plain(value) else {
			bail!("{at} is not a plain number, it can't be {name:?}");
		};
		if encoding == name.as_str() {
			return Ok(());
		}
		ensure!(
			NUMBERS.contains(&encoding),
			"{at} is {encoding}, only {} can be {name:?}",
			NUMBERS.join(", ")
		);
		let (known, _) = encodings
			.entry(name.clone())
			.or_insert_with(|| (encoding.to_owned(), false));
		ensure!(
			known == encoding,
			"{at} is {encoding}, but {name:?} is {known} elsewhere in this version"
		);
		*value = Value::new_simple_item(name.clone());
		Ok(())
	}
}

fn plain(value: &Value) -> Option<&str> {
	let item = value.item()?;
	(item.args.is_empty() && item.block.is_empty())
		.then(|| item.head_name())
		.flatten()
}

fn defined(s: &Statement) -> Option<&str> {
	let head = s.head()?;
	(head.head_name() == Some("def"))
		.then(|| head.first_name())
		.flatten()
}

fn definition(name: &Ident, encoding: &str) -> Statement {
	let derive = ["Copy", "Eq", "Hash"]
		.into_iter()
		.fold(ItemArgs::builder(), |args, d| {
			args.arg(Value::new_simple_item(d))
		});
	Statement::simple(
		Item::simple_builder("def")
			.argsb(ItemArgs::builder().arg(Value::new_simple_item(name.clone())))
			.block(Block {
				statements: vec![
					Statement::simple(Item::simple_builder("derive").argsb(derive).build_values()),
					Statement::simple(vec![Value::new_simple_item("nominal")]),
				],
				..Default::default()
			})
			.then(vec![Value::new_simple_item(encoding)]),
	)
}

#[cfg(test)]
mod tests {
	use super::*;

	const SCHEMA: &str = r#"
@!protocol [1]

def(Slot) => union(Tag: varint) {
	variant(v0, match: 0);
	default => container { field(itemId) => varint; field(count) => varint; };
};
namespace(play) {
	namespace(toClient) {
		def(packet_cooldown) => container { field(item) => varint; };
		def(packet_recipes) => container {
			field(items) => array(Count: varint) => option => varint;
			field(trades) => array(Count: varint) => container { field(input) => varint; };
		};
	};
};
"#;
	const TYPES: &str = r#"
type(ItemId) => [
	"Slot/*/itemId",
	"play::toClient::packet_cooldown/item",
	"play::toClient::packet_recipes/items/items/value",
	"play::toClient::packet_recipes/trades/items/input",
	"HashedSlot/itemId",
];
"#;

	#[test]
	fn names_the_listed_fields_once() {
		let types = NamedTypes::parse(TYPES).unwrap();
		let mut schema = ast::parse(SCHEMA).unwrap();
		types.apply(&mut schema).unwrap();
		let once = ast::format(&schema);
		insta::assert_snapshot!(once);
		assert_eq!(
			types.unused().collect::<Vec<_>>(),
			["ItemId: HashedSlot/itemId"]
		);
		let mut again = ast::parse(&once).unwrap();
		types.apply(&mut again).unwrap();
		assert_eq!(ast::format(&again), once);
	}

	#[test]
	fn rejects_what_can_not_be_named() {
		let error = |types: &str, schema: &str| {
			let mut schema = ast::parse(schema).unwrap();
			let types = NamedTypes::parse(types).unwrap();
			types.apply(&mut schema).unwrap_err().to_string()
		};
		let two =
			"def(a) => container { field(x) => varint; field(y) => i16; field(z) => string; };";
		for (types, expected) in [
			(
				r#"type(Id) => ["a/x", "a/y"];"#,
				"elsewhere in this version",
			),
			(r#"type(Id) => ["a/z"];"#, "a/z is string"),
			(r#"type(Id) => ["a"];"#, "not a plain number"),
			(r#"type(Id) => ["a/x"]; type(Other) => ["a/*"];"#, "is both"),
		] {
			let e = error(types, two);
			assert!(e.contains(expected), "{types}: {e}");
		}
	}
}
