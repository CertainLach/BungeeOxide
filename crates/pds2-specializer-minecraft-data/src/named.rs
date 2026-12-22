use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context as _, Result, bail, ensure};
use pds2_core::ast::{
	self, BaseFieldRef, Block, FieldRef, FieldRefSegment, Ident, Item, ItemArgs, Statement, Value,
};

const NUMBERS: &[&str] = &["i8", "u8", "i16", "u16", "i32", "varint"];

struct Pattern {
	text: String,
	used: Cell<bool>,
}

impl Pattern {
	fn new(text: &str) -> Self {
		Self {
			text: text.to_owned(),
			used: Cell::new(false),
		}
	}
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

type Release = Vec<u32>;

fn release(text: &str) -> Result<Release> {
	text.split('.')
		.map(|p| p.parse().with_context(|| format!("{text:?} is not a version")))
		.collect()
}

struct Range {
	from: Option<Release>,
	until: Option<Release>,
}

impl Range {
	fn parse(args: &ItemArgs) -> Result<Self> {
		let bound = |name: &str| {
			args.named_values()
				.find(|(n, _)| n.as_str() == name)
				.map(|(_, v)| {
					release(v.string().with_context(|| format!("{name}: expected a version"))?)
				})
				.transpose()
		};
		Ok(Self {
			from: bound("from")?,
			until: bound("until")?,
		})
	}
	fn holds(&self, version: &Release) -> bool {
		self.from.as_ref().is_none_or(|f| version >= f)
			&& self.until.as_ref().is_none_or(|u| version <= u)
	}
}

struct Named {
	name: Ident,
	range: Range,
	paths: Vec<Pattern>,
}

enum Source {
	Tag,
	Field(Ident),
	Fixed(i128),
}

struct Join {
	name: Ident,
	field: Ident,
	range: Range,
	places: Vec<(Pattern, Vec<(Ident, Source)>)>,
}

pub struct NamedTypes {
	named: Vec<Named>,
	joins: Vec<Join>,
	structs: Vec<Statement>,
}

fn known_args(args: &ItemArgs, known: &[&str]) -> Result<()> {
	for name in args.named_names() {
		ensure!(
			known.contains(&name.as_str()),
			"unknown argument {name:?}, expected {}",
			known.join(", ")
		);
	}
	Ok(())
}

fn paths(name: &Ident, values: &[Value]) -> Result<Vec<Pattern>> {
	let [Value::List(paths)] = values else {
		bail!("{name:?}: expected a list of paths");
	};
	paths
		.iter()
		.map(|p| {
			p.string()
				.map(Pattern::new)
				.with_context(|| format!("{name:?}: expected a path, got {p:?}"))
		})
		.collect()
}

fn place(value: &Value) -> Result<(Pattern, Vec<(Ident, Source)>)> {
	let Value::Record(entries) = value else {
		bail!("expected `(in: \"path\", field: source, ...)`, got {value:?}");
	};
	let mut at = None;
	let mut parts = Vec::new();
	for (name, value) in entries {
		if name.as_str() == "in" {
			at = Some(Pattern::new(value.string().context("in: expected a path")?));
			continue;
		}
		let source = match value {
			Value::Bind(tag) if tag.as_str() == "tag" => Source::Tag,
			Value::Int(n) => Source::Fixed(*n),
			v => Source::Field(
				plain(v)
					.map(Ident::new)
					.with_context(|| format!("{name:?}: expected a field, `$tag` or a number"))?,
			),
		};
		parts.push((name.clone(), source));
	}
	Ok((at.context("needs `in: \"path\"`")?, parts))
}

fn down(up: usize, path: &[&Ident]) -> FieldRef {
	FieldRef {
		up,
		path: BaseFieldRef(
			path.iter()
				.map(|p| FieldRefSegment::Down {
					to: (*p).clone(),
					ignore_delegation: false,
				})
				.collect(),
		),
	}
}

fn cast(value: Value, from: &str, to: &str) -> Value {
	if from == to {
		return value;
	}
	Item::simple_builder(to)
		.argsb(ItemArgs::builder().arg(value))
		.build()
		.into()
}

fn field_named<'s>(s: &'s Statement, kind: &str) -> Option<&'s str> {
	let head = s.head()?;
	(head.head_name() == Some(kind))
		.then(|| head.first_name())
		.flatten()
}

