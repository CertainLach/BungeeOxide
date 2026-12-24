use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use pds2_core::ast::{Block, Item, Value};

use super::Dir;
use super::functions::{self, Functions};
use super::metadata::{MetadataRules, MetadataUse};
use super::state::{EFFECTS, Effect};
use crate::registries::{EntryState, entry_name, metadata_ranges, property_value};

#[derive(Clone, Debug)]
#[allow(clippy::large_enum_variant)]
pub enum Action {
	Drop,
	Default,
	Unsupported,
	Custom(String),
	Both(String),
	Registry(IdRule),
	Tags(TagRule),
	Metadata(MetadataUse),
	Expr(Value),
}

#[derive(Clone, Debug)]
pub struct IdRule {
	pub registry: String,
	pub states: bool,
	pub missing: Missing,
}

#[derive(Clone, Default, Debug)]
pub struct TagRule {
	pub complete: bool,
	pub fields: BTreeMap<String, String>,
}

impl TagRule {
	fn parse(item: &Item) -> Result<Self> {
		ensure!(item.args.positional().is_empty(), "`tags` takes `complete: true` and `field: registry`");
		let mut rule = Self::default();
		for (key, value) in item.args.named_values() {
			let value = entry_name(value)?;
			match key.as_str() {
				"complete" => rule.complete = value == "true",
				field => {
					rule.fields.insert(field.to_owned(), value);
				}
			}
		}
		Ok(rule)
	}
}

#[derive(Clone, Debug)]
pub enum Missing {
	Drop,
	Keep,
	Id(u16),
	Other(Box<Value>),
}

impl IdRule {
	pub(crate) fn plain(registry: &str) -> Self {
		Self {
			registry: registry.to_owned(),
			states: false,
			missing: Missing::Drop,
		}
	}

	fn parse(item: &Item) -> Result<Self> {
		let [registry] = item.args.positional() else {
			bail!("`registry` needs one name");
		};
		let mut rule = Self::plain(&entry_name(registry)?);
		for (key, value) in item.args.named_values() {
			let word = match value {
				Value::Item(i) if i.args.is_empty() => i.name.item.as_str(),
				_ => "",
			};
			match (key.as_str(), value, word) {
				("states", _, "true") => rule.states = true,
				("missing", _, "drop") => {}
				("missing", _, "self") => rule.missing = Missing::Keep,
				("missing", Value::Int(id), _) => rule.missing = Missing::Id(u16::try_from(*id)?),
				("missing", Value::Record(_), _) => {
					rule.missing = Missing::Other(Box::new(value.clone()));
				}
				("missing", Value::Item(i), "") if i.args.positional().is_empty() => {
					rule.missing = Missing::Other(Box::new(value.clone()));
				}
				_ => bail!("`registry` takes `states: true` and `missing: drop`, `self`, an id or what a holder has inline"),
			}
		}
		Ok(rule)
	}
}

#[derive(Clone, Default, Debug)]
pub struct Change {
	pub up: Option<Action>,
	pub down: Option<Action>,
	pub every: bool,
}

impl Change {
	pub(super) fn get(&self, dir: Dir) -> Option<&Action> {
		match dir {
			Dir::Up => self.up.as_ref(),
			Dir::Down => self.down.as_ref(),
		}
	}

	pub(super) fn remove(&mut self, dir: Dir) {
		match dir {
			Dir::Up => self.up = None,
			Dir::Down => self.down = None,
		}
	}
}

#[derive(Clone, Default, Debug)]
pub struct Rules {
	pub path: String,
	pub own: bool,
	pub whole: Change,
	pub added: BTreeMap<String, Change>,
	pub removed: BTreeMap<String, Change>,
	pub converted: BTreeMap<String, Change>,
	pub hooked: BTreeMap<String, Change>,
	pub renamed: BTreeMap<String, String>,
	pub updated: BTreeMap<String, Rules>,
	pub effects: Vec<Effect>,
}

impl Rules {
	fn is_empty(&self) -> bool {
		let given = |c: &Change| c.up.is_some() || c.down.is_some();
		!given(&self.whole)
			&& self.effects.is_empty()
			&& [&self.added, &self.removed, &self.converted, &self.hooked].iter().all(|m| m.is_empty())
			&& self.renamed.is_empty()
			&& self.updated.is_empty()
	}

