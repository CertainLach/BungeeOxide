use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context as _, Result, bail, ensure};
use genco::prelude::*;
use pds2_core::ast::{self, Attributes, FieldRefSegment, Ident, Item, Value};
use pds2_core::definition::{
	Definition, DefinitionUse, ExtraFile, ExtraModule, LowerCtx, Lowered,
};
use pds2_core::generator::layout;
use pds2_core::generator::rust::DefinitionRustCtx;

use crate::metadata_keys::{Changes, MetadataKeys};
use crate::migrations::{Dir, IdRule, MigrationsData, RegistryRules};

const NONE: u16 = u16::MAX;
const FILE: &str = "registry";
const METADATA: &str = "metadata";
const ENTITIES: &str = "entity_type";

#[derive(Clone)]
pub struct RegistryData {
	name: String,
	entries: BTreeMap<u16, String>,
	shapes: BTreeMap<u16, Shape>,
	metadata: bool,
	sent: bool,
	data: bool,
	contents: BTreeMap<u16, Nbt>,
}

#[derive(Clone, Debug, PartialEq)]
enum Nbt {
	Byte(i8),
	Short(i16),
	Int(i32),
	Long(i64),
	Float(f32),
	Double(f64),
	String(String),
	Ints(Vec<i32>),
	List(Vec<Nbt>),
	Compound(Vec<(String, Nbt)>),
}

impl Nbt {
	fn parse(value: &Value) -> Result<Self> {
		let int = |v: &Value| match v {
			Value::Int(n) => Ok(*n),
			v => bail!("expected a number, got {}", ast::format_value(v)),
		};
		Ok(match value {
			Value::Int(_) => Self::Int(int(value)?.try_into()?),
			Value::Float(f) => Self::Float(f.0 as f32),
			Value::String { string, .. } => Self::String(string.clone()),
			Value::Record(fields) => Self::Compound(
				fields
					.iter()
					.map(|(k, v)| {
						let v = Self::parse(v).with_context(|| k.as_str().to_owned())?;
						Ok((k.as_str().to_owned(), v))
					})
					.collect::<Result<_>>()?,
			),
			Value::List(items) => {
				let items = items.iter().map(Self::parse).collect::<Result<Vec<_>>>()?;
				ensure!(
					items
						.windows(2)
						.all(|w| std::mem::discriminant(&w[0]) == std::mem::discriminant(&w[1])),
					"a list holds values of one type"
				);
				Self::List(items)
			}
			Value::Item(item) if item.block.is_empty() && item.name.path.is_empty() => {
				match (item.name.item.as_str(), item.args.positional()) {
					("true", []) => Self::Byte(1),
					("false", []) => Self::Byte(0),
					("i8", [v]) => Self::Byte(int(v)?.try_into()?),
					("i16", [v]) => Self::Short(int(v)?.try_into()?),
					("i64", [v]) => Self::Long(int(v)?.try_into()?),
					("f64", [Value::Float(f)]) => Self::Double(f.0),
					("f64", [v]) => Self::Double(int(v)? as f64),
					("ints", values) => Self::Ints(
						values
							.iter()
							.map(|v| Ok(int(v)?.try_into()?))
							.collect::<Result<_>>()?,
					),
					_ => bail!("expected a value, got {}", ast::format_value(value)),
				}
			}
			v => bail!("expected a value, got {}", ast::format_value(v)),
		})
	}

	fn tokens(&self, ty: &rust::Tokens) -> rust::Tokens {
		let nested = |items: Vec<rust::Tokens>| layout::array_at("&[", items, 2);
		match self {
			Self::Byte(n) => quote!($ty::Byte($(*n))),
			Self::Short(n) => quote!($ty::Short($(*n))),
			Self::Int(n) => quote!($ty::Int($(*n))),
			Self::Long(n) => quote!($ty::Long($(*n))),
			Self::Float(n) => quote!($ty::Float($(format!("{n:?}")))),
			Self::Double(n) => quote!($ty::Double($(format!("{n:?}")))),
			Self::String(s) => quote!($ty::String($(quoted(s)))),
			Self::Ints(items) => {
				let items = items.iter().map(|n| quote!($(*n))).collect();
				quote!($ty::Ints($(nested(items))))
			}
			Self::List(items) => {
				let items = items.iter().map(|v| v.tokens(ty)).collect();
				quote!($ty::List($(nested(items))))
			}
			Self::Compound(fields) => {
				let fields = fields
					.iter()
					.map(|(k, v)| quote!(($(quoted(k)), $(v.tokens(ty)))))
					.collect();
				quote!($ty::Compound($(nested(fields))))
			}
		}
	}
}

type Collected<'a> = Vec<(&'a [Ident], RegistryData)>;

fn collect<'a>(uses: &[&'a DefinitionUse]) -> Result<Collected<'a>> {
	let mut out: Collected = Vec::new();
	let mut lonely = BTreeSet::new();
	for u in uses.iter().filter(|u| u.data::<Changes>().is_err()) {
		let r: &RegistryData = u.data()?;
		let same = out
			.iter_mut()
			.find(|(ns, o)| **ns == *u.namespace && o.name == r.name);
		match same {
			None => {
				if r.data {
					lonely.insert((&u.namespace, &r.name));
				}
				out.push((&u.namespace, r.clone()));
			}
			Some((_, o)) => {
				let (list, contents) = match (o.sent || o.data, r.sent || r.data) {
					(false, true) => (&*o, r),
					(true, false) => (r, &*o),
					_ => bail!("registry {} is given twice in {:?}", r.name, u.namespace),
				};
				lonely.remove(&(&u.namespace, &r.name));
				let ids = index(list);
				let mut merged = list.clone();
				merged.sent = contents.sent;
				merged.data = contents.data;
				for (id, value) in &contents.contents {
					let name = &contents.entries[id];
					let id = ids
						.get(name.as_str())
						.with_context(|| format!("registry {}: {name} is not in its list", r.name))?;
					merged.contents.insert(*id, value.clone());
				}
				ensure!(
					merged.data || merged.contents.len() == merged.entries.len(),
					"registry {}: entries of its list have no contents",
					r.name
				);
				*o = merged;
			}
		}
	}
	if let Some((namespace, name)) = lonely.first() {
		bail!("registry {name} of {namespace:?} has data, but no list");
	}
	Ok(out)
}

type Properties = Vec<(String, Vec<String>)>;

#[derive(Clone, Default, PartialEq, Eq)]
struct Shape {
	properties: Properties,
	default: u16,
}

#[derive(Clone, Debug)]
pub struct EntryState {
	pub name: String,
	pub values: Vec<(String, String)>,
	pub metadata: Option<Value>,
}

impl EntryState {
	pub(crate) fn parse(value: &Value) -> Result<Self> {
		let Value::Item(item) = value else {
			return Ok(Self {
				name: entry_name(value)?,
				values: vec![],
				metadata: None,
			});
		};
		ensure!(
			item.block.is_empty() && item.name.path.is_empty() && item.args.positional().is_empty(),
			"expected a name with property values, got {value:?}"
		);
		Ok(Self {
			name: item.name.item.as_str().to_owned(),
			metadata: item
				.args
				.named_values()
				.find(|(k, _)| k.as_str() == METADATA)
				.map(|(_, v)| v.clone()),
			values: item
				.args
				.named_values()
				.filter(|(k, _)| k.as_str() != METADATA)
				.map(|(k, v)| Ok((k.as_str().to_owned(), property_value(v)?)))
				.collect::<Result<_>>()?,
		})
	}
}

impl std::fmt::Display for EntryState {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		f.write_str(&shown(&self.name))?;
		let metadata = self.metadata.iter().map(|m| format!("{METADATA}: {}", ast::format_value(m)));
		let values: Vec<String> = self
			.values
			.iter()
			.map(|(k, v)| format!("{k}: {v}"))
			.chain(metadata)
			.collect();
		if values.is_empty() {
			return Ok(());
		}
		write!(f, "({})", values.join(", "))
	}
}

