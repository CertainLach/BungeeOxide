use std::cell::Cell;
use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context as _, Result, bail, ensure};
use pds2_core::ast::{
	self, BaseFieldRef, BinOp, Block, FieldRef, FieldRefSegment, Ident, Item, ItemArgs, Statement, Value,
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

impl Range {
	fn overlaps(&self, other: &Self) -> bool {
		let starts_in = |a: &Self, b: &Self| match (&a.from, &b.until) {
			(Some(from), Some(until)) => from <= until,
			_ => true,
		};
		starts_in(self, other) && starts_in(other, self)
	}
}

struct Named {
	name: Ident,
	range: Range,
	paths: Vec<Pattern>,
}

struct Payload {
	value: Value,
	range: Range,
	unions: Vec<Pattern>,
}

struct Replaced {
	types: Vec<Value>,
	range: Range,
	paths: Vec<Pattern>,
}

struct Arms {
	names: Vec<Ident>,
	range: Range,
	unions: Vec<Pattern>,
}

struct Def {
	name: Ident,
	range: Range,
	statement: Statement,
}

impl Def {
	fn parse(mut statement: Statement) -> Result<Self> {
		let Some(Value::Item(head)) = statement.items.first_mut() else {
			bail!("not a `def`");
		};
		let name: Ident = head.args.arg(0, "type name")?;
		known_args(&head.args, &["from", "until"]).with_context(|| format!("{name:?}"))?;
		let range = Range::parse(&head.args).with_context(|| format!("{name:?}"))?;
		head.args = ItemArgs::builder()
			.arg(Value::new_simple_item(name.clone()))
			.build();
		Ok(Self {
			name,
			range,
			statement,
		})
	}
}

enum Source {
	Tag(Option<String>),
	Field(Ident),
	Packed(Ident, BinOp, i128),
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
	payloads: Vec<Payload>,
	replaced: Vec<Replaced>,
	arms: Vec<Arms>,
	defs: Vec<Def>,
	imports: Vec<Statement>,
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
		let source = source(value).with_context(|| {
			format!("{name:?}: expected a field, `field / n`, `field % n`, `$tag`, `type($tag)` or a number")
		})?;
		parts.push((name.clone(), source));
	}
	Ok((at.context("needs `in: \"path\"`")?, parts))
}

fn is_tag(value: &Value) -> bool {
	matches!(value, Value::Bind(tag) if tag.as_str() == "tag")
}

fn source(value: &Value) -> Option<Source> {
	Some(match value {
		v if is_tag(v) => Source::Tag(None),
		Value::Int(n) => Source::Fixed(*n),
		Value::Binary(op @ (BinOp::Div | BinOp::Rem), field, by) => {
			let Value::Int(by @ 1..) = **by else {
				return None;
			};
			Source::Packed(Ident::new(plain(field)?), *op, by)
		}
		Value::Item(cast) if matches!(cast.args.positional(), [v] if is_tag(v)) => {
			Source::Tag(Some(cast.head_name()?.to_owned()))
		}
		v => Source::Field(Ident::new(plain(v)?)),
	})
}

