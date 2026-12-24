use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet, HashMap};

use anyhow::{Context as _, Result, bail, ensure};
use genco::lang::{Rust, rust};
use genco::prelude::*;
use pds2_core::ast::{FieldRefSegment, Ident, Value};
use pds2_core::generator::common::scalar_of;
use pds2_core::generator::layout;
use pds2_core::generator::naming::{Case, Scope};
use pds2_core::generator::recursion::{Graph, feedback_vertices};
use pds2_core::generator::rust::{DefinitionRustCtx, RustNames};
use pds2_core::hir::TypeId;
use pds2_core::mir::{self, Expr, TypeKind, TypeMap};
use pds2_core::specializer::expr::Elaborator;
use pds2_core::specializer::{Direction, Scalar, VALUE, specialization_use};
use pds2_specializer_protodef::{container, union};

use crate::chunks;

mod expr;
mod metadata;
mod state;
mod tags;

use expr::{Arm, Place as Rule};
use pds2_core::generator::common::bind_local;

use super::rules::{Action, IdRule, Missing, RegistryRules, Rules, merge_rules};
use crate::entry_names::EntryNames;
use crate::tags::TagLists;
use super::{Dir, MigrationsData};
use crate::registries::{IdLists, Ids, variant};

#[derive(Clone)]
enum Conv {
	Identity,
	Call(String),
}

struct Place {
	t: rust::Tokens,
	deref: usize,
}

impl Place {
	fn base(&self) -> rust::Tokens {
		self.t.clone()
	}
	fn borrow(&self) -> rust::Tokens {
		quote!(&mut $("*".repeat(self.deref))$(&self.t))
	}
}

struct ConvFn {
	at: (usize, Dir),
	name: String,
	params: Vec<rust::Tokens>,
	ret: rust::Tokens,
	body: rust::Tokens,
}
impl ConvFn {
	fn emit(&self, guarded: bool) -> rust::Tokens {
		let (name, ret, body) = (&self.name, &self.ret, &self.body);
		let cx = quote!(cx: &mut crate::Session);
		let result = "crate::pds::convert::Result";
		let line = layout::width(ret).map(|w| ") -> ".len() + result.len() + w + "<>".len());
		let tail = match line {
			Some(w) if w + " {".len() <= 100 => quote!($[' ']-> $result<$ret>),
			Some(w) if w <= 102 => quote!($[' ']-> $result<$ret>$['\r']$("{")),
			_ => {
				let mut tail = quote!($[' ']-> $result<);
				tail.indent();
				tail.append(ret);
				tail.append(",");
				tail.unindent();
				tail.append(">");
				tail
			}
		};
		let signature = layout::signature(
			quote!(pub fn $name),
			self.params.iter().cloned().chain([cx]).collect(),
			tail,
			0,
		);
		let brace_line = line.is_some_and(|w| w + " {".len() > 100 && w <= 102);
		let body = layout::lines([
			if guarded {
				quote!(crate::pds::stack::check()?;)
			} else {
				quote!()
			},
			body.clone(),
		]);
		let mut out = signature;
		if !brace_line {
			out.space();
			out.append("{");
		}
		out.indent();
		out.append(body);
		out.unindent();
		out.append("}");
		out
	}
}

const CONTEXT: u32 = 1;

#[derive(Clone, Default)]
struct Passed {
	always: Vec<(i64, i64)>,
	tested: Vec<(i64, i64, u32)>,
}

struct Gen<'a> {
	types: &'a TypeMap,
	by_full_name: HashMap<String, TypeId>,
	by_readable_name: HashMap<String, TypeId>,
	names: RustNames<'a>,
	elab: Elaborator<'a>,
	base: BTreeMap<String, String>,
	alias_base: BTreeMap<TypeId, String>,
	fns: RefCell<BTreeMap<(usize, Dir, TypeId, TypeId, bool, Option<String>), String>>,
	code: RefCell<Vec<ConvFn>>,
	calls: RefCell<Graph<String>>,
	current: RefCell<Vec<String>>,
	errors: RefCell<BTreeSet<String>>,
	used: RefCell<BTreeSet<String>>,
	dirty: RefCell<BTreeMap<(usize, Dir, TypeId), bool>>,
	passed: RefCell<BTreeMap<(usize, Dir, TypeId, TypeId), Passed>>,
	needs: &'a BTreeMap<String, String>,
	tests: Vec<String>,
	taken: RefCell<BTreeSet<String>>,
	version_variants: Vec<String>,
	id_lists: IdLists,
	entry_names: EntryNames,
	tag_lists: TagLists,
	tag_types: RefCell<BTreeSet<(TypeId, [String; 2])>>,
	metadata: RefCell<BTreeSet<(usize, Dir, TypeId, TypeId)>>,
	metadata_code: RefCell<Vec<(String, rust::Tokens)>>,
	observed_in: RefCell<Vec<usize>>,
	metadata_entries: RefCell<BTreeSet<(TypeId, TypeId)>>,
	idle_types: RefCell<BTreeSet<(usize, Dir, String)>>,
	tag_groups: RefCell<BTreeSet<(TypeId, [String; 2], TypeId)>>,
	tags: Vec<String>,
	data: &'a MigrationsData,
}

fn full_name(types: &TypeMap, id: TypeId) -> String {
	let p = &types[id].name;
	p.path
		.iter()
		.chain([&p.item])
		.map(|i| i.as_str())
		.collect::<Vec<_>>()
		.join("::")
}

fn part_of<'p>(
	step: &'p Step<'p>,
	dir: Dir,
	src: TypeId,
	rules: Option<&'p Rules>,
	at: &'p str,
) -> Rule<'p> {
	Rule {
		step,
		dir,
		src,
		owner: None,
		rules,
		root: false,
		arm: None,
		at,
	}
}

struct Step<'s> {
	index: usize,
	name: String,
	label: String,
	rules: &'s BTreeMap<String, Rules>,
	registries: &'s BTreeMap<String, RegistryRules>,
	kept: BTreeSet<(Dir, String)>,
}

fn kind_of(types: &TypeMap, id: TypeId) -> Option<&str> {
	match &types[id].kind {
		TypeKind::Native(n) => n.specializer.as_ref().map(|(s, _)| s.as_str()),
		TypeKind::Alias(_) => None,
	}
}

fn native(types: &TypeMap, id: TypeId) -> Option<&mir::NativeType> {
	match &types[id].kind {
		TypeKind::Native(n) => Some(n),
		TypeKind::Alias(_) => None,
	}
}

fn stored_fields(types: &TypeMap, id: TypeId) -> Option<Vec<(String, TypeId)>> {
	let n = native(types, id)?;
	match kind_of(types, id)? {
		"container" => Some(
			container::view(n)?
				.into_iter()
				.filter(|f| f.load_from.is_none())
				.map(|f| (f.name.as_str().to_owned(), f.ty.target))
				.collect(),
		),
		"bitfield" | "bitflags" => Some(
			n.fields
				.iter()
				.map(|(name, t)| (name.as_str().to_owned(), t.target))
				.collect(),
		),
		_ => None,
	}
}

fn field_use<'t>(types: &'t TypeMap, id: TypeId, name: &str) -> Option<&'t mir::Type> {
	let n = native(types, id)?;
	match kind_of(types, id)? {
		"container" => container::view(n)?
			.into_iter()
			.find(|f| f.load_from.is_none() && f.name.as_str() == name)
			.map(|f| f.ty),
		_ => n
			.fields
			.iter()
			.find(|(f, _)| f.as_str() == name)
			.map(|(_, t)| t),
	}
}

impl<'a> Gen<'a> {
	fn resolve(&self, mut id: TypeId) -> TypeId {
		while let TypeKind::Alias(t) = &self.types[id].kind
			&& !self.types[id].nominal
		{
			id = t.target;
		}
		id
	}

	fn children(&self, id: TypeId) -> Vec<TypeId> {
		if let Some(fields) = stored_fields(self.types, id) {
			return fields.into_iter().map(|(_, t)| t).collect();
		}
		let Some(n) = native(self.types, id) else {
			return vec![];
		};
		if let Some(u) = union::view(n) {
			return u
				.arms
				.iter()
				.map(|(_, _, t)| t.target)
				.chain(u.default.map(|(_, t)| t.target))
				.collect();
		}
		if matches!(kind_of(self.types, id), Some("registryEntryHolder" | "registryEntryHolderSet")) {
			let id = specialization_use(n, "Id").map(|t| t.target);
			return n.fields.iter().map(|(_, t)| t.target).chain(id).collect();
		}
		specialization_use(n, VALUE)
			.map(|t| t.target)
			.into_iter()
			.collect()
	}

	fn base_name(&self, id: TypeId) -> Option<&String> {
		let resolved = self.resolve(id);
		self.base
			.get(&full_name(self.types, id))
			.or_else(|| self.base.get(&full_name(self.types, resolved)))
			.or_else(|| self.alias_base.get(&resolved))
	}

	fn dirty(&self, step: &Step, dir: Dir, id: TypeId) -> bool {
		let key = |id: TypeId| (step.index, dir, id);
		let id = self.resolve(id);
		let mut seen = BTreeSet::from([id]);
		let mut open = vec![id];
		while let Some(at) = open.pop() {
			let known = self.dirty.borrow().get(&key(at)).copied();
			let own = || {
				self.base_name(at)
					.and_then(|b| step.rules.get(b))
					.is_some_and(|r| r.active(dir))
			};
			if known.unwrap_or_else(own) {
				self.dirty.borrow_mut().insert(key(id), true);
				return true;
			}
			if known.is_none() {
				let children = self.children(at).into_iter().map(|c| self.resolve(c));
				open.extend(children.filter(|c| seen.insert(*c)));
			}
		}
		self.dirty.borrow_mut().extend(seen.into_iter().map(|id| (key(id), false)));
		false
	}

	fn hooks_need(&self, dir: Dir, r: &Rules) -> Option<u32> {
		if r.changes(dir) {
			return None;
		}
		let mut out = 0;
		for action in r.hooked.values().filter_map(|c| c.get(dir)) {
			let (Action::Custom(f) | Action::Both(f)) = action else {
				return None;
			};
			let test = self.needs.get(f)?;
			let bit = self.tests.iter().position(|t| t == test)?;
			out |= CONTEXT << (bit + 1);
		}
		for nested in r.updated.values() {
			out |= self.hooks_need(dir, nested)?;
		}
		Some(out)
	}

	fn passes(&self, step: &Step, dir: Dir, id: TypeId) -> Option<u32> {
		let id = self.resolve(id);
		let mut seen = BTreeSet::from([id]);
		let mut open = vec![id];
		let mut out = 0;
		while let Some(at) = open.pop() {
			if let Some(r) = self.base_name(at).and_then(|b| step.rules.get(b)) {
				out |= self.hooks_need(dir, r)?;
			}
			let children = self.children(at).into_iter().map(|c| self.resolve(c));
			open.extend(children.filter(|c| seen.insert(*c)));
		}
		if !self.names.requirements(id, Direction::Output).is_empty() {
			out |= CONTEXT;
		}
		Some(out)
	}

	fn leaf(&self, id: TypeId) -> bool {
		let id = self.resolve(id);
		match kind_of(self.types, id) {
			Some(
				"container"
				| "bitfield"
				| "bitflags"
				| "union"
				| "registryEntryHolder"
				| "registryEntryHolderSet",
			) => false,
			Some(_) => self.children(id).into_iter().all(|c| self.leaf(c)),
			None => true,
		}
	}

	fn hook_tree(
		&self,
		dir: Dir,
		versions: (usize, usize),
		id: TypeId,
		r: &Rules,
		place: Place,
		depth: usize,
		out: &mut Vec<rust::Tokens>,
	) {
		let id = self.resolve(id);
		let p = format!("__h{depth}");
		let visit = |name: &str, ty: TypeId, value: Place, body: &mut Vec<rust::Tokens>| {
			if let Some(Action::Custom(f) | Action::Both(f)) = r.hooked.get(name).and_then(|c| c.get(dir))
				&& self.leaf(ty)
			{
				let f = self.custom(f);
				let (a, b) = (
					&self.version_variants[versions.0],
					&self.version_variants[versions.1],
				);
				let call = layout::call(
					f,
					vec![
						value.borrow(),
						quote!(Version::$a),
						quote!(Version::$b),
						quote!(cx),
					],
				);
				body.push(quote!($call?;));
				self.used(format!("{}/hooked({name})", r.path));
			}
			if let Some(nested) = r.updated.get(name) {
				if !nested.whole.every {
					self.used(nested.path.clone());
				}
				self.hook_tree(dir, versions, ty, nested, value, depth + 1, body);
			}
		};
		if let Some(fields) = stored_fields(self.types, id) {
			for (name, ty) in fields {
				let ident = Ident::new(&name);
				let value = Place {
					t: quote!($(place.base()).$(self.names.field(id, &name))),
					deref: if self.names.boxed(id, &ident) { 1 } else { 0 },
				};
				visit(&name, ty, value, out);
			}
			return;
		}
		let Some(n) = native(self.types, id) else {
			return;
		};
		let ty = self.names.ty(id);
		let inner = |boxed: bool| Place {
			t: quote!($(&p)),
			deref: if boxed { 2 } else { 1 },
		};
		let arm = |pat: rust::Tokens, body: Vec<rust::Tokens>| match body.as_slice() {
			[only] if layout::text_starts(only, "match ") => quote!($pat => $only,),
			_ => quote!($pat => $(layout::block(body))),
		};
		if let Some(u) = union::view(n) {
			let mut arms = Vec::new();
			let void = |t: TypeId| self.types.is_void(self.resolve(t));
			for (_, name, t) in u.arms.iter().filter(|(_, _, t)| !void(t.target)) {
				let mut body = Vec::new();
				visit(
					name.as_str(),
					t.target,
					inner(self.names.boxed(id, name)),
					&mut body,
				);
				if !body.is_empty() {
					arms.push(arm(
						quote!($(&ty)::$(self.names.variant(id, name.as_str()))($(&p))),
						body,
					));
				}
			}
			if let Some((name, t)) = u.default.filter(|(_, t)| !void(t.target)) {
				let mut body = Vec::new();
				visit(
					"default",
					t.target,
					inner(self.names.boxed(id, name)),
					&mut body,
				);
				if !body.is_empty() {
					arms.push(arm(
						match u.default_tag {
							Some(_) => quote!($(&ty)::$(self.names.variant(id, name.as_str()))($(&p))),
							None => quote!($(&ty)::$(self.names.variant(id, name.as_str()))(_, $(&p))),
						},
						body,
					));
				}
			}
			if !arms.is_empty() {
				arms.push(quote!(_ => {}));
				out.push(quote!(match $(place.borrow()) $(layout::block(arms))));
			}
			return;
		}
		let slot = Ident::new(VALUE);
		let mut body = Vec::new();
		match kind_of(self.types, id) {
			Some("array" | "terminated" | "entityMetadataLoop" | "topBitSetTerminatedArray") => {
				let Some(e) = self.element(id) else { return };
				visit("items", e, inner(false), &mut body);
				if !body.is_empty() {
					out.push(
						quote!(for $(&p) in $(place.base()).iter_mut() $(layout::block(body))),
					);
				}
			}
			Some("option") => {
				let Some(e) = self.element(id) else { return };
				visit("value", e, inner(self.names.boxed(id, &slot)), &mut body);
				if !body.is_empty() {
					out.push(quote!(if let Some($(&p)) = $(place.borrow()) $(layout::block(body))));
				}
			}
			Some("registryEntryHolder") => {
				let Some((name, t)) = n.fields.first() else {
					return;
				};
				visit(
					name.as_str(),
					t.target,
					inner(self.names.boxed(id, name)),
					&mut body,
				);
				if !body.is_empty() {
					out.push(
						quote!(if let $(&ty)::Inline($(&p)) = $(place.borrow()) $(layout::block(body))),
					);
				}
			}
			_ => {}
		}
	}