pub(crate) fn metadata_ranges(value: &Value) -> Result<Vec<(u16, u16)>> {
	let one = |v: &Value| match v {
		Value::Int(n) => u16::try_from(*n).with_context(|| format!("metadata {n}")),
		v => bail!("expected a number, a range or a list of them, got {v:?}"),
	};
	match value {
		Value::List(items) => {
			let ranges = items.iter().map(metadata_ranges).collect::<Result<Vec<_>>>()?;
			Ok(ranges.concat())
		}
		Value::Concat(ends) => {
			let [from, to] = ends.as_slice() else {
				bail!("a range has two ends");
			};
			let (from, to) = (one(from)?, one(to)?);
			ensure!(from <= to, "the range {from}..{to} is empty");
			Ok(vec![(from, to)])
		}
		v => one(v).map(|n| vec![(n, n)]),
	}
}

fn metadata_value(value: &Value) -> Result<rust::Tokens> {
	Ok(match value {
		Value::Int(n) => {
			let n = u16::try_from(*n).with_context(|| format!("metadata {n}"))?;
			quote!($n)
		}
		Value::FieldRef(r)
			if r.up == 0
				&& matches!(r.path.0.as_slice(), [FieldRefSegment::Down { to, .. }] if to.as_str() == METADATA) =>
		{
			quote!(metadata)
		}
		Value::Binary(op, a, b) if !op.is_comparison() && !op.is_logical() => {
			let side = |v: &Value| -> Result<rust::Tokens> {
				let tokens = metadata_value(v)?;
				Ok(match v {
					Value::Binary(..) => quote!(($tokens)),
					_ => tokens,
				})
			};
			quote!($(side(a)?) $(op.symbol()) $(side(b)?))
		}
		v => bail!(
			"expected numbers and `./{METADATA}`, got {}",
			ast::format_value(v)
		),
	})
}

pub(crate) fn property_value(value: &Value) -> Result<String> {
	match value {
		Value::Int(n) => Ok(n.to_string()),
		v => entry_name(v),
	}
}

impl Shape {
	fn parse(item: &Item) -> Result<Self> {
		let mut properties = Properties::new();
		let mut defaults = &[][..];
		for (name, value) in item.args.named_values() {
			match value {
				Value::List(values) if name.as_str() != "default" => {
					let values: Vec<String> =
						values.iter().map(property_value).collect::<Result<_>>()?;
					ensure!(!values.is_empty(), "{name} has no values");
					properties.push((name.as_str().to_owned(), values));
				}
				Value::Record(values) if name.as_str() == "default" => defaults = values,
				v => bail!("{name}: expected a list of values, got {v:?}"),
			}
		}
		let defaults = defaults
			.iter()
			.map(|(k, v)| Ok((k.as_str().to_owned(), property_value(v)?)))
			.collect::<Result<Vec<_>>>()?;
		let shape = Self {
			properties,
			default: 0,
		};
		ensure!(shape.states() < NONE.into(), "too many states");
		for (k, v) in &defaults {
			ensure!(shape.has(k, v), "default: there is no {k}: {v}");
		}
		let default = shape.state(&defaults);
		Ok(Self { default, ..shape })
	}

	fn states(&self) -> usize {
		self.properties.iter().map(|(_, v)| v.len()).product()
	}

	fn has(&self, property: &str, value: &str) -> bool {
		self.properties
			.iter()
			.any(|(p, values)| p == property && values.iter().any(|v| v == value))
	}

	fn values(&self, mut state: u16) -> Vec<(String, String)> {
		let mut out = Vec::new();
		for (name, values) in self.properties.iter().rev() {
			let len = values.len() as u16;
			out.push((name.clone(), values[usize::from(state % len)].clone()));
			state /= len;
		}
		out.reverse();
		out
	}

	fn state(&self, given: &[(String, String)]) -> u16 {
		let defaults = self.values(self.default);
		self.properties
			.iter()
			.zip(&defaults)
			.fold(0, |state, ((name, values), (_, default))| {
				let at = |value: &str| values.iter().position(|v| v == value);
				let value = given
					.iter()
					.rev()
					.find(|(k, _)| k == name)
					.and_then(|(_, v)| at(v))
					.or_else(|| at(default))
					.expect("the default is one of the values");
				state * values.len() as u16 + value as u16
			})
	}
}

pub struct Registries;

pub(crate) fn entry_name(value: &Value) -> Result<String> {
	match value {
		Value::String { string, .. } => Ok(string.clone()),
		Value::Item(i) if i.args.is_empty() && i.block.is_empty() && i.name.path.is_empty() => {
			Ok(i.name.item.as_str().to_owned())
		}
		v => bail!("expected a name, got {v:?}"),
	}
}

impl RegistryData {
	fn parse(name: String, metadata: bool, values: &[Value]) -> Result<Self> {
		let mut entries = BTreeMap::new();
		let mut shapes = BTreeMap::new();
		let mut seen = BTreeSet::new();
		let mut next = 0u16;
		for value in values {
			if let Value::Int(id) = value {
				let id = u16::try_from(*id).with_context(|| format!("id {id}"))?;
				ensure!(id < NONE, "id {id} is out of range");
				next = id;
				continue;
			}
			let entry = match value {
				Value::Item(item) if !item.args.is_empty() => {
					let name = item.name.item.as_str();
					ensure!(
						item.block.is_empty()
							&& item.name.path.is_empty()
							&& item.args.positional().is_empty(),
						"{name}: expected properties, got {value:?}"
					);
					shapes.insert(next, Shape::parse(item).with_context(|| name.to_owned())?);
					name.to_owned()
				}
				v => entry_name(v)?,
			};
			ensure!(seen.insert(entry.clone()), "{entry} is listed twice");
			ensure!(next < NONE, "{entry}: too many entries");
			if let Some(other) = entries.insert(next, entry.clone()) {
				bail!("{other} and {entry} both have id {next}");
			}
			next += 1;
		}
		let out = Self {
			name,
			entries,
			shapes,
			metadata,
			sent: false,
			data: false,
			contents: BTreeMap::new(),
		};
		ensure!(
			!metadata || out.shapes.is_empty(),
			"entries have metadata or properties, not both"
		);
		ensure!(out.states().last().is_none_or(|(_, first, shape)| first + shape.states() < NONE.into()), "too many states");
		Ok(out)
	}

	fn with_contents(name: String, data: bool, fields: &[(Ident, Value)]) -> Result<Self> {
		ensure!(fields.len() < NONE.into(), "too many entries");
		let mut out = Self {
			name,
			entries: BTreeMap::new(),
			shapes: BTreeMap::new(),
			metadata: false,
			sent: !data,
			data,
			contents: BTreeMap::new(),
		};
		for ((name, value), id) in fields.iter().zip(0..) {
			let value = Nbt::parse(value).with_context(|| name.as_str().to_owned())?;
			out.entries.insert(id, name.as_str().to_owned());
			out.contents.insert(id, value);
		}
		Ok(out)
	}

	fn shape(&self, id: u16) -> &Shape {
		static PLAIN: Shape = Shape {
			properties: Vec::new(),
			default: 0,
		};
		self.shapes.get(&id).unwrap_or(&PLAIN)
	}

	fn states(&self) -> impl Iterator<Item = (u16, usize, &Shape)> {
		self.entries.keys().scan(0, |first, id| {
			let shape = self.shape(*id);
			let at = *first;
			*first += shape.states();
			Some((*id, at, shape))
		})
	}
}