fn binary(op: BinOp, a: Value, b: Value) -> Value {
	Value::Binary(op, Box::new(a), Box::new(b))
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
			payloads: Vec::new(),
			replaced: Vec::new(),
			arms: Vec::new(),
			defs: Vec::new(),
			imports: Vec::new(),
		};
		for s in ast::parse(text)?.statements {
			if defined(&s).is_some() {
				out.defs.push(Def::parse(s)?);
				continue;
			}
			if is_import(&s) {
				out.imports.push(s);
				continue;
			}
			let (_, head, values) = s.pop_item()?;
			if head.head_name() == Some("default") {
				let [value] = head.args.positional() else {
					bail!("expected `default(payload) => [\"path\", ...];`");
				};
				known_args(&head.args, &["from", "until"])?;
				out.payloads.push(Payload {
					value: value.clone(),
					range: Range::parse(&head.args)?,
					unions: paths(&Ident::new("default"), &values)?,
				});
				continue;
			}
			if head.head_name() == Some("arms") {
				known_args(&head.args, &["from", "until"])?;
				let [Value::List(names)] = values.as_slice() else {
					bail!("expected `arms(\"path\", ...) => [name, ...];`");
				};
				let name = |v: &Value| plain(v).map(Ident::new).context("arms: expected a name");
				out.arms.push(Arms {
					unions: paths(&Ident::new("arms"), &[Value::List(head.args.positional().to_vec())])?,
					names: names.iter().map(name).collect::<Result<_>>()?,
					range: Range::parse(&head.args)?,
				});
				continue;
			}
			if head.head_name() == Some("field") {
				known_args(&head.args, &["from", "until"])?;
				ensure!(!values.is_empty(), "expected `field(\"path\", ...) => type;`");
				out.replaced.push(Replaced {
					paths: paths(&Ident::new("field"), &[Value::List(head.args.positional().to_vec())])?,
					types: values,
					range: Range::parse(&head.args)?,
				});
				continue;
			}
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
					"expected `type(Name) => [\"path\", ...];`, `join(Name, as: field) => [...];`, `default(payload) => [\"path\", ...];`, `field(\"path\", ...) => type;`, `arms(\"path\", ...) => [name, ...];` or a `def`"
				),
			}
		}
		for join in &out.joins {
			out.members(join)?;
		}
		for (i, def) in out.defs.iter().enumerate() {
			ensure!(
				out.defs[..i]
					.iter()
					.all(|d| d.name != def.name || !d.range.overlaps(&def.range)),
				"{:?} has two `def`s for one version",
				def.name
			);
		}
		Ok(out)
	}

	fn members(&self, join: &Join) -> Result<Option<Vec<(String, String)>>> {
		let name = &join.name;
		if self.named.iter().any(|n| n.name == *name) {
			return Ok(None);
		}
		let def = self
			.defs
			.iter()
			.find(|d| d.name == *name)
			.map(|d| &d.statement)
			.with_context(|| {
				format!("join of {name:?} needs its `def` or `type` in the same file")
			})?;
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
			.collect::<Result<_>>()
			.map(Some)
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
			.map(|(name, p)| (name.as_str(), p))
			.chain(self.payloads.iter().flat_map(|d| d.unions.iter().map(|p| ("default", p))))
			.chain(self.replaced.iter().flat_map(|d| d.paths.iter().map(|p| ("field", p))))
			.chain(self.arms.iter().flat_map(|d| d.unions.iter().map(|p| ("arms", p))))
			.filter(|(_, p)| !p.used.get())
			.map(|(name, p)| format!("{name}: {}", p.text))
	}

	pub fn apply(&self, version: &str, schema: &mut Block) -> Result<()> {
		let version = release(version)?;
		let mut encodings = BTreeMap::new();
		for s in &schema.statements {
			let alias = s.head().is_some_and(|head| head.block.is_empty());
			if let Some(name) = defined(s)
				&& (alias || self.named.iter().any(|n| n.name.as_str() == name))
				&& let Some(encoding) = s.items.last().and_then(plain)
			{
				encodings.insert(Ident::new(name), (encoding.to_owned(), true));
			}
		}
		self.name_arms(&version, schema)?;
		let mut used = BTreeSet::new();
		self.replace(&version, schema, &mut used)?;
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
		for name in &joined {
			ensure!(
				encodings.contains_key(name) || self.def(&version, name).is_some(),
				"{name:?} is joined, but no field of this version gives its encoding"
			);
		}
		let at = schema
			.statements
			.iter()
			.position(|s| defined(s).is_some())
			.unwrap_or(schema.statements.len());
		let missing = |name: &Ident| {
			!schema
				.statements
				.iter()
				.any(|s| defined(s) == Some(name.as_str()))
		};
		let mut added: Vec<(&Ident, Statement)> = Vec::new();
		for def in self.defs.iter().filter(|d| d.range.holds(&version)) {
			if joined.contains(&def.name) && missing(&def.name) {
				added.push((&def.name, def.statement.clone()));
			}
		}
		for n in &self.named {
			if let Some((encoding, false)) = encodings.get(&n.name)
				&& added.iter().all(|(name, _)| *name != &n.name)
			{
				added.push((&n.name, self.definition(&version, &n.name, encoding)?));
			}
		}
		for (_, s) in &added {
			s.mentioned(&mut used);
		}
		loop {
			let next = self.defs.iter().find(|d| {
				d.range.holds(&version)
					&& used.contains(&d.name)
					&& missing(&d.name)
					&& added.iter().all(|(name, _)| *name != &d.name)
			});
			let Some(def) = next else {
				break;
			};
			def.statement.mentioned(&mut used);
			added.push((&def.name, def.statement.clone()));
		}
		schema
			.statements
			.splice(at..at, added.into_iter().map(|(_, s)| s));
		for import in &self.imports {
			bring(import, &used, schema)?;
		}
		Ok(())
	}

	fn def(&self, version: &Release, name: &Ident) -> Option<&Def> {
		self.defs
			.iter()
			.find(|d| d.name == *name && d.range.holds(version))
	}

	fn name_arms(&self, version: &Release, schema: &mut Block) -> Result<()> {
		visit(schema, &mut Vec::new(), &mut Vec::new(), &mut |s, path| {
			for arms in self.arms.iter().filter(|a| a.range.holds(version)) {
				if arms.unions.iter().filter(|p| p.matches(path)).count() > 0 {
					let union = s.items.last_mut().expect("visited statements have a type");
					rename(union, &arms.names).with_context(|| path.join("/"))?;
				}
			}
			Ok(())
		})
	}

	fn replace(
		&self,
		version: &Release,
		schema: &mut Block,
		used: &mut BTreeSet<Ident>,
	) -> Result<()> {
		visit(schema, &mut Vec::new(), &mut Vec::new(), &mut |s, path| {
			let mut rules = self
				.replaced
				.iter()
				.filter(|r| r.range.holds(version))
				.filter(|r| r.paths.iter().filter(|p| p.matches(path)).count() > 0);
			let Some(rule) = rules.next() else {
				return Ok(());
			};
			ensure!(
				rules.next().is_none(),
				"{} is given two types",
				path.join("/")
			);
			let element = s.items.iter().rposition(|w| step(w).is_some());
			s.items.truncate(element.map_or(1, |at| at + 1));
			s.items.extend(rule.types.iter().cloned());
			s.mentioned(used);
			Ok(())
		})
	}

	fn definition(&self, version: &Release, name: &Ident, encoding: &str) -> Result<Statement> {
		let Some(def) = self.def(version, name) else {
			return Ok(definition(name, encoding));
		};
		let own = def.statement.items.last().and_then(plain);
		ensure!(
			own == Some(encoding),
			"the `def` of {name:?} is not over {encoding}, which its fields are"
		);
		Ok(def.statement.clone())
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
		let single = Ident::new("value");
		let members = self.members(join)?;
		let is_struct = members.is_some();
		let members =
			members.unwrap_or_else(|| vec![(single.to_string(), join.name.to_string())]);
		let stored = |member: &Ident| {
			let path = [&join.field, member];
			Value::FieldRef(down(0, if is_struct { &path } else { &path[..1] }))
		};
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
				Source::Tag(wire) => {
					let wire = wire.as_deref().unwrap_or(encoding);
					let Value::Item(head) = &mut *head else {
						bail!("`$tag` needs the default of a union");
					};
					ensure!(
						head.head_name() == Some("default") && head.args.is_empty(),
						"`$tag` needs the default of a union"
					);
					head.args = ItemArgs::builder()
						.named("value", cast(stored(&member), encoding, wire))
						.build();
					let tag = Value::FieldRef(FieldRef {
						up: 1,
						path: BaseFieldRef(vec![FieldRefSegment::Arg(Ident::new("tag"))]),
					});
					cast(tag, wire, encoding)
				}
				Source::Field(name) | Source::Packed(name, ..) => {
					let at = body
						.statements
						.iter()
						.position(|s| {
							field_named(s, "field") == Some(name.as_str())
								|| (matches!(source, Source::Packed(..))
									&& field_named(s, "virtual_field") == Some(name.as_str()))
						})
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
					let wire_ref = Value::FieldRef(down(0, &[name]));
					let (from, read) = match source {
						Source::Packed(_, op, by) => {
							let part = |wanted: BinOp| {
								parts.iter().find_map(|(p, s)| match s {
									Source::Packed(n, o, b) if n == name && *o == wanted && b == by => {
										let encoding = &members.iter().find(|(m, _)| p.as_str() == m)?.1;
										Some(cast(stored(p), encoding, &wire))
									}
									_ => None,
								})
							};
							let (Some(high), Some(low)) = (part(BinOp::Div), part(BinOp::Rem)) else {
								bail!("{name:?} needs both `{name} / {by}` and `{name} % {by}`");
							};
							let by = || Value::Int(*by);
							(
								binary(BinOp::Add, binary(BinOp::Mul, high, by()), low),
								binary(*op, wire_ref, by()),
							)
						}
						_ => (cast(stored(&member), encoding, &wire), wire_ref),
					};
					field.items[0] = Item::simple_builder("virtual_field")
						.argsb(
							ItemArgs::builder()
								.arg(Value::new_simple_item(name.clone()))
								.named("value", from),
						)
						.build()
						.into();
					cast(read, &wire, encoding)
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
							.named(
								"value",
								match record.pop() {
									Some((_, value)) if !is_struct => value,
									last => {
										record.extend(last);
										Value::Record(record)
									}
								},
							),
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
			for payload in self.payloads.iter().filter(|p| p.range.holds(version)) {
				if payload.unions.iter().filter(|p| p.matches(path)).count() > 0 {
					fill(last, &payload.value).with_context(|| path.join("/"))?;
				}
			}
			let Some(name) = self.name(version, last, path, encodings)? else {
				return Ok(());
			};
			if let Some(Value::Item(head)) = s.items.first_mut() {
				cast_value(head, name);
			}
			Ok(())
		})
	}

	fn name(
		&self,
		version: &Release,
		value: &mut Value,
		path: &[String],
		encodings: &mut BTreeMap<Ident, (String, bool)>,
	) -> Result<Option<&Ident>> {
		let mut names = self
			.named
			.iter()
			.filter(|n| n.range.holds(version))
			.filter(|n| n.paths.iter().filter(|p| p.matches(path)).count() > 0)
			.map(|n| &n.name);
		let Some(name) = names.next() else {
			return Ok(None);
		};
		let at = path.join("/");
		if let Some(other) = names.next() {
			bail!("{at} is both {name:?} and {other:?}");
		}
		let Some(encoding) = plain(value) else {
			bail!("{at} is not a plain number, it can't be {name:?}");
		};
		if encoding == name.as_str() {
			return Ok(None);
		}
		let alias = encodings
			.get(&Ident::new(encoding))
			.map(|(encoding, _)| encoding.clone());
		let encoding = alias.as_deref().unwrap_or(encoding);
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
		Ok(Some(name))
	}
}