	fn take_effects(&mut self, all: &mut BTreeSet<String>, out: &mut Vec<(String, Effect)>) {
		let path = &self.path;
		out.extend(self.effects.drain(..).map(|e| (path.clone(), e)));
		self.updated.retain(|_, nested| {
			let had = out.len();
			nested.take_effects(all, out);
			let gone = out.len() > had && nested.is_empty();
			if gone {
				all.remove(&nested.path);
			}
			!gone
		});
	}

	pub(super) fn hooks(&self, out: &mut BTreeSet<String>) {
		let given = self.hooked.values().flat_map(|c| [&c.up, &c.down]).flatten();
		out.extend(given.filter_map(|a| match a {
			Action::Custom(f) | Action::Both(f) => Some(f.clone()),
			_ => None,
		}));
		self.updated.values().for_each(|r| r.hooks(out));
	}

	pub(super) fn applies(&self, dir: Dir) -> bool {
		self.own
			|| self.whole.every && self.whole.get(dir).is_some()
			|| self.converted.values().any(|c| c.get(dir).is_some())
			|| self.updated.values().any(|u| u.applies(dir))
	}

	pub(super) fn changes(&self, dir: Dir) -> bool {
		self.whole.get(dir).is_some()
			|| self.converted.values().any(|c| c.get(dir).is_some())
			|| !(self.added.is_empty() && self.removed.is_empty() && self.renamed.is_empty())
	}

	pub(super) fn active(&self, dir: Dir) -> bool {
		self.applies(dir)
			|| self.hooked.values().any(|c| c.get(dir).is_some())
			|| self.updated.values().any(|u| u.active(dir))
	}

	pub(super) fn yield_to(&mut self, own: &Rules) {
		self.converted.retain(|name, _| {
			![&own.converted, &own.added, &own.removed]
				.iter()
				.any(|m| m.contains_key(name))
				&& !own.renamed.iter().any(|(old, new)| old == name || new == name)
		});
		for (name, nested) in &mut self.updated {
			if let Some(own) = own.updated.get(name) {
				nested.yield_to(own);
			}
		}
	}

	fn disown(&mut self) -> Result<()> {
		ensure!(
			[&self.whole.up, &self.whole.down]
				.into_iter()
				.flatten()
				.all(|a| matches!(a, Action::Custom(_) | Action::Both(_) | Action::Registry(_) | Action::Tags(_) | Action::Expr(_)))
				&& self.added.is_empty()
				&& self.removed.is_empty()
				&& self.renamed.is_empty(),
			"{}: rules for every step can only be `hooked`, `updated`, `converted` with an expression or a type's `custom(...)`, `registry(...)` or `tags`",
			self.path
		);
		for (name, change) in &self.converted {
			let given: Vec<_> = [&change.up, &change.down].into_iter().flatten().collect();
			ensure!(
				!given.is_empty() && given.iter().all(|a| matches!(a, Action::Expr(_) | Action::Metadata(_))),
				"{}: converted({name}) in `every` needs an expression",
				self.path
			);
		}
		self.own = false;
		self.whole.every = self.whole.up.is_some() || self.whole.down.is_some();
		self.updated.values_mut().try_for_each(Rules::disown)
	}
}

fn first_name(item: &Item) -> Result<String> {
	match item.args.positional().first() {
		Some(Value::Item(i)) => Ok(i.name.item.as_str().to_owned()),
		_ => bail!("`{:?}` needs a name", item.name),
	}
}

pub(super) fn action(item: &Item, key: &str, fns: &Functions) -> Result<Option<Action>> {
	let Some((_, v)) = item.args.named_values().find(|(n, _)| n.as_str() == key) else {
		return Ok(None);
	};
	let v = &fns.expand(v)?;
	Ok(Some(match v {
		Value::Item(i) if i.name.item.as_str() == "drop" && i.args.is_empty() => Action::Drop,
		Value::Item(i) if i.name.item.as_str() == "default" && i.args.is_empty() => Action::Default,
		Value::Item(i) if i.name.item.as_str() == "unsupported" && i.args.is_empty() => {
			Action::Unsupported
		}
		Value::Item(i) if i.name.item.as_str() == "custom" => {
			Action::Custom(first_name(i).unwrap_or_default())
		}
		Value::Item(i) if i.name.item.as_str() == "registry" => Action::Registry(IdRule::parse(i)?),
		Value::Item(i) if i.name.item.as_str() == "tags" && i.block.is_empty() => Action::Tags(TagRule::parse(i)?),
		Value::Item(i) if i.name.item.as_str() == "metadata" && i.block.is_empty() => {
			Action::Metadata(MetadataUse::parse(i, fns)?)
		}
		v => Action::Expr(v.clone()),
	}))
}

