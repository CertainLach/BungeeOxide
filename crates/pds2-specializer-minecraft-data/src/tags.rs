use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context as _, Result, bail, ensure};
use genco::prelude::*;
use pds2_core::ast::{self, Attributes, Item, Value};
use pds2_core::definition::{Definition, DefinitionUse, ExtraModule, LowerCtx, Lowered};
use pds2_core::generator::layout;
use pds2_core::generator::rust::DefinitionRustCtx;

use crate::migrations::{Dir, MigrationsData};
use crate::registries::{IdLists, entry_name, shown, variant};

pub struct TagsData {
	registry: String,
	tags: BTreeMap<String, Change>,
}

enum Change {
	Entries(Vec<String>),
	Drop,
	Differ { added: Vec<String>, removed: Vec<String> },
}

impl Change {
	fn parse(value: &Value) -> Result<Self> {
		let names = |v: &Value| match v {
			Value::List(entries) => entries.iter().map(entry_name).collect::<Result<Vec<_>>>(),
			v => bail!("expected a list, got {}", ast::format_value(v)),
		};
		Ok(match value {
			Value::Record(fields) => {
				let (mut added, mut removed) = (vec![], vec![]);
				for (key, value) in fields {
					match key.as_str() {
						"added" => added = names(value)?,
						"removed" => removed = names(value)?,
						k => bail!("unknown field `{k}`, expected `added` or `removed`"),
					}
				}
				Self::Differ { added, removed }
			}
			Value::List(_) => Self::Entries(names(value)?),
			v if entry_name(v).is_ok_and(|v| v == "drop") => Self::Drop,
			v => bail!(
				"expected a list, `drop` or `(added: [...], removed: [...])`, got {}",
				ast::format_value(v)
			),
		})
	}

	fn apply(&self, before: Option<&Vec<String>>) -> Result<Option<Vec<String>>> {
		let entries = match self {
			Self::Entries(entries) => entries.clone(),
			Self::Drop => vec![],
			Self::Differ { added, removed } => {
				let mut entries = before.context("the version before has no such tag")?.clone();
				for entry in removed {
					let at = entries.iter().position(|e| e == entry);
					entries.remove(at.with_context(|| format!("it had no {}", shown(entry)))?);
				}
				entries.extend(added.iter().cloned());
				entries
			}
		};
		let distinct = entries.iter().collect::<BTreeSet<_>>().len();
		ensure!(distinct == entries.len(), "an entry is listed twice");
		let after = (!matches!(self, Self::Drop)).then_some(entries);
		ensure!(after.as_ref() != before, "the version before has the same");
		Ok(after)
	}
}

pub struct Tags;

impl Definition for Tags {
	fn lower(
		&self,
		attributes: Attributes,
		item: Item,
		chain: Vec<Value>,
		ctx: &LowerCtx,
	) -> Result<Lowered> {
		ensure!(attributes.is_empty(), "tags take no attributes");
		ensure!(
			ctx.namespace.len() == 1 && item.block.is_empty(),
			"tags stand at the top of a package and have no block"
		);
		let ([registry], [Value::Record(fields)]) = (item.args.positional(), chain.as_slice()) else {
			bail!("expected `tags(registry) => (tag: [entry, ...], gone: drop)`");
		};
		let registry = entry_name(registry)?;
		let mut tags = BTreeMap::new();
		for (name, value) in fields {
			let name = name.as_str().to_owned();
			let at = || format!("tags({registry}): {}", shown(&name));
			let change = Change::parse(value).with_context(at)?;
			let at = at();
			ensure!(tags.insert(name, change).is_none(), "{at} is given twice");
		}
		Ok(Lowered {
			statements: vec![],
			data: Box::new(TagsData { registry, tags }),
			paths: Vec::new(),
		})
	}

	fn generate_rust(
		&self,
		_uses: &[&DefinitionUse],
		_ctx: &DefinitionRustCtx,
	) -> Result<Vec<ExtraModule>> {
		Ok(vec![])
	}
}

type Listed = BTreeMap<String, BTreeMap<String, Vec<String>>>;

pub(crate) struct TagLists {
	versions: Vec<Listed>,
}