	fn alias_names(&self, id: TypeId, path: Option<String>, out: &mut BTreeMap<String, TypeId>) {
		let id = self.resolve(id);
		let name = match self.base.get(&full_name(self.types, id)) {
			Some(base) => base.replace("::", "_"),
			None => match path {
				Some(p) if !matches!(&self.types[id].kind, TypeKind::Native(n) if n.specializer.is_none()) => {
					p
				}
				_ => return,
			},
		};
		if out.values().any(|v| *v == id) || out.contains_key(&name) {
			return;
		}
		out.insert(name.clone(), id);
		let TypeKind::Native(n) = &self.types[id].kind else {
			return;
		};
		for (field, t) in &n.fields {
			self.alias_names(t.target, Some(format!("{name}__{}", field.as_str())), out);
		}
		if let Some(t) = specialization_use(n, VALUE) {
			self.alias_names(t.target, Some(format!("{name}__items")), out);
		}
	}

	fn error(&self, msg: String) {
		self.errors.borrow_mut().insert(msg);
	}

	fn used(&self, key: String) {
		self.used.borrow_mut().insert(key);
	}

	fn numeric(&self, id: TypeId) -> bool {
		!self.types[id].nominal
			&& scalar_of(self.types, id).is_some_and(|s| s.is_number() || s == Scalar::Bool)
	}

	fn fresh(
		&self,
		step: &Step,
		dir: Dir,
		from: TypeId,
		to: TypeId,
		same: bool,
		nested: Option<&Rules>,
	) -> String {
		let unversioned = |id: TypeId| {
			let name = full_name(self.types, id);
			let own = self.tags.iter().find_map(|tag| name.strip_prefix(tag)?.strip_prefix("::"));
			own.unwrap_or(&name).to_owned()
		};
		let ident = |name: &str| {
			let words = name.split(|c: char| !c.is_ascii_alphanumeric());
			words.filter(|w| !w.is_empty()).collect::<Vec<_>>().join("_")
		};
		let what = match nested {
			Some(rules) => ident(&rules.path),
			None if same || unversioned(from) == unversioned(to) => self.names.flat_name(to).to_owned(),
			None => format!("{}_from_{}", self.names.flat_name(to), ident(&unversioned(from))),
		};
		let name = format!("{}_{}_{what}", dir.name(), step.label);
		let mut taken = self.taken.borrow_mut();
		let free = std::iter::once(name.clone())
			.chain((2..).map(|n| format!("{name}_{n}")))
			.find(|name| !taken.contains(name))
			.expect("numbers don't end");
		taken.insert(free.clone());
		free
	}

	fn apply(&self, conv: &Conv, value: rust::Tokens) -> rust::Tokens {
		match conv {
			Conv::Identity => value,
			Conv::Call(f) => quote!($(layout::call(quote!($f), vec![value, quote!(cx)]))?),
		}
	}

	fn cast(&self, value: rust::Tokens, to: TypeId) -> rust::Tokens {
		if scalar_of(self.types, to) == Some(Scalar::Bool) {
			quote!($value != 0)
		} else {
			quote!($value as $(self.names.ty(to)))
		}
	}

	fn unsupported(&self, at: &str) -> rust::Tokens {
		quote!(return crate::pds::convert::unconvertible($(quoted(at))))
	}

	fn custom(&self, name: &str) -> rust::Tokens {
		quote!(crate::custom::$name)
	}

	fn field_value(
		&self,
		action: &Action,
		place: &Rule,
		to_field: TypeId,
	) -> Option<rust::Tokens> {
		let at = place.at;
		match action {
			Action::Default => {
				self.rule_value(place, &Value::new_simple_item("default"), to_field)
			}
			Action::Registry(_) => {
				self.error(format!("{at}: `registry(...)` converts a whole type, write it on `updated`"));
				None
			}
			Action::Tags(_) => {
				self.error(format!("{at}: `tags` convert a whole type, write them on `updated`"));
				None
			}
			Action::Metadata(_) => {
				self.error(format!("{at}: `metadata(...)` converts a field, write it as `converted(field, both: metadata(...))`"));
				None
			}
			Action::Drop => Some(quote!(return Err(crate::pds::convert::Error::Dropped))),
			Action::Unsupported => Some(self.unsupported(at)),
			Action::Custom(f) => {
				let f = self.custom(f);
				Some(quote!($f(value, cx)?))
			}
			Action::Both(f) => {
				let call = self.both(place.step, place.dir, f, quote!(value));
				Some(quote!($call?))
			}
			Action::Expr(v) => self.rule_value(place, v, to_field),
		}
	}

	fn convert(
		&self,
		step: &Step,
		dir: Dir,
		from: TypeId,
		to: TypeId,
		rules: Option<&Rules>,
		root: bool,
		at: &str,
	) -> Conv {
		let (bf, bt) = (self.base_name(from), self.base_name(to));
		let (from, to) = (self.resolve(from), self.resolve(to));
		if let Some(r) = rules {
			self.used(r.path.clone());
		}
		let rules = rules.filter(|r| r.applies(dir));
		let nested = rules;
		if let Some(r) = rules.filter(|r| !r.own && r.whole.get(dir).is_none())
			&& let Some(own) = bt.and_then(|b| step.rules.get(b)).filter(|own| own.active(dir))
		{
			self.error(format!(
				"{}: {} has rules of its own, write this one there",
				r.path, own.path
			));
		}
		if from == to && !root && rules.is_none() && !self.dirty(step, dir, from) {
			return Conv::Identity;
		}
		let same = bf.is_some() && bf == bt;
		let at = match (same, rules) {
			(true, None) => format!("{}: {}", step.name, bt.expect("same base")),
			_ => at.to_owned(),
		};
		let at = at.as_str();
		if !root && from != to && self.numeric(from) && self.numeric(to) {
			self.error(format!(
				"{at}: {} became {}, mention it with `converted`",
				full_name(self.types, from),
				full_name(self.types, to)
			));
			return Conv::Identity;
		}
		let rules = match rules {
			Some(r) => Some(r),
			None if same => bt
				.and_then(|b| step.rules.get(b))
				.inspect(|r| self.used(r.path.clone()))
				.filter(|r| r.active(dir)),
			None => None,
		};
		if from == to && !root && rules.is_none() && !self.dirty(step, dir, from) {
			return Conv::Identity;
		}
		let key = (
			step.index,
			dir,
			from,
			to,
			root,
			rules.map(|r| r.path.clone()),
		);
		if let Some(name) = self.fns.borrow().get(&key) {
			self.call(name);
			return Conv::Call(name.clone());
		}
		let name = self.fresh(step, dir, from, to, same, nested);
		self.call(&name);
		self.fns.borrow_mut().insert(key, name.clone());
		self.current.borrow_mut().push(name.clone());
		let (from_ty, to_ty) = (self.names.ty(from), self.names.ty(to));
		let ret = if root {
			quote!(Vec<$(&to_ty)>)
		} else {
			to_ty.clone()
		};
		let mut hooks = Vec::new();
		if let Some(r) = rules.filter(|_| nested.is_none()) {
			let versions = match dir {
				Dir::Up => (step.index, step.index + 1),
				Dir::Down => (step.index + 1, step.index),
			};
			self.hook_tree(
				dir,
				versions,
				from,
				r,
				Place {
					t: quote!(v),
					deref: 0,
				},
				0,
				&mut hooks,
			);
		}
		let body = self.body(step, dir, from, to, rules, root, at);
		let body = body.unwrap_or_else(|| quote!(unreachable!()));
		let body = if hooks.is_empty() {
			body
		} else {
			quote! {
				let mut v = v;
				$(for h in hooks join($['\r']) => $h)
				$body
			}
		};
		self.current.borrow_mut().pop();
		self.code.borrow_mut().push(ConvFn {
			at: (step.index, dir),
			name: name.clone(),
			params: vec![quote!(v: $from_ty)],
			ret,
			body,
		});
		Conv::Call(name)
	}

	fn call(&self, callee: &str) {
		if let Some(caller) = self.current.borrow().last() {
			self.calls
				.borrow_mut()
				.entry(caller.clone())
				.or_default()
				.insert(callee.to_owned());
		}
	}

	fn settle(
		&self,
		step: usize,
		name: &str,
		registries: &BTreeMap<String, RegistryRules>,
		r: &mut Rules,
		kept: &mut BTreeSet<(Dir, String)>,
	) {
		for dir in [Dir::Up, Dir::Down] {
			if let Some(Action::Tags(_)) = r.whole.get(dir)
				&& !self.tag_lists.changed(self.data, step, dir)
				&& !self.id_lists.renumbered(step, dir, registries)
			{
				r.whole.remove(dir);
				self.used(r.path.clone());
			}
			let Some(Action::Registry(id)) = r.whole.get(dir) else {
				continue;
			};
			let at = format!("{name}: {}, {}", r.path, dir.name());
			let rules = registries.get(&id.registry);
			let keeps = || r.whole.every && self.id_lists.keeps(step, dir, id, rules);
			match self.id_lists.between(step, dir, id, rules) {
				Err(e) => self.error(format!("{at}: {e:#}")),
				Ok(ids) if r.whole.every && ids == Ids::Same || keeps() => {
					r.whole.remove(dir);
					kept.insert((dir, r.path.clone()));
				}
				Ok(Ids::Same) => {
					self.error(format!("{at}: registry({}) does not change here", id.registry))
				}
				Ok(_) => {}
			}
		}
		for nested in r.updated.values_mut() {
			self.settle(step, name, registries, nested, kept);
		}
	}

	fn both(&self, step: &Step, dir: Dir, f: &str, value: rust::Tokens) -> rust::Tokens {
		let [a, b] = self.versions(step, dir);
		layout::call(self.custom(f), vec![value, a, b, quote!(cx)])
	}

	fn versions(&self, step: &Step, dir: Dir) -> [rust::Tokens; 2] {
		let (old, new) = (step.index, step.index + 1);
		match dir {
			Dir::Up => [old, new],
			Dir::Down => [new, old],
		}
		.map(|i| quote!(Version::$(&self.version_variants[i])))
	}

	fn small(&self, id: TypeId) -> bool {
		matches!(
			scalar_of(self.types, id),
			Some(Scalar::I8 | Scalar::U8 | Scalar::I16 | Scalar::U16 | Scalar::I32)
		)
	}

	fn same_ids(&self, from: TypeId, to: TypeId, at: &str) -> Option<()> {
		for id in [from, to] {
			if !self.types[id].nominal || !self.small(id) {
				self.error(format!(
					"{at}: a rule of a `nominal` type needs both versions to be one over a number that fits i32, not {}",
					full_name(self.types, id)
				));
				return None;
			}
		}
		Some(())
	}