pub(super) fn change(item: &Item, name: Option<&str>, fns: &Functions) -> Result<Change> {
	for (key, _) in item.args.named_values() {
		ensure!(
			matches!(key.as_str(), "up" | "down" | "both" | "to"),
			"unknown argument `{key}`, expected `up`, `down` or `both`"
		);
	}
	let (mut up, mut down) = (action(item, "up", fns)?, action(item, "down", fns)?);
	if let Some(both) = action(item, "both", fns)? {
		ensure!(up.is_none() && down.is_none(), "`both` stands instead of `up` and `down`");
		let both = match both {
			Action::Custom(f) => Action::Both(f),
			both => both,
		};
		(up, down) = (Some(both.clone()), Some(both));
	}
	let inverse = |a: &Option<Action>| {
		matches!(a, Some(Action::Expr(v)) if functions::word(v) == Some("inverse"))
	};
	for (own, other) in [(inverse(&up), 1), (inverse(&down), 0)] {
		if !own {
			continue;
		}
		let given = if other == 0 { &up } else { &down };
		let Some(Action::Expr(v)) = given else {
			bail!("`inverse` needs an expression for the other direction");
		};
		let read = match name {
			Some(name) if !functions::whole(v) => functions::field(name),
			_ => Value::new_simple_item("self"),
		};
		let back = functions::inverse(v, name.unwrap_or_default(), &read)?;
		*(if other == 0 { &mut down } else { &mut up }) = Some(Action::Expr(back));
	}
	Ok(Change {
		up,
		down,
		every: false,
	})
}

fn parse_rules(
	item: &Item,
	path: String,
	all: &mut BTreeSet<String>,
	fns: &Functions,
) -> Result<Rules> {
	all.insert(path.clone());
	let mut r = Rules {
		path: path.clone(),
		own: true,
		whole: change(item, None, fns).with_context(|| path.clone())?,
		..Default::default()
	};
	for stmt in &item.block.statements {
		let Some(Value::Item(op)) = stmt.items.first() else {
			bail!("{path}: expected a rule");
		};
		let name = first_name(op)?;
		let kind = op.name.item.as_str();
		let key = format!("{path}/{kind}({name})");
		if EFFECTS.contains(&kind) {
			r.effects.push(Effect::parse(op, fns).with_context(|| key)?);
			continue;
		}
		all.insert(key.clone());
		let changed = || change(op, Some(&name), fns).with_context(|| key.clone());
		match kind {
			"added" => merge_change(r.added.entry(name.clone()).or_default(), changed()?, &key)?,
			"removed" => merge_change(r.removed.entry(name.clone()).or_default(), changed()?, &key)?,
			"converted" => merge_change(r.converted.entry(name.clone()).or_default(), changed()?, &key)?,
			"hooked" => {
				let c = change(op, None, fns)?;
				for a in [&c.up, &c.down].into_iter().flatten() {
					ensure!(
						matches!(a, Action::Custom(_) | Action::Both(_)),
						"{key}: a hook should be custom(...)"
					);
				}
				merge_change(r.hooked.entry(name).or_default(), c, &key)?
			}
			"renamed" => {
				let (_, to) = op
					.args
					.named_values()
					.find(|(n, _)| n.as_str() == "to")
					.ok_or_else(|| anyhow!("{key}: needs `to: <new name>`"))?;
				let Value::Item(to) = to else {
					bail!("{key}: `to` should be a name");
				};
				r.renamed.insert(name, to.name.item.as_str().to_owned());
			}
			"updated" => {
				all.remove(&key);
				let nested = parse_rules(op, format!("{path}/{name}"), all, fns)?;
				match r.updated.get_mut(&name) {
					Some(existing) => merge_rules(existing, nested)?,
					None => {
						r.updated.insert(name.clone(), nested);
					}
				}
			}
			k => bail!("{path}: unknown rule `{k}`"),
		}
	}
	Ok(r)
}