impl Definition for Registries {
	fn lower(
		&self,
		attributes: Attributes,
		item: Item,
		chain: Vec<Value>,
		ctx: &LowerCtx,
	) -> Result<Lowered> {
		ensure!(attributes.is_empty(), "a registry takes no attributes");
		ensure!(
			ctx.namespace.len() == 1,
			"a registry stands at the top of a package"
		);
		let [name] = item.args.positional() else {
			bail!("a registry needs a name");
		};
		let name = entry_name(name)?;
		let (mut metadata, mut data, mut keys) = (false, false, false);
		for (key, value) in item.args.named_values() {
			let flag = match key.as_str() {
				METADATA => &mut metadata,
				"data" => &mut data,
				"keys" => &mut keys,
				k => bail!("registry {name}: unknown argument `{k}`, expected {METADATA}, data or keys"),
			};
			*flag = entry_name(value)? == "true";
		}
		ensure!(item.block.is_empty(), "registry {name} has no block");
		if keys {
			ensure!(name == ENTITIES, "only {ENTITIES} has metadata keys, not {name}");
			let [Value::Record(fields)] = chain.as_slice() else {
				bail!("metadata keys need `=> (entity: (extends: parent, key: type, ...), ...)`");
			};
			return Ok(Lowered {
				statements: vec![],
				data: Box::new(Changes::parse(fields)?),
				paths: Vec::new(),
			});
		}
		let data = match chain.as_slice() {
			[Value::List(values)] if !data => RegistryData::parse(name.clone(), metadata, values),
			[Value::Record(fields)] if !metadata => {
				RegistryData::with_contents(name.clone(), data, fields)
			}
			_ => bail!("registry {name} needs `=> [entry, ...]` or `=> (entry: contents, ...)`"),
		}
		.with_context(|| name)?;
		Ok(Lowered {
			statements: vec![],
			data: Box::new(data),
			paths: Vec::new(),
		})
	}

	fn generate_rust(
		&self,
		uses: &[&DefinitionUse],
		ctx: &DefinitionRustCtx,
	) -> Result<Vec<ExtraModule>> {
		let uses = collect(uses)?;
		let names = Names::of(&uses)?;
		let shapes = Shapes::of(&uses);
		let mut root = vec![names.module()?, shapes.module()];
		if uses.iter().any(|(_, r)| r.sent || r.data) {
			root.push(nbt_module());
		}
		let mut out = vec![module(vec![], layout::paragraphs(root))];
		let mut packages: BTreeMap<&[Ident], Vec<&RegistryData>> = BTreeMap::new();
		for (namespace, r) in &uses {
			packages.entry(namespace).or_default().push(r);
		}
		for (package, registries) in packages {
			let mut statics = Vec::new();
			if registries.iter().any(|r| r.sent || r.data) {
				let nbt = ctx.item_in(package, &[], &format!("{FILE}::Nbt"))?;
				statics.push(quote!(use $nbt;));
			}
			for r in registries {
				let first = uses
					.iter()
					.find(|(_, o)| {
						o.name == r.name && o.entries == r.entries && o.shapes == r.shapes
					})
					.map(|(namespace, _)| *namespace)
					.expect("it is among them");
				let ident = constant(&r.name);
				if r.sent || r.data {
					let nbt = quote!(Nbt);
					let mut entries = Vec::new();
					for (id, value) in &r.contents {
						let entry = &r.entries[id];
						let first = uses
							.iter()
							.find(|(_, o)| {
								o.name == r.name
									&& o.contents
										.iter()
										.any(|(i, v)| v == value && o.entries[i] == *entry)
							})
							.map(|(namespace, _)| *namespace)
							.expect("it is among them");
						let own = format!("{ident}_{}", constant(entry));
						if first == package {
							statics.push(quote!(pub static $(&own): $(&nbt) = $(value.tokens(&nbt));));
						}
						let path = match first == package {
							true => quote!($own),
							false => ctx.item_in(package, first, &format!("{FILE}::{own}"))?,
						};
						entries.push(quote!(($(*id), &$path)));
					}
					statics.push(quote! {
						pub static $(&ident)_$(if r.sent { CONTENTS } else { DATA }): &[(u16, &$nbt)] = $(layout::array_at("&[", entries, 1));
					});
				}
				let states = format!("{ident}_STATES");
				if !r.shapes.is_empty() {
					statics.push(match first == package {
						true => shapes.table(r, &states, |item| {
							ctx.item_in(package, &[], &format!("{FILE}::{item}"))
						})?,
						false => {
							let path = ctx.item_in(package, first, &format!("{FILE}::{states}"))?;
							quote!(pub use $path;)
						}
					});
				}
				statics.push(match first == package {
					true => {
						let ty = ctx.item_in(package, &[], &format!("{FILE}::Registry"))?;
						names.table(r, &ident, &ty)
					}
					false => {
						let path = ctx.item_in(package, first, &format!("{FILE}::{ident}"))?;
						quote!(pub use $path;)
					}
				});
			}
			out.push(module(package.to_vec(), layout::paragraphs(statics)));
		}
		Ok(out)
	}
}

fn module(namespace: Vec<Ident>, tokens: rust::Tokens) -> ExtraModule {
	ExtraModule {
		namespace,
		tokens,
		file: Some(ExtraFile {
			name: FILE.to_owned(),
			declaration: quote!(
				pub mod $FILE;
			),
		}),
	}
}

fn constant(name: &str) -> String {
	name.replace(|c: char| !c.is_ascii_alphanumeric(), "_")
		.to_uppercase()
}

pub(crate) fn variant(name: &str) -> String {
	name.split(|c: char| !c.is_ascii_alphanumeric())
		.filter(|w| !w.is_empty())
		.map(|w| w[..1].to_uppercase() + &w[1..])
		.collect()
}

struct Names<'a>(BTreeMap<&'a str, u16>);

impl<'a> Names<'a> {
	fn of(uses: &'a Collected) -> Result<Self> {
		let mut names = BTreeSet::new();
		for (_, r) in uses {
			names.extend(r.entries.values().map(String::as_str));
		}
		ensure!(names.len() < usize::from(NONE), "too many registry entries");
		Ok(Self(names.into_iter().zip(0..).collect()))
	}

	fn table(&self, r: &RegistryData, ident: &str, ty: &rust::Tokens) -> rust::Tokens {
		let len = r.entries.last_key_value().map_or(0, |(id, _)| id + 1);
		let names = (0..len).map(|id| r.entries.get(&id).map_or(NONE, |n| self.0[n.as_str()]));
		let mut ids: Vec<(u16, u16)> = r
			.entries
			.iter()
			.map(|(id, n)| (self.0[n.as_str()], *id))
			.collect();
		ids.sort_unstable();
		quote! {
			pub static $ident: $ty = $ty {
				names: $(numbers(names)),
				ids: $(numbers(ids.into_iter().map(|(_, id)| id))),
			};
		}
	}

	fn module(&self) -> Result<rust::Tokens> {
		let names: Vec<&str> = self.0.keys().copied().collect();
		ensure!(!names.is_empty(), "registries have no entries");
		let hash = phf_generator::generate_hash(&names);
		let list = |items: Vec<rust::Tokens>| layout::array_at("&[", items, 1);
		let disps = list(
			hash.disps
				.iter()
				.map(|(a, b)| quote!(($(*a), $(*b))))
				.collect(),
		);
		let entries = list(
			hash.map
				.iter()
				.map(|i| quote!(($(quoted(names[*i])), $(*i))))
				.collect(),
		);
		let all = list(names.iter().map(|n| quote!($(quoted(*n)))).collect());
		Ok(quote! {
			static NAMES: &[&str] = $all;

			static INDEX: ::phf::Map<&str, u16> = ::phf::Map {
				key: $(hash.key),
				disps: $disps,
				entries: $entries,
			};

			#[derive(Debug, PartialEq, Eq)]
			pub struct Registry {
				pub names: &'static [u16],
				pub ids: &'static [u16],
			}

			impl Registry {
				pub fn name(&self, id: u32) -> Option<&'static str> {
					let name = *self.names.get(usize::try_from(id).ok()?)?;
					NAMES.get(usize::from(name)).copied()
				}

				pub fn id(&self, name: &str) -> Option<u32> {
					let name = *INDEX.get(name)?;
					let at = self
						.ids
						.binary_search_by_key(&name, |id| self.names[usize::from(*id)])
						.ok()?;
					Some(self.ids[at].into())
				}

				pub fn len(&self) -> usize {
					self.ids.len()
				}

				pub fn is_empty(&self) -> bool {
					self.ids.is_empty()
				}

				pub fn iter(&self) -> impl Iterator<Item = (u32, &'static str)> {
					(0..)
						.zip(self.names)
						.filter_map(|(id, name)| Some((id, *NAMES.get(usize::from(*name))?)))
				}
			}
		})
	}
}