	fn looked_up(
		&self,
		step: &Step,
		dir: Dir,
		from: TypeId,
		to: TypeId,
		rule: &IdRule,
		at: &str,
	) -> Option<rust::Tokens> {
		let name = &rule.registry;
		let ids = self
			.id_lists
			.between(step.index, dir, rule, step.registries.get(name))
			.ok()?;
		if ids == Ids::Flattened {
			self.error(format!(
				"{at}: registry({name}) has metadata in one version only, the step needs a rule of its own"
			));
			return None;
		}
		let key = quote!(RegistryKey::$(variant(name)));
		let [a, b] = self.versions(step, dir);
		let to_ty = self.names.ty(to);
		let look = |f: &str, given: Vec<rust::Tokens>, found: rust::Tokens, missing: rust::Tokens| {
			let call = layout::call(
				quote!(cx.registries.$f),
				[key.clone(), a.clone(), b.clone()].into_iter().chain(given).collect(),
			);
			quote! {
				let Some($found) = $call else {
					return $missing;
				};
			}
		};
		if matches!(rule.missing, Missing::Other(_)) {
			self.error(format!(
				"{at}: only a registryEntryHolder takes what is missing inline"
			));
			return None;
		}
		let missing = |keep: rust::Tokens, id: &dyn Fn(u16) -> rust::Tokens| match &rule.missing {
			Missing::Drop | Missing::Other(_) => quote!(Err(crate::pds::convert::Error::Dropped)),
			Missing::Keep => quote!(Ok($keep)),
			Missing::Id(n) => quote!(Ok($(id(*n)))),
		};
		if self.types[from].nominal || self.types[to].nominal {
			self.same_ids(from, to, at)?;
			let repr = self.names.ty(self.elab.resolve(to));
			let given = quote!(v.0 as i32);
			let missing = missing(quote!($(&to_ty)(v.0 as $(&repr))), &|n| quote!($(&to_ty)($n)));
			let found = match (rule.states, ids) {
				(true, _) => look("remap_state", vec![given], quote!(id), missing),
				(false, Ids::Metadata) => {
					look("remap_metadata", vec![given, quote!(0)], quote!((id, _)), missing)
				}
				(false, _) => look("remap", vec![given], quote!(id), missing),
			};
			return Some(layout::lines([found, quote!(Ok($to_ty(id as $repr)))]));
		}
		let fields = stored_fields(self.types, from).unwrap_or_default();
		let ([(id, id_ty), (metadata, metadata_ty)], true) =
			(fields.as_slice(), from == to && ids == Ids::Metadata)
		else {
			self.error(format!(
				"{at}: registry({name}) converts a `nominal` number, or an id and a metadata where its entries have metadata"
			));
			return None;
		};
		if !self.small(*id_ty) || !self.small(*metadata_ty) {
			self.error(format!("{at}: an id and a metadata are numbers that fit i32"));
			return None;
		}
		let [(id, id_ty), (metadata, metadata_ty)] = [(id, id_ty), (metadata, metadata_ty)]
			.map(|(n, t)| (self.names.field(from, n), self.names.ty(*t)));
		let record = |i: rust::Tokens, m: rust::Tokens| {
			layout::record(to_ty.clone(), vec![layout::field(&id, i), layout::field(&metadata, m)])
		};
		let given = vec![quote!(v.$(&id) as i32), quote!(v.$(&metadata) as i32)];
		let missing = missing(quote!(v), &|n| record(quote!($n), quote!(0)));
		Some(layout::lines([
			look("remap_metadata", given, quote!((id, metadata)), missing),
			layout::call(
				quote!(Ok),
				vec![record(quote!(id as $id_ty), quote!(metadata as $metadata_ty))],
			),
		]))
	}

	fn looked_up_holder(
		&self,
		step: &Step,
		dir: Dir,
		from: TypeId,
		to: TypeId,
		rule: &IdRule,
		at: &str,
	) -> Option<rust::Tokens> {
		let ids = [from, to].map(|t| specialization_use(native(self.types, t)?, "Id"));
		let [Some(a), Some(b)] = ids else {
			return None;
		};
		if self.types.nominal(a.target).is_some() || self.types.nominal(b.target).is_some() || rule.states {
			self.error(format!(
				"{at}: registry({}) of a holder converts its plain id, a nominal one has a rule itself",
				rule.registry
			));
			return None;
		}
		let key = quote!(RegistryKey::$(variant(&rule.registry)));
		let [old, new] = self.versions(step, dir);
		let ty = self.names.ty(to);
		let repr = self.names.ty(self.elab.resolve(b.target));
		let missing = match &rule.missing {
			Missing::Drop => quote!(None => return Err(crate::pds::convert::Error::Dropped),),
			Missing::Keep => quote!(None => $(&ty)::Id(i as $(&repr)),),
			Missing::Id(n) => quote!(None => $(&ty)::Id($(*n)),),
			Missing::Other(v) => {
				let (name, body) = native(self.types, to)?.fields.first()?;
				let place = Rule {
					step,
					dir,
					src: from,
					owner: None,
					rules: None,
					root: false,
					arm: None,
					at,
				};
				let value = self.inline_value(&place, v, body.target)?;
				let value = match self.names.boxed(to, name) {
					true => quote!(Box::new($value)),
					false => value,
				};
				quote! {
					None => {
						let Some(name) = cx.registries.name($(&old), $(&key).name(), i as i32) else {
							return Err(crate::pds::convert::Error::Dropped);
						};
						let $(bind_local(&Ident::new("name"))) = &name.to_owned();
						$(&ty)::Inline($value)
					}
				}
			}
		};
		Some(quote! {
			match cx.registries.remap($key, $old, $new, i as i32) {
				Some(id) => $ty::Id(id as $repr),
				$(missing)
			}
		})
	}

	fn holder(
		&self,
		step: &Step,
		dir: Dir,
		from: TypeId,
		to: TypeId,
		rules: Option<&Rules>,
		id: rust::Tokens,
		at: &str,
	) -> Option<rust::Tokens> {
		let (fname, fty) = native(self.types, from)?.fields.first()?;
		let (tname, tty) = native(self.types, to)?.fields.first()?;
		let unbox = match self.names.boxed(from, fname) {
			true => quote!(*p),
			false => quote!(p),
		};
		let nested = rules.and_then(|r| r.updated.get(fname.as_str()));
		let at = format!("{at}/{}", fname.as_str());
		if !self.same_args(Some(fty), Some(tty), nested, dir, &at) {
			return None;
		}
		let conv = self.convert(step, dir, fty.target, tty.target, nested, false, &at);
		let value = self.apply(&conv, unbox);
		let value = match self.names.boxed(to, tname) {
			true => quote!(Box::new($value)),
			false => value,
		};
		let (fm, tm) = (self.names.ty(from), self.names.ty(to));
		let arms = vec![
			layout::arm(quote!($(&fm)::Id(i)), vec![], id, 2),
			layout::arm(
				quote!($(&fm)::Inline(p)),
				vec![],
				layout::call(quote!($(&tm)::Inline), vec![value]),
				2,
			),
		];
		Some(quote!(Ok(match v $(layout::block(arms)))))
	}

	fn holder_ids(
		&self,
		step: &Step,
		dir: Dir,
		from: TypeId,
		to: TypeId,
		rules: Option<&Rules>,
		at: &str,
	) -> Option<Conv> {
		let [a, b] = [from, to].map(|t| specialization_use(native(self.types, t)?, "Id"));
		let (a, b) = (a?.target, b?.target);
		Some(self.convert(step, dir, a, b, rules, false, &format!("{at}/id")))
	}

	fn dropping(&self, step: &Step, dir: Dir, id: TypeId) -> Option<Rules> {
		let mut rules = step.rules.get(self.base_name(id)?)?.clone();
		let action = match dir {
			Dir::Up => &mut rules.whole.up,
			Dir::Down => &mut rules.whole.down,
		};
		let Some(Action::Registry(rule)) = action else {
			return None;
		};
		if matches!(rule.missing, Missing::Drop) {
			return None;
		}
		self.used(rules.path.clone());
		rule.missing = Missing::Drop;
		rules.path = format!("{}, dropping", rules.path);
		Some(rules)
	}

	fn remapped(
		&self,
		step: &Step,
		dir: Dir,
		from: TypeId,
		to: TypeId,
		f: &str,
		at: &str,
	) -> Option<rust::Tokens> {
		self.same_ids(from, to, at)?;
		let [a, b] = self.versions(step, dir);
		let repr = self.names.ty(self.elab.resolve(to));
		let f = self.custom(f);
		let call = layout::call(
			f,
			vec![quote!(v.0 as i32), a, b, quote!(cx)],
		);
		Some(quote!(Ok($(self.names.ty(to))($call? as $repr))))
	}

	fn body(
		&self,
		step: &Step,
		dir: Dir,
		from: TypeId,
		to: TypeId,
		rules: Option<&Rules>,
		root: bool,
		at: &str,
	) -> Option<rust::Tokens> {
		if let Some(action) = rules.and_then(|r| r.whole.get(dir)) {
			return match action {
				Action::Registry(rule)
					if [from, to]
						.iter()
						.all(|id| kind_of(self.types, *id) == Some("registryEntryHolder")) =>
				{
					let id = self.looked_up_holder(step, dir, from, to, rule, at)?;
					self.holder(step, dir, from, to, rules, id, at)
				}
				Action::Tags(rule) if !root => self.converted_tags(step.index, dir, from, to, rule, at),
				Action::Registry(rule) if !root => self.looked_up(step, dir, from, to, rule, at),
				Action::Custom(f) | Action::Both(f)
					if self.types[from].nominal || self.types[to].nominal =>
				{
					self.remapped(step, dir, from, to, f, at)
				}
				Action::Custom(f) if rules.is_some_and(|r| r.whole.every) => {
					Some(self.both(step, dir, f, quote!(v)))
				}
				Action::Both(f) => Some(self.both(step, dir, f, quote!(v))),
				Action::Custom(f) => {
					let f = self.custom(f);
					Some(quote!($f(v, cx)))
				}
				Action::Drop if root => Some(quote!(Ok(vec![]))),
				Action::Drop => Some(quote!(Err(crate::pds::convert::Error::Dropped))),
				Action::Unsupported => Some(self.unsupported(at)),
				Action::Expr(_) if !root => {
					let own = rules.map(|r| {
						let mut own = r.clone();
						own.whole = Default::default();
						own.path = format!("{} without its own rule", r.path);
						own.own = true;
						own
					});
					let place = Rule {
						step,
						dir,
						src: from,
						owner: Some(quote!(v)),
						rules: own.as_ref(),
						root: false,
						arm: None,
						at,
					};
					let value = self.field_value(action, &place, to)?;
					let bind = mentions_self(&layout::text(&value)).then(|| quote!(let value = &v;));
					Some(layout::lines(
						bind.into_iter()
							.chain([layout::call(quote!(Ok), vec![value])]),
					))
				}
				_ => {
					self.error(format!(
						"{at}: `{}` of a whole packet should be drop or custom(...)",
						dir.name()
					));
					None
				}
			};
		}
		let wrap = |t: rust::Tokens| {
			if root {
				layout::call(quote!(Ok), vec![layout::array("vec![", vec![t])])
			} else {
				layout::call(quote!(Ok), vec![t])
			}
		};
		let (kf, kt) = (kind_of(self.types, from), kind_of(self.types, to));
		if from == to && rules.is_none() && !self.dirty(step, dir, from) {
			return Some(wrap(quote!(v)));
		}
		let kept = |b: &String| step.kept.contains(&(dir, b.clone()));
		if self.types[from].nominal && self.types[to].nominal && self.base_name(from).is_some_and(kept) {
			self.same_ids(from, to, at)?;
			let repr = self.names.ty(self.elab.resolve(to));
			return Some(wrap(quote!($(self.names.ty(to))(v.0 as $repr))));
		}
		match (kf, kt) {
			(Some("container" | "bitfield" | "bitflags"), Some(k2)) if kf == Some(k2) => self
				.record(step, dir, from, to, rules, at)
				.map(|(stmts, value)| layout::lines(stmts.into_iter().chain([wrap(value)]))),
			(Some("union"), Some("union")) => self.union(step, dir, from, to, rules, root, at),
			(Some(a), Some(b))
				if a == b
					&& matches!(
						a,
						"array"
							| "terminated" | "entityMetadataLoop"
							| "topBitSetTerminatedArray"
							| "chunkSections"
					) =>
			{
				self.same_counts(from, to, at)?;
				let (ef, et) = (self.element(from)?, self.element(to)?);
				let (rf, rt) = (self.resolve(ef), self.resolve(et));
				if rf != rt
					&& self.numeric(rf)
					&& self.numeric(rt)
					&& rules.is_some_and(|r| r.converted.contains_key("items"))
				{
					self.used(format!("{}/converted(items)", rules.expect("checked").path));
					let cast = self.cast(quote!(x), rt);
					let links = vec![
						quote!(.into_iter()),
						quote!(.map(|x| $cast)),
						quote!(.collect::<Vec<_>>()),
					];
					let items = layout::chain(quote!(v), links.clone(), quote!());
					if layout::width(&items).is_some() {
						return Some(wrap(items));
					}
					let items = layout::chain(quote!(let items = v), links, quote!(;));
					return Some(layout::lines([items, wrap(quote!(items))]));
				}
				let nested = rules.and_then(|r| r.updated.get("items"));
				if !self.same_args(
					native(self.types, from).and_then(|n| specialization_use(n, VALUE)),
					native(self.types, to).and_then(|n| specialization_use(n, VALUE)),
					nested,
					dir,
					&format!("{at}/items"),
				) {
					return None;
				}
				match self.convert(step, dir, ef, et, nested, false, &format!("{at}/items")) {
					Conv::Identity => Some(wrap(quote!(v))),
					Conv::Call(f) => {
						let closure = format!("|x| match {f}(x, cx) {{").len();
						let filter = if closure <= 60 {
							quote! {
								.filter_map(|x| match $f(x, cx) {
									Err(crate::pds::convert::Error::Dropped) => None,
									r => Some(r),
								})
							}
						} else if closure <= 70 {
							quote! {
								.filter_map(
									|x| match $f(x, cx) {
										Err(crate::pds::convert::Error::Dropped) => None,
										r => Some(r),
									},
								)
							}
						} else {
							quote! {
								.filter_map(|x| {
									match $f(x, cx) {
										Err(crate::pds::convert::Error::Dropped) => None,
										r => Some(r),
									}
								})
							}
						};
						let links = vec![
							quote!(.into_iter()),
							filter,
							quote!(.collect::<crate::pds::convert::Result<Vec<_>>>()),
						];
						Some(if root {
							let items = layout::chain(quote!(v), links, quote!(?;));
							quote! {
								let items = $items
								Ok(vec![items])
							}
						} else {
							layout::chain(quote!(v), links, quote!())
						})
					}
				}
			}
			(Some(a), Some(b)) if a == b && chunks::PALETTED.contains(&a) => {
				let sizes = [from, to].map(|id| native(self.types, id).map(chunks::entries));
				let [Some(Ok(a)), Some(Ok(b))] = sizes else {
					return None;
				};
				if a != b {
					self.error(format!(
						"{at}: {a} entries became {b}, they can't be converted automatically, add a rule"
					));
					return None;
				}
				let nested = rules.and_then(|r| r.updated.get("items"));
				let (ef, et) = (self.element(from)?, self.element(to)?);
				Some(wrap(
					match self.convert(step, dir, ef, et, nested, false, &format!("{at}/items")) {
						Conv::Identity => quote!(v),
						Conv::Call(f) => quote!(v.try_map(|x| $f(x, cx))?),
					},
				))
			}
			(Some("option"), Some("option")) => {
				let (ef, et) = (self.element(from)?, self.element(to)?);
				let slot = Ident::new(VALUE);
				let unbox = if self.names.boxed(from, &slot) {
					quote!(*x)
				} else {
					quote!(x)
				};
				let rebox = |t: rust::Tokens| {
					if self.names.boxed(to, &slot) {
						quote!(Box::new($t))
					} else {
						t
					}
				};
				let nested = rules.and_then(|r| r.updated.get("value"));
				if !self.same_args(
					native(self.types, from).and_then(|n| specialization_use(n, VALUE)),
					native(self.types, to).and_then(|n| specialization_use(n, VALUE)),
					nested,
					dir,
					&format!("{at}/value"),
				) {
					return None;
				}
				let conv = self.convert(step, dir, ef, et, nested, false, &format!("{at}/value"));
				let inner = rebox(self.apply(&conv, unbox));
				let mapped = layout::chain(
					quote!(v),
					vec![
						quote!(.map(|x| -> crate::pds::convert::Result<_> { Ok($inner) })),
						quote!(.transpose()),
					],
					quote!(;),
				);
				let value = quote! {
					match v {
						Err(crate::pds::convert::Error::Dropped) => None,
						r => r?,
					}
				};
				Some(layout::lines([quote!(let v = $mapped), wrap(value)]))
			}
			(Some("registryEntryHolder"), Some("registryEntryHolder")) => {
				let ids = self.holder_ids(step, dir, from, to, None, at)?;
				let id = self.apply(&ids, quote!(i));
				let id = quote!($(self.names.ty(to))::Id($id));
				self.holder(step, dir, from, to, rules, id, at)
			}
			(Some("registryEntryHolderSet"), Some("registryEntryHolderSet")) => {
				let id = specialization_use(native(self.types, to)?, "Id")?.target;
				let rules = self.dropping(step, dir, id);
				let ids = match self.holder_ids(step, dir, from, to, rules.as_ref(), at)? {
					Conv::Identity => layout::arm(quote!($(self.names.ty(from))::Ids(i)), vec![], quote!($(self.names.ty(to))::Ids(i)), 2),
					Conv::Call(f) => {
						let links = vec![
							quote!(.into_iter()),
							quote! {
								.filter_map(|x| match $f(x, cx) {
									Err(crate::pds::convert::Error::Dropped) => None,
									r => Some(r),
								})
							},
							quote!(.collect::<crate::pds::convert::Result<Vec<_>>>()),
						];
						let ids = layout::chain(quote!(i), links, quote!(?;));
						quote! {
							$(self.names.ty(from))::Ids(i) => {
								let ids = $ids
								$(self.names.ty(to))::Ids(ids)
							}
						}
					}
				};
				let (fm, tm) = (self.names.ty(from), self.names.ty(to));
				let arms = vec![
					layout::arm(
						quote!($(&fm)::Named(n)),
						vec![],
						quote!($(&tm)::Named(n)),
						2,
					),
					ids,
				];
				Some(wrap(quote!(match v $(layout::block(arms)))))
			}
			_ if from == to && kf.is_some_and(|k| matches!(k, "buffer" | "pstring")) => {
				Some(wrap(quote!(v)))
			}
			(Some(a), Some(b)) if a == b && matches!(a, "buffer" | "pstring") => {
				self.same_counts(from, to, at)?;
				Some(wrap(quote!(v)))
			}
			_ if self.is_text(from) && self.is_text(to) => Some(wrap(quote!(v))),
			_ if self.numeric(from) && self.numeric(to) => {
				self.error(format!(
					"{at}: {} became {}, mention it with `converted`",
					full_name(self.types, from),
					full_name(self.types, to)
				));
				None
			}
			_ => {
				self.error(format!(
					"{at}: {} and {} can't be converted automatically, add a rule",
					full_name(self.types, from),
					full_name(self.types, to)
				));
				None
			}
		}
	}