impl TagLists {
	pub(crate) fn new(
		data: &MigrationsData,
		lists: &IdLists,
		ctx: &DefinitionRustCtx,
	) -> Result<Self> {
		let uses = ctx.definitions("tags");
		for u in &uses {
			let package = u.namespace[0].as_str();
			ensure!(
				data.versions.iter().any(|v| v.package == package),
				"tags of package {package}, which is no version"
			);
		}
		let mut versions: Vec<Listed> = Vec::new();
		for (i, version) in data.versions.iter().enumerate() {
			let mut listed = versions.last().cloned().unwrap_or_default();
			listed.retain(|registry, _| lists.entries(i, registry).is_some());
			let mut stated = BTreeSet::new();
			for u in uses.iter().filter(|u| u.namespace[0].as_str() == version.package) {
				let t: &TagsData = u.data()?;
				let at = format!("version {}: tags({})", version.name, t.registry);
				ensure!(stated.insert(&t.registry), "{at} are given twice");
				ensure!(
					lists.entries(i, &t.registry).is_some(),
					"{at}: there is no registry({})",
					t.registry
				);
				let tags = listed.entry(t.registry.clone()).or_default();
				for (name, change) in &t.tags {
					let after = change.apply(tags.get(name));
					match after.with_context(|| format!("{at}: {}", shown(name)))? {
						Some(entries) => tags.insert(name.clone(), entries),
						None => tags.remove(name),
					};
				}
			}
			for (registry, tags) in &listed {
				let known = lists.entries(i, registry).expect("others were left out");
				for (tag, entries) in tags {
					let at = || format!("version {}: tags({registry}): {}", version.name, shown(tag));
					for entry in entries {
						let found = match entry.strip_prefix('#') {
							Some(other) => tags.contains_key(other),
							None => known.contains(entry.as_str()),
						};
						ensure!(found, "{}: there is no {}", at(), shown(entry));
					}
					ensure!(!circular(tags, tag, &mut vec![]), "{} holds itself", at());
				}
			}
			versions.push(listed);
		}
		Ok(Self { versions })
	}

	pub(crate) fn changed(&self, data: &MigrationsData, step: usize, dir: Dir) -> bool {
		let renames = data.steps[step].iter().flat_map(|m| &m.tags);
		if renames.flat_map(|(_, r)| r).next().is_some() {
			return true;
		}
		let (from, to) = match dir {
			Dir::Up => (step, step + 1),
			Dir::Down => (step + 1, step),
		};
		self.versions[to].iter().any(|(registry, tags)| {
			let known = self.versions[from].get(registry);
			tags.keys().any(|t| known.is_none_or(|k| !k.contains_key(t)))
		})
	}

	fn renamed(&self, data: &MigrationsData) -> Result<Vec<rust::Tokens>> {
		let mut out = Vec::new();
		for (i, step) in data.steps.iter().enumerate() {
			for (registry, renamed) in step.iter().flat_map(|m| &m.tags) {
				for (old, new) in renamed {
					for (v, tag) in [(i, old), (i + 1, new)] {
						ensure!(
							self.versions[v].get(registry).is_some_and(|t| t.contains_key(tag)),
							"{} -> {}: tags({registry})/renamed({}): version {} has no {}",
							data.versions[i].name,
							data.versions[i + 1].name,
							shown(old),
							data.versions[v].name,
							shown(tag)
						);
					}
					let (version, key) = (&data.variants()[i + 1], variant(registry));
					out.push(quote!((Version::$version, RegistryKey::$key, $(quoted(old)), $(quoted(new)))));
				}
			}
		}
		Ok(out)
	}

	pub(crate) fn module(&self, data: &MigrationsData, lists: &IdLists) -> Result<rust::Tokens> {
		type History<'a> = Vec<(usize, Option<&'a Vec<String>>)>;
		let mut found: BTreeMap<&str, BTreeMap<&str, History>> = BTreeMap::new();
		for (i, listed) in self.versions.iter().enumerate() {
			for (registry, tags) in listed {
				let histories = found.entry(registry).or_default();
				for (tag, entries) in tags {
					let history = histories.entry(tag).or_default();
					if history.last().is_none_or(|(_, e)| *e != Some(entries)) {
						history.push((i, Some(entries)));
					}
				}
			}
			for (registry, histories) in &mut found {
				let tags = listed.get(*registry);
				for (tag, history) in histories {
					let gone = tags.is_none_or(|t| !t.contains_key(*tag));
					if gone && history.last().is_some_and(|(_, e)| e.is_some()) {
						history.push((i, None));
					}
				}
			}
		}
		let names: BTreeSet<&str> = self
			.versions
			.iter()
			.flat_map(|v| v.values().flat_map(BTreeMap::values).flatten())
			.map(String::as_str)
			.collect();
		ensure!(names.len() < u16::MAX.into(), "too many entries of tags");
		let index: BTreeMap<&str, usize> = names.iter().copied().zip(0..).collect();
		let variants = data.variants();
		let registries = found.iter().map(|(registry, histories)| {
			let histories = histories.iter().map(|(tag, history)| {
				let since = history.iter().map(|(i, entries)| {
					let entries = match entries {
						None => quote!(None),
						Some(entries) => {
							let entries = entries.iter().map(|e| quote!($(index[e.as_str()]))).collect();
							quote!(Some($(layout::array_at("&[", entries, 4))))
						}
					};
					quote!((Version::$(&variants[*i]), $entries))
				});
				let since = layout::array_at("&[", since.collect(), 3);
				let name = layout::field("name", quote!($(quoted(*tag))));
				layout::record(quote!(TagHistory), vec![name, layout::field("since", since)])
			});
			let histories = layout::array_at("&[", histories.collect(), 2);
			quote!((RegistryKey::$(variant(registry)), $histories))
		});
		let registries = layout::array_at("&[", registries.collect(), 1);
		let renamed = layout::array_at("&[", self.renamed(data)?, 1);
		let became = layout::array_at("&[", lists.replaced(data, |r| found.contains_key(r)), 1);
		Ok(quote! {
			static TAG_ENTRIES: &[&str] = $(layout::array_at("&[", names.iter().map(|n| quote!($(quoted(*n)))).collect(), 1));

			static TAGS: &[(RegistryKey, &[TagHistory])] = $registries;

			type Renames = &'static [(Version, RegistryKey, &'static str, &'static str)];

			static RENAMED_TAGS: Renames = $renamed;

			static REPLACED_ENTRIES: Renames = $became;

			$(runtime(lists.sent()))
		})
	}
}