impl NamedTypes {
	pub fn parse(text: &str) -> Result<Self> {
		let mut out = Self {
			named: Vec::new(),
			joins: Vec::new(),
			structs: Vec::new(),
		};
		for s in ast::parse(text)?.statements {
			if defined(&s).is_some() {
				out.structs.push(s);
				continue;
			}
			let (_, head, values) = s.pop_item()?;
			let name: Ident = head.args.arg(0, "type name")?;
			let range = Range::parse(&head.args).with_context(|| format!("{name:?}"))?;
			match head.head_name() {
				Some("type") => {
					known_args(&head.args, &["from", "until"])?;
					out.named.push(Named {
						paths: paths(&name, &values)?,
						name,
						range,
					});
				}
				Some("join") => {
					known_args(&head.args, &["as", "from", "until"])?;
					let field = head
						.args
						.named_values()
						.find(|(n, _)| n.as_str() == "as")
						.and_then(|(_, v)| plain(v))
						.with_context(|| format!("{name:?}: needs `as: <field>`"))?;
					let [Value::List(places)] = values.as_slice() else {
						bail!("{name:?}: expected a list of places");
					};
					out.joins.push(Join {
						field: Ident::new(field),
						places: places
							.iter()
							.map(place)
							.collect::<Result<_>>()
							.with_context(|| format!("{name:?}"))?,
						name,
						range,
					});
				}
				_ => bail!(
					"expected `type(Name) => [\"path\", ...];`, `join(Name, as: field) => [...];` or a `def`"
				),
			}
		}
		for join in &out.joins {
			out.members(&join.name)?;
		}
		Ok(out)
	}

	fn members(&self, name: &Ident) -> Result<Vec<(String, String)>> {
		let def = self
			.structs
			.iter()
			.find(|s| defined(s) == Some(name.as_str()))
			.with_context(|| format!("join of {name:?} needs its `def` in the same file"))?;
		let body = def
			.items
			.last()
			.and_then(Value::item)
			.filter(|i| i.head_name() == Some("container"))
			.with_context(|| format!("{name:?} is not a container"))?;
		body.block
			.statements
			.iter()
			.map(|s| {
				let member = field_named(s, "field").context("only fields can be joined")?;
				let encoding = s
					.items
					.last()
					.and_then(plain)
					.with_context(|| format!("{member} is not a plain number"))?;
				Ok((member.to_owned(), encoding.to_owned()))
			})
			.collect()
	}

	pub fn unused(&self) -> impl Iterator<Item = String> {
		let joined = self
			.joins
			.iter()
			.flat_map(|j| j.places.iter().map(|(p, _)| (&j.name, p)));
		self.named
			.iter()
			.flat_map(|n| n.paths.iter().map(|p| (&n.name, p)))
			.chain(joined)
			.filter(|(_, p)| !p.used.get())
			.map(|(name, p)| format!("{}: {}", name.as_str(), p.text))
	}

	pub fn apply(&self, version: &str, schema: &mut Block) -> Result<()> {
		let version = release(version)?;
		let mut encodings = BTreeMap::new();
		for s in &schema.statements {
			if let Some(name) = defined(s)
				&& let Some(named) = self.named.iter().find(|n| n.name.as_str() == name)
				&& let Some(encoding) = s.items.last().and_then(plain)
			{
				encodings.insert(named.name.clone(), (encoding.to_owned(), true));
			}
		}
		let mut joined = BTreeSet::new();
		self.join(
			&version,
			schema,
			&mut Vec::new(),
			&mut Vec::new(),
			&mut joined,
		)?;
		self.walk(
			&version,
			schema,
			&mut Vec::new(),
			&mut Vec::new(),
			&mut encodings,
		)?;
		let at = schema
			.statements
			.iter()
			.position(|s| defined(s).is_some())
			.unwrap_or(schema.statements.len());
		let missing = |name: &str| !schema.statements.iter().any(|s| defined(s) == Some(name));
		let structs = self.structs.iter().filter(|s| {
			defined(s).is_some_and(|n| joined.contains(&Ident::new(n)) && missing(n))
		});
		let mut seen = BTreeSet::new();
		let types = self.named.iter().filter_map(|n| {
			let (encoding, defined) = encodings.get(&n.name)?;
			(!defined && seen.insert(&n.name)).then(|| definition(&n.name, encoding))
		});
		let added = structs.cloned().chain(types).collect::<Vec<_>>();
		schema.statements.splice(at..at, added);
		Ok(())
	}

