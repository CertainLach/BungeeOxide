use std::collections::{BTreeMap, BTreeSet};

use genco::lang::rust;
use genco::prelude::*;
use pds2_core::ast::Ident;
use pds2_core::generator::common::scalar_of;
use pds2_core::generator::layout;
use pds2_core::hir::TypeId;
use pds2_core::mir;
use pds2_core::specializer::Scalar;
use pds2_specializer_protodef::union::{self, ArmMatch};

use super::super::Dir;
use super::super::metadata::{MetadataRules, MetadataUse};
use super::super::rules::{Action, Rules};
use super::expr::Place as Rule;
use super::{Conv, ConvFn, Gen, Place, Step, mentions_self, native, stored_fields};
use crate::registries::variant;

const PLAIN: &[&str] = &["byte", "short", "int", "long", "float", "boolean"];
const KEY: &str = "key";
const TYPE: &str = "type";
const ENTRY_VALUE: &str = "value";

type Kinds<'n> = BTreeSet<(&'n str, Option<&'n str>)>;

struct Changed<'n> {
	key: &'n str,
	new: &'n str,
	from: String,
	to: String,
	action: &'n Action,
	path: String,
	usual: bool,
	kinds: Kinds<'n>,
}

#[derive(Default)]
struct Table<'n> {
	having: BTreeMap<&'n str, BTreeSet<&'n str>>,
	changed: Vec<Changed<'n>>,
	renamed: BTreeMap<(bool, &'n str, &'n str), Kinds<'n>>,
}