fn cast_value(virtual_field: &mut Item, to: &Ident) {
	if virtual_field.head_name() != Some("virtual_field") {
		return;
	}
	let named = virtual_field.args.named_values();
	let args = (virtual_field.args.positional().iter())
		.fold(ItemArgs::builder(), |args, v| args.arg(v.clone()));
	virtual_field.args = named
		.fold(args, |args, (name, v)| {
			let v = match name.as_str() {
				"value" => Value::Item(
					Item::simple_builder(to.as_str())
						.argsb(ItemArgs::builder().arg(v.clone()))
						.build(),
				),
				_ => v.clone(),
			};
			args.named(name.clone(), v)
		})
		.build();
}

fn bring(import: &Statement, used: &BTreeSet<Ident>, schema: &mut Block) -> Result<()> {
	let args = |s: &Statement| -> Option<(String, Vec<Value>)> {
		let (module, names) = s.head()?.args.positional().split_first()?;
		Some((module.string()?.to_owned(), names.to_vec()))
	};
	let (module, names) = args(import).context("expected `import(\"module\", name, ...);`")?;
	let known: Vec<Value> = schema
		.statements
		.iter()
		.filter(|s| is_import(s))
		.filter_map(args)
		.filter(|(m, _)| *m == module)
		.flat_map(|(_, names)| names)
		.collect();
	let missing: Vec<Value> = names
		.into_iter()
		.filter(|n| plain(n).is_none_or(|n| used.contains(&Ident::new(n))))
		.filter(|n| known.iter().all(|k| format!("{k:?}") != format!("{n:?}")))
		.collect();
	if missing.is_empty() {
		return Ok(());
	}
	let own = schema
		.statements
		.iter_mut()
		.find(|s| is_import(s) && args(s).is_some_and(|(m, _)| m == module));
	if let Some(Value::Item(head)) = own.and_then(|s| s.items.first_mut()) {
		head.args = head
			.args
			.positional()
			.iter()
			.cloned()
			.chain(missing)
			.fold(ItemArgs::builder(), |args, v| args.arg(v))
			.build();
		return Ok(());
	}
	let args = missing.into_iter().fold(
		ItemArgs::builder().arg(Value::new_string(module)),
		|args, v| args.arg(v),
	);
	let last = schema.statements.iter().rposition(is_import);
	schema.statements.insert(
		last.map_or(0, |at| at + 1),
		Statement::simple(Item::simple_builder("import").argsb(args).build_values()),
	);
	Ok(())
}