struct Shapes<'a>(BTreeMap<(&'a str, &'a [String]), usize>);

impl<'a> Shapes<'a> {
	fn of(uses: &'a Collected) -> Self {
		let mut out = BTreeMap::new();
		for (_, r) in uses {
			for (name, values) in r.shapes.values().flat_map(|s| &s.properties) {
				let next = out.len();
				out.entry((name.as_str(), values.as_slice())).or_insert(next);
			}
		}
		Self(out)
	}

	fn module(&self) -> rust::Tokens {
		if self.0.is_empty() {
			return quote!();
		}
		let properties = self.0.iter().map(|((name, values), i)| {
			let values = values.iter().map(|v| quote!($(quoted(v)))).collect();
			quote! {
				pub const PROPERTY_$(*i): Property = Property {
					name: $(quoted(*name)),
					values: $(layout::array_at("&[", values, 2)),
				};
			}
		});
		quote! {
			#[derive(Debug, Clone, Copy, PartialEq, Eq)]
			pub struct Property {
				pub name: &'static str,
				pub values: &'static [&'static str],
			}

			#[derive(Debug, PartialEq, Eq)]
			pub struct EntryStates {
				pub first: u16,
				pub default: u16,
				pub properties: &'static [Property],
			}

			#[derive(Debug, PartialEq, Eq)]
			pub struct States {
				pub entries: &'static [EntryStates],
			}

			impl EntryStates {
				pub fn count(&self) -> u32 {
					self.properties.iter().map(|p| p.values.len() as u32).product()
				}

				pub fn values(&self, state: u32) -> impl Iterator<Item = (&'static str, &'static str)> + use<> {
					let mut size = self.count();
					let state = state - u32::from(self.first);
					self.properties
						.iter()
						.map(move |p| {
							let len = p.values.len() as u32;
							size /= len;
							(p.name, p.values[(state / size % len) as usize])
						})
				}

				pub fn state(&self, values: &[(&str, &str)]) -> u32 {
					let index = self.values(self.default.into()).zip(self.properties).fold(
						0,
						|index, ((name, default), property)| {
							let at = |value: &str| property.values.iter().position(|v| *v == value);
							let value = values
								.iter()
								.find(|(k, _)| *k == name)
								.and_then(|(_, v)| at(v))
								.or_else(|| at(default))
								.unwrap_or(0);
							index * property.values.len() as u32 + value as u32
						},
					);
					u32::from(self.first) + index
				}
			}

			impl States {
				pub fn len(&self) -> u32 {
					self.entries.last().map_or(0, |e| u32::from(e.first) + e.count())
				}

				pub fn is_empty(&self) -> bool {
					self.entries.is_empty()
				}

				pub fn entry(&self, id: u32) -> Option<&'static EntryStates> {
					self.entries.get(usize::try_from(id).ok()?)
				}

				pub fn owner(&self, state: u32) -> Option<u32> {
					if state >= self.len() {
						return None;
					}
					let after = self.entries.partition_point(|e| u32::from(e.first) <= state);
					Some(after as u32 - 1)
				}
			}

			$(for p in properties join($['\n']) => $p)
		}
	}

	fn table(
		&self,
		r: &RegistryData,
		ident: &str,
		item: impl Fn(&str) -> Result<rust::Tokens>,
	) -> Result<rust::Tokens> {
		ensure!(
			r.entries.keys().copied().eq(0..r.entries.len() as u16),
			"registry {}: a registry with states has no gaps",
			r.name
		);
		let entry = item("EntryStates")?;
		let entries = r
			.states()
			.map(|(_, first, shape)| {
				let properties = shape
					.properties
					.iter()
					.map(|(n, v)| item(&format!("PROPERTY_{}", self.0[&(n.as_str(), v.as_slice())])))
					.collect::<Result<Vec<_>>>()?;
				let default = first + usize::from(shape.default);
				Ok(quote!($(&entry) {
					first: $first,
					default: $default,
					properties: $(layout::array_at("&[", properties, 3)),
				}))
			})
			.collect::<Result<Vec<_>>>()?;
		let ty = item("States")?;
		Ok(quote! {
			pub static $ident: $(&ty) = $(&ty) {
				entries: $(layout::array_at("&[", entries, 2)),
			};
		})
	}
}

fn nbt_module() -> rust::Tokens {
	quote! {
		#[derive(Debug, Clone, Copy, PartialEq)]
		pub enum Nbt {
			Byte(i8),
			Short(i16),
			Int(i32),
			Long(i64),
			Float(f32),
			Double(f64),
			String(&'static str),
			Ints(&'static [i32]),
			List(&'static [Nbt]),
			Compound(&'static [(&'static str, Nbt)]),
		}
	}
}

fn identity(table: &[u16], known: impl Fn(u16) -> bool) -> bool {
	table.iter().zip(0..).all(|(to, id)| *to == id || !known(id))
}

fn runs(table: &[u16]) -> rust::Tokens {
	let mut out: Vec<(u16, u16)> = Vec::new();
	for (to, id) in table.iter().zip(0..) {
		let same = out.last().is_some_and(|(start, target)| match *target {
			NONE => *to == NONE,
			target => *to != NONE && target.checked_add(id - start) == Some(*to),
		});
		if !same {
			out.push((id, *to));
		}
	}
	let items = out.into_iter().map(|(a, b)| quote!(($a, $b))).collect();
	layout::array_at("&[", items, 1)
}

fn numbers(items: impl Iterator<Item = u16>) -> rust::Tokens {
	layout::array_at("&[", items.map(|n| quote!($n)).collect(), 2)
}

struct Tables {
	ids: Vec<u16>,
	states: Vec<u16>,
	metadata: Vec<rust::Tokens>,
}

struct Side<'a> {
	dir: Dir,
	from: &'a RegistryData,
	to: &'a RegistryData,
	renamed: BTreeMap<&'a str, &'a str>,
	given: &'a BTreeMap<String, Option<EntryState>>,
	kind: &'static str,
}

fn compare(
	old: &RegistryData,
	new: &RegistryData,
	rules: &RegistryRules,
	problems: &mut Vec<String>,
) -> [Tables; 2] {
	let at = &old.name;
	let (old_names, new_names) = (index(old), index(new));
	for (kind, name, from, other) in rules
		.added
		.keys()
		.map(|n| ("added", n, &new_names, &old_names))
		.chain(rules.removed.keys().map(|n| ("removed", n, &old_names, &new_names)))
		.chain(rules.renamed.keys().map(|n| ("renamed", n, &old_names, &new_names)))
	{
		if !from.contains_key(name.as_str()) {
			problems.push(format!("registry({at})/{kind}({name}): there is no {name}"));
		} else if kind != "renamed" && other.contains_key(name.as_str()) {
			problems.push(format!(
				"registry({at})/{kind}({name}): {name} is in both versions"
			));
		}
	}
	let renamed = rules.renamed.iter().map(|(a, b)| (a.as_str(), b.as_str()));
	let up = Side {
		dir: Dir::Up,
		from: old,
		to: new,
		renamed: renamed.clone().collect(),
		given: &rules.removed,
		kind: "removed",
	};
	let down = Side {
		dir: Dir::Down,
		from: new,
		to: old,
		renamed: renamed.map(|(a, b)| (b, a)).collect(),
		given: &rules.added,
		kind: "added",
	};
	[up, down].map(|s| s.tables(rules, problems))
}

