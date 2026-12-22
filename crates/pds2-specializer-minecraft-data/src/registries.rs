use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context as _, Result, bail, ensure};
use genco::prelude::*;
use pds2_core::ast::{Attributes, Ident, Item, Value};
use pds2_core::definition::{
	Definition, DefinitionUse, ExtraFile, ExtraModule, LowerCtx, Lowered,
};
use pds2_core::generator::layout;
use pds2_core::generator::rust::DefinitionRustCtx;

use crate::migrations::{Dir, MigrationsData, RegistryRules};

const NONE: u16 = u16::MAX;
const FILE: &str = "registry";

pub struct RegistryData {
	name: String,
	entries: BTreeMap<u16, String>,
	shapes: BTreeMap<u16, Shape>,
}

type Properties = Vec<(String, Vec<String>)>;

#[derive(Default, PartialEq, Eq)]
struct Shape {
	properties: Properties,
	default: u16,
}

#[derive(Clone, Debug)]
pub struct EntryState {
	pub name: String,
	pub values: Vec<(String, String)>,
}

impl EntryState {
	pub(crate) fn parse(value: &Value) -> Result<Self> {
		let Value::Item(item) = value else {
			return Ok(Self {
				name: entry_name(value)?,
				values: vec![],
			});
		};
		ensure!(
			item.block.is_empty() && item.name.path.is_empty() && item.args.positional().is_empty(),
			"expected a name with property values, got {value:?}"
		);
		Ok(Self {
			name: item.name.item.as_str().to_owned(),
			values: item
				.args
				.named_values()
				.map(|(k, v)| Ok((k.as_str().to_owned(), property_value(v)?)))
				.collect::<Result<_>>()?,
		})
	}
}

impl std::fmt::Display for EntryState {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		f.write_str(&shown(&self.name))?;
		if self.values.is_empty() {
			return Ok(());
		}
		let values: Vec<String> = self
			.values
			.iter()
			.map(|(k, v)| format!("{k}: {v}"))
			.collect();
		write!(f, "({})", values.join(", "))
	}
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
	fn parse(name: String, values: &[Value]) -> Result<Self> {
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
		};
		ensure!(out.states().last().is_none_or(|(_, first, shape)| first + shape.states() < NONE.into()), "too many states");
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
		ensure!(
			item.args.named_names().next().is_none() && item.block.is_empty(),
			"registry {name} takes only a name"
		);
		let [Value::List(values)] = chain.as_slice() else {
			bail!("registry {name} needs `=> [entry, ...]`");
		};
		let data = RegistryData::parse(name.clone(), values).with_context(|| name)?;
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
		let names = Names::of(uses)?;
		let shapes = Shapes::of(uses)?;
		let mut out = vec![module(
			vec![],
			layout::paragraphs(vec![names.module()?, shapes.module()]),
		)];
		let mut packages: BTreeMap<&[Ident], Vec<&RegistryData>> = BTreeMap::new();
		for u in uses {
			packages.entry(&u.namespace).or_default().push(u.data()?);
		}
		for (package, registries) in packages {
			let mut statics = Vec::new();
			let mut seen = BTreeSet::new();
			for r in registries {
				ensure!(
					seen.insert(&r.name),
					"registry {} is given twice in {:?}",
					r.name,
					package
				);
				let first = uses
					.iter()
					.map(|u| Ok((&u.namespace, u.data::<RegistryData>()?)))
					.collect::<Result<Vec<_>>>()?
					.into_iter()
					.find(|(_, o)| {
						o.name == r.name && o.entries == r.entries && o.shapes == r.shapes
					})
					.map(|(namespace, _)| namespace.as_slice())
					.expect("it is among them");
				let ident = constant(&r.name);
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

fn variant(name: &str) -> String {
	name.split(|c: char| !c.is_ascii_alphanumeric())
		.filter(|w| !w.is_empty())
		.map(|w| w[..1].to_uppercase() + &w[1..])
		.collect()
}

struct Names<'a>(BTreeMap<&'a str, u16>);

impl<'a> Names<'a> {
	fn of(uses: &[&'a DefinitionUse]) -> Result<Self> {
		let mut names = BTreeSet::new();
		for u in uses {
			let r: &RegistryData = u.data()?;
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
	fn of(uses: &[&'a DefinitionUse]) -> Result<Self> {
		let mut out = BTreeMap::new();
		for u in uses {
			let r: &RegistryData = u.data()?;
			for (name, values) in r.shapes.values().flat_map(|s| &s.properties) {
				let next = out.len();
				out.entry((name.as_str(), values.as_slice())).or_insert(next);
			}
		}
		Ok(Self(out))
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
		let mut find = |to: &EntryState, report: &mut dyn FnMut(String)| {
			let id = known.get(to.name.as_str()).copied();
			if id.is_none() {
				report(format!("{}: there is no {} to use instead", dir.name(), to.name));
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
			let target_id = target.as_ref().and_then(|t| find(t, &mut report));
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
						(Some(to), find(to, &mut report))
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
		Tables { ids, states }
	}
}

fn shown(name: &str) -> String {
	let plain = name.starts_with(|c: char| c.is_ascii_alphabetic() || c == '_')
		&& name.chars().all(|c| c.is_ascii_alphanumeric() || c == '_');
	if plain {
		name.to_owned()
	} else {
		format!("{name:?}")
	}
}

pub(crate) fn steps(
	data: &MigrationsData,
	ctx: &DefinitionRustCtx,
	namespace: &[Ident],
) -> Result<Option<rust::Tokens>> {
	let uses = ctx.definitions("registry");
	let mut problems = Vec::new();
	let mut by_version: Vec<BTreeMap<&str, &RegistryData>> = Vec::new();
	for v in &data.versions {
		let mut own = BTreeMap::new();
		for u in &uses {
			if u.namespace.iter().map(Ident::as_str).eq([v.package.as_str()]) {
				let r: &RegistryData = u.data()?;
				own.insert(r.name.as_str(), r);
			}
		}
		by_version.push(own);
	}
	let known: BTreeSet<&str> = by_version.iter().flat_map(BTreeMap::keys).copied().collect();
	let none = RegistryRules::default();
	let mut tables: Vec<rust::Tokens> = Vec::new();
	let mut ids: [BTreeMap<&str, Vec<rust::Tokens>>; 2] = Default::default();
	let mut states: [BTreeMap<&str, Vec<rust::Tokens>>; 2] = Default::default();
	for (i, step) in data.steps.iter().enumerate() {
		let label = format!("{} -> {}", data.versions[i].name, data.versions[i + 1].name);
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
			if let (Some(old), Some(new), true) = (
				by_version[i].get(name),
				by_version[i + 1].get(name),
				step.is_some(),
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
						if t.iter().zip(0..).all(|(to, id)| *to == id || !known(id)) {
							return quote!(Step::Same);
						}
						let ident = format!("{}{kind}_{dir}_{i}", constant(name));
						tables.push(quote!(static $(&ident): &[(u16, u16)] = $(runs(t));));
						quote!(Step::Runs($ident))
					};
					let ids = table("", &t.ids, &|id| from.entries.contains_key(&id));
					pushed[side].push(ids);
					if !old.shapes.is_empty() && !new.shapes.is_empty() {
						pushed[side].push(table("_STATES", &t.states, &|_| true));
					}
				}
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

		$(if has_states {
			static REGISTRY_STATES: &[&[Option<&States>]] = $(layout::array_at("&[", state_lists, 1));

			static STATE_STEPS: [&[&[Step]]; 2] = $(step_lists(states));
		})

		$(for t in tables join($['\n']) => $t)
	}))
}