fn fill(union: &mut Value, payload: &Value) -> Result<()> {
	let Value::Item(union) = union else {
		bail!("not a union");
	};
	let default = union
		.block
		.statements
		.iter_mut()
		.find(|s| s.head().and_then(Item::head_name) == Some("default"))
		.context("no `default` arm")?;
	match &default.items[1..] {
		[] => default.items.push(payload.clone()),
		[own] if format!("{own:?}") == format!("{payload:?}") => {}
		_ => bail!("the `default` arm has another payload"),
	}
	Ok(())
}

fn rename(union: &mut Value, names: &[Ident]) -> Result<()> {
	let Value::Item(union) = union else {
		bail!("not a union");
	};
	for s in &mut union.block.statements {
		let Some(Value::Item(head)) = s.items.first_mut() else {
			continue;
		};
		if head.head_name() != Some("variant") {
			continue;
		}
		let tag = head.args.named_values().find(|(n, _)| n.as_str() == "match");
		let Some((_, Value::Int(tag))) = tag else {
			bail!("only arms of numbers get names");
		};
		let tag = *tag;
		let name = usize::try_from(tag).ok().and_then(|tag| names.get(tag));
		let name = name.with_context(|| format!("the arm {tag} has no name"))?;
		head.args = ItemArgs::builder()
			.arg(Value::new_simple_item(name.clone()))
			.named("match", Value::Int(tag))
			.build();
	}
	Ok(())
}