fn index(r: &RegistryData) -> BTreeMap<&str, u16> {
	r.entries.iter().map(|(id, n)| (n.as_str(), *id)).collect()
}

impl Side<'_> {
	fn target(&self, name: &str, known: &BTreeMap<&str, u16>) -> Result<Option<EntryState>, String> {
		let plain = |name: &str| EntryState {
			name: name.to_owned(),
			values: vec![],
			metadata: None,
		};
		match (self.renamed.get(name), self.given.get(name)) {
			(Some(_), Some(_)) => Err(format!("{name} is both renamed and {}", self.kind)),
			(Some(to), None) => Ok(Some(plain(to))),
			(None, Some(to)) => Ok(to.clone()),
			(None, None) if known.contains_key(name) => Ok(Some(plain(name))),
			(None, None) => Err(format!(
				"add `{}({}, {}: ...);`",
				self.kind,
				shown(name),
				self.dir.name()
			)),
		}
	}

	fn tables(&self, rules: &RegistryRules, problems: &mut Vec<String>) -> Tables {
		let at = format!("registry({})", self.from.name);
		let dir = self.dir;
		let mut report = |p: String| {
			let p = format!("{at}: {p}");
			if !problems.contains(&p) {
				problems.push(p);
			}
		};
		let known = index(self.to);
		let firsts: BTreeMap<u16, usize> =
			self.to.states().map(|(id, first, _)| (id, first)).collect();
		let len = self.from.entries.last_key_value().map_or(0, |(id, _)| id + 1);
		let mut ids = vec![NONE; len.into()];
		let mut states = Vec::new();
		let mut used_states = BTreeSet::new();
		let mut used_values = BTreeSet::new();
		let mut find = |name: &str, to: &EntryState, report: &mut dyn FnMut(String)| {
			let id = known.get(to.name.as_str()).copied();
			if id.is_none() {
				report(format!(
					"{}, {}: there is no {} to use instead",
					shown(name),
					dir.name(),
					shown(&to.name)
				));
			}
			id
		};
		for (id, _, shape) in self.from.states() {
			let name = self.from.entries[&id].as_str();
			let target = match self.target(name, &known) {
				Ok(target) => target,
				Err(problem) => {
					report(problem);
					continue;
				}
			};
			let target_id = target.as_ref().and_then(|t| find(name, t, &mut report));
			if let Some(to) = target_id {
				ids[usize::from(id)] = to;
			}
			let same = target
				.as_ref()
				.is_some_and(|t| t.name == name || self.renamed.contains_key(name));
			for state in 0..shape.states() as u16 {
				let values = shape.values(state);
				let special = rules.states.iter().position(|(d, from, _)| {
					*d == dir && from.name == name && from.values.iter().all(|v| values.contains(v))
				});
				let (to, to_id) = match special {
					Some(i) => {
						used_states.insert(i);
						let to = &rules.states[i].2;
						(Some(to), find(name, to, &mut report))
					}
					None => (target.as_ref(), target_id),
				};
				let (Some(to), Some(to_id)) = (to, to_id) else {
					states.push(NONE);
					continue;
				};
				let shape = self.to.shape(to_id);
				let mut given = Vec::new();
				for (property, value) in values {
					if shape.has(&property, &value) {
						given.push((property, value));
						continue;
					}
					if !shape.properties.iter().any(|(p, _)| *p == property) {
						continue;
					}
					let key = (dir, property);
					let mapped = rules
						.values
						.get(&key)
						.and_then(|m| m.iter().find(|(from, _)| *from == value));
					if let Some((_, to)) = mapped.filter(|(_, to)| shape.has(&key.1, to)) {
						given.push((key.1.clone(), to.clone()));
						used_values.insert(key);
					} else if same && special.is_none() {
						let name = shown(name);
						let rule = match value.parse::<u64>() {
							Ok(_) => format!("converted({name}({}: {value}), {}: ...);", key.1, dir.name()),
							Err(_) => format!("converted({}, {}: ({value}: ...));", key.1, dir.name()),
						};
						report(format!("{name}: {} has no {value}, add `{rule}`", key.1));
					}
				}
				for (property, value) in &to.values {
					if !shape.has(property, value) {
						report(format!("{} has no {property}: {value}", shown(&to.name)));
					}
				}
				given.extend(to.values.iter().cloned());
				states.push(firsts[&to_id] as u16 + shape.state(&given));
			}
		}
		for (i, (d, from, _)) in rules.states.iter().enumerate() {
			if *d == dir && !used_states.contains(&i) {
				report(format!("converted({from}, {}) matches no state", dir.name()));
			}
		}
		for key in rules.values.keys() {
			if key.0 == dir && !used_values.contains(key) {
				report(format!("converted({}, {}) is not needed", key.1, dir.name()));
			}
		}
		let metadata = self.metadata(rules, &known, &mut report);
		Tables {
			ids,
			states,
			metadata,
		}
	}
}

impl Side<'_> {
	fn metadata(
		&self,
		rules: &RegistryRules,
		known: &BTreeMap<&str, u16>,
		report: &mut dyn FnMut(String),
	) -> Vec<rust::Tokens> {
		let from = index(self.from);
		let mut arms = Vec::new();
		let variants = rules
			.variants
			.iter()
			.filter(|v| v.dir == self.dir)
			.map(|v| (&v.name, Some(&v.metadata), &v.to));
		for (name, ranges, to) in variants.chain(self.given.iter().map(|(n, to)| (n, None, to))) {
			let plain = ranges.is_none() && to.as_ref().is_none_or(|t| t.metadata.is_none());
			if !self.from.metadata {
				if !plain {
					report(format!("{}: the entries have no metadata", shown(name)));
				}
				continue;
			}
			let Some(id) = from.get(name.as_str()) else {
				if ranges.is_some() {
					report(format!("{}({}): there is no such entry", self.kind, shown(name)));
				}
				continue;
			};
			let ranges = match ranges {
				Some(ranges) => {
					let ranges: Vec<rust::Tokens> = ranges
						.iter()
						.map(|(a, b)| if a == b { quote!($(*a)) } else { quote!($(*a)..=$(*b)) })
						.collect();
					quote!($(for r in ranges join ( | ) => $r))
				}
				None => quote!(_),
			};
			let value = match to {
				None => quote!(None),
				Some(to) => {
					let Some(to_id) = known.get(to.name.as_str()) else {
						report(format!(
							"{}: there is no {} to use instead",
							self.dir.name(),
							to.name
						));
						continue;
					};
					let value = to.metadata.as_ref().map_or(Ok(quote!(0)), metadata_value);
					match value {
						Ok(value) => quote!(Some(($(*to_id), $value))),
						Err(e) => {
							report(format!("{}({}): {e:#}", self.kind, shown(name)));
							continue;
						}
					}
				}
			};
			arms.push(quote!(($(*id), $ranges) => $value,));
		}
		arms
	}
}