	fn expr_key(&self, e: &Expr) -> String {
		let list = |items: &[Expr]| {
			items
				.iter()
				.map(|e| self.expr_key(e))
				.collect::<Vec<_>>()
				.join(", ")
		};
		let ty = |t: TypeId| {
			self.base_name(t)
				.cloned()
				.unwrap_or_else(|| full_name(self.types, self.resolve(t)))
		};
		match e {
			Expr::Var(n, _) => n.as_str().to_owned(),
			Expr::Field(f) => {
				f.0.iter()
					.map(|i| match &i.segment {
						FieldRefSegment::Down { to, .. } => to.as_str().to_owned(),
						FieldRefSegment::Virtual(v) => format!("@{}", v.as_str()),
						FieldRefSegment::Arg(a) => format!("${}", a.as_str()),
					})
					.collect::<Vec<_>>()
					.join("/")
			}
			Expr::Const(v) => format!("{v:?}"),
			Expr::Record(fields) => format!(
				"({})",
				fields
					.iter()
					.map(|(n, e)| format!("{}: {}", n.as_str(), self.expr_key(e)))
					.collect::<Vec<_>>()
					.join(", ")
			),
			Expr::List(items) => format!("[{}]", list(items)),
			Expr::Call(n, args, _) => format!("{n}({})", list(args)),
			Expr::Op(op, args, _) => format!("{}({})", op.name(), list(args)),
			Expr::Construct(t, c) => format!("{}({c:?})", ty(*t)),
			Expr::Cast(e, t) | Expr::Typed(e, t) => format!("{}({})", ty(*t), self.expr_key(e)),
			Expr::Binary(op, a, b) | Expr::Compare(op, a, b, _) => {
				format!("({} {op:?} {})", self.expr_key(a), self.expr_key(b))
			}
			Expr::Eq(a, b) => format!("({} == {})", self.expr_key(a), self.expr_key(b)),
			Expr::Match {
				scrutinee, arms, ..
			} => format!(
				"match({}) {{ {} }}",
				self.expr_key(scrutinee),
				arms.iter()
					.map(|(p, r)| format!("{p:?} => {}", self.expr_key(r)))
					.collect::<Vec<_>>()
					.join("; ")
			),
			Expr::Pattern(p) => format!("{p:?}"),
		}
	}

	fn args_key(&self, t: Option<&mir::Type>) -> BTreeMap<String, String> {
		t.map(|t| {
			t.args
				.iter()
				.map(|(name, e)| (name.as_str().to_owned(), self.expr_key(e)))
				.collect()
		})
		.unwrap_or_default()
	}

	fn same_args(
		&self,
		from: Option<&mir::Type>,
		to: Option<&mir::Type>,
		nested: Option<&Rules>,
		dir: Dir,
		at: &str,
	) -> bool {
		if nested.is_some_and(|r| r.whole.get(dir).is_some()) {
			return true;
		}
		let (af, ato) = (self.args_key(from), self.args_key(to));
		let changed: Vec<String> = af
			.iter()
			.filter_map(|(name, a)| {
				let b = ato.get(name)?;
				(a != b).then(|| format!("{name} changed from {a} to {b}"))
			})
			.collect();
		if changed.is_empty() {
			return true;
		}
		self.error(format!(
			"{at}: argument {}, it can't be converted automatically, add a rule",
			changed.join(", ")
		));
		false
	}

	fn same_counts(&self, from: TypeId, to: TypeId, at: &str) -> Option<()> {
		let counts = |id: TypeId| -> Vec<String> {
			native(self.types, id)
				.map(|n| {
					n.ref_args
						.iter()
						.map(|(name, e)| format!("{}: {}", name.as_str(), self.expr_key(e)))
						.collect()
				})
				.unwrap_or_default()
		};
		let (cf, ct) = (counts(from), counts(to));
		if cf == ct {
			return Some(());
		}
		self.error(format!(
			"{at}: the length takes ({}) in one version and ({}) in the other, it can't be converted automatically, add a rule",
			cf.join(", "),
			ct.join(", ")
		));
		None
	}

	fn element(&self, id: TypeId) -> Option<TypeId> {
		Some(specialization_use(native(self.types, id)?, VALUE)?.target)
	}

	fn record(
		&self,
		step: &Step,
		dir: Dir,
		from: TypeId,
		to: TypeId,
		rules: Option<&Rules>,
		at: &str,
	) -> Option<(Vec<rust::Tokens>, rust::Tokens)> {
		let src = stored_fields(self.types, from)?;
		let dst = stored_fields(self.types, to)?;
		let empty = Rules::default();
		let r = rules.unwrap_or(&empty);
		let rule_key = |kind: &str, name: &str| format!("{}/{kind}({name})", r.path);
		let source_name = |d: &str| -> String {
			match dir {
				Dir::Up => r
					.renamed
					.iter()
					.find(|(_, new)| *new == d)
					.map(|(old, _)| old.clone())
					.unwrap_or_else(|| d.to_owned()),
				Dir::Down => r.renamed.get(d).cloned().unwrap_or_else(|| d.to_owned()),
			}
		};
		let mut computed = Vec::new();
		let mut moved = Vec::new();
		let mut fields = Vec::new();
		let mut consumed = BTreeSet::new();
		for (d, dty) in &dst {
			let s = source_name(d);
			let newer = match dir {
				Dir::Up => d.clone(),
				Dir::Down => s.clone(),
			};
			if s != *d {
				let old = if dir == Dir::Up { &s } else { d };
				self.used(rule_key("renamed", old));
			}
			let local = format!("__f_{d}");
			let field_at = format!("{at}/{d}");
			if let Some((_, sty)) = src.iter().find(|(n, _)| *n == s) {
				consumed.insert(s.clone());
				let rule = r.converted.get(&newer);
				if rule.is_some() {
					self.used(rule_key("converted", &newer));
				}
				let value = match rule.and_then(|c| c.get(dir)) {
					Some(Action::Metadata(used)) => {
						let place = part_of(step, dir, from, rules, &field_at);
						let of = self.metadata_of(step, dir, used, &place)?;
						let f = self.converted_metadata(step, dir, *sty, *dty, &field_at)?;
						let of_local = format!("__of_{d}");
						computed.push(quote!(let $(&of_local) = $of;));
						let field = self.names.field(from, &s);
						moved.push(field.clone());
						quote!($f($field, $of_local, cx)?)
					}
					Some(action) => {
						let v = self.field_value(action, &part_of(step, dir, from, rules, &field_at), *dty)?;
						computed.push(quote!(let $(&local) = $v;));
						quote!($(&local))
					}
					None => {
						let nested = r.updated.get(&newer);
						let unbox = if self.names.boxed(from, &Ident::new(&s)) {
							quote!(*$(self.names.field(from, &s)))
						} else {
							quote!($(self.names.field(from, &s)))
						};
						moved.push(self.names.field(from, &s));
						let (fs, ft) = (self.resolve(*sty), self.resolve(*dty));
						if rule.is_some() && fs != ft && self.numeric(fs) && self.numeric(ft) {
							self.cast(unbox, ft)
						} else {
							let conv = if self.same_args(
								field_use(self.types, from, &s),
								field_use(self.types, to, d),
								nested,
								dir,
								&field_at,
							) {
								self.convert(step, dir, *sty, *dty, nested, false, &field_at)
							} else {
								Conv::Identity
							};
							self.apply(&conv, unbox)
						}
					}
				};
				let value = if self.names.boxed(to, &Ident::new(d)) {
					quote!(Box::new($value))
				} else {
					value
				};
				fields.push(layout::field(&self.names.field(to, d), value));
			} else {
				let (kind, map) = match dir {
					Dir::Up => ("added", &r.added),
					Dir::Down => ("removed", &r.removed),
				};
				let Some(action) = map.get(d).and_then(|c| c.get(dir)) else {
					self.error(format!(
						"{field_at}: only in the {} version, add `{kind}({d}, {}: ...)`",
						if dir == Dir::Up { "newer" } else { "older" },
						dir.name()
					));
					continue;
				};
				self.used(rule_key(kind, d));
				let v = self.field_value(action, &part_of(step, dir, from, rules, &field_at), *dty)?;
				computed.push(quote!(let $(&local) = $v;));
				let value = if self.names.boxed(to, &Ident::new(d)) {
					quote!(Box::new($(&local)))
				} else {
					quote!($(&local))
				};
				fields.push(layout::field(&self.names.field(to, d), value));
			}
		}
		for (s, _) in &src {
			if consumed.contains(s) {
				continue;
			}
			let (kind, map) = match dir {
				Dir::Up => ("removed", &r.removed),
				Dir::Down => ("added", &r.added),
			};
			if map.contains_key(s) {
				self.used(rule_key(kind, s));
			} else {
				self.error(format!(
					"{at}/{s}: only in the {} version, add `{kind}({s})`",
					if dir == Dir::Up { "older" } else { "newer" }
				));
			}
		}
		let (from_ty, to_ty) = (self.names.ty(from), self.names.ty(to));
		let mut stmts = Vec::new();
		if computed.iter().any(|c| mentions_self(&layout::text(c))) {
			stmts.push(quote!(let value = &v;));
		}
		stmts.extend(computed);
		if !moved.is_empty() {
			stmts.push(quote!(let $(rest_pattern(from_ty, moved)) = v;));
		}
		Some((stmts, layout::record(to_ty, fields)))
	}