impl Gen<'_> {
	pub(super) fn metadata_rules(&self, step: usize) -> Vec<(&MetadataRules, bool)> {
		let own = self.data.steps[step].iter().flat_map(|m| &m.metadata);
		let every = self.data.every.iter().filter(|e| e.from <= step && step < e.until);
		own.map(|r| (r, false))
			.chain(every.flat_map(|e| &e.migration.metadata).map(|r| (r, true)))
			.collect()
	}

	fn sides(step: usize, dir: Dir) -> (usize, usize) {
		match dir {
			Dir::Up => (step, step + 1),
			Dir::Down => (step + 1, step),
		}
	}

	fn layout(&self, version: usize, name: &str) -> BTreeMap<u16, (&str, &str)> {
		self.entry_names.keys[version].of(name).unwrap_or_default()
	}

	fn holds(&self, r: &MetadataRules, step: usize, dir: Dir, from: &str, to: &str) -> bool {
		let (a, b) = Self::sides(step, dir);
		let keys = &self.entry_names.keys;
		let of = [keys[a].classes(from), keys[b].classes(to)];
		of.iter().flatten().any(|class| r.of.iter().any(|name| name == class))
	}

	fn metadata_list(&self, id: TypeId) -> Option<(TypeId, TypeId)> {
		let entry = self.resolve(self.element(self.resolve(id))?);
		let fields = stored_fields(self.types, entry)?;
		let (_, value) = fields.into_iter().find(|(name, _)| name == ENTRY_VALUE)?;
		let value = self.resolve(value);
		native(self.types, value).and_then(union::view)?;
		Some((entry, value))
	}

	pub(super) fn quiet_metadata(&self, index: usize, step: &Step) -> Vec<(String, String, Dir)> {
		let mut out = Vec::new();
		for (path, rules) in step.rules {
			for (field, change) in &rules.converted {
				for dir in [Dir::Up, Dir::Down] {
					if !matches!(change.get(dir), Some(Action::Metadata(_))) {
						continue;
					}
					let (a, b) = Self::sides(index, dir);
					let [from, to] = [a, b].map(|v| {
						let packet = self.resolve(self.type_named(path, v)?);
						self.child(packet, field).map(|id| self.resolve(id))
					});
					let same = from.is_some() && from == to
						&& from.is_some_and(|id| self.passes(step, dir, id).is_some())
						&& self.same_metadata(index, dir);
					if from.is_none() || to.is_none() || same {
						self.used(format!("{path}/converted({field})"));
						out.push((path.clone(), field.clone(), dir));
					}
				}
			}
		}
		out
	}

	fn same_metadata(&self, step: usize, dir: Dir) -> bool {
		let (a, b) = Self::sides(step, dir);
		self.entry_names.known(a).iter().all(|from| {
			let Some(to) = self.entry_names.next(step, dir, from) else {
				return true;
			};
			self.layout(a, from) == self.layout(b, to) && !self.converts_some(step, dir, from, to)
		})
	}

	fn converts_some(&self, step: usize, dir: Dir, from: &str, to: &str) -> bool {
		let (a, _) = Self::sides(step, dir);
		let keys: BTreeSet<&str> = self.layout(a, from).into_values().map(|(name, _)| name).collect();
		self.metadata_rules(step).into_iter().any(|(r, every)| {
			let mut given = r.converted.iter().filter(|(k, c)| keys.contains(k.as_str()) && c.get(dir).is_some());
			let whole = r.whole.get(dir).is_some();
			let kept = every && given.clone().all(|(_, c)| self.idle(step, dir, c.get(dir)));
			(whole || given.next().is_some() && !kept) && self.holds(r, step, dir, from, to)
		})
	}

	fn idle(&self, step: usize, dir: Dir, action: Option<&Action>) -> bool {
		let Some(Action::Expr(v)) = action else {
			return false;
		};
		let mut types = Vec::new();
		super::super::functions::converted_types(v, &mut types);
		let (from, to) = Self::sides(step, dir);
		!types.is_empty()
			&& types.iter().all(|name| {
				let [a, b] = [from, to].map(|v| self.type_named(name, v).map(|id| self.resolve(id)));
				a.is_none() || b.is_none() || a == b && !self.idle_types.borrow().contains(&(step, dir, name.clone()))
			})
	}

	fn arm_named(dir: Dir, value: Option<&Rules>, name: &str) -> String {
		let renamed = value.and_then(|r| match dir {
			Dir::Up => r.renamed.get(name),
			Dir::Down => r.renamed.iter().find(|(_, new)| *new == name).map(|(old, _)| old),
		});
		renamed.cloned().unwrap_or_else(|| name.to_owned())
	}

	fn table<'s>(&'s self, step: &Step, dir: Dir, value: Option<&Rules>, at: &str) -> Table<'s> {
		let (a, b) = Self::sides(step.index, dir);
		let mut out = Table::default();
		let mut missing: BTreeMap<(&str, String, String), Vec<&str>> = BTreeMap::new();
		let rules = self.metadata_rules(step.index);
		for from in self.entry_names.known(a) {
			let layout = self.layout(a, from);
			for (key, _) in layout.values() {
				out.having.entry(key).or_default().insert(from.as_str());
			}
			let usual = self.entry_names.next(step.index, dir, from);
			let mut seen: BTreeMap<&str, (&str, Option<String>)> = BTreeMap::new();
			for to in usual.into_iter().chain(self.entry_names.others(step.index, dir, from)) {
				let target: BTreeMap<&str, &str> = self.layout(b, to).into_values().collect();
				let here: Vec<_> = rules
					.iter()
					.filter(|(r, _)| self.holds(r, step.index, dir, from, to))
					.collect();
				for (key, ty) in layout.values() {
					let new = here.iter().flat_map(|(r, _)| r.renamed.iter().map(move |n| (r, n))).find_map(
						|(r, (old, new))| match dir {
							Dir::Up if old == key => Some((r, old, new.as_str())),
							Dir::Down if new == key => Some((r, old, old.as_str())),
							_ => None,
						},
					);
					if let Some((r, old, _)) = new {
						self.used(format!("{}/renamed({old})", r.path));
					}
					let renamed = new.is_some();
					let new = new.map_or(*key, |(_, _, new)| new);
					let newer = if dir == Dir::Up { new } else { key };
					let rule = here.iter().find_map(|(r, every)| {
						let (_, change) = r.converted.iter().find(|(k, _)| k == newer)?;
						let action = change.get(dir);
						if target.contains_key(new) {
							self.used(format!("{}/converted({newer})", r.path));
						}
						Some((r, action?)).filter(|_| !*every || !self.idle(step.index, dir, action))
					});
					let Some(to_ty) = target.get(new) else {
						continue;
					};
					if usual != Some(to) && !renamed && rule.is_none() {
						if seen.get(key).is_some_and(|(name, path)| name != key || path.is_some()) {
							self.error(format!("{at}: {from}: {key} has a rule, but not when it becomes {to}"));
						}
						continue;
					}
					let path = rule.map(|(r, _)| format!("{at}, {}/converted({newer})", r.path));
					let other = seen.get(key).is_some_and(|had| *had != (new, path.clone()));
					let kind = (from.as_str(), other.then_some(to));
					if !other {
						seen.insert(key, (new, path));
					}
					let known = other && seen.get(key).is_some_and(|(had, _)| *had == new);
					if new != *key && !known {
						out.renamed.entry((!other, key, new)).or_default().insert(kind);
					}
					if let Some((r, action)) = rule {
						let path = format!("{at}, {}/converted({newer})", r.path);
						let same = out.changed.iter_mut().find(|c| {
							c.key == *key && c.new == new && c.from == *ty && c.to == *to_ty && c.path == path && c.usual == !other
						});
						match same {
							Some(c) => {
								c.kinds.insert(kind);
							}
							None => out.changed.push(Changed {
								key,
								new,
								from: (*ty).to_owned(),
								to: (*to_ty).to_owned(),
								action,
								path,
								usual: !other,
								kinds: [kind].into(),
							}),
						}
						continue;
					}
					let plain = |ty: &str| PLAIN.contains(&ty);
					let own = Self::arm_named(dir, value, ty);
					if own != *to_ty && !(plain(ty) && plain(to_ty)) {
						let at = ((*key), own, (*to_ty).to_owned());
						missing.entry(at).or_default().push(from.as_str());
					}
				}
			}
		}
		out.changed.sort_by_key(|c| c.usual);
		for ((key, from, to), of) in missing {
			self.error(format!(
				"{at}: metadata of {}: {key} is {from} and becomes {to}, add `converted({key}, {}: ...)`",
				of.join(", "),
				dir.name()
			));
		}
		out
	}

	fn guard(&self, table: &Table, key: &str, kinds: &Kinds) -> rust::Tokens {
		let any: BTreeSet<&str> = kinds.iter().filter(|(_, to)| to.is_none()).map(|(from, _)| *from).collect();
		if table.having.get(key) == Some(&any) {
			return quote!();
		}
		let mut when = Vec::new();
		if !any.is_empty() {
			when.push(quote!(matches!(of.from, $(self.names(any)))));
		}
		for (from, to) in kinds.iter().filter_map(|(from, to)| Some((from, (*to)?))) {
			let (from, to) = (variant(from), variant(to));
			when.push(quote!(matches!((of.from, of.to), (EntityTypeName::$from, Some(EntityTypeName::$to)))));
		}
		quote!($[' ']if $(layout::binary(when, "||", 0, quote!())))
	}

	fn names<'n>(&self, names: impl IntoIterator<Item = &'n str>) -> rust::Tokens {
		let names = names.into_iter().map(|n| quote!(EntityTypeName::$(variant(n))));
		layout::binary(names.collect(), "|", 0, quote!())
	}

	pub(super) fn converted_metadata(
		&self,
		step: &Step,
		dir: Dir,
		from: TypeId,
		to: TypeId,
		at: &str,
	) -> Option<String> {
		let (from, to) = (self.resolve(from), self.resolve(to));
		let name = format!("{}_{}_{}", dir.name(), step.label, "metadata");
		if self.metadata.borrow().contains(&(step.index, dir, from, to)) {
			self.call(&name);
			return Some(name);
		}
		let (Some((entry, old)), Some((new_entry, new))) = (self.metadata_list(from), self.metadata_list(to)) else {
			self.error(format!("{at}: `metadata` converts lists of entries with a `{KEY}` and a union as `{ENTRY_VALUE}`"));
			return None;
		};
		if self.metadata.borrow().iter().any(|(s, d, ..)| *s == step.index && *d == dir) {
			self.error(format!("{at}: a version has two lists of metadata"));
			return None;
		}
		self.metadata.borrow_mut().insert((step.index, dir, from, to));
		self.metadata_entries.borrow_mut().extend([(entry, old), (new_entry, new)]);
		self.call(&name);
		self.current.borrow_mut().push(name.clone());
		let done = self.metadata_function(step, dir, &name, (from, to), (old, new), at);
		self.current.borrow_mut().pop();
		done.map(|()| name)
	}

	fn metadata_function(
		&self,
		step: &Step,
		dir: Dir,
		name: &str,
		(from, to): (TypeId, TypeId),
		(old, new): (TypeId, TypeId),
		at: &str,
	) -> Option<()> {
		let list = self.base_name(from).and_then(|b| step.rules.get(b));
		let entry = self.element(from).and_then(|entry| self.base_name(entry));
		let items = entry.and_then(|name| step.rules.get(name));
		let items = items.or_else(|| list?.updated.get("items"));
		let nested = items.and_then(|r| r.updated.get(ENTRY_VALUE));
		for r in [list, items].into_iter().flatten() {
			self.used(r.path.clone());
		}
		let value_rules = nested.or_else(|| step.rules.get(self.base_name(old)?));
		for (version, value) in [Self::sides(step.index, dir).0, Self::sides(step.index, dir).1].into_iter().zip([old, new]) {
			self.check_types(version, value);
		}
		let table = self.table(step, dir, value_rules, at);
		let mut hooks = Vec::new();
		if let Some(r) = list {
			let place = Place {
				t: quote!(v),
				deref: 0,
			};
			self.hook_tree(dir, Self::sides(step.index, dir), from, r, place, 0, &mut hooks);
		}
		let conv = self.convert(step, dir, old, new, nested, false, &format!("{at}/{ENTRY_VALUE}"));
		let (old_ty, new_ty) = (self.names.ty(old), self.names.ty(new));
		let key = |name: &str| quote!(MetadataKey::$(variant(name)));
		let mut arms = Vec::new();
		for c in &table.changed {
			let guard = self.guard(&table, c.key, &c.kinds);
			let arm = |id: TypeId, name: &str| {
				let u = native(self.types, id).and_then(union::view)?;
				let found = u.arms.iter().find(|(_, n, _)| n.as_str() == name);
				let found = found.map(|(_, n, ty)| ((*n).clone(), ty.target, self.names.boxed(id, n)));
				if found.is_none() {
					self.error(format!("{}: there is no arm {name} for its type", c.path));
				}
				found
			};
			let ((a, a_ty, a_boxed), (b, b_ty, b_boxed)) = (arm(old, &c.from)?, arm(new, &c.to)?);
			let place = Rule {
				step,
				dir,
				src: a_ty,
				owner: Some(if a_boxed { quote!(*p) } else { quote!(p) }),
				rules: None,
				root: false,
				arm: None,
				at: &c.path,
			};
			let value = self.field_value(c.action, &place, b_ty)?;
			let bind = match (mentions_self(&layout::text(&value)), a_boxed) {
				(false, _) => quote!(),
				(true, true) => quote!(let value = &*p;),
				(true, false) => quote!(let value = &p;),
			};
			let value = if b_boxed { quote!(Box::new($value)) } else { value };
			let pattern = quote!(($(key(c.key)), $(&old_ty)::$(self.names.variant(old, a.as_str()))(p))$guard);
			let made = quote!($(&new_ty)::$(self.names.variant(new, b.as_str()))($value));
			let made = match matches!(c.action, Action::Drop) {
				true => value_dropped(),
				false => layout::call(quote!(Ok), vec![quote!(($(key(c.new)), $made))]),
			};
			arms.push(layout::arm(pattern, vec![bind], made, 1));
		}
		let mut renamed = Vec::new();
		for ((_, old, new), kinds) in &table.renamed {
			let guard = self.guard(&table, old, kinds);
			renamed.push(quote!($(key(old))$guard => $(key(new)),));
		}
		let renamed = match renamed.is_empty() {
			true => quote!(name),
			false => {
				renamed.push(quote!(_ => name,));
				quote!(match name $(layout::block(renamed)))
			}
		};
		let value = match conv {
			Conv::Identity => quote!(value),
			Conv::Call(f) => quote!($f(value, cx)?),
		};
		let rest = quote!(Ok(($renamed, $value)));
		let body = match arms.is_empty() {
			true => rest,
			false => {
				arms.push(layout::arm(quote!((name, value)), vec![], rest, 1));
				quote!(match (name, value) $(layout::block(arms)))
			}
		};
		self.metadata_code.borrow_mut().push((name.to_owned(), quote! {
			fn $(name)_entry(
				name: MetadataKey,
				value: $(&old_ty),
				of: &MetadataOf,
				cx: &mut crate::Session,
			) -> crate::pds::convert::Result<(MetadataKey, $(&new_ty))> {
				$body
			}
		}));
		let extra = self.metadata_extra(step, dir, new, at)?;
		let [a, b] = self.versions(step, dir);
		let done = quote!(converted_metadata(v, ($a, $b), &of, $(name)_entry, cx));
		let body = match extra {
			None => done,
			Some((first, more)) => quote! {
				$(if !more.is_empty() => let mut more = Vec::new();)
				$(for m in &more join($['\r']) => $m)
				let mut out = $done?;
				$(if !more.is_empty() => out.extend(more);)
				$(for f in first join($['\r']) => $f)
				Ok(out)
			},
		};
		let hidden = quote!(if of.to.is_none() $(layout::block(vec![quote!(return $(value_dropped());)])));
		let body = match hooks.is_empty() {
			true => quote! {
				$hidden
				$body
			},
			false => quote! {
				$hidden
				let mut v = v;
				$(for h in hooks join($['\r']) => $h)
				$body
			},
		};
		self.code.borrow_mut().push(ConvFn {
			at: (step.index, dir),
			name: name.to_owned(),
			params: vec![quote!(v: $(self.names.ty(from))), quote!(of: MetadataOf)],
			ret: self.names.ty(to),
			body,
		});
		Some(())
	}

	fn check_types(&self, version: usize, value: TypeId) {
		let u = native(self.types, value).and_then(union::view).expect("checked before");
		let arms: BTreeSet<&str> = u.arms.iter().map(|(_, name, _)| name.as_str()).collect();
		for entity in self.entry_names.known(version) {
			for (key, ty) in self.layout(version, entity).values().filter(|(_, ty)| !arms.contains(ty)) {
				self.error(format!(
					"version {}: {entity}: the key {key} is {ty}, which is no arm of the metadata's value",
					self.data.versions[version].name
				));
			}
		}
	}

	fn metadata_extra(&self, step: &Step, dir: Dir, new: TypeId, at: &str) -> Option<Option<(Vec<rust::Tokens>, Vec<rust::Tokens>)>> {
		let (a, b) = Self::sides(step.index, dir);
		let of = |r: &MetadataRules| -> BTreeSet<&str> {
			let known = self.entry_names.known(a).iter().map(String::as_str);
			known
				.filter(|from| {
					let to = self.entry_names.next(step.index, dir, from);
					to.is_some_and(|to| self.holds(r, step.index, dir, from, to))
				})
				.collect()
		};
		let all = self.entry_names.known(a).iter();
		let all = all.filter(|from| self.entry_names.next(step.index, dir, from).is_some()).count();
		let when = |r: &MetadataRules, first: bool| {
			let of = of(r);
			let mut when = Vec::new();
			if first {
				when.push(quote!(of.first));
			}
			if of.len() < all {
				when.push(quote!(matches!(of.from, $(self.names(of)))));
			}
			layout::binary(when, "&&", usize::MAX, quote!())
		};
		let (mut firsts, mut more) = (Vec::new(), Vec::new());
		let new_ty = self.names.ty(new);
		let [_, b_version] = self.versions(step, dir);
		for (r, _) in self.metadata_rules(step.index) {
			let given = match dir {
				Dir::Up => &r.added,
				Dir::Down => &r.removed,
			};
			let mut first = Vec::new();
			for (key, change) in given {
				let kind = if dir == Dir::Up { "added" } else { "removed" };
				let at = format!("{at}, {}/{kind}({key})", r.path);
				let Some(action) = change.get(dir) else {
					self.error(format!("{at}: needs `{}: ...`", dir.name()));
					continue;
				};
				let mut types = BTreeSet::new();
				for from in of(r) {
					let to = self.entry_names.next(step.index, dir, from).expect("it holds");
					types.extend(self.layout(b, to).into_values().filter(|(k, _)| k == key).map(|(_, ty)| ty));
				}
				let (Some(ty), None) = (types.pop_first(), types.first()) else {
					self.error(format!("{at}: the entities have no key of this name, or one of two types"));
					continue;
				};
				self.used(format!("{}/{kind}({key})", r.path));
				let u = native(self.types, new).and_then(union::view)?;
				let (_, name, payload) = u.arms.iter().find(|(_, n, _)| n.as_str() == ty)?;
				let place = Rule {
					step,
					dir,
					src: new,
					owner: None,
					rules: None,
					root: false,
					arm: None,
					at: &at,
				};
				let value = self.field_value(action, &place, payload.target)?;
				let value = if self.names.boxed(new, name) { quote!(Box::new($value)) } else { value };
				first.push(quote!(of.fill(&mut out, $(&b_version), MetadataKey::$(variant(key)), $(&new_ty)::$(self.names.variant(new, name.as_str()))($value));));
			}
			if let Some(Action::Custom(f)) = r.whole.get(dir) {
				self.used(r.path.clone());
				let f = self.custom(f);
				more.push(quote! {
					if $(when(r, false)) {
						more.extend($f(&v, &of, cx)?);
					}
				});
			}
			if !first.is_empty() {
				firsts.push(quote! {
					if $(when(r, true)) {
						$(for f in first join($['\r']) => $f)
					}
				});
			}
		}
		Some((!firsts.is_empty() || !more.is_empty()).then_some((firsts, more)))
	}

	pub(super) fn metadata_of(&self, step: &Step, dir: Dir, u: &MetadataUse, place: &Rule) -> Option<rust::Tokens> {
		let state = self.data.states.iter().find(|s| s.name == u.state && s.key.is_some());
		let Some(ty) = state.and_then(|s| s.key.as_ref()) else {
			self.error(format!("{}: there is no state({}) with a key", place.at, u.state));
			return None;
		};
		let (from, _) = Self::sides(step.index, dir);
		let ty = self.type_named(ty, from)?;
		let key = self.rule_number(place, &u.key, ty)?;
		let [a, b] = self.versions(step, dir);
		Some(layout::call(
			quote!(MetadataOf::new),
			vec![
				quote!(&cx.known.$(&u.state)),
				quote!($key as i32),
				a,
				b,
				quote!($(u.first.to_string())),
			],
		))
	}

	fn metadata_tag(&self, value: TypeId) -> Vec<(Ident, rust::Tokens)> {
		let u = native(self.types, value).and_then(union::view).expect("checked before");
		u.arms
			.iter()
			.map(|(tag, name, _)| {
				let tag = match tag {
					ArmMatch::Const(mir::Value::Signed(n)) => quote!($(*n as i64)),
					_ => quote!(),
				};
				((*name).clone(), tag)
			})
			.collect()
	}

	fn metadata_entry(&self, entry: TypeId, value: TypeId) -> Option<rust::Tokens> {
		let fields = stored_fields(self.types, entry)?;
		let place = |wanted: &str| {
			fields.iter().find_map(|(name, id)| {
				if name == wanted {
					return Some((None, *id));
				}
				let nested = stored_fields(self.types, self.resolve(*id))?;
				let (_, inner) = nested.into_iter().find(|(n, _)| n == wanted)?;
				Some((Some((name.clone(), self.resolve(*id))), inner))
			})
		};
		let (key_in, key_ty) = place(KEY)?;
		let tag = place(TYPE);
		let field = |id: TypeId, name: &str| self.names.field(id, name);
		let read = |at: &Option<(String, TypeId)>, name: &str| match at {
			Some((outer, id)) => quote!(self.$(field(entry, outer)).$(field(*id, name))),
			None => quote!(self.$(field(entry, name))),
		};
		let (entry_ty, value_ty) = (self.names.ty(entry), self.names.ty(value));
		let boxed = |name: &str| self.names.boxed(entry, &Ident::new(name));
		let make = |name: &str, v: rust::Tokens| match boxed(name) {
			true => quote!(Box::new($v)),
			false => v,
		};
		let u = native(self.types, value).and_then(union::view)?;
		let ty = tag.as_ref().map(|(_, tag)| {
			let tag = self.resolve(*tag);
			let named = native(self.types, tag).and_then(union::view);
			let mut arms: Vec<rust::Tokens> = self
				.metadata_tag(value)
				.into_iter()
				.zip(&u.arms)
				.map(|((name, number), (_, _, payload))| {
					let bound = match self.types.is_void(self.resolve(payload.target)) {
						true => quote!(),
						false => quote!((_)),
					};
					let made = match named {
						Some(_) => quote!($(self.names.ty(tag))::$(self.names.variant(tag, name.as_str()))),
						None => number,
					};
					quote!($(&value_ty)::$(self.names.variant(value, name.as_str()))$bound => $made,)
				})
				.collect();
			if let Some((name, payload)) = u.default {
				let more = match self.types.is_void(self.resolve(payload.target)) {
					true => quote!(),
					false => quote!(, _),
				};
				arms.push(quote!($(&value_ty)::$(self.names.variant(value, name.as_str()))(t$more) => t.clone(),));
			}
			quote!(let ty = match &value $(layout::block(arms));)
		});
		let mut made = vec![];
		for (name, id) in &fields {
			let value = match name.as_str() {
				KEY => quote!(key as $(self.names.ty(key_ty))),
				TYPE => quote!(ty),
				ENTRY_VALUE => quote!(value),
				_ => {
					let id = self.resolve(*id);
					let inner = stored_fields(self.types, id)?;
					let inner = inner.iter().map(|(n, t)| {
						let given = if n == KEY { quote!(key as $(self.names.ty(*t))) } else { quote!(ty) };
						layout::field(&field(id, n), given)
					});
					layout::record(self.names.ty(id), inner.collect())
				}
			};
			made.push(layout::field(&field(entry, name), make(name, value)));
		}
		let given = match boxed(ENTRY_VALUE) {
			true => quote!(*self.$(field(entry, ENTRY_VALUE))),
			false => quote!(self.$(field(entry, ENTRY_VALUE))),
		};
		Some(quote! {
			impl MetadataEntry for $(&entry_ty) {
				type Value = $value_ty;

				fn new(key: u8, value: Self::Value) -> Self {
					$(ty)
					$(layout::record(entry_ty.clone(), made))
				}

				fn key(&self) -> u8 {
					$(read(&key_in, KEY)) as u8
				}

				fn parts(self) -> (u8, Self::Value) {
					($(read(&key_in, KEY)) as u8, $given)
				}
			}
		})
	}

	fn metadata_value(&self, value: TypeId, types: &BTreeSet<&str>) -> Option<rust::Tokens> {
		let u = native(self.types, value).and_then(union::view)?;
		let ty = self.names.ty(value);
		let arm = |name: &str| quote!($(&ty)::$(self.names.variant(value, name)));
		let mut names = Vec::new();
		let mut casts = Vec::new();
		let scalar = |id: TypeId| scalar_of(self.types, id);
		let plain = || u.arms.iter().filter(|(_, n, _)| PLAIN.contains(&n.as_str()));
		for (_, name, _) in u.arms.iter().filter(|(_, n, _)| types.contains(n.as_str())) {
			names.push(quote!($(arm(name.as_str()))(_) => MetadataType::$(variant(name.as_str())),));
		}
		names.push(quote!(_ => return None,));
		for (_, a, from) in plain() {
			for (_, b, to) in plain().filter(|(_, b, _)| *b != *a) {
				let to_ty = self.names.ty(to.target);
				let float = |s: Option<Scalar>| matches!(s, Some(Scalar::F32 | Scalar::F64));
				let (from, to) = (scalar(from.target), scalar(to.target));
				let made = match (from, to) {
					(from, Some(Scalar::Bool)) if float(from) => quote!(n != 0.0),
					(_, Some(Scalar::Bool)) => quote!(n != 0),
					(Some(Scalar::Bool), to) if float(to) => quote!(u8::from(n) as $to_ty),
					(Some(Scalar::Bool), _) => quote!(n as $to_ty),
					(from, to) if float(from) || float(to) => quote!(n as $to_ty),
					_ => quote!((n as i64).clamp(<$(&to_ty)>::MIN as i64, <$(&to_ty)>::MAX as i64) as $to_ty),
				};
				casts.push(quote!(($(arm(a.as_str()))(n), MetadataType::$(variant(b.as_str()))) => $(arm(b.as_str()))($made),));
			}
		}
		casts.push(quote!(_ => return None,));
		Some(quote! {
			impl MetadataValue for $(&ty) {
				fn ty(&self) -> Option<MetadataType> {
					Some(match self $(layout::block(names)))
				}

				fn cast(self, to: MetadataType) -> Option<Self> {
					if self.ty() == Some(to) {
						return Some(self);
					}
					Some(match (self, to) $(layout::block(casts)))
				}
			}
		})
	}

	pub(super) fn metadata_module(&self) -> Option<rust::Tokens> {
		let lists = self.metadata.borrow();
		if lists.is_empty() {
			return None;
		}
		let mut layouts: Vec<BTreeMap<u16, (&str, &str)>> = Vec::new();
		let mut tables = Vec::new();
		let mut had: BTreeMap<Vec<(&str, usize)>, String> = BTreeMap::new();
		let mut arms = Vec::new();
		let (mut names, mut types) = (BTreeSet::new(), BTreeSet::new());
		for (version, name) in self.version_variants.iter().enumerate() {
			let mut entries = Vec::new();
			for entity in self.entry_names.known(version) {
				let layout = self.layout(version, entity);
				if layout.is_empty() {
					continue;
				}
				names.extend(layout.values().map(|(name, _)| *name));
				types.extend(layout.values().map(|(_, ty)| *ty));
				let at = layouts.iter().position(|l| *l == layout).unwrap_or_else(|| {
					layouts.push(layout);
					layouts.len() - 1
				});
				entries.push((entity.as_str(), at));
			}
			if entries.is_empty() {
				continue;
			}
			let ident = match had.get(&entries) {
				Some(ident) => ident.clone(),
				None => format!("METADATA_{}", name.to_uppercase()),
			};
			arms.push(quote!(Version::$name => $(&ident),));
			if had.insert(entries.clone(), ident.clone()).is_some() {
				continue;
			}
			let entries = entries.into_iter().map(|(entity, at)| quote!((EntityTypeName::$(variant(entity)), $at)));
			let entries = layout::array_at("&[", entries.collect(), 0);
			tables.push(quote!(static $ident: &[(EntityTypeName, u16)] = $entries;));
		}
		arms.push(quote!(_ => &[],));
		let layouts = layouts.iter().map(|l| {
			let keys = l.iter().map(|(at, (name, ty))| {
				quote!(($(*at), MetadataKey::$(variant(name)), MetadataType::$(variant(ty))))
			});
			layout::array_at("&[", keys.collect(), 1)
		});
		let layouts = layout::array_at("&[", layouts.collect(), 0);
		let entries: Vec<rust::Tokens> = self
			.metadata_entries
			.borrow()
			.iter()
			.filter_map(|(entry, value)| self.metadata_entry(*entry, *value))
			.collect();
		let values: BTreeSet<TypeId> = self.metadata_entries.borrow().iter().map(|(_, v)| *v).collect();
		let values: Vec<rust::Tokens> = values.iter().filter_map(|v| self.metadata_value(*v, &types)).collect();
		let root = self.entry_names.keys.iter().rev().find_map(|k| k.root())?;
		let root = quote!(EntityTypeName::$(variant(root)));
		let block = |names: &BTreeSet<&str>| layout::block(names.iter().map(|n| quote!($(variant(n)),)).collect());
		let mut code = self.metadata_code.borrow().clone();
		code.sort_by(|(a, _), (b, _)| a.cmp(b));
		Some(quote! {
			#[derive(Debug, Clone, Copy, PartialEq, Eq)]
			pub enum MetadataKey $(block(&names))

			#[derive(Debug, Clone, Copy, PartialEq, Eq)]
			pub enum MetadataType $(block(&types))

			pub trait MetadataEntry: Sized {
				type Value: MetadataValue;

				fn new(key: u8, value: Self::Value) -> Self;

				fn key(&self) -> u8;

				fn parts(self) -> (u8, Self::Value);
			}

			pub trait MetadataValue: Sized {
				fn ty(&self) -> Option<MetadataType>;

				fn cast(self, to: MetadataType) -> Option<Self>;
			}

			pub struct MetadataOf {
				pub key: i32,
				pub from: EntityTypeName,
				pub to: Option<EntityTypeName>,
				pub first: bool,
			}

			impl MetadataOf {
				pub fn new(known: &Entries, key: i32, from: Version, to: Version, first: bool) -> Self {
					let own = known.get(key, from);
					let shown = match own {
						Some(_) => known.target(key, from, to),
						None => known.get(key, to),
					};
					let (from, to) = match own.or(shown) {
						Some(name) => (name, shown),
						None => ($(&root), Some($root)),
					};
					Self {
						key,
						from,
						to,
						first,
					}
				}

				pub fn fill<E: MetadataEntry>(
					&self,
					list: &mut Vec<E>,
					version: Version,
					name: MetadataKey,
					value: E::Value,
				) {
					let keys = self.to.map_or(&[][..], |of| metadata_keys(version, of));
					let key = keys.iter().find(|(_, n, _)| *n == name).map(|(key, ..)| *key);
					if list.iter().all(|e| Some(e.key()) != key) {
						self.push(list, version, name, value);
					}
				}

				pub fn push<E: MetadataEntry>(
					&self,
					list: &mut Vec<E>,
					version: Version,
					name: MetadataKey,
					value: E::Value,
				) {
					let Some(of) = self.to else {
						return;
					};
					let keys = metadata_keys(version, of);
					if let Some((key, _, ty)) = keys.iter().find(|(_, n, _)| *n == name)
						&& let Some(value) = value.cast(*ty)
					{
						list.push(E::new(*key, value));
					}
				}
			}

			pub fn metadata_keys(
				version: Version,
				of: EntityTypeName,
			) -> &'static [(u8, MetadataKey, MetadataType)] {
				let entities = match version $(layout::block(arms));
				match entities.binary_search_by_key(&of, |(name, _)| *name) {
					Ok(at) => LAYOUTS[entities[at].1 as usize],
					Err(_) => &[],
				}
			}

			pub fn metadata_name(version: Version, of: EntityTypeName, key: u8) -> Option<MetadataKey> {
				let keys = metadata_keys(version, of);
				keys.iter().find(|(at, ..)| *at == key).map(|(_, name, _)| *name)
			}

			fn converted_metadata<A: MetadataEntry, B: MetadataEntry>(
				entries: Vec<A>,
				(from, to): (Version, Version),
				of: &MetadataOf,
				convert: impl Fn(
					MetadataKey,
					A::Value,
					&MetadataOf,
					&mut crate::Session,
				) -> crate::pds::convert::Result<(MetadataKey, B::Value)>,
				cx: &mut crate::Session,
			) -> crate::pds::convert::Result<Vec<B>> {
				let mut out = Vec::with_capacity(entries.len());
				for entry in entries {
					let (key, value) = entry.parts();
					let Some(name) = metadata_name(from, of.from, key) else {
						continue;
					};
					match convert(name, value, of, cx) {
						Ok((name, value)) => of.push(&mut out, to, name, value),
						Err(crate::pds::convert::Error::Dropped) => {}
						Err(e) => return Err(e),
					}
				}
				Ok(out)
			}

			static LAYOUTS: &[&[(u8, MetadataKey, MetadataType)]] = $layouts;

			$(for t in tables join($['\n']) => $t)

			$(for (_, c) in code join($['\n']) => $c)

			$(for e in entries join($['\n']) => $e)

			$(for v in values join($['\n']) => $v)
		})
	}
}

fn value_dropped() -> rust::Tokens {
	quote!(Err(crate::pds::convert::Error::Dropped))
}
