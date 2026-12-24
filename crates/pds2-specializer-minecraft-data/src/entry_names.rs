use std::collections::{BTreeMap, BTreeSet};

use anyhow::Result;
use genco::lang::rust;
use genco::prelude::*;
use pds2_core::ast::Ident;
use pds2_core::generator::layout;
use pds2_core::generator::rust::DefinitionRustCtx;

use crate::metadata_keys::{Changes, MetadataKeys};
use crate::migrations::{Dir, MigrationsData, RegistryRules};
use crate::registries::{IdLists, variant};

pub(crate) const ENTITIES: &str = "entity_type";
pub(crate) const LISTS: [&str; 2] = [ENTITIES, "object"];

type Next = BTreeMap<String, Option<String>>;

pub(crate) struct EntryNames {
	names: Vec<String>,
	known: Vec<BTreeSet<String>>,
	pub(crate) keys: Vec<MetadataKeys>,
	next: Vec<[Next; 2]>,
}

fn target(name: &str, dir: Dir, rules: &[&RegistryRules], known: &BTreeSet<String>) -> Option<String> {
	let renamed = rules.iter().find_map(|r| match dir {
		Dir::Up => r.renamed.get(name),
		Dir::Down => r.renamed.iter().find(|(_, new)| *new == name).map(|(old, _)| old),
	});
	if let Some(name) = renamed {
		return Some(name.clone());
	}
	if known.contains(name) {
		return Some(name.to_owned());
	}
	let given = rules.iter().filter_map(|r| match dir {
		Dir::Up => r.removed.get(name),
		Dir::Down => r.added.get(name),
	});
	given.flatten().map(|s| s.name.clone()).next()
}

impl EntryNames {
	pub(crate) fn new(
		data: &MigrationsData,
		lists: &IdLists,
		ctx: &DefinitionRustCtx,
	) -> Self {
		let uses = ctx.definitions("registry");
		let mut keys: Vec<MetadataKeys> = Vec::new();
		let mut listed: BTreeSet<String> = BTreeSet::new();
		let mut known: Vec<BTreeSet<String>> = Vec::new();
		for (i, version) in data.versions.iter().enumerate() {
			let mut own = keys.last().cloned().unwrap_or_default();
			for u in &uses {
				if u.namespace.iter().map(Ident::as_str).eq([version.package.as_str()])
					&& let Ok(changes) = u.data::<Changes>()
				{
					own.update(changes);
				}
			}
			let entries = LISTS.iter().filter_map(|l| lists.entries(i, l)).flatten();
			let entries: BTreeSet<String> = entries.map(str::to_owned).collect();
			listed.extend(entries.iter().cloned());
			let unlisted = own.names().filter(|n| !listed.contains(*n)).map(str::to_owned);
			known.push(entries.iter().cloned().chain(unlisted).collect());
			keys.push(own);
		}
		let next = data
			.steps
			.iter()
			.enumerate()
			.map(|(i, step)| {
				let rules = LISTS.iter().filter_map(|l| step.as_ref()?.registries.get(*l));
				let rules: Vec<&RegistryRules> = rules.collect();
				[(Dir::Up, i, i + 1), (Dir::Down, i + 1, i)].map(|(dir, from, to)| {
					let next = |n: &String| (n.clone(), target(n, dir, &rules, &known[to]));
					known[from].iter().map(next).collect()
				})
			})
			.collect();
		let names: BTreeSet<String> = known.iter().flatten().cloned().collect();
		Self {
			names: names.into_iter().collect(),
			known,
			keys,
			next,
		}
	}

	pub(crate) fn contains(&self, name: &str) -> bool {
		self.names.binary_search_by(|n| n.as_str().cmp(name)).is_ok()
	}

	pub(crate) fn known(&self, version: usize) -> &BTreeSet<String> {
		&self.known[version]
	}

	pub(crate) fn next(&self, step: usize, dir: Dir, name: &str) -> Option<&str> {
		self.next[step][dir as usize].get(name)?.as_deref()
	}