fn flatten(
	old: &RegistryData,
	new: &RegistryData,
	rules: &RegistryRules,
	problems: &mut Vec<String>,
) -> (Vec<rust::Tokens>, Vec<rust::Tokens>) {
	let at = format!("registry({})", old.name);
	let (from, to) = (index(old), index(new));
	let firsts: BTreeMap<u16, usize> = new.states().map(|(id, first, _)| (id, first)).collect();
	let mut pairs = Vec::new();
	let (mut left, mut reached) = (BTreeSet::new(), BTreeSet::new());
	for (name, ranges, target) in &rules.flattened {
		let (Some(id), Some(target_id)) = (from.get(name.as_str()), to.get(target.name.as_str())) else {
			let missing = match from.contains_key(name.as_str()) {
				true => &target.name,
				false => name,
			};
			problems.push(format!("{at}/renamed({name}): there is no {missing}"));
			continue;
		};
		left.insert(name.as_str());
		reached.insert(target.name.as_str());
		let shape = new.shape(*target_id);
		for (property, value) in &target.values {
			if !shape.has(property, value) {
				problems.push(format!("{at}: {target} has no {property}: {value}"));
			}
		}
		let value = match new.shapes.is_empty() {
			true => *target_id,
			false => firsts[target_id] as u16 + shape.state(&target.values),
		};
		for (first, last) in ranges {
			pairs.extend((*first..=*last).map(|m| (*id, m, value)));
		}
	}
	for name in from.keys().filter(|n| !left.contains(*n)) {
		if !rules.removed.contains_key(*name) {
			problems.push(format!(
				"{at}: add `renamed({}(metadata: ...), to: ...);` or `removed`",
				shown(name)
			));
		}
	}
	let mut substitutes = Vec::new();
	for (name, id) in to.iter().filter(|(n, _)| !reached.contains(*n)) {
		match rules.added.get(*name) {
			None => problems.push(format!("{at}: add `added({}, down: ...);`", shown(name))),
			Some(None) => {}
			Some(Some(other)) => match to.get(other.name.as_str()) {
				Some(other) => substitutes.push(quote!(($(*id), $(*other)))),
				None => problems.push(format!(
					"{at}/added({name}): there is no {} in the newer version",
					other.name
				)),
			},
		}
	}
	for name in rules.added.keys() {
		if reached.contains(name.as_str()) || !to.contains_key(name.as_str()) {
			problems.push(format!("{at}/added({name}) is not needed"));
		}
	}
	pairs.sort_unstable();
	if let Some(w) = pairs.windows(2).find(|w| (w[0].0, w[0].1) == (w[1].0, w[1].1)) {
		problems.push(format!("{at}: {}:{} is renamed twice", old.entries[&w[0].0], w[0].1));
	}
	let pairs = pairs.into_iter().map(|(id, m, to)| quote!(($id, $m, $to)));
	(pairs.collect(), substitutes)
}

pub(crate) fn shown(name: &str) -> String {
	let plain = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
		&& name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
	if plain {
		name.to_owned()
	} else {
		format!("{name:?}")
	}
}

fn metadata_problems(
	data: &MigrationsData,
	definitions: &[&DefinitionUse],
	lists: &[BTreeMap<&str, &RegistryData>],
) -> Result<Vec<String>> {
	let mut keys = MetadataKeys::default();
	let mut problems = Vec::new();
	for (version, lists) in data.versions.iter().zip(lists) {
		let given = definitions
			.iter()
			.filter(|u| u.namespace.iter().map(Ident::as_str).eq([version.package.as_str()]))
			.filter_map(|u| u.data::<Changes>().ok());
		for changes in given {
			keys.update(changes);
		}
		let lists = || [ENTITIES, "object"].iter().filter_map(|l| lists.get(l));
		let named = |facts: &Nbt| {
			matches!(facts, Nbt::Compound(facts) if facts.iter().any(|(k, _)| k == METADATA))
		};
		if keys.names().next().is_none() || lists().any(|l| l.contents.values().any(named)) {
			continue;
		}
		let listed = lists().flat_map(|l| l.entries.values()).map(String::as_str);
		let names: BTreeSet<&str> = listed.chain(keys.names()).collect();
		for name in names {
			if let Err(e) = keys.of(name) {
				problems.push(format!("{}: {e:#}", version.name));
			}
		}
	}
	Ok(problems)
}