fn merge_change(into: &mut Change, from: Change, at: &str) -> Result<()> {
	for (slot, new) in [(&mut into.up, from.up), (&mut into.down, from.down)] {
		if let Some(new) = new {
			ensure!(slot.is_none(), "{at} is given twice");
			*slot = Some(new);
		}
	}
	Ok(())
}

pub(super) fn merge_rules(into: &mut Rules, from: Rules) -> Result<()> {
	into.own |= from.own;
	into.effects.extend(from.effects);
	let given = |c: &Change| c.up.is_some() || c.down.is_some();
	if given(&from.whole) {
		ensure!(
			!given(&into.whole) || into.whole.every == from.whole.every,
			"{}: a step and `every` both replace this conversion",
			into.path
		);
		into.whole.every = from.whole.every;
	}
	merge_change(&mut into.whole, from.whole, &into.path)?;
	for (map, other, kind) in [
		(&mut into.added, from.added, "added"),
		(&mut into.removed, from.removed, "removed"),
		(&mut into.converted, from.converted, "converted"),
		(&mut into.hooked, from.hooked, "hooked"),
	] {
		for (name, change) in other {
			let at = format!("{}/{kind}({name})", into.path);
			merge_change(map.entry(name).or_default(), change, &at)?;
		}
	}
	for (old, new) in from.renamed {
		ensure!(
			into.renamed.insert(old.clone(), new).is_none(),
			"{}/renamed({old}) is given twice",
			into.path
		);
	}
	for (name, nested) in from.updated {
		match into.updated.get_mut(&name) {
			Some(existing) => merge_rules(existing, nested)?,
			None => {
				into.updated.insert(name, nested);
			}
		}
	}
	Ok(())
}

#[derive(Clone, Default, Debug)]
pub struct RegistryRules {
	pub added: BTreeMap<String, Option<EntryState>>,
	pub removed: BTreeMap<String, Option<EntryState>>,
	pub renamed: BTreeMap<String, String>,
	pub states: Vec<(Dir, EntryState, EntryState)>,
	pub values: BTreeMap<(Dir, String), Vec<(String, String)>>,
	pub variants: Vec<Variants>,
	pub flattened: Vec<(String, Vec<(u16, u16)>, EntryState)>,
}

#[derive(Clone, Debug)]
pub struct Variants {
	pub(crate) dir: Dir,
	pub name: String,
	pub metadata: Vec<(u16, u16)>,
	pub to: Option<EntryState>,
}

pub struct Migration {
	pub rules: BTreeMap<String, Rules>,
	pub registries: BTreeMap<String, RegistryRules>,
	pub tags: BTreeMap<String, BTreeMap<String, String>>,
	pub all: BTreeSet<String>,
	pub needs: BTreeMap<String, String>,
	pub effects: Vec<(String, Effect)>,
	pub metadata: Vec<MetadataRules>,
}

pub(super) fn named<'v>(op: &'v Item, key: &str, at: &str) -> Result<&'v Value> {
	let mut named = op.args.named_values();
	match (named.next(), named.next()) {
		(Some((n, v)), None) if n.as_str() == key => Ok(v),
		_ => bail!("{at}: needs `{key}: ...` and nothing else"),
	}
}

fn substitute(op: &Item, key: &str, at: &str) -> Result<Option<EntryState>> {
	let value = named(op, key, at)?;
	if matches!(value, Value::Item(i) if i.name.item.as_str() == "drop" && i.args.is_empty()) {
		return Ok(None);
	}
	EntryState::parse(value)
		.map(Some)
		.with_context(|| at.to_owned())
}

fn converted(op: &Item, entry: &Value, at: &str, out: &mut RegistryRules) -> Result<()> {
	let from = EntryState::parse(entry).with_context(|| at.to_owned())?;
	let mut any = false;
	for (key, value) in op.args.named_values() {
		let dir = match key.as_str() {
			"up" => Dir::Up,
			"down" => Dir::Down,
			k => bail!("{at}: unknown argument `{k}`, expected up or down"),
		};
		any = true;
		if !from.values.is_empty() {
			let to = EntryState::parse(value).with_context(|| at.to_owned())?;
			out.states.push((dir, from.clone(), to));
			continue;
		}
		let Value::Record(map) = value else {
			bail!("{at}: expected `(value: other, ...)`");
		};
		let map = map
			.iter()
			.map(|(k, v)| Ok((k.as_str().to_owned(), property_value(v)?)))
			.collect::<Result<_>>()
			.with_context(|| at.to_owned())?;
		ensure!(
			out.values.insert((dir, from.name.clone()), map).is_none(),
			"{at} is given twice"
		);
	}
	ensure!(any, "{at}: needs `up` or `down`");
	Ok(())
}