	fn join(
		&self,
		version: &Release,
		block: &mut Block,
		namespace: &mut Vec<String>,
		path: &mut Vec<String>,
		joined: &mut BTreeSet<Ident>,
	) -> Result<()> {
		visit(block, namespace, path, &mut |s, path| {
			for join in self.joins.iter().filter(|j| j.range.holds(version)) {
				for (at, parts) in &join.places {
					if !at.matches(path) {
						continue;
					}
					self.join_at(join, parts, s)
						.with_context(|| format!("{} of {:?}", path.join("/"), join.name))?;
					joined.insert(join.name.clone());
				}
			}
			Ok(())
		})
	}

	fn join_at(&self, join: &Join, parts: &[(Ident, Source)], s: &mut Statement) -> Result<()> {
		let members = self.members(&join.name)?;
		ensure!(
			members.len() == parts.len()
				&& members
					.iter()
					.all(|(m, _)| parts.iter().any(|(p, _)| p.as_str() == m)),
			"needs a source for each of {}",
			members
				.iter()
				.map(|(m, _)| m.as_str())
				.collect::<Vec<_>>()
				.join(", ")
		);
		let Some((head, rest)) = s.items.split_first_mut() else {
			bail!("not a container");
		};
		let body = rest
			.last_mut()
			.and_then(|v| match v {
				Value::Item(i) if i.head_name() == Some("container") => Some(&mut i.block),
				_ => None,
			})
			.context("not a container")?;
		if body
			.statements
			.iter()
			.any(|s| field_named(s, "computed_field") == Some(join.field.as_str()))
		{
			return Ok(());
		}
		let mut record = Vec::new();
		let mut last = 0;
		for (member, encoding) in &members {
			let member = Ident::new(member);
			let (_, source) = parts
				.iter()
				.find(|(p, _)| p == &member)
				.expect("checked above");
			let value = match source {
				Source::Fixed(n) => Value::Int(*n),
				Source::Tag => {
					let Value::Item(head) = &mut *head else {
						bail!("`$tag` needs the default of a union");
					};
					ensure!(
						head.head_name() == Some("default") && head.args.is_empty(),
						"`$tag` needs the default of a union"
					);
					head.args = ItemArgs::builder()
						.named("value", Value::FieldRef(down(0, &[&join.field, &member])))
						.build();
					Value::FieldRef(FieldRef {
						up: 1,
						path: BaseFieldRef(vec![FieldRefSegment::Arg(Ident::new("tag"))]),
					})
				}
				Source::Field(name) => {
					let at = body
						.statements
						.iter()
						.position(|s| field_named(s, "field") == Some(name.as_str()))
						.with_context(|| format!("no field {name:?}"))?;
					last = last.max(at + 1);
					let field = &mut body.statements[at];
					let wire = field
						.items
						.last()
						.and_then(plain)
						.filter(|e| NUMBERS.contains(e))
						.with_context(|| format!("{name:?} is not a plain number"))?
						.to_owned();
					let from = Value::FieldRef(down(0, &[&join.field, &member]));
					field.items[0] = Item::simple_builder("virtual_field")
						.argsb(
							ItemArgs::builder()
								.arg(Value::new_simple_item(name.clone()))
								.named("value", cast(from, encoding, &wire)),
						)
						.build()
						.into();
					cast(Value::FieldRef(down(0, &[name])), &wire, encoding)
				}
			};
			record.push((member, value));
		}
		body.statements.insert(
			last,
			Statement::simple(
				Item::simple_builder("computed_field")
					.argsb(
						ItemArgs::builder()
							.arg(Value::new_simple_item(join.field.clone()))
							.named("value", Value::Record(record)),
					)
					.then(vec![Value::new_simple_item(join.name.clone())]),
			),
		);
		Ok(())
	}