fn circular<'a>(
	tags: &'a BTreeMap<String, Vec<String>>,
	tag: &'a str,
	above: &mut Vec<&'a str>,
) -> bool {
	if above.contains(&tag) {
		return true;
	}
	above.push(tag);
	let nested = tags.get(tag).into_iter().flatten().filter_map(|e| e.strip_prefix('#'));
	let found = nested.into_iter().any(|t| circular(tags, t, above));
	above.pop();
	found
}

fn runtime(sent: bool) -> rust::Tokens {
	quote! {
		pub trait Tag {
			fn new(name: String, entries: Vec<i32>) -> Self;
			fn parts(self) -> (String, Vec<i32>);
		}

		pub trait TagGroup {
			type Tag: Tag;
			fn new(registry: String, tags: Vec<Self::Tag>) -> Self;
			fn parts(self) -> (String, Vec<Self::Tag>);
		}

		struct TagHistory {
			name: &'static str,
			since: &'static [(Version, Option<&'static [u16]>)],
		}

		impl TagHistory {
			fn at(&self, version: Version) -> Option<&'static [u16]> {
				self.since.iter().rev().find(|(since, _)| *since <= version)?.1
			}
		}

		fn tag_histories(key: RegistryKey) -> &'static [TagHistory] {
			TAGS.iter().find(|(k, _)| *k == key).map_or(&[], |(_, tags)| tags)
		}

		fn tag_ids(
			key: RegistryKey,
			version: Version,
			list: Version,
			tag: &str,
			cx: &crate::Session,
		) -> Vec<i32> {
			let mut names = Vec::new();
			tag_entries(tag_histories(key), version, tag, &mut names);
			let mut ids = Vec::with_capacity(names.len());
			for id in names.into_iter().filter_map(|n| cx.registries.id(list, key.name(), n)) {
				if !ids.contains(&id) {
					ids.push(id);
				}
			}
			ids
		}

		fn tag_entries(tags: &[TagHistory], version: Version, tag: &str, out: &mut Vec<&'static str>) {
			let Ok(at) = tags.binary_search_by_key(&tag, |t| t.name) else {
				return;
			};
			for entry in tags[at].at(version).into_iter().flatten() {
				let entry = TAG_ENTRIES[usize::from(*entry)];
				match entry.strip_prefix('#') {
					Some(other) => tag_entries(tags, version, other, out),
					None => out.push(entry),
				}
			}
		}

		fn bare(name: &str) -> &str {
			name.strip_prefix("minecraft:").unwrap_or(name)
		}

		fn renames(
			list: Renames,
			key: RegistryKey,
			from: Version,
			to: Version,
		) -> impl Iterator<Item = (&'static str, &'static str)> + Clone {
			list.iter()
				.filter(move |(newer, k, ..)| *newer == from.max(to) && *k == key)
				.map(move |(_, _, old, new)| if from < to { (*old, *new) } else { (*new, *old) })
		}

		fn sent(key: RegistryKey, version: Version) -> bool {
			$(match sent {
				true => key.contents(version).is_some(),
				false => {
					let _ = (key, version);
					false
				}
			})
		}

		fn converted_tags<A: Tag, B: Tag>(
			tags: Vec<A>,
			key: RegistryKey,
			from: Version,
			to: Version,
			cx: &crate::Session,
		) -> Vec<B> {
			let learned = |version| cx.registries.learned(version, key.name());
			let unknown = |version| sent(key, version) && !learned(version);
			let known = key.list(from).is_some();
			let sent_on = sent(key, from) && (unknown(from) || unknown(to));
			let kept = !known || key.list(to).is_none() || sent_on;
			let listed = ![from, to].into_iter().any(|v| sent(key, v) || learned(v));
			let remap = |id: i32, from, to| match listed {
				true => key.remap(from, to, u32::try_from(id).ok()?).map(|id| id as i32),
				false => cx.registries.remap(key, from, to, id),
			};
			let id = |version, name: &str| cx.registries.id(version, key.name(), name);
			let replaced: Vec<(i32, i32)> = renames(REPLACED_ENTRIES, key, from, to)
				.filter_map(|(a, b)| Some((id(from, a)?, id(to, b)?)))
				.collect();
			let histories = tag_histories(key);
			let find = |tag: &str| histories.binary_search_by_key(&tag, |t| t.name).ok();
			let renamed = renames(RENAMED_TAGS, key, from, to);
			let mut given = vec![false; histories.len()];
			let mut out: Vec<B> = Vec::with_capacity(tags.len());
			for tag in tags {
				let (mut name, mut entries) = tag.parts();
				if let Some((_, new)) = renamed.clone().find(|(old, _)| *old == bare(&name)) {
					name = format!("minecraft:{new}");
				}
				if let Some(at) = find(bare(&name)) {
					given[at] = true;
				}
				if !kept {
					let added: Vec<i32> = replaced
						.iter()
						.filter(|(old, _)| entries.contains(old))
						.map(|(_, new)| *new)
						.collect();
					entries.retain_mut(|id| {
						let old = *id;
						remap(old, from, to)
							.filter(|new| remap(*new, to, from) == Some(old))
							.map(|new| *id = new)
							.is_some()
					});
					for id in added {
						if !entries.contains(&id) {
							entries.push(id);
						}
					}
				}
				out.push(B::new(name, entries));
			}
			for (tag, _) in histories.iter().zip(given).filter(|(t, given)| !given && t.at(to).is_some()) {
				let before = renamed.clone().find(|(_, new)| *new == tag.name).map_or(tag.name, |(old, _)| old);
				let list = if known && kept { from } else { to };
				let entries = match find(before).and_then(|at| histories[at].at(from)) {
					Some(_) => Vec::new(),
					None => tag_ids(key, to, list, tag.name, cx),
				};
				out.push(B::new(format!("minecraft:{}", tag.name), entries));
			}
			out
		}

		pub fn tag_groups<A: Tag, G: TagGroup>(
			groups: impl DoubleEndedIterator<Item = (String, Vec<A>)>,
			from: Version,
			to: Version,
			complete: bool,
			cx: &crate::Session,
		) -> Vec<G> {
			let mut given = [false; RegistryKey::ALL.len()];
			let mut out: Vec<G> = Vec::new();
			for (registry, tags) in groups.rev() {
				let Some(key) = RegistryKey::of(bare(&registry)) else {
					let tags = tags.into_iter().map(|t| {
						let (name, entries) = t.parts();
						G::Tag::new(name, entries)
					});
					out.push(G::new(registry, tags.collect()));
					continue;
				};
				let gone = key.list(from).is_some() && key.list(to).is_none();
				if !std::mem::replace(&mut given[key as usize], true) && !gone {
					out.push(G::new(registry, converted_tags(tags, key, from, to, cx)));
				}
			}
			out.reverse();
			for (key, tags) in TAGS.iter().filter(|(key, _)| complete && !given[*key as usize]) {
				if tags.iter().any(|t| t.at(to).is_some()) {
					let tags = converted_tags(Vec::<A>::new(), *key, from, to, cx);
					out.push(G::new(format!("minecraft:{}", key.name()), tags));
				}
			}
			out
		}

		pub fn vanilla_tags<T: Tag>(key: RegistryKey, version: Version, cx: &crate::Session) -> Vec<T> {
			let histories = tag_histories(key);
			let known = histories.iter().filter(|tag| tag.at(version).is_some());
			let tags = known.map(|tag| {
				T::new(format!("minecraft:{}", tag.name), tag_ids(key, version, version, tag.name, cx))
			});
			tags.collect()
		}

		pub fn missing_tags<G: TagGroup>(from: Version, to: Version, cx: &crate::Session) -> Vec<G> {
			let groups = TAGS.iter().map(|(key, _)| {
				let tags: Vec<G::Tag> = vanilla_tags(*key, from, cx);
				(format!("minecraft:{}", key.name()), tags)
			});
			tag_groups(groups.filter(|(_, tags)| !tags.is_empty()), from, to, true, cx)
		}
	}
}