fn registry_rules(name: &str, block: &Block) -> Result<RegistryRules> {
	let mut out = RegistryRules::default();
	for stmt in &block.statements {
		let Some(Value::Item(op)) = stmt.items.first() else {
			bail!("registry({name}): expected a rule");
		};
		let [entry] = op.args.positional() else {
			bail!("registry({name}): `{:?}` needs one name", op.name);
		};
		let kind = op.name.item.as_str();
		if kind == "converted" {
			let at = format!("registry({name})/converted({})", EntryState::parse(entry)?);
			converted(op, entry, &at, &mut out)?;
			continue;
		}
		let entry = EntryState::parse(entry).with_context(|| format!("registry({name})"))?;
		let sides = [("added", Dir::Down), ("removed", Dir::Up)];
		if let (Some(metadata), Some((_, dir))) = (
			&entry.metadata,
			sides.into_iter().find(|(k, _)| *k == kind),
		) {
			let at = format!("registry({name})/{kind}({entry})");
			out.variants.push(Variants {
				dir,
				metadata: metadata_ranges(metadata).with_context(|| at.clone())?,
				to: substitute(op, dir.name(), &at)?,
				name: entry.name,
			});
			continue;
		}
		if let ("renamed", Some(metadata)) = (kind, &entry.metadata) {
			let at = format!("registry({name})/{kind}({entry})");
			let metadata = metadata_ranges(metadata).with_context(|| at.clone())?;
			let to = EntryState::parse(named(op, "to", &at)?).with_context(|| at.clone())?;
			out.flattened.push((entry.name, metadata, to));
			continue;
		}
		ensure!(
			entry.values.is_empty() && entry.metadata.is_none(),
			"registry({name})/{kind}({entry}): only a name fits here"
		);
		let entry = entry.name;
		let at = format!("registry({name})/{kind}({entry})");
		let fresh = match kind {
			"added" => out
				.added
				.insert(entry, substitute(op, "down", &at)?)
				.is_none(),
			"removed" => out
				.removed
				.insert(entry, substitute(op, "up", &at)?)
				.is_none(),
			"renamed" => {
				let to = entry_name(named(op, "to", &at)?).with_context(|| at.clone())?;
				out.renamed.insert(entry, to).is_none()
			}
			k => bail!("registry({name}): unknown rule `{k}`, expected added, removed, renamed or converted"),
		};
		ensure!(fresh, "{at} is given twice");
	}
	Ok(out)
}

fn tag_rules(head: &Item) -> Result<(String, BTreeMap<String, String>)> {
	let [registry] = head.args.positional() else {
		bail!("`tags` needs a registry");
	};
	let registry = entry_name(registry)?;
	let mut out = BTreeMap::new();
	for stmt in &head.block.statements {
		let Some(Value::Item(op)) = stmt.items.first() else {
			bail!("tags({registry}): expected a rule");
		};
		let ("renamed", [old]) = (op.name.item.as_str(), op.args.positional()) else {
			bail!("tags({registry}): expected `renamed(old, to: new)`");
		};
		let old = entry_name(old)?;
		let at = format!("tags({registry})/renamed({old})");
		let new = entry_name(named(op, "to", &at)?)?;
		ensure!(out.insert(old, new).is_none(), "{at} is given twice");
	}
	Ok((registry, out))
}