	fn union(
		&self,
		step: &Step,
		dir: Dir,
		from: TypeId,
		to: TypeId,
		rules: Option<&Rules>,
		root: bool,
		at: &str,
	) -> Option<rust::Tokens> {
		let uf = union::view(native(self.types, from)?)?;
		let ut = union::view(native(self.types, to)?)?;
		let empty = Rules::default();
		let r = rules.unwrap_or(&empty);
		let rule_key = |kind: &str, name: &str| format!("{}/{kind}({name})", r.path);
		let (from_ty, to_ty) = (self.names.ty(from), self.names.ty(to));
		let void = |id: TypeId| self.types.is_void(self.resolve(id));
		let target_name = |n: &str| -> String {
			match dir {
				Dir::Up => r.renamed.get(n).cloned().unwrap_or_else(|| n.to_owned()),
				Dir::Down => r
					.renamed
					.iter()
					.find(|(_, new)| *new == n)
					.map(|(old, _)| old.clone())
					.unwrap_or_else(|| n.to_owned()),
			}
		};
		let one = |t: rust::Tokens| {
			if root {
				layout::array("vec![", vec![t])
			} else {
				t
			}
		};
		let arm = |pat: rust::Tokens, stmts: Vec<rust::Tokens>, value: rust::Tokens| {
			layout::arm(pat, stmts, value, 2)
		};
		let mut arms = Vec::new();
		for (tag_value, name, ty) in &uf.arms {
			let n = name.as_str();
			let arm_at = format!("{at}/{n}");
			let src_pat = |bound: bool| {
				if void(ty.target) {
					quote!($(&from_ty)::$(self.names.variant(from, n)))
				} else if bound {
					quote!($(&from_ty)::$(self.names.variant(from, n))(p))
				} else {
					quote!($(&from_ty)::$(self.names.variant(from, n))(_))
				}
			};
			let t = target_name(n);
			let newer = match dir {
				Dir::Up => t.clone(),
				Dir::Down => n.to_owned(),
			};
			if t != n {
				let old = if dir == Dir::Up { n } else { t.as_str() };
				self.used(rule_key("renamed", old));
			}
			let override_ = r.converted.get(&newer).and_then(|c| c.get(dir));
			if r.converted.contains_key(&newer) {
				self.used(rule_key("converted", &newer));
			}
			let target = ut.arms.iter().find(|(_, m, _)| m.as_str() == t);
			let missing = match target {
				Some(_) => None,
				None => {
					let (kind, map) = match dir {
						Dir::Up => ("removed", &r.removed),
						Dir::Down => ("added", &r.added),
					};
					match map.get(n).and_then(|c| c.get(dir)) {
						Some(a) => {
							self.used(rule_key(kind, n));
							Some(a)
						}
						None => {
							self.error(format!(
								"{arm_at}: only in the {} version, add `{kind}({n}, {}: drop)` or custom(...)",
								if dir == Dir::Up { "older" } else { "newer" },
								dir.name()
							));
							continue;
						}
					}
				}
			};
			if let Some(action) = override_.or(missing) {
				let default = |tag_value: &union::ArmMatch| {
					let (tname, _) = ut.default.filter(|(_, t)| void(t.target))?;
					let union::ArmMatch::Const(mir::Value::Signed(tag)) = tag_value else {
						return None;
					};
					let tag = self.cast(quote!($(*tag as i64)), self.resolve(ut.tag_type));
					Some(layout::call(
						quote!($(&to_ty)::$(self.names.variant(to, tname.as_str()))),
						vec![tag],
					))
				};
				let to_arm = Arm {
					to,
					payload: target.map(|(_, tname, tty)| {
						let ctor = quote!($(&to_ty)::$(self.names.variant(to, tname.as_str())));
						(tty.target, ctor, self.names.boxed(to, tname))
					}),
					default: default(tag_value),
				};
				let payload = if void(ty.target) {
					quote!(())
				} else {
					quote!(p)
				};
				let unboxed = if !void(ty.target) && self.names.boxed(from, name) {
					quote!(*$payload)
				} else {
					payload
				};
				let place = Rule {
					step,
					dir,
					src: ty.target,
					owner: Some(quote!($(&unboxed))),
					rules: r.updated.get(&newer),
					root,
					arm: Some(&to_arm),
					at: &arm_at,
				};
				let body = match action {
					Action::Default => {
						let Some((tname, tty)) = ut.default.filter(|(_, t)| void(t.target)) else {
							self.error(format!(
								"{arm_at}: `default` needs a payload-less default arm in the target"
							));
							continue;
						};
						let union::ArmMatch::Const(mir::Value::Signed(tag)) = tag_value else {
							self.error(format!("{arm_at}: `default` needs a numeric tag"));
							continue;
						};
						let _ = tty;
						let tag = self.cast(quote!($(*tag as i64)), self.resolve(ut.tag_type));
						one(layout::call(
							quote!($(&to_ty)::$(self.names.variant(to, tname.as_str()))),
							vec![tag],
						))
					}
					Action::Drop if root => quote!(return Ok(vec![])),
					Action::Drop => quote!(return Err(crate::pds::convert::Error::Dropped)),
					Action::Unsupported => self.unsupported(&arm_at),
					Action::Tags(_) | Action::Metadata(_) => {
						self.field_value(action, &place, to);
						continue;
					}
					Action::Custom(_) | Action::Both(_) => {
						let call = match action {
							Action::Both(f) => self.both(step, dir, f, unboxed),
							Action::Custom(f) => {
								layout::call(self.custom(f), vec![unboxed, quote!(cx)])
							}
							_ => unreachable!("matched above"),
						};
						if root {
							quote!(return $call)
						} else {
							quote!($call?)
						}
					}
					Action::Registry(_) => {
						self.field_value(action, &place, to);
						continue;
					}
					Action::Expr(v) => {
						let bind = match (void(ty.target), self.names.boxed(from, name)) {
							(true, _) => quote!(let value = &();),
							(false, true) => quote!(let value = &*p;),
							(false, false) => quote!(let value = &p;),
						};
						let payload = to_arm.payload.as_ref().map(|(ty, _, _)| *ty);
						if root && self.sends_several(v, to, payload) {
							let Some(packets) = self.rule_packets(&place, v) else {
								continue;
							};
							let bind = match mentions_self(&layout::text(&packets)) {
								true => bind,
								false => quote!(),
							};
							arms.push(arm(src_pat(!void(ty.target)), vec![bind], packets));
							continue;
						}
						let value = match target {
							Some((_, tname, tty)) if !void(tty.target) => {
								let Some(v) =
									self.field_value(action, &place, tty.target)
								else {
									continue;
								};
								let v = if self.names.boxed(to, tname) {
									quote!(Box::new($v))
								} else {
									v
								};
								layout::call(
									quote!($(&to_ty)::$(self.names.variant(to, tname.as_str()))),
									vec![v],
								)
							}
							Some((_, tname, _)) if matches!(v, Value::Record(f) if f.is_empty()) => {
								quote!($(&to_ty)::$(self.names.variant(to, tname.as_str())))
							}
							Some(_) => {
								self.error(format!(
									"{arm_at}: the target arm carries no data, write it as `()`"
								));
								continue;
							}
							None => {
								let Some(v) = self.field_value(action, &place, to)
								else {
									continue;
								};
								v
							}
						};
						let bind = if mentions_self(&layout::text(&value)) {
							bind
						} else {
							quote!()
						};
						arms.push(arm(src_pat(!void(ty.target)), vec![bind], one(value)));
						continue;
					}
				};
				arms.push(arm(src_pat(!void(ty.target)), vec![], body));
				continue;
			}
			let (new_tag, tname, tty) = target.expect("checked above");
			let hooked = |name: &str| -> Option<u32> {
				let mut own = Rules::default();
				if let Some(c) = r.hooked.get(name) {
					own.hooked.insert(name.to_owned(), c.clone());
				}
				if let Some(u) = r.updated.get(name) {
					own.updated.insert(name.to_owned(), u.clone());
				}
				self.hooks_need(dir, &own)
			};
			let pass = |same: bool| {
				let (union::ArmMatch::Const(mir::Value::Signed(old)), union::ArmMatch::Const(mir::Value::Signed(new))) =
					(tag_value, new_tag)
				else {
					return;
				};
				let (Ok(old), Ok(new)) = (i64::try_from(*old), i64::try_from(*new)) else {
					return;
				};
				if !root || !same || old != new && !ty.args.is_empty() {
					return;
				}
				let tests = match void(ty.target) {
					true => Some(0),
					false => self.passes(step, dir, ty.target),
				};
				let (Some(own), Some(renamed), Some(tests)) = (hooked(n), hooked(&newer), tests) else {
					return;
				};
				let mut passed = self.passed.borrow_mut();
				let passed = passed.entry((step.index, dir, from, to)).or_default();
				match own | renamed | tests {
					0 => passed.always.push((old, new)),
					tests => passed.tested.push((old, new, tests)),
				}
			};
			let to_arm = quote!($(&to_ty)::$(self.names.variant(to, tname.as_str())));
			match (void(ty.target), void(tty.target)) {
				(true, true) => {
					pass(true);
					arms.push(arm(src_pat(false), vec![], one(to_arm)))
				}
				(false, false) => {
					let unbox = if self.names.boxed(from, name) {
						quote!(*p)
					} else {
						quote!(p)
					};
					let (fs, ft) = (self.resolve(ty.target), self.resolve(tty.target));
					let value = if r.converted.contains_key(&newer)
						&& fs != ft && self.numeric(fs)
						&& self.numeric(ft)
					{
						self.cast(unbox, ft)
					} else {
						let same_args = self.same_args(
							Some(ty),
							Some(tty),
							r.updated.get(&newer),
							dir,
							&arm_at,
						);
						pass(same_args && fs == ft);
						let conv = if same_args {
							self.convert(
								step,
								dir,
								ty.target,
								tty.target,
								r.updated.get(&newer),
								false,
								&arm_at,
							)
						} else {
							Conv::Identity
						};
						self.apply(&conv, unbox)
					};
					let value = if self.names.boxed(to, tname) {
						quote!(Box::new($value))
					} else {
						value
					};
					arms.push(arm(
						src_pat(true),
						vec![],
						one(layout::call(to_arm, vec![value])),
					));
				}
				_ => {
					self.error(format!(
						"{arm_at}: payload appeared or disappeared, add `converted({n}, ...)`"
					));
				}
			}
		}
		let dropped = matches!(
			r.converted.get("default").and_then(|c| c.get(dir)),
			Some(Action::Drop)
		);
		if dropped {
			self.used(rule_key("converted", "default"));
		}
		if uf.default.is_some() && dropped {
			let body = match root {
				true => quote!(return Ok(vec![])),
				false => quote!(return Err(crate::pds::convert::Error::Dropped)),
			};
			arms.push(arm(quote!(_), vec![], body));
		} else if let Some((dname, dty)) = uf.default {
			let Some((tname, tty)) = ut.default else {
				self.error(format!("{at}: the default arm disappeared"));
				return None;
			};
			if uf.default_tag.is_some() != ut.default_tag.is_some() {
				self.error(format!("{at}: the default arm changed shape"));
				return None;
			}
			let holds_tag = uf.default_tag.is_some();
			let tf = self.resolve(uf.tag_type);
			let tt = self.resolve(ut.tag_type);
			let tag = if tf == tt {
				quote!(t)
			} else if self.numeric(tf) && self.numeric(tt) {
				self.cast(quote!(t), tt)
			} else {
				self.error(format!(
					"{at}: the tag type changed in a way that needs a rule"
				));
				return None;
			};
			let src_ty = &from_ty;
			let to_d = quote!($(&to_ty)::$(self.names.variant(to, tname.as_str())));
			let from_d = self.names.variant(from, dname.as_str());
			match (void(dty.target), void(tty.target)) {
				(true, true) => arms.push(arm(
					quote!($src_ty::$(&from_d)(t)),
					vec![],
					one(layout::call(to_d, vec![tag])),
				)),
				(false, false) => {
					let unbox = if self.names.boxed(from, dname) {
						quote!(*p)
					} else {
						quote!(p)
					};
					let nested = r.updated.get("default");
					let conv = if self.same_args(
						Some(dty),
						Some(tty),
						nested,
						dir,
						&format!("{at}/default"),
					) {
						self.convert(
							step,
							dir,
							dty.target,
							tty.target,
							nested,
							false,
							&format!("{at}/default"),
						)
					} else {
						Conv::Identity
					};
					let value = self.apply(&conv, unbox);
					let value = if self.names.boxed(to, tname) {
						quote!(Box::new($value))
					} else {
						value
					};
					arms.push(arm(
						match holds_tag {
							true => quote!($src_ty::$(&from_d)(p)),
							false => quote!($src_ty::$(&from_d)(t, p)),
						},
						vec![],
						one(layout::call(
							to_d,
							match holds_tag {
								true => vec![value],
								false => vec![tag, value],
							},
						)),
					));
				}
				_ => {
					self.error(format!("{at}: the default arm changed shape"));
					return None;
				}
			}
		}
		Some(quote!(Ok(match v $(layout::block(arms)))))
	}
}

fn mentions_self(text: &str) -> bool {
	let ident = |c: char| c.is_alphanumeric() || c == '_';
	text.match_indices("value").any(|(i, name)| {
		let (before, after) = (&text[..i], &text[i + name.len()..]);
		let field = before.ends_with('.') || after.starts_with(": ");
		!field && !before.ends_with(ident) && !after.starts_with(ident)
	})
}