	pub(crate) fn others<'n>(&'n self, step: usize, dir: Dir, name: &'n str) -> impl Iterator<Item = &'n str> {
		let back = match dir {
			Dir::Up => Dir::Down,
			Dir::Down => Dir::Up,
		};
		let usual = self.next(step, dir, name);
		let others = self.next[step][back as usize].iter();
		let others = others.filter(move |(_, to)| to.as_deref() == Some(name));
		others.map(|(other, _)| other.as_str()).filter(move |other| Some(*other) != usual)
	}

	pub(crate) fn module(&self, data: &MigrationsData) -> Result<rust::Tokens> {
		let variants = data.variants();
		let of = |name: &str| quote!(EntityTypeName::$(variant(name)));
		let names = layout::array_at("&[", self.names.iter().map(|n| quote!($(quoted(n)))).collect(), 1);
		let all = layout::array_at("&[", self.names.iter().map(|n| of(n)).collect(), 1);
		let mut statics = Vec::new();
		let mut arms = Vec::new();
		let mut renamed = Vec::new();
		for (step, sides) in self.next.iter().enumerate() {
			let [old, new] = [step, step + 1].map(|v| quote!(Version::$(&variants[v])));
			for (dir, next) in [Dir::Up, Dir::Down].into_iter().zip(sides) {
				let changed: Vec<rust::Tokens> = next
					.iter()
					.filter(|(name, to)| to.as_ref() != Some(name))
					.map(|(name, to)| match to {
						Some(to) => quote!(($(of(name)), Some($(of(to))))),
						None => quote!(($(of(name)), None)),
					})
					.collect();
				if changed.is_empty() {
					continue;
				}
				let ident = format!("NEXT_{}_{}", dir.name(), data.step_label(step)).to_uppercase();
				let [from, to] = match dir {
					Dir::Up => [&old, &new],
					Dir::Down => [&new, &old],
				};
				arms.push(layout::arm(quote!(($from, $to)), vec![], quote!($(&ident)), 2));
				statics.push(quote!(static $ident: &[(EntityTypeName, Option<EntityTypeName>)] = $(layout::array_at("&[", changed, 0));));
			}
			let rules = LISTS.iter().filter_map(|l| data.steps[step].as_ref()?.registries.get(*l));
			for (a, b) in rules.flat_map(|r| &r.renamed) {
				renamed.push(quote!(($(&new), $(of(a)), $(of(b)))));
			}
		}
		let enumerated = self.names.iter().map(|n| quote!($(variant(n)),)).collect();
		Ok(quote! {
			#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
			#[repr(u16)]
			pub enum EntityTypeName $(layout::block(enumerated))

			impl EntityTypeName {
				pub const NAMES: &[&str] = $names;
				pub const ALL: &[EntityTypeName] = $all;

				pub fn name(self) -> &'static str {
					Self::NAMES[self as usize]
				}

				pub fn of(name: &str) -> Option<Self> {
					let at = Self::NAMES.binary_search(&name).ok()?;
					Some(Self::ALL[at])
				}

				fn at(at: i32) -> Option<Self> {
					let at = usize::try_from(at).ok()?;
					Self::ALL.get(at).copied()
				}

				pub fn next(self, from: Version, to: Version) -> Option<Self> {
					let changed = match (from, to) {
						$(for a in arms join($['\r']) => $a)
						_ => return Some(self),
					};
					match changed.binary_search_by_key(&self, |(name, _)| *name) {
						Ok(at) => changed[at].1,
						Err(_) => Some(self),
					}
				}

				fn renamed(self, from: Version, to: Version) -> Self {
					let mut name = self;
					if from < to {
						for (at, old, new) in RENAMED {
							if from < *at && *at <= to && name == *old {
								name = *new;
							}
						}
					} else {
						for (at, old, new) in RENAMED.iter().rev() {
							if to < *at && *at <= from && name == *new {
								name = *old;
							}
						}
					}
					name
				}
			}

			static RENAMED: &[(Version, EntityTypeName, EntityTypeName)] = $(layout::array_at("&[", renamed, 0));

			$(for s in statics join($['\n']) => $s)
		})
	}
}
