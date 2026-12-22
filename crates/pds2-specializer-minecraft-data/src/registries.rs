use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context as _, Result, bail, ensure};
use genco::prelude::*;
use pds2_core::ast::{Attributes, Ident, Item, Value};
use pds2_core::definition::{
	Definition, DefinitionUse, ExtraFile, ExtraModule, LowerCtx, Lowered,
};
use pds2_core::generator::layout;
use pds2_core::generator::rust::DefinitionRustCtx;

use crate::migrations::MigrationsData;
use crate::migrations::RegistryRules;

const NONE: u16 = u16::MAX;
const FILE: &str = "registry";

pub struct RegistryData {
	name: String,
	entries: BTreeMap<u16, String>,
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
		let mut seen = BTreeSet::new();
		let mut next = 0u16;
		for value in values {
			if let Value::Int(id) = value {
				let id = u16::try_from(*id).with_context(|| format!("id {id}"))?;
				ensure!(id < NONE, "id {id} is out of range");
				next = id;
				continue;
			}
			let entry = entry_name(value)?;
			ensure!(seen.insert(entry.clone()), "{entry} is listed twice");
			ensure!(next < NONE, "{entry}: too many entries");
			if let Some(other) = entries.insert(next, entry.clone()) {
				bail!("{other} and {entry} both have id {next}");
			}
			next += 1;
		}
		Ok(Self { name, entries })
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
		let mut out = vec![module(vec![], names.module()?)];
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
					.find(|(_, o)| o.name == r.name && o.entries == r.entries)
					.map(|(namespace, _)| namespace.as_slice())
					.expect("it is among them");
				let ident = constant(&r.name);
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

fn numbers(items: impl Iterator<Item = u16>) -> rust::Tokens {
	layout::array_at("&[", items.map(|n| quote!($n)).collect(), 2)
}

fn compare(
	old: &RegistryData,
	new: &RegistryData,
	rules: &RegistryRules,
	problems: &mut Vec<String>,
) -> [Vec<u16>; 2] {
	let index = |r: &RegistryData| -> BTreeMap<String, u16> {
		r.entries.iter().map(|(id, n)| (n.clone(), *id)).collect()
	};
	let (old_ids, new_ids) = (index(old), index(new));
	let at = &old.name;
	let mut check = |kind: &str, name: &str, from: &BTreeMap<String, u16>, other: &BTreeMap<String, u16>| {
		if !from.contains_key(name) {
			problems.push(format!("registry({at})/{kind}({name}): there is no {name}"));
		} else if kind != "renamed" && other.contains_key(name) {
			problems.push(format!(
				"registry({at})/{kind}({name}): {name} is in both versions"
			));
		}
	};
	for name in rules.added.keys() {
		check("added", name, &new_ids, &old_ids);
	}
	for name in rules.removed.keys() {
		check("removed", name, &old_ids, &new_ids);
	}
	for from in rules.renamed.keys() {
		check("renamed", from, &old_ids, &new_ids);
	}
	for (from, to) in &rules.renamed {
		if !new_ids.contains_key(to) {
			problems.push(format!(
				"registry({at})/renamed({from}): there is no {to}"
			));
		}
	}
	let back: BTreeMap<&str, &str> = rules
		.renamed
		.iter()
		.map(|(a, b)| (b.as_str(), a.as_str()))
		.collect();
	let mut side = |from: &RegistryData,
	                to: &BTreeMap<String, u16>,
	                renamed: &dyn Fn(&str) -> Option<String>,
	                given: &BTreeMap<String, Option<String>>,
	                (kind, dir): (&str, &str)| {
		let len = from.entries.last_key_value().map_or(0, |(id, _)| id + 1);
		let mut table = vec![NONE; len.into()];
		for (id, name) in &from.entries {
			let target = match (renamed(name), given.get(name)) {
				(Some(_), Some(_)) => {
					problems.push(format!("registry({at}): {name} is both renamed and {kind}"));
					continue;
				}
				(Some(to), None) => to,
				(None, Some(Some(to))) => to.clone(),
				(None, Some(None)) => continue,
				(None, None) if to.contains_key(name) => name.clone(),
				(None, None) => {
					problems.push(format!(
						"registry({at}): add `{kind}({}, {dir}: ...);`",
						shown(name)
					));
					continue;
				}
			};
			match to.get(&target) {
				Some(id_to) => table[usize::from(*id)] = *id_to,
				None => problems.push(format!(
					"registry({at})/{kind}({name}): there is no {target} to use instead"
				)),
			}
		}
		table
	};
	let up = side(
		old,
		&new_ids,
		&|n| rules.renamed.get(n).cloned(),
		&rules.removed,
		("removed", "up"),
	);
	let down = side(
		new,
		&old_ids,
		&|n| back.get(n).map(|s| (*s).to_owned()),
		&rules.added,
		("added", "down"),
	);
	[up, down]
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
	let mut ups: BTreeMap<&str, Vec<rust::Tokens>> = BTreeMap::new();
	let mut downs: BTreeMap<&str, Vec<rust::Tokens>> = BTreeMap::new();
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
			let (up, down) = match (by_version[i].get(name), by_version[i + 1].get(name)) {
				(Some(old), Some(new)) if step.is_some() => {
					let rules = rules.and_then(|r| r.get(*name)).unwrap_or(&none);
					let mut found = Vec::new();
					let [up, down] = compare(old, new, rules, &mut found);
					problems.extend(found.into_iter().map(|p| format!("{label}: {p}")));
					let mut table = |dir: &str, from: &RegistryData, t: Vec<u16>| {
						if from.entries.keys().all(|id| t[usize::from(*id)] == *id) {
							return quote!(Step::Same);
						}
						let ident = format!("{}_{dir}_{i}", constant(name));
						tables.push(quote!(static $(&ident): &[u16] = $(numbers(t.into_iter()));));
						quote!(Step::Table($ident))
					};
					(table("UP", old, up), table("DOWN", new, down))
				}
				_ => (quote!(Step::Missing), quote!(Step::Missing)),
			};
			ups.entry(name).or_default().push(up);
			downs.entry(name).or_default().push(down);
		}
	}
	if !problems.is_empty() {
		bail!("registries are incomplete:\n{}", problems.join("\n"));
	}
	if known.is_empty() {
		return Ok(None);
	}
	let ty = ctx.item_in(namespace, &[], &format!("{FILE}::Registry"))?;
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
	let step_lists = |steps: BTreeMap<&str, Vec<rust::Tokens>>| -> rust::Tokens {
		layout::array_at("&[", steps.into_values().map(list).collect(), 1)
	};
	let keys = |f: &dyn Fn(&str, &str) -> rust::Tokens| -> Vec<rust::Tokens> {
		known.iter().zip(&variants).map(|(n, v)| f(n, v)).collect()
	};
	Ok(Some(quote! {
		pub use $ty;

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
				let mut id = u16::try_from(id).ok()?;
				self.list(from)?.name(id.into())?;
				let (from, to) = (from as usize, to as usize);
				let next = |id: u16, step: &Step| match step {
					Step::Same => Some(id),
					Step::Table(t) => t.get(usize::from(id)).copied().filter(|id| *id != u16::MAX),
					Step::Missing => None,
				};
				if from <= to {
					for step in &REGISTRY_UP[self as usize][from..to] {
						id = next(id, step)?;
					}
				} else {
					for step in REGISTRY_DOWN[self as usize][to..from].iter().rev() {
						id = next(id, step)?;
					}
				}
				Some(id.into())
			}
		}

		enum Step {
			Same,
			Table(&'static [u16]),
			Missing,
		}

		static REGISTRIES: &[&[Option<&Registry>]] = $(layout::array_at("&[", lists, 1));

		static REGISTRY_UP: &[&[Step]] = $(step_lists(ups));

		static REGISTRY_DOWN: &[&[Step]] = $(step_lists(downs));

		$(for t in tables join($['\n']) => $t)
	}))
}