fn step(wrapper: &Value) -> Option<&'static str> {
	match wrapper.item().and_then(Item::head_name)? {
		"option" => Some("value"),
		"array" | "entityMetadataLoop" | "topBitSetTerminatedArray" | "terminated" => Some("items"),
		_ => None,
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
			(Some("field" | "virtual_field" | "variant"), Some(name)) => path.push(name),
			(Some("default"), None) => path.push("default".to_owned()),
			_ => continue,
		}
		if let Some((_, wrappers)) = s.items[1..].split_last() {
			for w in wrappers {
				path.extend(step(w).map(str::to_owned));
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

fn is_import(s: &Statement) -> bool {
	s.head().and_then(Item::head_name) == Some("import")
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

def(optvarint) => varint;
def(Slot) => union(Tag: varint) {
	variant(v0, match: 0);
	default => container { field(itemId) => varint; field(count) => varint; };
};
namespace(play) {
	namespace(toClient) {
		def(packet_cooldown) => container { field(item) => varint; field(shown) => optvarint; };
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
	"play::toClient::packet_cooldown/*",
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
	fn a_type_can_bring_its_definition() {
		let types = |def: &str| {
			let import = "import(\"specializer:generic\", assert);";
			let text = format!("{import} {def} type(GridSize) => [\"grid/width\", \"grid/height\"];");
			NamedTypes::parse(&text).unwrap()
		};
		let schema = "import(\"specializer:bytes\", varint);
			def(grid) => container { field(width) => varint; field(height) => varint; };";
		let given = types("def(GridSize) => assert(assertion: ./$value <= 10) => varint;");
		let apply = |types: &NamedTypes, text: &str| {
			let mut schema = ast::parse(text).unwrap();
			types.apply("1.13", &mut schema).map(|()| ast::format(&schema))
		};
		let once = apply(&given, schema).unwrap();
		insta::assert_snapshot!(once);
		assert_eq!(apply(&given, &once).unwrap(), once);
		let other = types("def(GridSize) => assert(assertion: ./$value <= 10) => u8;");
		let e = apply(&other, schema).unwrap_err();
		assert!(e.to_string().contains("not over varint"), "{e}");
	}

	#[test]
	fn a_virtual_field_casts_its_value() {
		let types = NamedTypes::parse(
			"import(\"specializer:generic\", assert);
			def(Few) => assert(assertion: ./$value <= 9) => varint;
			type(Few) => [\"slot/count\"];",
		)
		.unwrap();
		let mut schema = ast::parse(
			"def(slot) => container {
				virtual_field(count, value: varint(./items/@size)) => varint;
				field(items) => array(count: ../count) => u8;
			};",
		)
		.unwrap();
		types.apply("1.21", &mut schema).unwrap();
		let once = ast::format(&schema);
		insta::assert_snapshot!(once);
		types.apply("1.21", &mut schema).unwrap();
		assert_eq!(ast::format(&schema), once);
	}

	#[test]
	fn a_field_gets_another_type() {
		let types = NamedTypes::parse(
			r#"
import("specializer:minecraft_data", chunkColumn, chunkSections, palettedContainer);
def(Biome) { nominal; } => varint;
def(Section, until: "1.17") => container { field(states) => palettedContainer(bits: 14) => State; };
def(Section, from: "1.18") => container { field(states) => palettedContainer(bits: 15) => State; field(biome) => Biome; };
type(State) => ["packet_block/type"];
field("packet_chunk/data", until: "1.14") => chunkColumn(bits: 14) => State;
field("packet_chunk/data", from: "1.15") => chunkSections(Count: varint) => Section;
"#,
		)
		.unwrap();
		let apply = |version: &str, text: &str| {
			let mut schema = ast::parse(text).unwrap();
			types.apply(version, &mut schema).unwrap();
			ast::format(&schema)
		};
		let schema = |import: &str, data: &str| {
			format!(
				"{import} def(packet_block) => container {{ field(type) => varint; }};
				def(packet_chunk) => container {{ field(x) => i32; field(data) => {data}; }};"
			)
		};
		let imported = "import(\"specializer:minecraft_data\", entityMetadataLoop);";
		let out = [
			apply("1.14", &schema(imported, "buffer(Count: varint)")),
			apply("1.17", &schema("", "ByteArray")),
			apply("1.18", &schema(imported, "ByteArray")),
		];
		insta::assert_snapshot!(out.join("\n---\n"));
		for (version, once) in ["1.14", "1.17", "1.18"].into_iter().zip(&out) {
			assert_eq!(&apply(version, once), once);
		}
		assert_eq!(types.unused().count(), 0);
		let nested = NamedTypes::parse("def(Ids) => u16; field(\"a/x/value/items\") => Ids;").unwrap();
		let mut schema = ast::parse(
			"def(a) => container { field(x) => option => array(Count: u8) => u8; };",
		)
		.unwrap();
		for _ in 0..2 {
			nested.apply("1.9", &mut schema).unwrap();
			assert!(ast::format(&schema).contains("field(x) => option => array(Count: u8) => Ids;"));
		}
		let error = |text: &str| NamedTypes::parse(text).err().unwrap().to_string();
		assert!(error("def(A, until: \"1.9\") => u8; def(A, from: \"1.9\") => u16;").contains("two `def`s"));
		let two = NamedTypes::parse("field(\"a/x\") => u8; field(\"a/*\") => u16;").unwrap();
		let mut schema = ast::parse("def(a) => container { field(x) => i8; };").unwrap();
		let e = two.apply("1.9", &mut schema).unwrap_err();
		assert!(e.to_string().contains("a/x is given two types"), "{e}");
	}

	#[test]
	fn a_default_arm_gets_a_payload() {
		let types = NamedTypes::parse(
			"default(extension(type: varint(../$tag)), from: \"1.9\") => [\"item\", \"entry/value\"];",
		)
		.unwrap();
		let apply = |version: &str, text: &str| {
			let mut schema = ast::parse(text).unwrap();
			types.apply(version, &mut schema).map(|()| ast::format(&schema))
		};
		let old = "def(item) { argument(tag) => u8; } => union(tag: $tag) { variant(a, match: 0) => u8; default; };";
		let filled = apply("1.9", old).unwrap();
		insta::assert_snapshot!(filled);
		assert_eq!(apply("1.9", &filled).unwrap(), filled);
		assert!(!apply("1.8", old).unwrap().contains("extension"));
		assert_eq!(types.unused().collect::<Vec<_>>(), ["default: entry/value"]);
		let new = "def(entry) => container { field(value) => union(Tag: u8) { variant(a, match: 0); default; }; };";
		assert!(apply("1.20.5", new).unwrap().contains("default => extension("));
		let error = |text: &str| format!("{:#}", apply("1.9", text).unwrap_err());
		assert!(error(&old.replace("default;", "")).contains("no `default` arm"));
		assert!(error(&old.replace("default;", "default => u8;")).contains("another payload"));
		assert!(error("def(item) => u8;").contains("no `default` arm"));
	}

	#[test]
	fn arms_get_the_names_of_their_tags() {
		let schema = "def(item) { argument(kind) => u8; } => union(tag: ./$kind) {\n\tvariant(v1, match: 1) => i32;\n\n\tvariant(v0, match: 0) => i8;\n\n\tdefault;\n};\n";
		let schema = &ast::format(&ast::parse(schema).unwrap());
		let names = NamedTypes::parse("arms(\"item\", until: \"1.8\") => [byte, int, float];").unwrap();
		let named = |version: &str, text: &str| {
			let mut schema = ast::parse(text).unwrap();
			names.apply(version, &mut schema).map(|()| ast::format(&schema))
		};
		let out = named("1.8", schema).unwrap();
		assert_eq!(out, schema.replace("v1", "int").replace("v0", "byte"));
		assert_eq!(named("1.8", &out).unwrap(), out);
		assert_eq!(&named("1.9", schema).unwrap(), schema);
		let e = named("1.8", &schema.replace("match: 1", "match: 7")).unwrap_err();
		assert!(format!("{e:#}").contains("item: the arm 7 has no name"), "{e:#}");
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

	#[test]
	fn joins_packed_fields_and_plain_ids() {
		let types = NamedTypes::parse(
			r#"
def(LegacyBlock) => container { field(id) => u16; field(metadata) => u8; };
join(LegacyBlock, as: block, until: "1.12.2") => [
	(in: "play::packet_block_change", id: type / 16, metadata: type % 16),
];
join(ItemId, as: itemId, from: "1.13", until: "1.13.1") => [(in: "slot/default", value: i16($tag))];
type(ItemId, from: "1.13") => ["play::packet_cooldown/itemID"];
"#,
		)
		.unwrap();
		let text = format!(
			"{LEGACY}namespace(play) {{ def(packet_block_change) => container {{ field(type) => varint; }}; }};"
		);
		let apply = |version: &str, text: &str| {
			let mut schema = ast::parse(text).unwrap();
			types.apply(version, &mut schema).map(|()| ast::format(&schema))
		};
		let packed = apply("1.12.2", &text).unwrap();
		insta::assert_snapshot!(packed);
		assert_eq!(apply("1.12.2", &packed).unwrap(), packed);
		let flat = apply("1.13", &text).unwrap();
		insta::assert_snapshot!(flat);
		assert_eq!(apply("1.13", &flat).unwrap(), flat);
		let e = apply("1.13", &text.replace("field(itemID)", "field(item)")).unwrap_err();
		assert!(e.to_string().contains("gives its encoding"), "{e}");
		let half = JOINS.replace("id: itemID, damage: 0", "id: itemID / 16, damage: 0");
		let types = NamedTypes::parse(&half).unwrap();
		let e = types.apply("1.9", &mut ast::parse(LEGACY).unwrap()).unwrap_err();
		assert!(format!("{e:#}").contains("needs both"), "{e:#}");
	}
}