fn rest_pattern(path: rust::Tokens, fields: Vec<String>) -> rust::Tokens {
	let short = fields.iter().all(|f| f.len() <= 10);
	let lens: Vec<usize> = fields.iter().map(String::len).collect();
	let inner: usize = lens.iter().map(|l| l + ", ".len()).sum::<usize>() + "..".len();
	let one_line = inner <= 18
		&& layout::width(&path)
			.is_some_and(|h| layout::TAB + "let ".len() + h + inner + " {  } = v;".len() <= 100);
	let mut out = path;
	out.space();
	out.append("{");
	if one_line {
		for f in fields {
			out.space();
			out.append(f);
			out.append(",");
		}
		out.space();
		out.append("..");
		out.space();
	} else if short {
		out.indent();
		let mut col = 2 * layout::TAB;
		for (f, len) in fields.into_iter().zip(lens) {
			if col > 2 * layout::TAB && col + 1 + len + 1 > 100 {
				out.push();
				col = 2 * layout::TAB;
			} else if col > 2 * layout::TAB {
				out.space();
				col += 1;
			}
			out.append(f);
			out.append(",");
			col += len + 1;
		}
		if col > 2 * layout::TAB && col + 3 > 100 {
			out.push();
		} else if col > 2 * layout::TAB {
			out.space();
		}
		out.append("..");
		out.unindent();
	} else {
		out.indent();
		for f in fields {
			out.append(f);
			out.append(",");
			out.push();
		}
		out.append("..");
		out.unindent();
	}
	out.append("}");
	out
}

fn root_variant(name: &str) -> String {
	name.split("::")
		.map(|p| {
			let mut c = p.chars();
			c.next()
				.map(|f| f.to_uppercase().collect::<String>() + c.as_str())
				.unwrap_or_default()
		})
		.collect()
}

fn version_range_macro(variants: &[String]) -> rust::Tokens {
	let from = |i: usize| -> rust::Tokens { quote!($(for v in &variants[i..] join ( ) => $v)) };
	let all = &from(0);
	let mut arms: Vec<rust::Tokens> = vec![
		quote!(($$a:ident ..= $$b:ident) => { $$crate::version_range!(@from $$a [= $$b]) };),
		quote!(($$a:ident .. $$b:ident) => { $$crate::version_range!(@from $$a [$$b]) };),
		quote!(($$a:ident ..) => { $$crate::version_range!(@from $$a []) };),
		quote!((..= $$b:ident) => { $$crate::version_range!(@take [= $$b] [] $all) };),
		quote!((.. $$b:ident) => { $$crate::version_range!(@take [$$b] [] $all) };),
	];
	for (i, v) in variants.iter().enumerate() {
		arms.push(quote!((@from $v $$end:tt) => { $$crate::version_range!(@take $$end [] $(from(i))) };));
	}
	for v in variants {
		arms.extend([
			quote!((@take [= $v] [$$($$acc:ident)*] $v $$($$rest:ident)*) => { $$(Version::$$acc |)* Version::$v };),
			quote!((@take [$v] [] $v $$($$rest:ident)*) => { compile_error!("empty version range") };),
			quote!((@take [$v] [$$($$acc:ident)+] $v $$($$rest:ident)*) => { $$(Version::$$acc)|+ };),
		]);
	}
	arms.extend([
		quote!((@from $$a:ident $$end:tt) => { compile_error!(concat!("unknown version ", stringify!($$a))) };),
		quote!((@take [] [$$($$acc:ident)*]) => { $$(Version::$$acc)|* };),
		quote!((@take $$end:tt [$$($$acc:ident)*]) => { compile_error!(concat!("version range end not reached: ", stringify!($$end))) };),
		quote!((@take $$end:tt [$$($$acc:ident)*] $$head:ident $$($$rest:ident)*) => { $$crate::version_range!(@take $$end [$$($$acc)* $$head] $$($$rest)*) };),
	]);
	quote! {
		#[macro_export]
		macro_rules! version_range $(layout::block(arms))
	}
}

fn runs(mut numbers: Vec<(i64, i64)>) -> Vec<(i64, i64, i64)> {
	numbers.sort_unstable();
	let mut out: Vec<(i64, i64, i64)> = Vec::new();
	for (old, new) in numbers {
		match out.last_mut() {
			Some((first, last, start)) if old == *last + 1 && new - *start == old - *first => {
				*last = old;
			}
			_ => out.push((old, old, new)),
		}
	}
	out
}