fn by_version<'a>(
	data: &MigrationsData,
	uses: &'a Collected,
) -> Vec<BTreeMap<&'a str, &'a RegistryData>> {
	let of = |package: &str| {
		uses.iter()
			.filter(|(ns, _)| ns.iter().map(Ident::as_str).eq([package]))
			.map(|(_, r)| (r.name.as_str(), r))
			.collect()
	};
	data.versions.iter().map(|v| of(&v.package)).collect()
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub(crate) enum Ids {
	Same,
	Renumbered,
	Metadata,
	Flattened,
}

pub(crate) struct IdLists {
	versions: Vec<BTreeMap<String, RegistryData>>,
	kept: RefCell<BTreeMap<(usize, String), [Kept; 2]>>,
}

#[derive(Clone, Copy)]
struct Kept {
	ids: bool,
	states: bool,
}

impl IdLists {
	pub(crate) fn new(data: &MigrationsData, ctx: &DefinitionRustCtx) -> Result<Self> {
		let uses = collect(&ctx.definitions("registry"))?;
		let owned = |v: BTreeMap<&str, &RegistryData>| {
			v.into_iter().map(|(n, r)| (n.to_owned(), r.clone())).collect()
		};
		Ok(Self {
			versions: by_version(data, &uses).into_iter().map(owned).collect(),
			kept: RefCell::default(),
		})
	}

	pub(crate) fn entries(&self, version: usize, registry: &str) -> Option<BTreeSet<&str>> {
		let list = self.versions[version].get(registry)?;
		Some(list.entries.values().map(String::as_str).collect())
	}

	pub(crate) fn sent(&self) -> bool {
		self.versions.iter().flat_map(BTreeMap::values).any(|r| r.sent || r.data)
	}

	pub(crate) fn replaced(
		&self,
		data: &MigrationsData,
		tagged: impl Fn(&str) -> bool,
	) -> Vec<rust::Tokens> {
		let mut out = Vec::new();
		for (step, version) in data.steps.iter().zip(data.variants().into_iter().skip(1)) {
			let registries = step.iter().flat_map(|m| &m.registries);
			for (registry, rules) in registries.filter(|(r, _)| tagged(r)) {
				let removed = rules.removed.iter().filter_map(|(old, to)| Some((old, &to.as_ref()?.name)));
				out.extend(removed.map(|(old, new)| {
					let key = variant(registry);
					quote!((Version::$(&version), RegistryKey::$key, $(quoted(old)), $(quoted(new))))
				}));
			}
		}
		out
	}

	pub(crate) fn renumbered(&self, step: usize, dir: Dir, rules: &BTreeMap<String, RegistryRules>) -> bool {
		let (from, to) = match dir {
			Dir::Up => (step, step + 1),
			Dir::Down => (step + 1, step),
		};
		self.versions[from].keys().any(|registry| {
			let id = IdRule::plain(registry);
			let rules = rules.get(registry);
			let same = matches!(self.between(step, dir, &id, rules), Ok(Ids::Same));
			!self.versions[to].contains_key(registry) || !same && !self.keeps(step, dir, &id, rules)
		})
	}

	pub(crate) fn between(
		&self,
		step: usize,
		dir: Dir,
		id: &IdRule,
		rules: Option<&RegistryRules>,
	) -> Result<Ids> {
		let name = &id.registry;
		let lists = || self.versions.iter().filter_map(|v| v.get(name));
		ensure!(lists().next().is_some(), "no version has a registry({name})");
		ensure!(
			!id.states || lists().any(|r| !r.shapes.is_empty()),
			"entries of registry({name}) have no states"
		);
		let (Some(old), Some(new)) =
			(self.versions[step].get(name), self.versions[step + 1].get(name))
		else {
			return Ok(Ids::Same);
		};
		let changed = rules.is_some_and(|r| {
			!r.renamed.is_empty()
				|| r.variants.iter().any(|v| v.dir == dir)
				|| id.states
					&& (r.states.iter().any(|(d, ..)| *d == dir)
						|| r.values.keys().any(|(d, _)| *d == dir))
		});
		Ok(match old.metadata == new.metadata {
			false => Ids::Flattened,
			true if !changed
				&& old.entries == new.entries
				&& (!id.states || old.shapes == new.shapes) => Ids::Same,
			true if old.metadata => Ids::Metadata,
			true => Ids::Renumbered,
		})
	}

	pub(crate) fn keeps(
		&self,
		step: usize,
		dir: Dir,
		id: &IdRule,
		rules: Option<&RegistryRules>,
	) -> bool {
		let name = id.registry.as_str();
		let (Some(old), Some(new)) =
			(self.versions[step].get(name), self.versions[step + 1].get(name))
		else {
			return false;
		};
		if old.sent || new.sent || old.metadata != new.metadata {
			return false;
		}
		let mut known = self.kept.borrow_mut();
		let kept = known.entry((step, old.name.clone())).or_insert_with(|| {
			let mut problems = Vec::new();
			let tables = compare(old, new, rules.unwrap_or(&RegistryRules::default()), &mut problems);
			let mut side = 0;
			tables.map(|t| {
				let from = [old, new][side];
				side += 1;
				let known = |id: u16| from.entries.contains_key(&id);
				let sound = problems.is_empty() && t.metadata.is_empty();
				Kept {
					ids: sound && identity(&t.ids, known),
					states: sound && !t.states.is_empty() && identity(&t.states, |_| true),
				}
			})
		});
		let kept = kept[dir as usize];
		kept.ids && (!id.states || kept.states || old.metadata)
	}
}

pub(crate) fn steps(
	data: &MigrationsData,
	ctx: &DefinitionRustCtx,
	namespace: &[Ident],
) -> Result<Option<rust::Tokens>> {
	let definitions = ctx.definitions("registry");
	let uses = collect(&definitions)?;
	let by_version = by_version(data, &uses);
	let mut problems = metadata_problems(data, &definitions, &by_version)?;
	let known: BTreeSet<&str> = by_version.iter().flat_map(BTreeMap::keys).copied().collect();
	let none = RegistryRules::default();
	let mut tables: Vec<rust::Tokens> = Vec::new();
	let mut ids: [BTreeMap<&str, Vec<rust::Tokens>>; 2] = Default::default();
	let mut states: [BTreeMap<&str, Vec<rust::Tokens>>; 2] = Default::default();
	let mut metadata: [BTreeMap<&str, Vec<rust::Tokens>>; 2] = Default::default();
	let mut functions: Vec<rust::Tokens> = Vec::new();
	let mut flattenings: Vec<rust::Tokens> = Vec::new();
	for (i, step) in data.steps.iter().enumerate() {
		let label = format!("{} -> {}", data.versions[i].name, data.versions[i + 1].name);
		let step_label = data.step_label(i);
		let rules = step.as_ref().map(|m| &m.registries);
		for name in rules.into_iter().flat_map(BTreeMap::keys) {
			if !(by_version[i].contains_key(name.as_str())
				&& by_version[i + 1].contains_key(name.as_str()))
			{
				problems.push(format!(
					"{label}: registry({name}) is not defined in both versions"
				));
			}
		}
		for name in &known {
			let mut pushed = [const { Vec::new() }; 2];
			let mut formulas = [quote!(None), quote!(None)];
			let sent = [i, i + 1]
				.iter()
				.any(|v| by_version[*v].get(name).is_some_and(|r| r.sent));
			if sent && rules.is_some_and(|r| r.contains_key(*name)) {
				problems.push(format!(
					"{label}: registry({name}) is sent by the server, its entries keep their names"
				));
			}
			let flattened = match (by_version[i].get(name), by_version[i + 1].get(name)) {
				(Some(old), Some(new)) if !old.metadata && new.metadata => {
					problems.push(format!(
						"{label}: registry({name}): metadata can only go away, not appear"
					));
					continue;
				}
				(Some(old), Some(new)) => old.metadata != new.metadata,
				_ => false,
			};
			if let (true, Some(old), Some(new)) =
				(flattened, by_version[i].get(name), by_version[i + 1].get(name))
			{
				let rules = rules.and_then(|r| r.get(*name)).unwrap_or(&none);
				let mut found = Vec::new();
				let (pairs, substitutes) = flatten(old, new, rules, &mut found);
				problems.extend(found.into_iter().map(|p| format!("{label}: {p}")));
				flattenings.push(quote!(RegistryKey::$(variant(name)) => Some(&Flattening {
					pairs: $(layout::array_at("&[", pairs, 4)),
					substitutes: $(layout::array_at("&[", substitutes, 4)),
				}),));
			} else if rules.and_then(|r| r.get(*name)).is_some_and(|r| !r.flattened.is_empty()) {
				problems.push(format!(
					"{label}: registry({name}): metadata is renamed only in the step it goes away"
				));
			}
			if let (Some(old), Some(new), true) = (
				by_version[i].get(name),
				by_version[i + 1].get(name),
				step.is_some() && !flattened && !sent,
			) {
				let rules = rules.and_then(|r| r.get(*name)).unwrap_or(&none);
				let mut found = Vec::new();
				let both = compare(old, new, rules, &mut found);
				problems.extend(found.into_iter().map(|p| format!("{label}: {p}")));
				for (side, (dir, from, t)) in [("UP", old, &both[0]), ("DOWN", new, &both[1])]
					.into_iter()
					.enumerate()
				{
					let mut table = |kind: &str, t: &[u16], known: &dyn Fn(u16) -> bool| {
						if identity(t, known) {
							return quote!(Step::Same);
						}
						let ident = format!("{}{kind}_{dir}_{}", constant(name), step_label.to_uppercase());
						tables.push(quote!(static $(&ident): &[(u16, u16)] = $(runs(t));));
						quote!(Step::Runs($ident))
					};
					let ids = table("", &t.ids, &|id| from.entries.contains_key(&id));
					if !t.metadata.is_empty() {
						let ident = format!("{}_metadata_{dir}_{step_label}", constant(name)).to_lowercase();
						let body = t.metadata.iter().cloned();
						let others = quote!(_ => $(&ids).next(id).map(|id| (id, metadata)),);
						let arms = layout::block(body.chain([others]).collect());
						functions.push(quote! {
							fn $(&ident)(id: u16, metadata: u16) -> Option<(u16, u16)> {
								match (id, metadata) $arms
							}
						});
						formulas[side] = quote!(Some($ident));
					}
					pushed[side].push(ids);
					if !old.shapes.is_empty() && !new.shapes.is_empty() {
						pushed[side].push(table("_STATES", &t.states, &|_| true));
					}
				}
			}
			for (side, formula) in formulas.into_iter().enumerate() {
				metadata[side].entry(name).or_default().push(formula);
			}
			for (side, pushed) in pushed.into_iter().enumerate() {
				let mut pushed = pushed.into_iter();
				for lists in [&mut ids[side], &mut states[side]] {
					let step = pushed.next().unwrap_or_else(|| quote!(Step::Missing));
					lists.entry(name).or_default().push(step);
				}
			}
		}
	}
	if !problems.is_empty() {
		bail!("registries are incomplete:\n{}", problems.join("\n"));
	}
	if known.is_empty() {
		return Ok(None);
	}
	let ty = ctx.item_in(namespace, &[], &format!("{FILE}::Registry"))?;
	let states_ty = ctx.item_in(namespace, &[], &format!("{FILE}::{{EntryStates, Property, States}}"))?;
	let variants: Vec<String> = known.iter().map(|n| variant(n)).collect();
	ensure!(
		variants.iter().collect::<BTreeSet<_>>().len() == variants.len(),
		"two registries have the same Rust name"
	);
	let list = |items: Vec<rust::Tokens>| layout::array_at("&[", items, 2);
	let lists = known
		.iter()
		.map(|name| {
			let of = |v: usize| -> Result<rust::Tokens> {
				Ok(match by_version[v].contains_key(name) {
					true => {
						let package = [Ident::new(&data.versions[v].package)];
						let item = format!("{FILE}::{}", constant(name));
						let path = ctx.item_in(namespace, &package, &item)?;
						quote!(Some(&$path))
					}
					false => quote!(None),
				})
			};
			(0..by_version.len()).map(of).collect::<Result<Vec<_>>>().map(list)
		})
		.collect::<Result<Vec<_>>>()?;
	let step_lists = |steps: [BTreeMap<&str, Vec<rust::Tokens>>; 2]| -> rust::Tokens {
		let sides = steps
			.into_iter()
			.map(|s| layout::array_at("&[", s.into_values().map(list).collect(), 2))
			.collect();
		layout::array_at("[", sides, 1)
	};
	let has_states = by_version
		.iter()
		.flat_map(BTreeMap::values)
		.any(|r| !r.shapes.is_empty());
	let has_metadata = by_version.iter().flat_map(BTreeMap::values).any(|r| r.metadata);
	let has_contents = uses.iter().any(|(_, r)| r.sent || r.data);
	let content_lists = |suffix: &str, given: fn(&RegistryData) -> bool| {
		known
			.iter()
			.map(|name| {
				let of = |v: usize| -> Result<rust::Tokens> {
					Ok(match by_version[v].get(name) {
						Some(r) if given(r) => {
							let package = [Ident::new(&data.versions[v].package)];
							let item = format!("{FILE}::{}_{suffix}", constant(name));
							quote!(Some($(ctx.item_in(namespace, &package, &item)?)))
						}
						_ => quote!(None),
					})
				};
				(0..by_version.len()).map(of).collect::<Result<Vec<_>>>().map(list)
			})
			.collect::<Result<Vec<_>>>()
	};
	let sent_lists = content_lists("CONTENTS", |r| r.sent)?;
	let data_lists = content_lists("DATA", |r| r.data)?;
	let nbt = ctx.item_in(namespace, &[], &format!("{FILE}::Nbt"))?;
	let state_lists = known
		.iter()
		.map(|name| {
			let of = |v: usize| -> Result<rust::Tokens> {
				Ok(match by_version[v].get(name) {
					Some(r) if !r.shapes.is_empty() => {
						let package = [Ident::new(&data.versions[v].package)];
						let item = format!("{FILE}::{}_STATES", constant(name));
						quote!(Some(&$(ctx.item_in(namespace, &package, &item)?)))
					}
					_ => quote!(None),
				})
			};
			(0..by_version.len()).map(of).collect::<Result<Vec<_>>>().map(list)
		})
		.collect::<Result<Vec<_>>>()?;
	let keys = |f: &dyn Fn(&str, &str) -> rust::Tokens| -> Vec<rust::Tokens> {
		known.iter().zip(&variants).map(|(n, v)| f(n, v)).collect()
	};
	Ok(Some(quote! {
		pub use $ty;
		$(if has_states { pub use $states_ty; })
		$(if has_contents { pub use $nbt; })

		#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
		pub enum RegistryKey $(layout::block(keys(&|_, v| quote!($v,))))

		impl RegistryKey {
			pub const ALL: &[RegistryKey] = $(layout::array_at("&[", keys(&|_, v| quote!(RegistryKey::$v)), 2));

			pub fn name(self) -> &'static str {
				match self $(layout::block(keys(&|n, v| quote!(RegistryKey::$v => $(quoted(n)),))))
			}

			pub fn of(name: &str) -> Option<RegistryKey> {
				Self::ALL.iter().copied().find(|k| k.name() == name)
			}

			pub fn list(self, version: Version) -> Option<&'static Registry> {
				REGISTRIES[self as usize][version as usize]
			}

			pub fn remap(self, from: Version, to: Version, id: u32) -> Option<u32> {
				self.list(from)?.name(id)?;
				follow(&REGISTRY_STEPS, self, from, to, id)
			}

			$(if has_contents {
				pub fn contents(self, version: Version) -> Option<&'static [(u16, &'static Nbt)]> {
					REGISTRY_CONTENTS[self as usize][version as usize]
				}

				pub fn data(self, version: Version) -> Option<&'static [(u16, &'static Nbt)]> {
					REGISTRY_DATA[self as usize][version as usize]
				}
			})

			$(if !flattenings.is_empty() {
				pub fn flattening(self) -> Option<&'static Flattening> {
					match self $(layout::block(flattenings.iter().cloned().chain([quote!(_ => None,)]).collect()))
				}
			})

			$(if has_metadata {
				pub fn remap_metadata(
					self,
					from: Version,
					to: Version,
					id: u32,
					metadata: u16,
				) -> Option<(u32, u16)> {
					self.list(from)?.name(id)?;
					let mut at = (u16::try_from(id).ok()?, metadata);
					let (from, to) = (from as usize, to as usize);
					let up = from <= to;
					let (steps, formulas) = (
						&REGISTRY_STEPS[usize::from(!up)][self as usize][from.min(to)..from.max(to)],
						&METADATA_STEPS[usize::from(!up)][self as usize][from.min(to)..from.max(to)],
					);
					for i in 0..steps.len() {
						let i = if up { i } else { steps.len() - 1 - i };
						at = match formulas[i] {
							Some(formula) => formula(at.0, at.1)?,
							None => (steps[i].next(at.0)?, at.1),
						};
					}
					Some((at.0.into(), at.1))
				}
			})

			$(if has_states {
				pub fn states(self, version: Version) -> Option<&'static States> {
					REGISTRY_STATES[self as usize][version as usize]
				}

				pub fn remap_state(self, from: Version, to: Version, state: u32) -> Option<u32> {
					if state >= self.states(from)?.len() {
						return None;
					}
					follow(&STATE_STEPS, self, from, to, state)
				}
			})
		}

		fn follow(
			steps: &[&[&[Step]]; 2],
			key: RegistryKey,
			from: Version,
			to: Version,
			id: u32,
		) -> Option<u32> {
			let mut id = u16::try_from(id).ok()?;
			let (from, to) = (from as usize, to as usize);
			if from <= to {
				for step in &steps[0][key as usize][from..to] {
					id = step.next(id)?;
				}
			} else {
				for step in steps[1][key as usize][to..from].iter().rev() {
					id = step.next(id)?;
				}
			}
			Some(id.into())
		}

		$(if !flattenings.is_empty() {
			pub struct Flattening {
				pub pairs: &'static [(u16, u16, u16)],
				pub substitutes: &'static [(u16, u16)],
			}
		})

		enum Step {
			Same,
			Runs(&'static [(u16, u16)]),
			Missing,
		}

		impl Step {
			fn next(&self, id: u16) -> Option<u16> {
				match self {
					Step::Same => Some(id),
					Step::Runs(runs) => {
						let after = runs.partition_point(|(start, _)| *start <= id);
						let (start, target) = runs[after - 1];
						(target != u16::MAX).then(|| target + (id - start))
					}
					Step::Missing => None,
				}
			}
		}

		static REGISTRIES: &[&[Option<&Registry>]] = $(layout::array_at("&[", lists, 1));

		static REGISTRY_STEPS: [&[&[Step]]; 2] = $(step_lists(ids));

		$(if has_contents {
			type Contents = &'static [(u16, &'static Nbt)];

			static REGISTRY_CONTENTS: &[&[Option<Contents>]] = $(layout::array_at("&[", sent_lists, 1));

			static REGISTRY_DATA: &[&[Option<Contents>]] = $(layout::array_at("&[", data_lists, 1));
		})

		$(if has_metadata {
			type Formula = fn(u16, u16) -> Option<(u16, u16)>;

			static METADATA_STEPS: [&[&[Option<Formula>]]; 2] = $(step_lists(metadata));
		})

		$(for f in functions join($['\n']) => $f)

		$(if has_states {
			static REGISTRY_STATES: &[&[Option<&States>]] = $(layout::array_at("&[", state_lists, 1));

			static STATE_STEPS: [&[&[Step]]; 2] = $(step_lists(states));
		})

		$(for t in tables join($['\n']) => $t)
	}))
}