pub fn parse_migration(block: &Block, shared: &Functions) -> Result<Migration> {
	fn walk(
		block: &Block,
		ns: &mut Vec<String>,
		out: &mut BTreeMap<String, Rules>,
		all: &mut BTreeSet<String>,
		registries: &mut BTreeMap<String, RegistryRules>,
		fns: &Functions,
	) -> Result<()> {
		for stmt in &block.statements {
			let Some(Value::Item(head)) = stmt.items.first() else {
				bail!("expected `namespace`, `updated` or `registry`");
			};
			if head.name.item.as_str() == "fn" {
				ensure!(ns.is_empty(), "`fn` stands outside of namespaces");
				continue;
			}
			if head.name.item.as_str() == "registry" {
				ensure!(ns.is_empty(), "`registry` rules stand outside of namespaces");
				let [name] = head.args.positional() else {
					bail!("`registry` needs a name");
				};
				let name = entry_name(name)?;
				let rules = registry_rules(&name, &head.block)?;
				ensure!(
					registries.insert(name.clone(), rules).is_none(),
					"registry({name}) is given twice"
				);
				continue;
			}
			let name = first_name(head)?;
			match head.name.item.as_str() {
				"namespace" => {
					ns.push(name);
					walk(&head.block, ns, out, all, registries, fns)?;
					ns.pop();
				}
				"updated" => {
					let full = ns
						.iter()
						.chain([&name])
						.cloned()
						.collect::<Vec<_>>()
						.join("::");
					let rules = parse_rules(head, full.clone(), all, fns)?;
					match out.get_mut(&full) {
						Some(existing) => merge_rules(existing, rules)?,
						None => {
							out.insert(full, rules);
						}
					}
				}
				k => bail!("unexpected `{k}` in a migration"),
			}
		}
		Ok(())
	}
	let mut rest = block.clone();
	let mut tags = BTreeMap::new();
	for stmt in &block.statements {
		if let Some(head) = stmt.head().filter(|h| h.head_name() == Some("tags")) {
			let (registry, rules) = tag_rules(head)?;
			ensure!(
				tags.insert(registry.clone(), rules).is_none(),
				"tags({registry}) are given twice"
			);
		}
	}
	let mut metadata = Vec::new();
	let mut metadata_heads = Vec::new();
	for stmt in &block.statements {
		metadata_heads.extend(stmt.head().filter(|h| h.head_name() == Some("metadata")));
	}
	let apart = [Some("tags"), Some("metadata")];
	rest.statements.retain(|s| !apart.contains(&s.head().and_then(Item::head_name)));
	let block = &rest;
	let mut fns = shared.clone();
	for stmt in &block.statements {
		if let Some((Value::Item(head), chain)) = stmt.items.split_first()
			&& head.name.item.as_str() == "fn"
		{
			fns.define(head, chain)?;
		}
	}
	let mut rules = BTreeMap::new();
	let mut all = BTreeSet::new();
	for head in metadata_heads {
		metadata.push(MetadataRules::parse(head, &fns, &mut all)?);
	}
	let mut registries = BTreeMap::new();
	walk(
		block,
		&mut Vec::new(),
		&mut rules,
		&mut all,
		&mut registries,
		&fns,
	)?;
	let mut effects = Vec::new();
	rules.retain(|path, r| {
		r.take_effects(&mut all, &mut effects);
		let gone = !effects.is_empty() && r.is_empty();
		if gone {
			all.remove(path);
		}
		!gone
	});
	Ok(Migration {
		rules,
		registries,
		tags,
		all,
		needs: BTreeMap::new(),
		effects,
		metadata,
	})
}

fn need(op: &Item, needs: &mut BTreeMap<String, String>) -> Result<()> {
	let name = first_name(op)?;
	let at = format!("hook({name})");
	let Value::Item(test) = named(op, "when", &at)? else {
		bail!("{at}: `when` is `bytes(...)`");
	};
	ensure!(
		test.name.item.as_str() == "bytes" && op.block.is_empty(),
		"{at}: `when` is `bytes(...)`"
	);
	let test = first_name(test).with_context(|| at.clone())?;
	ensure!(needs.insert(name, test).is_none(), "{at} is given twice");
	Ok(())
}

pub fn parse_every(block: &Block, shared: &Functions) -> Result<Migration> {
	let mut needs = BTreeMap::new();
	let mut rules = block.clone();
	let mut failed = Ok(());
	rules.statements.retain(|s| match s.head() {
		Some(op) if op.head_name() == Some("hook") => {
			if failed.is_ok() {
				failed = need(op, &mut needs);
			}
			false
		}
		_ => true,
	});
	failed?;
	let mut m = parse_migration(&rules, shared)?;
	m.needs = needs;
	ensure!(
		m.registries.is_empty() && m.tags.is_empty(),
		"entries of a registry change in one step, not in every one"
	);
	m.rules.values_mut().try_for_each(Rules::disown)?;
	Ok(m)
}