pub fn generate(
	data: &MigrationsData,
	ctx: &DefinitionRustCtx,
	namespace: &[Ident],
) -> Result<rust::Tokens> {
	let (types, reg) = (ctx.types(), ctx.reg());
	let migrations = &data.steps;
	let mut needs = BTreeMap::new();
	for every in &data.every {
		for (hook, test) in &every.migration.needs {
			let known = needs.entry(hook.clone()).or_insert_with(|| test.clone());
			ensure!(known == test, "hook({hook}) has two tests");
		}
	}
	let needs = &needs;
	let every_at = |step: usize| {
		let every = data.every.iter();
		every.filter(move |e| e.from <= step && step < e.until).map(|e| &e.migration)
	};
	let protocols: Vec<(i32, usize)> = data
		.versions
		.iter()
		.enumerate()
		.flat_map(|(i, v)| v.protocols.iter().map(move |p| (*p, i)))
		.collect();
	let legacy: Vec<(i32, usize)> = data
		.versions
		.iter()
		.enumerate()
		.flat_map(|(i, v)| v.legacy.iter().map(move |p| (*p, i)))
		.collect();
	let mut snapshots: Vec<(i32, &str, usize)> = data
		.versions
		.iter()
		.enumerate()
		.flat_map(|(i, v)| v.snapshots.iter().map(move |(p, n)| (*p, n.as_str(), i)))
		.collect();
	snapshots.sort_by_key(|(p, _, _)| *p);
	let versions: Vec<String> = data.versions.iter().map(|v| v.name.clone()).collect();
	let variant_names = data.variants();
	ensure!(!versions.is_empty(), "migrations need at least one version");
	ensure!(
		migrations.len() + 1 == versions.len(),
		"{} versions need {} migrations",
		versions.len(),
		versions.len() - 1
	);
	let tags: Vec<String> = data.versions.iter().map(|v| v.package.clone()).collect();
	let base = data.base.clone();
	let id_lists = IdLists::new(data, ctx)?;
	let mut by_full_name = HashMap::new();
	let mut by_readable_name = HashMap::new();
	for (id, def) in &types.0 {
		by_full_name.entry(full_name(types, *id)).or_insert(*id);
		by_readable_name.entry(def.name.readable_name()).or_insert(*id);
	}
	let g = Gen {
		types,
		by_full_name,
		by_readable_name,
		names: ctx.names_in(namespace)?,
		elab: Elaborator::new(types, reg),
		alias_base: {
			let mut found: BTreeMap<TypeId, Option<String>> = BTreeMap::new();
			for (id, def) in &types.0 {
				let TypeKind::Alias(_) = def.kind else {
					continue;
				};
				let Some(name) = base.get(&full_name(types, *id)) else {
					continue;
				};
				let target = Elaborator::new(types, reg).resolve(*id);
				if base.contains_key(&full_name(types, target))
					|| matches!(&types[target].kind, TypeKind::Native(n) if n.specializer.is_none())
				{
					continue;
				}
				found
					.entry(target)
					.and_modify(|e| {
						if e.as_ref() != Some(name) {
							*e = None;
						}
					})
					.or_insert_with(|| Some(name.clone()));
			}
			found
				.into_iter()
				.filter_map(|(k, v)| Some((k, v?)))
				.collect()
		},
		base,
		fns: RefCell::default(),
		code: RefCell::default(),
		calls: RefCell::default(),
		current: RefCell::default(),
		errors: RefCell::default(),
		used: RefCell::default(),
		dirty: RefCell::default(),
		passed: RefCell::default(),
		needs,
		tests: needs.values().cloned().collect::<BTreeSet<_>>().into_iter().collect(),
		taken: RefCell::default(),
		version_variants: variant_names.clone(),
		tag_lists: TagLists::new(data, &id_lists, ctx)?,
		entry_names: EntryNames::new(data, &id_lists, ctx),
		id_lists,
		tag_types: RefCell::default(),
		metadata: RefCell::default(),
		metadata_code: RefCell::default(),
		observed_in: RefCell::default(),
		metadata_entries: RefCell::default(),
		idle_types: RefCell::default(),
		tag_groups: RefCell::default(),
		tags: tags.clone(),
		data,
	};
	let find_roots = |tag: &str| -> BTreeMap<String, TypeId> {
		types
			.0
			.keys()
			.filter_map(|id| {
				let full = full_name(types, *id);
				let rest = full.strip_prefix(&format!("{tag}::"))?;
				(rest.rsplit("::").next() == Some("packet"))
					.then(|| (rest.to_owned(), g.resolve(*id)))
			})
			.collect()
	};
	let roots: HashMap<&str, _> = tags
		.iter()
		.map(|tag| (tag.as_str(), find_roots(tag)))
		.collect();
	let roots_of = |tag: &str| roots[tag].clone();
	let mut dispatch = Vec::new();
	let mut arms = Vec::new();
	let mut root_names = BTreeSet::new();
	let mut unchanged = Vec::new();
	let mut passed = Vec::new();
	let mut tested = Vec::new();
	let mut packets: BTreeMap<TypeId, String> = BTreeMap::new();
	for (tag, version) in tags.iter().zip(&variant_names) {
		for (root, id) in roots_of(tag) {
			let variant = root_variant(root.trim_end_matches("::packet"));
			packets.entry(id).or_insert_with(|| format!("{variant}{version}"));
		}
	}
	for (i, rules) in migrations.iter().enumerate() {
		let Some(rules) = rules else { continue };
		let name = format!("{} -> {}", versions[i], versions[i + 1]);
		let mut kept = BTreeSet::new();
		let mut merged = rules.rules.clone();
		for r in merged.values_mut() {
			g.settle(i, &name, &rules.registries, r, &mut kept);
		}
		for (path, hooks) in every_at(i).flat_map(|e| &e.rules) {
			let mut hooks = hooks.clone();
			g.settle(i, &name, &rules.registries, &mut hooks, &mut kept);
			match merged.get_mut(path) {
				Some(existing) => {
					if existing.whole.up.is_some() || existing.whole.down.is_some() {
						hooks.whole = Default::default();
					}
					hooks.yield_to(existing);
					merge_rules(existing, hooks)?
				}
				None => {
					merged.insert(path.clone(), hooks);
				}
			}
		}
		g.quiet(i, &mut merged);
		let quiet = g.quiet_metadata(i, &Step {
			index: i,
			name: name.clone(),
			label: String::new(),
			rules: &merged,
			registries: &rules.registries,
			kept: BTreeSet::new(),
		});
		for (path, field, dir) in quiet {
			let rules = merged.get_mut(&path).expect("it was found there");
			rules.converted.get_mut(&field).expect("it was found there").remove(dir);
		}
		let step = Step {
			index: i,
			name,
			label: data.step_label(i),
			rules: &merged,
			registries: &rules.registries,
			kept,
		};
		let (a, b) = (roots_of(&tags[i]), roots_of(&tags[i + 1]));
		for (root, ta) in &a {
			let Some(tb) = b.get(root) else { continue };
			root_names.insert(root.clone());
			let variant = root_variant(root.trim_end_matches("::packet"));
			for (dir, from, to, fi, ti) in [
				(Dir::Up, *ta, *tb, i, i + 1),
				(Dir::Down, *tb, *ta, i + 1, i),
			] {
				let (vf, vt) = (&variant_names[fi], &variant_names[ti]);
				let at = quote!((Root::$(&variant), Version::$vf, Version::$vt));
				if from == to && !g.dirty(&step, dir, from) {
					unchanged.push(at);
					continue;
				}
				let Conv::Call(f) = g.convert(&step, dir, from, to, None, true, root) else {
					unreachable!("roots always get a function");
				};
				if let Some(numbers) = g.passed.borrow().get(&(i, dir, from, to)) {
					let runs: Vec<rust::Tokens> = runs(numbers.always.clone())
						.into_iter()
						.map(|(first, last, new)| quote!(($first, $last, $new)))
						.collect();
					if !runs.is_empty() {
						passed.push(layout::arm(at.clone(), vec![], layout::array("&[", runs), 2));
					}
					let mut some = numbers.tested.clone();
					some.sort_unstable();
					let some: Vec<rust::Tokens> = some
						.into_iter()
						.map(|(old, new, tests)| quote!(($old, $new, $tests)))
						.collect();
					if !some.is_empty() {
						tested.push(layout::arm(at.clone(), vec![], layout::array("&[", some), 2));
					}
				}
				let arm = format!("step_{}_{}_{}", variant.to_lowercase(), tags[fi], tags[ti]);
				dispatch.push(layout::arm(at, vec![], quote!($(&arm)(packet, cx)), 2));
				let signature = layout::signature(
					quote!(fn $(&arm)),
					vec![quote!(packet: Packet), quote!(cx: &mut crate::Session)],
					quote!($[' ']-> crate::pds::convert::Result<Vec<Packet>>),
					0,
				);
				arms.push(quote! {
					$signature {
						let Packet::$(&packets[&from])(v) = packet else {
							return misplaced();
						};
						stepped($f(v, cx), Packet::$(&packets[&to]))
					}
				});
			}
		}
		let unused: Vec<String> = rules.all.difference(&g.used.borrow()).cloned().collect();
		for u in unused {
			g.error(format!(
				"{} -> {}: rule {u} is not used",
				versions[i],
				versions[i + 1]
			));
		}
	}
	for u in data.every.iter().flat_map(|e| {
		e.migration.all
			.difference(&g.used.borrow())
			.cloned()
			.collect::<Vec<_>>()
	}) {
		g.error(format!("every step: rule {u} is not used"));
	}
	let mut hooks = BTreeSet::new();
	for m in migrations.iter().flatten().chain(data.every.iter().map(|e| &e.migration)) {
		m.rules.values().for_each(|r| r.hooks(&mut hooks));
	}
	for name in needs.keys().filter(|n| !hooks.contains(*n)) {
		g.error(format!("every step: hook({name}): nothing is `hooked` with custom({name})"));
	}
	let live: BTreeSet<TypeId> = roots
		.values()
		.flatten()
		.filter(|(root, _)| root_names.contains(*root))
		.map(|(_, id)| *id)
		.collect();
	packets.retain(|id, _| live.contains(id));
	let states = !data.states.is_empty();
	let observed = states.then(|| g.observed(&packets, root_variant));
	let errors = g.errors.borrow();
	if !errors.is_empty() {
		bail!(
			"migrations are incomplete:\n{}",
			errors.iter().cloned().collect::<Vec<_>>().join("\n")
		);
	}
	let variants: Vec<String> = root_names
		.iter()
		.map(|r| root_variant(r.trim_end_matches("::packet")))
		.collect();
	let required = |direction: Direction| -> Vec<rust::Tokens> {
		let mut seen = BTreeSet::new();
		tags.iter()
			.flat_map(|tag| roots_of(tag))
			.filter(|(root, _)| root_names.contains(root))
			.flat_map(|(_, id)| g.names.requirements(id, direction))
			.filter(|bound| seen.insert(layout::text(bound)))
			.collect()
	};
	let (input_bounds, output_bounds) = (required(Direction::Input), required(Direction::Output));
	let mut reads = Vec::new();
	let mut names = Vec::new();
	let mut tagged: BTreeMap<TypeId, Vec<rust::Tokens>> = BTreeMap::new();
	let mut untagged = Vec::new();
	for (i, tag) in tags.iter().enumerate() {
		for (root, id) in roots_of(tag) {
			if !root_names.contains(&root) {
				continue;
			}
			let variant = root_variant(root.trim_end_matches("::packet"));
			if let Some(u) = native(types, id).and_then(union::view)
				&& matches!(u.tag, union::TagView::Inline(_))
			{
				let arms: Vec<(i128, String)> = u
					.arms
					.iter()
					.filter_map(|(v, n, _)| match v {
						union::ArmMatch::Const(mir::Value::Signed(t)) => Some((*t, n.as_str().to_owned())),
						_ => None,
					})
					.collect();
				tagged
					.entry(u.tag_type)
					.or_default()
					.push(quote!((Root::$(&variant), Version::$(&variant_names[i]))));
				let de = g.names.item(u.tag_type, "deserialize");
				let table = layout::array(
					"&[",
					arms.iter()
						.map(|(t, n)| quote!(($(*t as i64), $(quoted(n)))))
						.collect(),
				);
				names.push(quote! {
					(Root::$(&variant), Version::$(&variant_names[i])) => {
						let tag = $de(&mut input).ok()? as i64;
						let table: &[(i64, &str)] = $table;
						$(layout::chain_at(
							quote!(table),
							vec![
								quote!(.iter()),
								quote!(.find(|(t, _)| *t == tag)),
								quote!(.map(|(_, n)| *n)),
							],
							quote!(),
							3 * layout::TAB,
						))
					}
				});
			} else {
				untagged.push(quote!((Root::$(&variant), Version::$(&variant_names[i]))));
			}
			let de = g.names.item(id, "deserialize");
			let plain = !input_bounds.is_empty()
				&& g.names.requirements(id, Direction::Input).is_empty();
			reads.push(layout::arm(
				quote!((Root::$(&variant), Version::$(&variant_names[i]))),
				vec![],
				layout::call_at(
					quote!(decoded),
					vec![
						if plain {
							quote!(input.plain($de))
						} else {
							quote!($de(input))
						},
						quote!(Packet::$(&packets[&id])),
					],
					3 * layout::TAB,
				),
				2,
			));
		}
	}
	let mut packet_types: Vec<(&TypeId, &String)> = packets.iter().collect();
	packet_types.sort_by_key(|(_, name)| *name);
	let mut variants_of_packet = Vec::new();
	let mut writes = Vec::new();
	let mut names_of_packet = Vec::new();
	let mut conversions = Vec::new();
	let unnamed = packets
		.keys()
		.any(|id| native(types, *id).and_then(union::view).is_none());
	for (id, variant) in packet_types {
		let ty = g.names.ty(*id);
		variants_of_packet.push(quote!($variant($(&ty)),));
		let ser = g.names.item(*id, "serialize");
		writes.push(layout::arm(
			quote!(Packet::$variant(p)),
			vec![],
			layout::call_at(
				quote!(encoded),
				vec![
					if output_bounds.is_empty() {
						quote!($ser(p, &mut out))
					} else if g.names.requirements(*id, Direction::Output).is_empty() {
						quote!(out.plain(|out| $ser(p, out)))
					} else {
						quote!($ser(p, out))
					},
				],
				3 * layout::TAB,
			),
			2,
		));
		names_of_packet.push(layout::arm(
			quote!(Packet::$variant(p)),
			vec![],
			match native(types, *id).and_then(union::view) {
				Some(_) => quote!($(g.names.item(*id, "name"))(p).to_owned()),
				None => quote!(debug_name(p)),
			},
			2,
		));
		conversions.push(quote! {
			impl From<$(&ty)> for Packet {
				fn from(packet: $(&ty)) -> Self {
					Packet::$variant(packet)
				}
			}

			impl TryFrom<Packet> for $(&ty) {
				type Error = crate::pds::convert::Error;

				fn try_from(packet: Packet) -> crate::pds::convert::Result<Self> {
					match packet {
						Packet::$variant(packet) => Ok(packet),
						_ => misplaced(),
					}
				}
			}
		});
	}
	let aliased: BTreeSet<usize> = migrations
		.iter()
		.enumerate()
		.filter(|(_, m)| m.is_some())
		.flat_map(|(i, _)| [i, i + 1])
		.collect();
	let version_mods: Vec<rust::Tokens> = aliased
		.iter()
		.map(|&i| {
			let mut names = BTreeMap::new();
			for id in roots_of(&tags[i]).into_values() {
				g.alias_names(id, None, &mut names);
			}
			let scope = Scope::new(Case::Snake, names.keys().map(String::as_str), &[])
				.with_context(|| format!("aliases of {}", tags[i]))?;
			let path = |id: TypeId| {
				let module = g.names.module(id);
				match module.starts_with("::") {
					true => module,
					false => format!("super::{module}"),
				}
			};
			let mut uses: Vec<rust::Tokens> = names
				.iter()
				.map(|(name, id)| layout::use_as(path(*id), &scope.get(name)))
				.collect();
			layout::sort_uses(&mut uses);
			Ok(quote!(pub mod $(&tags[i]) $(layout::block(uses))))
		})
		.collect::<Result<_>>()?;
	let guarded = feedback_vertices(&g.calls.borrow());
	g.code.borrow_mut().sort_by(|a, b| (a.at, &a.name).cmp(&(b.at, &b.name)));
	let code: Vec<rust::Tokens> = g
		.code
		.borrow()
		.iter()
		.map(|f| f.emit(guarded.contains(&f.name)))
		.collect();
	let list = |items: Vec<rust::Tokens>| layout::array_at("&[", items, 1);
	let versions_list = list(versions.iter().map(|v| quote!($(quoted(v)))).collect());
	let all_list = list(variant_names.iter().map(|t| quote!(Version::$t)).collect());
	let version_list = |pairs: &[(i32, usize)]| {
		list(
			pairs
				.iter()
				.map(|(p, i)| quote!(($(*p), Version::$(&variant_names[*i]))))
				.collect(),
		)
	};
	let protocols_list = version_list(&protocols);
	let legacy_list = version_list(&legacy);
	let snapshots_list = list(
		snapshots
			.iter()
			.map(|(p, n, i)| quote!(($(*p), $(quoted(*n)), Version::$(&variant_names[*i]))))
			.collect(),
	);
	let steps_list = list(
		migrations
			.iter()
			.map(|m| quote!($(if m.is_some() { true } else { false })))
			.collect(),
	);
	let mut tagged: Vec<(TypeId, Vec<rust::Tokens>)> = tagged.into_iter().collect();
	tagged.sort_by_key(|(_, at)| std::cmp::Reverse(at.len()));
	let mut numberings = vec![match tagged.is_empty() {
		true => quote!(_ => None,),
		false => quote!(_ => Some(0),),
	}];
	if !tagged.is_empty() && !untagged.is_empty() {
		numberings.insert(0, layout::arm(layout::binary(untagged, "|", 0, quote!()), vec![], quote!(None), 2));
	}
	for (n, (_, at)) in tagged.iter().enumerate().skip(1).rev() {
		let at = layout::binary(at.clone(), "|", 0, quote!());
		numberings.insert(0, layout::arm(at, vec![], quote!(Some($n)), 2));
	}
	let kinds = || tagged.iter().map(|(ty, _)| *ty).enumerate();
	let number_reads: Vec<rust::Tokens> = kinds()
		.map(|(n, ty)| {
			let read = g.names.item(ty, "deserialize");
			layout::arm(quote!($n), vec![], quote!($read(input).ok().map(|n| n as i64)), 2)
		})
		.collect();
	let number_writes: Vec<rust::Tokens> = kinds()
		.map(|(n, ty)| {
			let (write, as_tag) = (g.names.item(ty, "serialize"), g.names.ty(ty));
			layout::arm(quote!($n), vec![], quote!(encoded($write(&(number as $as_tag), out))), 2)
		})
		.collect();
	let unchanged_list = match unchanged.is_empty() {
		true => quote!(false),
		false => {
			let mut out = rust::Tokens::new();
			out.append("matches!(");
			out.indent();
			out.append("(root, from, to),");
			out.push();
			out.append(layout::binary(unchanged, "|", 0, quote!(,)));
			out.unindent();
			out.append(")");
			out
		}
	};
	let to_client = {
		let pats: Vec<rust::Tokens> = variants
			.iter()
			.filter(|v| v.ends_with("ToClient"))
			.map(|v| quote!(Root::$v))
			.collect();
		let width = <Rust as layout::Layout>::CALL_WIDTH;
		match layout::flat_width(&pats, " | ".len()) {
			Some(w) if "self, ".len() + w <= width => layout::call(
				quote!(matches!),
				vec![quote!(self), layout::binary(pats, "|", width, quote!())],
			),
			_ => {
				let mut out = rust::Tokens::new();
				out.append("matches!(");
				out.indent();
				out.append("self,");
				out.push();
				out.append(layout::binary(pats, "|", 0, quote!(,)));
				out.unindent();
				out.append(")");
				out
			}
		}
	};
	let read_body = quote! {
		match (root, version) {
			$(for r in reads join($['\r']) => $r)
			_ => crate::pds::convert::unconvertible(format!("{root:?} does not exist in {version}")),
		}
	};
	let read = match input_bounds.is_empty() {
		true => quote! {
			pub fn read(
				root: Root,
				version: Version,
				input: &mut crate::pds::Input,
			) -> crate::pds::convert::Result<Packet> {
				$read_body
			}
		},
		false => quote! {
			pub fn read<'i, B>(
				root: Root,
				version: Version,
				input: &mut crate::pds::Input<'i, B>,
			) -> crate::pds::convert::Result<Packet>
			where
				B: crate::pds::Backing<'i, Slice = &'i [u8]>$(for b in &input_bounds => $[' ']+ $b),
			{
				$read_body
			}
		},
	};
	let encode = match output_bounds.is_empty() {
		true => quote! {
			pub fn encode(&self) -> crate::pds::convert::Result<Vec<u8>> {
				let mut out = crate::pds::Output::new();
				match self {
					$(for w in writes join($['\r']) => $w)
				}?;
				Ok(out.into_inner())
			}
		},
		false => quote! {
			pub fn encode(&self) -> crate::pds::convert::Result<Vec<u8>> {
				self.encode_to(crate::pds::Output::new())
			}

			pub fn encode_to<S>(
				&self,
				mut output: crate::pds::Output<S>,
			) -> crate::pds::convert::Result<Vec<u8>>
			where
				S: $(for b in &output_bounds join( + ) => $b),
			{
				let out = &mut output;
				match self {
					$(for w in writes join($['\r']) => $w)
				}?;
				Ok(output.into_inner())
			}
		},
	};
	let decode_in = match input_bounds.is_empty() {
		true => quote!(Packet::decode(root, at, &bytes)?),
		false => quote!(Packet::read(root, at, &mut cx.input(at, &bytes))?),
	};
	let read_whole = match input_bounds.is_empty() {
		true => quote!(Packet::decode(root, from, data).ok()),
		false => quote!(Packet::read(root, from, &mut cx.input(from, data)).ok()),
	};
	let encode_in = match output_bounds.is_empty() {
		true => quote!(packet.encode()?),
		false => quote!(packet.encode_to(cx.output(to))?),
	};
	let context = match output_bounds.is_empty() {
		true => quote!(),
		false => quote! {
			if tests & $CONTEXT != 0 && !cx.same_output(from, to) {
				return true;
			}
		},
	};
	let asks = g.tests.iter().enumerate().map(|(i, test)| {
		let bit = CONTEXT << (i + 1);
		let test = g.custom(test);
		quote! {
			if tests & !self.asked & $bit != 0 {
				self.asked |= $bit;
				self.needed |= if $test(&self.data[self.body..]) { $bit } else { 0 };
			}
		}
	});
	let needs_body = quote! {
		$context
		$(for a in asks join($['\r']) => $a)
		tests & self.needed != 0
	};
	let given = match states {
		true => quote! {
			for p in &packets {
				if let Carrier::Packet(packet) = p {
					observe(packet, from, None, cx)?;
				}
			}
			carried(root, from, to, packets, cx)
		},
		false => quote!(),
	};
	let file: rust::Tokens = quote! {
		pub const VERSIONS: &[&str] = $versions_list;

		#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
		#[repr(usize)]
		pub enum Version $(layout::block(variant_names.iter().map(|t| quote!($t,)).collect()))

		impl Version {
			pub const ALL: &[Version] = $all_list;
			pub const FIRST: Version = Version::$(variant_names.first().expect("at least one version"));
			pub const LATEST: Version = Version::$(variant_names.last().expect("at least one version"));

			pub fn name(self) -> &'static str {
				VERSIONS[self as usize]
			}

			pub fn index(self) -> usize {
				self as usize
			}

			pub fn at(index: usize) -> Option<Version> {
				Self::ALL.get(index).copied()
			}

			pub fn of(name: &str) -> Option<Version> {
				VERSIONS.iter().position(|v| *v == name).and_then(Self::at)
			}

			pub fn next(self) -> Option<Version> {
				Self::at(self as usize + 1)
			}

			pub fn prev(self) -> Option<Version> {
				(self as usize).checked_sub(1).and_then(Self::at)
			}

			pub fn span(range: impl std::ops::RangeBounds<Version>) -> &'static [Version] {
				use std::ops::Bound;
				let start = match range.start_bound() {
					Bound::Included(v) => *v as usize,
					Bound::Excluded(v) => *v as usize + 1,
					Bound::Unbounded => 0,
				};
				let end = match range.end_bound() {
					Bound::Included(v) => *v as usize + 1,
					Bound::Excluded(v) => *v as usize,
					Bound::Unbounded => Self::ALL.len(),
				};
				Self::ALL.get(start..end).unwrap_or(&[])
			}
		}

		impl fmt::Display for Version {
			fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
				f.write_str(self.name())
			}
		}

		impl FromStr for Version {
			type Err = String;

			fn from_str(name: &str) -> Result<Self, String> {
				Self::of(name).ok_or_else(|| format!("unknown version {name}"))
			}
		}

		$(version_range_macro(&variant_names))

		pub const PROTOCOLS: &[(i32, Version)] = $protocols_list;

		pub fn version_of(protocol: i32) -> Option<Version> {
			PROTOCOLS
				.iter()
				.find(|(p, _)| *p == protocol)
				.map(|(_, v)| *v)
		}

		pub const LEGACY_PROTOCOLS: &[(i32, Version)] = $legacy_list;

		pub fn legacy_version_of(protocol: i32) -> Option<Version> {
			LEGACY_PROTOCOLS
				.iter()
				.find(|(p, _)| *p == protocol)
				.map(|(_, v)| *v)
		}

		pub const SNAPSHOTS: &[(i32, &str, Version)] = $snapshots_list;

		pub fn snapshots_of(protocol: i32) -> &'static [(i32, &'static str, Version)] {
			let start = SNAPSHOTS.partition_point(|(p, _, _)| *p < protocol);
			let end = SNAPSHOTS.partition_point(|(p, _, _)| *p <= protocol);
			&SNAPSHOTS[start..end]
		}

		pub const STEPS: &[bool] = $steps_list;

		pub fn reachable(a: Version, b: Version) -> bool {
			STEPS[a.min(b) as usize..a.max(b) as usize]
				.iter()
				.all(|s| *s)
		}

		#[derive(Debug, Clone, Copy, PartialEq, Eq)]
		pub enum Root $(layout::block(variants.iter().map(|v| quote!($v,)).collect()))

		impl Root {
			pub fn to_client(self) -> bool {
				$to_client
			}
		}

		pub enum Packet $(layout::block(variants_of_packet))

		impl Packet {
			$read

			pub fn decode(
				root: Root,
				version: Version,
				data: &[u8],
			) -> crate::pds::convert::Result<Packet> {
				Packet::read(root, version, &mut crate::pds::Input::new(data))
			}

			$encode

			pub fn name(&self) -> String {
				match self {
					$(for n in names_of_packet join($['\r']) => $n)
				}
			}
		}

		$(for c in conversions join($['\n']) => $c)

		$(if unnamed {
			fn debug_name(packet: &impl fmt::Debug) -> String {
				let text = format!("{packet:?}");
				text.split(['(', ' ']).next().unwrap_or_default().to_owned()
			}
		})

		fn decoded<T, E: fmt::Debug>(
			packet: std::result::Result<T, E>,
			wrap: fn(T) -> Packet,
		) -> crate::pds::convert::Result<Packet> {
			packet
				.map(wrap)
				.map_err(|e| crate::pds::convert::Error::Encoding(format!("{e:?}")))
		}

		fn encoded<E: fmt::Debug>(
			done: std::result::Result<(), E>,
		) -> crate::pds::convert::Result<()> {
			done.map_err(|e| crate::pds::convert::Error::Encoding(format!("{e:?}")))
		}

		fn stepped<T>(
			packets: crate::pds::convert::Result<Vec<T>>,
			wrap: fn(T) -> Packet,
		) -> crate::pds::convert::Result<Vec<Packet>> {
			match packets {
				Err(crate::pds::convert::Error::Dropped) => Ok(vec![]),
				packets => Ok(packets?.into_iter().map(wrap).collect()),
			}
		}

		fn misplaced<T>() -> crate::pds::convert::Result<T> {
			crate::pds::convert::unconvertible("a packet of another version")
		}

		pub fn unchanged(root: Root, from: Version, to: Version) -> bool {
			$unchanged_list
		}

		pub fn passed(root: Root, from: Version, to: Version) -> &'static [(i64, i64, i64)] {
			match (root, from, to) {
				$(for p in passed join($['\r']) => $p)
				_ => &[],
			}
		}

		pub fn tested(root: Root, from: Version, to: Version) -> &'static [(i64, i64, u32)] {
			match (root, from, to) {
				$(for p in tested join($['\r']) => $p)
				_ => &[],
			}
		}

		pub fn step(
			root: Root,
			from: Version,
			to: Version,
			packet: Packet,
			cx: &mut crate::Session,
		) -> crate::pds::convert::Result<Vec<Packet>> {
			match (root, from, to) {
				$(for d in dispatch join($['\r']) => $d)
				_ if unchanged(root, from, to) => Ok(vec![packet]),
				_ => crate::pds::convert::unconvertible(format!("no step {from} -> {to} for {root:?}")),
			}
		}

		pub fn packet_name(root: Root, version: Version, data: &[u8]) -> Option<&'static str> {
			let mut input = crate::pds::Input::new(data);
			match (root, version) {
				$(for n in names join($['\r']) => $n)
				_ => None,
			}
		}

		pub fn inspect(root: Root, version: Version, data: &[u8]) -> std::result::Result<String, String> {
			let mut input = crate::pds::Input::new(data);
			let name = Packet::read(root, version, &mut input)
				.map_err(|e| e.to_string())?
				.name();
			match input.remaining() {
				0 => Ok(name),
				n => Err(format!("{n} bytes left after {name}")),
			}
		}

		fn toward(at: Version, to: Version) -> Version {
			if to > at { at.next() } else { at.prev() }
				.expect("a version between two versions")
		}

		fn numbering(root: Root, version: Version) -> Option<usize> {
			match (root, version) {
				$(for n in numberings join($['\r']) => $n)
			}
		}

		fn read_number(numbering: usize, input: &mut crate::pds::Input) -> Option<i64> {
			match numbering {
				$(for r in number_reads join($['\r']) => $r)
				_ => None,
			}
		}

		fn write_number(
			numbering: usize,
			number: i64,
			out: &mut crate::pds::Output,
		) -> crate::pds::convert::Result<()> {
			match numbering {
				$(for w in number_writes join($['\r']) => $w)
				_ => misplaced(),
			}
		}

		pub struct Wire<'a> {
			data: &'a [u8],
			body: usize,
			written: Option<(usize, i64)>,
			number: i64,
			asked: u32,
			needed: u32,
		}

		impl<'a> Wire<'a> {
			pub fn new(root: Root, version: Version, data: &'a [u8]) -> Self {
				let mut input = crate::pds::Input::new(data);
				let written = numbering(root, version)
					.and_then(|numbering| Some((numbering, read_number(numbering, &mut input)?)));
				Wire {
					data,
					body: input.offset(),
					written,
					number: written.map_or(0, |(_, number)| number),
					asked: 0,
					needed: 0,
				}
			}

			fn needs(&mut self, tests: u32, from: Version, to: Version, cx: &crate::Session) -> bool {
				$needs_body
			}

			fn pass(&mut self, root: Root, from: Version, to: Version, cx: &crate::Session) -> bool {
				if unchanged(root, from, to) {
					return true;
				}
				if self.written.is_none() {
					return false;
				}
				let runs = passed(root, from, to);
				let at = runs.partition_point(|(_, last, _)| *last < self.number);
				match runs.get(at) {
					Some((first, _, new)) if *first <= self.number => {
						self.number += new - first;
						return true;
					}
					_ => {}
				}
				let tested = tested(root, from, to);
				let Ok(at) = tested.binary_search_by_key(&self.number, |(old, _, _)| *old) else {
					return false;
				};
				let (_, new, tests) = tested[at];
				if self.needs(tests, from, to, cx) {
					return false;
				}
				self.number = new;
				true
			}

			fn bytes(
				&self,
				root: Root,
				version: Version,
			) -> crate::pds::convert::Result<Cow<'a, [u8]>> {
				match (self.written, numbering(root, version)) {
					(Some(written), Some(numbering)) if written != (numbering, self.number) => {
						let mut out = crate::pds::Output::with_capacity(self.data.len() + 9);
						write_number(numbering, self.number, &mut out)?;
						out.write(&self.data[self.body..]);
						Ok(Cow::Owned(out.into_inner()))
					}
					_ => Ok(Cow::Borrowed(self.data)),
				}
			}

			fn finish(self, root: Root, version: Version) -> crate::pds::convert::Result<Vec<u8>> {
				Ok(self.bytes(root, version)?.into_owned())
			}
		}

		pub enum Carrier<'a> {
			Wire(Wire<'a>),
			Packet(Packet),
		}

		impl<T: Into<Packet>> From<T> for Carrier<'_> {
			fn from(packet: T) -> Self {
				Carrier::Packet(packet.into())
			}
		}

		pub fn convert(
			root: Root,
			from: Version,
			to: Version,
			data: &[u8],
			cx: &mut crate::Session,
		) -> crate::pds::convert::Result<Vec<Vec<u8>>> {
			let mut wire = Wire::new(root, from, data);
			$(if states {
				let mut seen = match from != to && watched(root, from).contains(&wire.number) {
					true => $read_whole,
					false => None,
				};
				if let Some(packet) = &seen {
					observe(packet, from, None, cx)?;
				}
			})
			let mut at = from;
			while at != to {
				let next = toward(at, to);
				if !wire.pass(root, at, next, cx) {
					$(if states {
						let packet = match seen.take().filter(|_| at == from) {
							Some(packet) => Carrier::Packet(packet),
							None => Carrier::Wire(wire),
						};
						return carried(root, at, to, vec![packet], cx);
					} else {
						return carry(root, at, to, vec![Carrier::Wire(wire)], cx);
					})
				}
				at = next;
			}
			Ok(vec![wire.finish(root, to)?])
		}

		$(if states {
			pub fn carry(
				root: Root,
				from: Version,
				to: Version,
				packets: Vec<Carrier>,
				cx: &mut crate::Session,
			) -> crate::pds::convert::Result<Vec<Vec<u8>>> {
				$given
			}
		})

		$(if states { fn carried } else { pub fn carry })(
			root: Root,
			from: Version,
			to: Version,
			mut packets: Vec<Carrier>,
			cx: &mut crate::Session,
		) -> crate::pds::convert::Result<Vec<Vec<u8>>> {
			let mut at = from;
			while at != to {
				let next = toward(at, to);
				let mut out = Vec::new();
				for p in packets {
					let packet = match p {
						Carrier::Wire(mut wire) => {
							if wire.pass(root, at, next, cx) {
								out.push(Carrier::Wire(wire));
								continue;
							}
							let bytes = wire.bytes(root, at)?;
							$decode_in
						}
						Carrier::Packet(packet) => packet,
					};
					$(if states {
						for packet in step(root, at, next, packet, cx)? {
							observe(&packet, next, Some(at), cx)?;
							out.push(Carrier::Packet(packet));
						}
					} else {
						out.extend(step(root, at, next, packet, cx)?.into_iter().map(Carrier::Packet));
					})
				}
				packets = out;
				at = next;
			}
			let mut wire = Vec::new();
			for p in packets {
				match p {
					Carrier::Wire(packet) => wire.push(packet.finish(root, to)?),
					Carrier::Packet(packet) => wire.push($encode_in),
				}
			}
			Ok(wire)
		}

		$(if let Some(observed) = &observed {
			pub fn observe(
				packet: &Packet,
				version: Version,
				before: Option<Version>,
				cx: &mut crate::Session,
			) -> crate::pds::convert::Result<()> {
				match (packet, version) {
					$(for d in &observed.dispatch join($['\r']) => $d)
					_ => Ok(()),
				}
			}

			fn watched(root: Root, version: Version) -> &'static [i64] {
				match (root, version) {
					$(for w in &observed.watched join($['\r']) => $w)
					_ => &[],
				}
			}

			$(for f in &observed.functions join($['\n']) => $f)

			$(g.known())
		})

		$(if states { $(g.entry_names.module(data)?) })

		$(if let Some(metadata) = g.metadata_module() { $metadata })

		$(for m in version_mods join($['\n']) => $m)

		$(for a in arms join($['\n']) => $a)

		$(for c in code.iter() join($['\n']) => $c)

		$(for i in g.tag_impls() join($['\n']) => $i)

		$(if !g.tag_types.borrow().is_empty() { $(g.tag_lists.module(data, &g.id_lists)?) })
	};
	Ok(quote! {
		$("#![allow(unreachable_code)]")

		use std::borrow::Cow;
		$(if states { use std::collections::BTreeMap; })
		use std::fmt;
		use std::str::FromStr;

		$file
	})
}