	fn walk(
		&self,
		version: &Release,
		block: &mut Block,
		namespace: &mut Vec<String>,
		path: &mut Vec<String>,
		encodings: &mut BTreeMap<Ident, (String, bool)>,
	) -> Result<()> {
		visit(block, namespace, path, &mut |s, path| {
			let last = s.items.last_mut().expect("visited statements have a type");
			self.name(version, last, path, encodings)
		})
	}

	fn name(
		&self,
		version: &Release,
		value: &mut Value,
		path: &[String],
		encodings: &mut BTreeMap<Ident, (String, bool)>,
	) -> Result<()> {
		let mut names = self
			.named
			.iter()
			.filter(|n| n.range.holds(version))
			.filter(|n| n.paths.iter().filter(|p| p.matches(path)).count() > 0)
			.map(|n| &n.name);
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

type Visitor<'v> = dyn FnMut(&mut Statement, &[String]) -> Result<()> + 'v;

fn visit(
	block: &mut Block,
	namespace: &mut Vec<String>,
	path: &mut Vec<String>,
	f: &mut Visitor,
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
				visit(&mut head.block, namespace, path, f)?;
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
		if let Some((_, wrappers)) = s.items[1..].split_last() {
			for w in wrappers {
				match w.item().and_then(Item::head_name) {
					Some("option") => path.push("value".to_owned()),
					Some(
						"array" | "entityMetadataLoop" | "topBitSetTerminatedArray" | "terminated",
					) => path.push("items".to_owned()),
					_ => {}
				}
			}
			f(s, path)?;
			if let Some(Value::Item(item)) = s.items.last_mut() {
				visit(&mut item.block, namespace, path, f)?;
			}
		}
		path.truncate(depth);
	}
	Ok(())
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
		types.apply("1.20", &mut schema).unwrap();
		let once = ast::format(&schema);
		insta::assert_snapshot!(once);
		assert_eq!(
			types.unused().collect::<Vec<_>>(),
			["ItemId: HashedSlot/itemId"]
		);
		let mut again = ast::parse(&once).unwrap();
		types.apply("1.20", &mut again).unwrap();
		assert_eq!(ast::format(&again), once);
	}

	#[test]
	fn rejects_what_can_not_be_named() {
		let error = |types: &str, schema: &str| {
			let mut schema = ast::parse(schema).unwrap();
			let types = NamedTypes::parse(types).unwrap();
			types.apply("1.20", &mut schema).unwrap_err().to_string()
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

	const LEGACY: &str = r#"
def(slot) => union(Tag: i16) {
	variant(_1, match: -1) => void;
	default => container { field(count) => i8; field(itemDamage) => i16; field(nbt) => nbt; };
};
namespace(play) {
	def(packet_cooldown) => container { field(itemID) => varint; field(ticks) => varint; };
};
"#;
	const JOINS: &str = r#"
def(LegacyItem) => container { field(id) => i16; field(damage) => i16; };
join(LegacyItem, as: item, until: "1.12.2") => [
	(in: "slot/default", id: $tag, damage: itemDamage),
	(in: "play::packet_cooldown", id: itemID, damage: 0),
];
type(ItemId, from: "1.13") => ["play::packet_cooldown/itemID"];
"#;

	#[test]
	fn joins_split_fields_in_the_versions_that_split_them() {
		let types = NamedTypes::parse(JOINS).unwrap();
		let apply = |version: &str, text: &str| {
			let mut schema = ast::parse(text).unwrap();
			types.apply(version, &mut schema).unwrap();
			ast::format(&schema)
		};
		let old = apply("1.12.2", LEGACY);
		insta::assert_snapshot!(old);
		assert_eq!(apply("1.12.2", &old), old);
		let new = apply("1.13", LEGACY);
		assert!(new.contains("field(itemID) => ItemId") && !new.contains("LegacyItem"));
		assert_eq!(types.unused().count(), 0);
		let mut other = ast::parse(&LEGACY.replace("itemDamage", "meta")).unwrap();
		let e = format!("{:#}", types.apply("1.9", &mut other).unwrap_err());
		assert!(e.contains("no field"), "{e}");
	}
}
