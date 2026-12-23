use std::cell::Cell;
use std::collections::BTreeMap;

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use genco::lang::rust;
use genco::prelude::*;
use pds2_core::ast::{FieldRefSegment, Ident, Item, Value};
use pds2_core::generator::common::{bind_local, scalar_of};
use pds2_core::generator::layout;
use pds2_core::hir::{Pattern, TypeId, match_arms};
use pds2_core::mir::{self, Expr, FieldItem, Operation};
use pds2_core::specializer::expr::{Elaborator, LocalCalls};
use pds2_core::specializer::{Function, Scalar, VALUE};

use pds2_specializer_protodef::union::{self, ArmMatch};

use super::super::functions;
use crate::entry_names::LISTS;
use crate::registries::variant;
use super::super::rules::{Action, Rules};
use super::{Conv, Dir, Gen, Step, full_name, kind_of, stored_fields};

const RULE: &str = "rule";
const CONVERT: &str = "convert";
const BUILT_IN: &[&str] = &["converted", "custom", "tagged", functions::RESTORED];

pub(super) struct Place<'p> {
	pub step: &'p Step<'p>,
	pub dir: Dir,
	pub src: TypeId,
	pub owner: Option<rust::Tokens>,
	pub rules: Option<&'p Rules>,
	pub root: bool,
	pub arm: Option<&'p Arm>,
	pub at: &'p str,
}

pub(super) struct Arm {
	pub to: TypeId,
	pub payload: Option<(TypeId, rust::Tokens, bool)>,
	pub default: Option<rust::Tokens>,
}

#[derive(Clone, Default)]
struct Env {
	locals: BTreeMap<Ident, TypeId>,
	item: bool,
	source: bool,
	inner: bool,
}

impl Env {
	fn part(&self) -> Self {
		Env {
			inner: true,
			..self.clone()
		}
	}
}

struct Rule<'r, 'g> {
	g: &'r Gen<'g>,
	place: &'r Place<'r>,
	names: Cell<usize>,
}

pub(super) fn word(v: &Value) -> Option<&str> {
	match v {
		Value::Item(i) if i.args.is_empty() && i.block.is_empty() => Some(i.name.item.as_str()),
		_ => None,
	}
}

fn called<'v>(v: &'v Value, name: &str) -> Option<&'v [Value]> {
	match v {
		Value::Item(i) if i.block.is_empty() && i.head_name() == Some(name) => {
			Some(i.args.positional()).filter(|a| !a.is_empty())
		}
		_ => None,
	}
}

fn missing(v: &Value) -> Result<Option<&Value>> {
	let Value::Item(i) = v else {
		return Ok(None);
	};
	let mut named = i.args.named_values();
	Ok(match (named.next(), named.next()) {
		(None, _) => None,
		(Some((name, v)), None) if name.as_str() == "missing" => Some(v),
		(Some((name, _)), _) => bail!("`converted` takes `missing`, not `{name}`"),
	})
}

fn called_rule(e: &Expr) -> Option<&str> {
	match e {
		Expr::Call(f, ..) if f.library.as_ref().is_some_and(|l| l.as_str() == RULE) => {
			Some(f.name.as_str())
		}
		_ => None,
	}
}

fn pushed(e: &Expr, value: rust::Tokens) -> rust::Tokens {
	let mut skips = false;
	e.walk(&mut |e| skips |= called_rule(e) == Some("skip"));
	match skips {
		true => quote! {
			$("'item:") {
				items.push($value);
			}
		},
		false => quote!(items.push($value);),
	}
}

fn block<'v>(v: &'v Value, name: &str) -> Option<&'v Item> {
	match v {
		Value::Item(i) if !i.block.is_empty() && i.head_name() == Some(name) => Some(i),
		_ => None,
	}
}

fn several(v: &Value) -> bool {
	let results = |i: &Item| {
		let mut arms = i.block.statements.iter().filter_map(|s| s.items.last());
		arms.any(|v| several(v) || matches!(word(v), Some("drop" | "default" | "unsupported")))
	};
	matches!(v, Value::List(_))
		|| block(v, "for").is_some()
		|| called(v, "custom").is_some()
		|| block(v, "match").is_some_and(results)
}

pub(super) fn arms(item: &Item) -> Result<(Value, Vec<(Pattern, Value)>)> {
	let mut item = item.clone();
	item.block.statements = std::mem::take(&mut item.block.statements)
		.into_iter()
		.flat_map(|s| match s.items.first() {
			Some(Value::List(patterns)) => patterns
				.iter()
				.map(|p| {
					let mut s = s.clone();
					s.items[0] = p.clone();
					s
				})
				.collect(),
			_ => vec![s],
		})
		.collect();
	match_arms(item)
}

fn call(library: &str, name: &str, args: Vec<Expr>, ty: TypeId) -> Expr {
	let f = mir::Callee {
		library: Some(Ident::new(library)),
		name: Ident::new(name),
	};
	Expr::Call(f, args, ty)
}

fn rule(name: &str, args: Vec<Expr>) -> Expr {
	call(RULE, name, args, TypeId::default())
}

fn dropped() -> rust::Tokens {
	quote!(crate::pds::convert::Error::Dropped)
}

impl<'g> Gen<'g> {
	pub(super) fn rule_value(
		&self,
		place: &Place,
		v: &Value,
		to: TypeId,
	) -> Option<rust::Tokens> {
		self.ruled(place, |rule| rule.lowered(v, to, &Env::default()))
	}

	pub(super) fn rule_number(&self, place: &Place, v: &Value, to: TypeId) -> Option<rust::Tokens> {
		self.ruled(place, |rule| {
			let value = Expr::Cast(Box::new(rule.expr(v, &Env::default())?), to);
			rule.lower(&rule.elab().elaborate(value)?)
		})
	}

	pub(super) fn rule_entry(&self, place: &Place, v: &Value, to: TypeId) -> Option<rust::Tokens> {
		self.ruled(place, |rule| {
			rule.lower(&rule.elab().coerce(rule.entry(v, to, &Env::default())?, to)?)
		})
	}

	pub(super) fn rule_list(&self, place: &Place, v: &Value) -> Option<rust::Tokens> {
		let rule = Rule {
			g: self,
			place,
			names: Cell::new(0),
		};
		let list = rule.elab().elaborate(rule.expr(v, &Env::default().part()).ok()?).ok()?;
		self.element(self.elab.resolve(list.ty()?))?;
		rule.lower_ref(&list).ok()
	}

	pub(super) fn inline_value(&self, place: &Place, v: &Value, to: TypeId) -> Option<rust::Tokens> {
		self.ruled(place, |rule| {
			let mut open = vec![to];
			let mut seen = Vec::new();
			let text = loop {
				let at = open.pop().ok_or_else(|| anyhow!("what is inline has no text for `$name`"))?;
				if self.is_text(at) {
					break at;
				}
				if !seen.contains(&at) {
					seen.push(at);
					open.extend(self.children(self.resolve(at)));
				}
			};
			let mut env = Env::default();
			env.locals.insert(Ident::new("name"), text);
			rule.lowered(v, to, &env)
		})
	}

	pub(super) fn rule_packets(&self, place: &Place, v: &Value) -> Option<rust::Tokens> {
		self.ruled(place, |rule| rule.lower(&rule.packets(v, &Env::default())?))
	}

	pub(super) fn is_text(&self, id: TypeId) -> bool {
		let id = self.elab.resolve(id);
		scalar_of(self.types, id) == Some(Scalar::String) || kind_of(self.types, id) == Some("pstring")
	}

	pub(super) fn sends_several(&self, v: &Value, to: TypeId, payload: Option<TypeId>) -> bool {
		let list = |id: TypeId| {
			matches!(
				kind_of(self.types, self.elab.resolve(id)),
				Some("array" | "terminated" | "entityMetadataLoop" | "topBitSetTerminatedArray")
			)
		};
		let itself = |v: &Value| matches!(called(v, "converted"), Some([v]) if word(v) == Some("self"));
		let elements = |v: &Value| matches!(v, Value::List(items) if !items.iter().any(itself));
		several(v) && !(elements(v) && payload.is_some_and(list))
			|| self.names_packet(v, to, payload)
	}

	fn names_packet(&self, v: &Value, to: TypeId, payload: Option<TypeId>) -> bool {
		if let Some(item) = block(v, "match") {
			let mut arms = item.block.statements.iter().filter_map(|s| s.items.last());
			return arms.any(|v| self.names_packet(v, to, payload));
		}
		let name = match v {
			Value::Record(fields) => match fields.as_slice() {
				[(name, _)] => name.as_str(),
				_ => return false,
			},
			Value::Item(i) if i.args.positional().is_empty() && i.block.is_empty() => {
				let mut names = i.args.named_values().map(|(n, _)| n.as_str());
				match (names.next(), names.next()) {
					(Some(name), None) => name,
					_ => return false,
				}
			}
			_ => return false,
		};
		let field = payload
			.and_then(|p| stored_fields(self.types, self.elab.resolve(p)))
			.is_some_and(|fields| fields.iter().any(|(n, _)| n == name));
		let name = Ident::new(name);
		let arm = payload.is_some_and(|p| self.elab.lookup_variant(p, &name).is_ok());
		!field && !arm && self.elab.lookup_variant(to, &name).is_ok()
	}

	fn ruled(
		&self,
		place: &Place,
		f: impl FnOnce(&Rule) -> Result<rust::Tokens>,
	) -> Option<rust::Tokens> {
		let rule = Rule {
			g: self,
			place,
			names: Cell::new(0),
		};
		f(&rule)
			.map_err(|e| self.error(format!("{}: {e:#}", place.at)))
			.ok()
	}

	pub(super) fn quiet(
		&self,
		step: usize,
		rules: &mut BTreeMap<String, Rules>,
	) {
		let active = |rules: &BTreeMap<String, Rules>, dir: Dir| -> Vec<String> {
			let whole = rules.iter().filter(|(_, r)| r.whole.get(dir).is_some());
			whole.map(|(name, _)| name.clone()).collect()
		};
		for dir in [Dir::Up, Dir::Down] {
			let active = active(rules, dir);
			let known = active.iter().map(|name| (step, dir, name.clone()));
			self.idle_types.borrow_mut().extend(known);
			let quiet = |name: &str| {
				let [a, b] = [step, step + 1].map(|v| self.type_named(name, v));
				a.zip(b).is_some_and(|(a, b)| self.resolve(a) == self.resolve(b))
					&& !active.iter().any(|n| n == name)
			};
			for (path, rules) in rules.iter_mut() {
				let from = if dir == Dir::Up { step } else { step + 1 };
				self.quiet_in(step, dir, self.type_named(path, from), rules, &quiet);
			}
		}
	}

	fn quiet_in(
		&self,
		step: usize,
		dir: Dir,
		ty: Option<TypeId>,
		rules: &mut Rules,
		quiet: &dyn Fn(&str) -> bool,
	) {
		let ty = ty.map(|ty| self.resolve(ty));
		let arms = ty.is_some_and(|ty| kind_of(self.types, ty) == Some("union"));
		let own = rules.own;
		for (name, change) in &mut rules.converted {
			let Some(Action::Expr(v)) = change.get(dir) else {
				continue;
			};
			let same = |v: &Value| match arms {
				true => functions::word(v) == Some("self"),
				false => functions::is_field(v, name),
			};
			let mut casts = Vec::new();
			functions::casts(v, &mut casts);
			let known = |name: &String| {
				BUILT_IN.contains(&name.as_str())
					|| Operation::named(name).is_some()
					|| self.data.states.iter().any(|s| s.name == *name)
					|| [step, step + 1]
						.iter()
						.all(|v| self.type_named(name, *v).is_some())
			};
			let typed = casts.iter().any(|c| c == "converted");
			let mut converted = Vec::new();
			functions::converted_types(v, &mut converted);
			let idle = !converted.is_empty() && converted.iter().all(|name| quiet(name));
			if (!own || typed) && functions::unchanged(v, &same, quiet)
				|| !own && (idle || !casts.iter().all(known)) {
				self.used(format!("{}/converted({name})", rules.path));
				change.remove(dir);
			}
		}
		for (name, nested) in &mut rules.updated {
			let ty = ty.and_then(|ty| self.child(ty, name));
			self.quiet_in(step, dir, ty, nested, quiet);
		}
	}

	pub(super) fn child(&self, ty: TypeId, name: &str) -> Option<TypeId> {
		if let Some(fields) = stored_fields(self.types, ty) {
			return fields.into_iter().find(|(n, _)| n == name).map(|(_, t)| t);
		}
		let native = super::native(self.types, ty)?;
		match pds2_specializer_protodef::union::view(native) {
			Some(u) => {
				let mut arms = u.arms.iter();
				arms.find(|(_, n, _)| n.as_str() == name).map(|(_, _, t)| t.target)
			}
			None => self.element(ty),
		}
	}

	pub(super) fn type_named(&self, name: &str, version: usize) -> Option<TypeId> {
		let find = |name: &str| {
			let mut types = self.types.0.iter();
			types
				.find(|(_, d)| d.name.readable_name() == name)
				.map(|(id, _)| *id)
		};
		let exact = |name: &str| {
			let mut types = self.types.0.keys();
			types
				.find(|id| full_name(self.types, **id) == name)
				.copied()
		};
		let mut name = name.to_owned();
		let mut own = format!("{}::{name}", self.tags[version]);
		for _ in 0..self.data.aliases.len() {
			let Some(to) = self.data.aliases.get(&own) else {
				break;
			};
			if let Some(found) = exact(&own) {
				return Some(found);
			}
			name.clone_from(to);
			own.clone_from(to);
		}
		exact(&own)
			.or_else(|| self.data.imports.get(&name).and_then(|n| find(n)))
			.or_else(|| find(&name))
	}
}

impl Rule<'_, '_> {
	fn elab(&self) -> Elaborator<'_> {
		let mut elab = Elaborator::new(self.g.types, self.g.elab.reg);
		elab.local = Some((RULE, self));
		elab
	}

	fn lowered(&self, v: &Value, to: TypeId, env: &Env) -> Result<rust::Tokens> {
		self.lower(&self.elab().coerce(self.expr(v, env)?, to)?)
	}

	fn lower(&self, e: &Expr) -> Result<rust::Tokens> {
		self.g.names.with_calls(&|f, args, ty| self.generated(f, args, ty)).lower(e)
	}

	fn lower_ref(&self, e: &Expr) -> Result<rust::Tokens> {
		self.g.names.with_calls(&|f, args, ty| self.generated(f, args, ty)).lower_ref(e)
	}

	fn local(&self, prefix: &str) -> Ident {
		self.names.set(self.names.get() + 1);
		Ident::new(&format!("{prefix}_{}", self.names.get()))
	}

	fn read(&self, name: &Ident, ty: TypeId) -> Expr {
		Expr::Field(mir::Field(vec![FieldItem {
			from: Cell::new(ty),
			segment: FieldRefSegment::Arg(name.clone()),
			to: Cell::new(ty),
			local: Cell::new(true),
		}]))
	}

	fn version(&self, source: bool) -> usize {
		let (old, new) = (self.place.step.index, self.place.step.index + 1);
		match (self.place.dir, source) {
			(Dir::Up, true) | (Dir::Down, false) => old,
			_ => new,
		}
	}

	fn ty(&self, name: &str, source: bool) -> Result<TypeId> {
		let [from, to] = [true, false].map(|source| self.g.type_named(name, self.version(source)));
		let number = |id: TypeId| {
			let id = self.g.elab.resolve(id);
			scalar_of(self.g.types, id).filter(|s| s.is_number()).map(|_| id)
		};
		if !source
			&& let (Some(a), Some(b)) = (from.and_then(number), to.and_then(number))
			&& a != b
		{
			bail!(
				"{name} is {} in one version and {} in the other, name the type itself",
				full_name(self.g.types, a),
				full_name(self.g.types, b)
			);
		}
		(if source { from } else { to }).ok_or_else(|| anyhow!("unknown type {name}"))
	}

	fn operation(&self, op: &'static Operation, args: &[Value], env: &Env) -> Result<Expr> {
		let env = env.part();
		let args = args
			.iter()
			.map(|v| self.expr(v, &env))
			.collect::<Result<Vec<_>>>()?;
		Ok(match op.call(&self.elab(), None, &args)? {
			Some(e) => e,
			None => {
				let f = mir::Callee {
					library: None,
					name: Ident::new(op.name()),
				};
				Expr::Call(f, args, TypeId::default())
			}
		})
	}

	fn whole(&self, env: &Env) -> Expr {
		let src = self.g.resolve(self.place.src);
		match self.place.owner {
			Some(_) if !env.inner => call(RULE, "owned", vec![], src),
			_ => Expr::Var(Ident::new("_0"), src),
		}
	}

	fn matched(
		&self,
		item: &Item,
		env: &Env,
		result: &dyn Fn(&Value, &Env) -> Result<Expr>,
	) -> Result<Expr> {
		let (scrutinee, arms) = arms(item)?;
		if let Some((state, key)) = self.keyed(&scrutinee) {
			return self.entries(state, key, &arms, env, result);
		}
		let scrutinee = self
			.expr(&scrutinee, &env.part())
			.and_then(|e| self.elab().elaborate(e))
			.context("match scrutinee")?;
		let ty = scrutinee
			.ty()
			.ok_or_else(|| anyhow!("match scrutinee has no type"))?;
		let option = self.g.elab.resolve(ty);
		if kind_of(self.g.types, option) != Some("option") {
			return self.arms(scrutinee, ty, &arms, env, result);
		}
		let element = self
			.g
			.element(option)
			.ok_or_else(|| anyhow!("option without a value"))?;
		let none = |p: &Pattern| {
			matches!(p, Pattern::Const(pds2_core::hir::Value::UnionDescriminator(n)) if n.as_str() == "none")
		};
		let missing = arms
			.iter()
			.find(|(p, _)| none(p) || matches!(p, Pattern::Wildcard))
			.ok_or_else(|| anyhow!("match on an option needs a `none` or `_` arm"))?;
		let some: Vec<_> = arms.iter().filter(|(p, _)| !none(p)).cloned().collect();
		ensure!(!some.is_empty(), "match on an option needs an arm for its value");
		let name = self.local("some");
		let found = self.arms(self.read(&name, element), element, &some, env, result)?;
		let bound = Expr::Pattern(mir::Pattern::Bind(name, element));
		Ok(rule("option", vec![scrutinee, bound, found, result(&missing.1, env)?]))
	}

	fn keyed<'v>(&self, v: &'v Value) -> Option<(&'v str, &'v Value)> {
		let Value::Item(item) = v else {
			return None;
		};
		let name = item.head_name()?;
		let known = self.g.data.states.iter().any(|s| s.name == name && s.key.is_some());
		match called(v, name)? {
			[key] if known => Some((name, key)),
			_ => None,
		}
	}

	fn entries(
		&self,
		state: &str,
		key: &Value,
		arms: &[(Pattern, Value)],
		env: &Env,
		result: &dyn Fn(&Value, &Env) -> Result<Expr>,
	) -> Result<Expr> {
		let key = self.elab().elaborate(self.expr(key, &env.part())?)?;
		let mut out = vec![Expr::Const(mir::Value::String(state.to_owned())), key];
		let mut other = None;
		for (pattern, value) in arms {
			let value = result(value, env)?;
			match pattern {
				Pattern::Wildcard => other = Some(value),
				Pattern::Const(pds2_core::hir::Value::UnionDescriminator(name)) => {
					ensure!(self.g.entry_names.contains(name.as_str()), "no version has an entity {name}");
					out.push(Expr::Const(mir::Value::String(name.as_str().to_owned())));
					out.push(value);
				}
				_ => bail!("a match on a state takes names of entries and `_`"),
			}
		}
		out.push(other.ok_or_else(|| anyhow!("a match on a state needs a `_` arm"))?);
		Ok(rule("entries", out))
	}

	fn entries_as(&self, args: &[Expr], to: Option<TypeId>) -> Result<Expr> {
		let elab = self.elab();
		let (given, other) = args[2..].split_at(args.len() - 3);
		let values = given.iter().skip(1).step_by(2).chain(other);
		let coerced = |ty: Option<TypeId>| {
			values
				.clone()
				.map(|e| match ty {
					Some(ty) => elab.coerce(e.clone(), ty),
					None => elab.elaborate(e.clone()),
				})
				.collect::<Result<Vec<_>>>()
		};
		let ty = match to {
			Some(ty) => ty,
			None => coerced(None)?
				.iter()
				.find_map(Expr::ty)
				.ok_or_else(|| anyhow!("match expression has no result type"))?,
		};
		let mut out = args[..2].to_vec();
		let mut names = given.iter().step_by(2);
		for value in coerced(Some(ty))? {
			out.extend(names.next().cloned());
			out.push(value);
		}
		Ok(call(RULE, "entries", out, ty))
	}

	fn arms(
		&self,
		scrutinee: Expr,
		ty: TypeId,
		arms: &[(Pattern, Value)],
		env: &Env,
		result: &dyn Fn(&Value, &Env) -> Result<Expr>,
	) -> Result<Expr> {
		let elab = &self.g.elab;
		let arms = arms
			.iter()
			.map(|(pat, rhs)| {
				let pat = mir::Pattern::from_hir(pat);
				let mut env = env.clone();
				let bound = elab.elaborate_pattern(pat.clone(), ty)?.1;
				env.locals.extend(bound);
				Ok((pat, result(rhs, &env)?))
			})
			.collect::<Result<Vec<_>>>()?;
		let has = |p: fn(&mir::Pattern) -> bool| arms.iter().any(|(pat, _)| p(pat));
		ensure!(
			elab.is_variant_type(ty)
				|| has(|p| matches!(p, mir::Pattern::Wildcard | mir::Pattern::Bind(..)))
				|| has(|p| matches!(p, mir::Pattern::Const(mir::Value::Bool(true))))
					&& has(|p| matches!(p, mir::Pattern::Const(mir::Value::Bool(false)))),
			"match needs a `_` arm for the values it doesn't list"
		);
		Ok(Expr::Match {
			scrutinee: Box::new(scrutinee),
			arms,
			ty: TypeId::default(),
		})
	}

	fn each(&self, item: &Item, env: &Env) -> Result<Vec<Expr>> {
		let list: Value = item.args.arg(0, "list")?;
		let (_, arms) = arms(item)?;
		let list = self.elab().elaborate(self.expr(&list, &env.part())?)?;
		let ty = list.ty().ok_or_else(|| anyhow!("the list has no type"))?;
		let from = self
			.g
			.element(self.g.elab.resolve(ty))
			.ok_or_else(|| anyhow!("`for` needs a list, got {}", full_name(self.g.types, ty)))?;
		let name = self.local("item");
		let inner = Env {
			item: true,
			..env.part()
		};
		let value = self.arms(self.read(&name, from), from, &arms, &inner, &|v, env| self.expr(v, env))?;
		let bound = Expr::Pattern(mir::Pattern::Bind(name, from));
		Ok(vec![list, bound, value])
	}

	fn entry(&self, v: &Value, ty: TypeId, env: &Env) -> Result<Expr> {
		if let Some(item) = block(v, "match") {
			return self.matched(item, env, &|v, env| self.entry(v, ty, env));
		}
		if let Some([registry, id]) = called(v, "entry") {
			let registry = crate::registries::entry_name(registry)?;
			ensure!(
				LISTS.contains(&registry.as_str()),
				"`entry` takes one of the registries {} and an id",
				LISTS.join(", ")
			);
			let id = Expr::Cast(Box::new(self.expr(id, &env.part())?), ty);
			let id = self.elab().elaborate(id)?;
			return Ok(call(RULE, "entry", vec![Expr::Const(mir::Value::String(registry)), id], ty));
		}
		let name = crate::registries::entry_name(v)?;
		ensure!(
			self.g.entry_names.contains(&name),
			"no version has an entity {name}"
		);
		for version in self.g.observed_in.borrow().iter() {
			ensure!(
				self.g.entry_names.known(*version).contains(&name),
				"version {} has no entity {name}",
				self.g.data.versions[*version].name
			);
		}
		Ok(call(RULE, "named", vec![Expr::Const(mir::Value::String(name))], ty))
	}

	fn custom(&self, name: &Value, value: Expr) -> Result<Vec<Expr>> {
		let name = word(name).ok_or_else(|| anyhow!("`custom` needs a name"))?;
		Ok(vec![Expr::Const(mir::Value::String(name.to_owned())), value])
	}

	fn field(&self, path: &[FieldRefSegment], env: &Env) -> Result<Expr> {
		let types = self.g.types;
		let mut path = path;
		let mut cur = self.g.resolve(self.place.src);
		let mut items = Vec::new();
		if let [seg @ FieldRefSegment::Arg(name), rest @ ..] = path {
			let ty = *env
				.locals
				.get(name)
				.ok_or_else(|| anyhow!("`${name}` is not bound by a `match` arm"))?;
			items.push(FieldItem {
				from: Cell::new(cur),
				segment: seg.clone(),
				to: Cell::new(ty),
				local: Cell::new(true),
			});
			cur = self.g.resolve(ty);
			path = rest;
		}
		let (path, tag) = match path {
			[path @ .., FieldRefSegment::Arg(name)] if name.as_str() == "tag" => (path, true),
			_ => (path, false),
		};
		for seg in path {
			let FieldRefSegment::Down { to, .. } = seg else {
				bail!("rule expressions can only read stored fields");
			};
			let fields = stored_fields(types, cur)
				.ok_or_else(|| anyhow!("{} has no fields", full_name(types, cur)))?;
			let (_, ty) = fields
				.iter()
				.find(|(n, _)| n == to.as_str())
				.ok_or_else(|| anyhow!("{} has no field {to:?}", full_name(types, cur)))?;
			items.push(FieldItem {
				from: Cell::new(cur),
				segment: seg.clone(),
				to: Cell::new(*ty),
				local: Cell::new(false),
			});
			cur = self.g.resolve(*ty);
		}
		let field = Expr::Field(mir::Field(items));
		if !tag {
			return Ok(field);
		}
		let view = super::native(types, cur).and_then(union::view);
		let ty = view.filter(|v| matches!(v.tag, union::TagView::Inline(_))).map(|v| v.tag_type);
		let ty = ty.ok_or_else(|| anyhow!("{} has no tag of its own", full_name(types, cur)))?;
		Ok(call(RULE, "tag", vec![field], ty))
	}

	fn expr(&self, v: &Value, env: &Env) -> Result<Expr> {
		if let Some(item) = block(v, "match") {
			return self.matched(item, env, &|v, env| self.expr(v, env));
		}
		if let Some(item) = block(v, "for") {
			return Ok(rule("for", self.each(item, env)?));
		}
		match called(v, "converted") {
			Some([value]) => return self.converted(value, missing(v)?, env),
			Some(_) => bail!("`converted` takes one value"),
			None => {}
		}
		if let Some([name]) = called(v, "custom") {
			return Ok(rule("custom", self.custom(name, self.whole(&env.part()))?));
		}
		for name in ["tagged", functions::RESTORED] {
			if let Some([value]) = called(v, name) {
				let value = self.elab().elaborate(self.expr(value, &env.part())?)?;
				return Ok(rule(name, vec![value]));
			}
		}
		if let Value::Item(item) = v
			&& item.block.is_empty()
			&& let args @ [_, ..] = item.args.positional()
			&& let Some(op) = item.head_name().and_then(Operation::named)
		{
			return self.operation(op, args, env);
		}
		let nested = env.part();
		let nested = &nested;
		Ok(match v {
			Value::Int(n) => Expr::Const(mir::Value::Signed(*n)),
			Value::Float(f) => Expr::Const(mir::Value::Float(f.0)),
			Value::String { string, .. } => Expr::Const(mir::Value::String(string.clone())),
			Value::Bytes(b) => Expr::Const(mir::Value::Bytes(b.clone())),
			Value::Concat(items) => self.operation(&Operation::Concat, items, env)?,
			Value::Binary(op, a, b) if op.is_comparison() => Expr::Compare(
				*op,
				Box::new(self.expr(a, nested)?),
				Box::new(self.expr(b, nested)?),
				TypeId::default(),
			),
			Value::Binary(op, a, b) => Expr::Binary(
				*op,
				Box::new(self.expr(a, nested)?),
				Box::new(self.expr(b, nested)?),
			),
			Value::FieldRef(r) => {
				ensure!(
					r.up == 0,
					"rule expressions read the converted value with `./field`"
				);
				self.field(&r.path.0, env)?
			}
			Value::List(items) => Expr::List(
				items
					.iter()
					.map(|i| self.expr(i, nested))
					.collect::<Result<_>>()?,
			),
			Value::Record(fields) => Expr::Record(
				fields
					.iter()
					.map(|(n, v)| Ok((n.clone(), self.expr(v, nested)?)))
					.collect::<Result<_>>()?,
			),
			Value::Item(item) if item.args.positional().is_empty() && !item.args.is_empty() => {
				Expr::Record(
					item.args
						.named_values()
						.map(|(n, v)| Ok((n.clone(), self.expr(v, nested)?)))
						.collect::<Result<_>>()?,
				)
			}
			Value::Item(item) if item.args.positional().len() == 1 => {
				let ty = self.ty(&item.name.readable_name(), env.source)?;
				Expr::Cast(Box::new(self.expr(&item.args.positional()[0], nested)?), ty)
			}
			Value::Item(item) if item.args.is_empty() => match item.name.item.as_str() {
				"true" => Expr::Const(mir::Value::Bool(true)),
				"false" => Expr::Const(mir::Value::Bool(false)),
				"self" => self.whole(nested),
				"drop" if env.item => rule("skip", vec![]),
				"drop" | "unsupported" => rule(item.name.item.as_str(), vec![]),
				"default" if self.place.arm.is_some_and(|a| a.default.is_some()) => {
					rule("default", vec![])
				}
				_ => Expr::Const(mir::Value::UnionDescriminator(item.name.item.clone())),
			},
			v => bail!("unsupported rule expression {v:?}"),
		})
	}

	fn tagged(&self, tag: &Expr, to: TypeId) -> Result<Expr> {
		let view = super::native(self.g.types, self.g.elab.resolve(to))
			.and_then(union::view)
			.ok_or_else(|| anyhow!("`tagged` makes a union, not {}", full_name(self.g.types, to)))?;
		let empty = |t: TypeId| self.g.types.is_void(self.g.elab.resolve(t));
		let mut arms = Vec::new();
		for (tag, name, ty) in &view.arms {
			let ArmMatch::Const(tag) = tag else {
				bail!("`tagged` needs plain tags");
			};
			let value = match empty(ty.target) {
				true => Expr::Const(mir::Value::UnionDescriminator((*name).clone())),
				false => rule("drop", vec![]),
			};
			arms.push((mir::Pattern::Const(tag.clone()), value));
		}
		let ty = tag.ty().ok_or_else(|| anyhow!("`tagged` needs a typed number"))?;
		let other = self.local("tag");
		let rest = match view.default {
			Some((name, ty)) if empty(ty.target) => {
				Expr::Record(vec![(name.clone(), self.read(&other, tag.ty().unwrap_or_default()))])
			}
			_ => rule("drop", vec![]),
		};
		arms.push((mir::Pattern::Bind(other, ty), rest));
		self.elab().coerce(
			Expr::Match {
				scrutinee: Box::new(tag.clone()),
				arms,
				ty: TypeId::default(),
			},
			to,
		)
	}

	fn converted(&self, value: &Value, missing: Option<&Value>, env: &Env) -> Result<Expr> {
		let source = Env {
			source: true,
			..env.clone()
		};
		if let Value::Item(item) = value
			&& item.block.is_empty()
			&& let [inner] = item.args.positional()
			&& let Some(from) = self.g.type_named(&item.name.readable_name(), self.version(true))
			&& let Some(to) = self.g.type_named(&item.name.readable_name(), self.version(false))
		{
			let e = Expr::Cast(Box::new(self.expr(inner, &source.part())?), from);
			let e = self.elab().elaborate(e)?;
			let place = self.place;
			let rules = missing.and_then(|_| self.g.dropping(place.step, place.dir, to));
			let missing = match missing {
				Some(v) => Some(self.elab().coerce(self.expr(v, env)?, to)?),
				None => env.item.then(|| call(RULE, "skip", vec![], to)),
			};
			let e = self.conversion(e, from, to, rules.as_ref(), missing);
			return Ok(rule(functions::RESTORED, vec![e]));
		}
		let given = match word(value) {
			Some("self") => self.whole(&source),
			_ => self.expr(value, &source)?,
		};
		let missing = missing.map(|v| self.expr(v, &env.part())).transpose()?;
		let name = match missing {
			None if env.item => "converted_or_skip",
			_ => "converted",
		};
		Ok(rule(name, [given].into_iter().chain(missing).collect()))
	}

	fn conversion(
		&self,
		value: Expr,
		from: TypeId,
		to: TypeId,
		rules: Option<&Rules>,
		missing: Option<Expr>,
	) -> Expr {
		let place = self.place;
		let conv = self
			.g
			.convert(place.step, place.dir, from, to, rules, false, place.at);
		match conv {
			Conv::Identity => call(RULE, "same", vec![value], to),
			Conv::Call(f) => call(CONVERT, &f, [value].into_iter().chain(missing).collect(), to),
		}
	}

	fn converted_as(&self, args: &[Expr], skip: bool, to: TypeId) -> Result<Expr> {
		let e = self.elab().elaborate(args[0].clone())?;
		let from = e
			.ty()
			.ok_or_else(|| anyhow!("the converted value has no type"))?;
		let rules = self.nested(&e);
		let missing = |default: Option<Expr>| match args.get(1).cloned().or(default) {
			Some(e) => self.elab().coerce(e, to).map(Some),
			None => Ok(None),
		};
		if self.is_option(to) && !self.is_option(from) {
			let element = self
				.g
				.element(self.g.elab.resolve(to))
				.ok_or_else(|| anyhow!("option without a value"))?;
			let e = self.conversion(e, from, element, rules, None);
			let none = Expr::Const(mir::Value::UnionDescriminator(Ident::new("none")));
			let missing = missing(Some(none))?;
			let same = called_rule(&e) == Some("same");
			let Expr::Call(f, mut args, _) = e else {
				unreachable!("built by conversion");
			};
			if !same {
				args.extend(missing);
			}
			return Ok(Expr::Call(f, args, to));
		}
		let missing = missing(skip.then(|| rule("skip", vec![])))?;
		Ok(self.conversion(e, from, to, rules, missing))
	}

	fn is_option(&self, id: TypeId) -> bool {
		kind_of(self.g.types, self.g.elab.resolve(id)) == Some("option")
	}

	fn nested(&self, value: &Expr) -> Option<&Rules> {
		match value {
			Expr::Var(..) => self.place.rules,
			e if called_rule(e) == Some("owned") => self.place.rules,
			Expr::Field(f) => match f.0.as_slice() {
				[FieldItem {
					segment: FieldRefSegment::Down { to, .. },
					..
				}] if self.place.arm.is_none() => {
					self.place.rules.and_then(|r| r.updated.get(to.as_str()))
				}
				_ => None,
			},
			_ => None,
		}
	}

	fn packet(&self, value: Expr, wrap: bool) -> Result<Expr> {
		let arm = self.arm()?;
		match (&arm.payload, wrap) {
			(Some((ty, ..)), true) => {
				Ok(call(RULE, "arm", vec![self.elab().coerce(value, *ty)?], arm.to))
			}
			_ => self.elab().coerce(value, arm.to),
		}
	}

	fn arm(&self) -> Result<&Arm> {
		self.place
			.arm
			.ok_or_else(|| anyhow!("only a packet can become several packets"))
	}

	fn packets(&self, v: &Value, env: &Env) -> Result<Expr> {
		let arm = self.arm()?;
		if word(v) == Some("drop") {
			return Ok(call(RULE, "drop", vec![], arm.to));
		}
		if let Some([name]) = called(v, "custom") {
			return Ok(call(RULE, "custom", self.custom(name, self.whole(env))?, arm.to));
		}
		if let Some(item) = block(v, "match") {
			let e = self.matched(item, env, &|v, env| self.packets(v, env))?;
			return self.elab().coerce(e, arm.to);
		}
		let items = match v {
			Value::List(items) => items
				.iter()
				.map(|item| self.sent(item, &env.part()))
				.collect::<Result<_>>()?,
			_ => {
				let payload = arm.payload.as_ref().map(|(ty, _, _)| *ty);
				let own = !self.g.names_packet(v, arm.to, payload);
				vec![self.packet(self.expr(v, env)?, own)?]
			}
		};
		Ok(call(RULE, "packets", items, arm.to))
	}

	fn sent(&self, item: &Value, env: &Env) -> Result<Expr> {
		let to = self.arm()?.to;
		if let Some(each) = block(item, "for") {
			return self.each_as(&self.each(each, env)?, to, to);
		}
		if let Some([name]) = called(item, "custom") {
			return Ok(call(RULE, "custom", self.custom(name, self.whole(env))?, to));
		}
		let inner = Env {
			item: block(item, "match").is_some(),
			..env.clone()
		};
		let whole = called(item, "converted").is_some_and(|a| word(&a[0]) == Some("self"));
		self.packet(self.expr(item, &inner)?, whole)
	}

	fn each_as(&self, args: &[Expr], element: TypeId, ty: TypeId) -> Result<Expr> {
		let [list, bound, value] = args else {
			unreachable!("built by each");
		};
		let value = self.elab().coerce(value.clone(), element)?;
		Ok(call(RULE, "for", vec![list.clone(), bound.clone(), value], ty))
	}

	fn option(&self, args: &[Expr], to: Option<TypeId>) -> Result<Expr> {
		let [scrutinee, bound, found, missing] = args else {
			unreachable!("built by matched");
		};
		let elab = self.elab();
		let coerced = |e: &Expr, to: Option<TypeId>| match to {
			Some(ty) => elab.coerce(e.clone(), ty),
			None => elab.elaborate(e.clone()),
		};
		let found = coerced(found, to)?;
		let missing = coerced(missing, to.or(found.ty()))?;
		let ty = to
			.or(found.ty())
			.or(missing.ty())
			.ok_or_else(|| anyhow!("match expression has no result type"))?;
		Ok(call(RULE, "option", vec![scrutinee.clone(), bound.clone(), found, missing], ty))
	}

	fn generated(&self, f: &mir::Callee, args: &[Expr], ty: TypeId) -> Result<rust::Tokens> {
		let name = f.name.as_str();
		if f.library.as_ref().is_some_and(|l| l.as_str() == CONVERT) {
			let value = self.lower(&args[0])?;
			let Some(missing) = args.get(1) else {
				return Ok(quote!($name($value, cx)?));
			};
			let missing = self.lower(missing)?;
			if self.fills(&args[0], ty) {
				return Ok(quote! {
					match $name($value, cx) {
						Ok(v) => $(self.filled(ty, quote!(v))),
						Err($(dropped())) => $missing,
						Err(e) => return Err(e),
					}
				});
			}
			return Ok(quote! {
				match $name($value, cx) {
					Err($(dropped())) => $missing,
					r => r?,
				}
			});
		}
		Ok(match (name, args) {
			("drop", _) if self.place.root => quote!(return Ok(vec![])),
			("drop", _) => quote!(return Err($(dropped()))),
			("skip", _) => quote!(break $("'item")),
			("unsupported", _) => self.g.unsupported(self.place.at),
			("entries", [Expr::Const(mir::Value::String(state)), key, given @ .., other]) => {
				let [version, _] = self.g.versions(self.place.step, self.place.dir);
				let mut arms: Vec<(rust::Tokens, Vec<rust::Tokens>)> = Vec::new();
				for pair in given.chunks(2) {
					let [Expr::Const(mir::Value::String(name)), value] = pair else {
						unreachable!("built by entries_as");
					};
					let value = self.lower(value)?;
					let pattern = quote!(Some(EntityTypeName::$(variant(name))));
					match arms.last_mut().filter(|(v, _)| layout::text(v) == layout::text(&value)) {
						Some((_, patterns)) => patterns.push(pattern),
						None => arms.push((value, vec![pattern])),
					}
				}
				let mut arms: Vec<rust::Tokens> = arms
					.into_iter()
					.map(|(value, patterns)| layout::arm(layout::binary(patterns, "|", 0, quote!()), vec![], value, 2))
					.collect();
				arms.push(layout::arm(quote!(_), vec![], self.lower(other)?, 2));
				quote! {
					match cx.known.$state.get($(self.lower(key)?) as i32, $version) $(layout::block(arms))
				}
			}
			("tag", [value]) => {
				let of = self.g.elab.resolve(value.ty().expect("it is a field"));
				let read = self.g.names.item(of, "virtual_tag");
				quote!($read($(self.lower_ref(value)?)))
			}
			("named", [Expr::Const(mir::Value::String(name))]) => quote!(EntityTypeName::$(variant(name)) as i32),
			("entry", [Expr::Const(mir::Value::String(registry)), id]) => {
				quote!(entry(cx, version, $(quoted(registry)), $(self.lower(id)?) as i32))
			}
			("owned", _) => self.place.owner.clone().expect("checked where it was read"),
			("default", _) => {
				let arm = self.place.arm.expect("checked where it was read");
				arm.default.clone().expect("checked where it was read")
			}
			("same", [value]) if self.fills(value, ty) => self.filled(ty, self.lower(value)?),
			("same", [value]) => self.lower(value)?,
			("custom", [Expr::Const(mir::Value::String(f)), value]) => {
				let value = match self.place.arm {
					Some(_) => self.lower(value)?,
					None => self.lower_ref(value)?,
				};
				quote!($(self.g.custom(f))($value, cx)?)
			}
			("arm", [value]) => {
				let (to, ctor, boxed) = self.arm()?.payload.as_ref().expect("checked where it was built");
				if self.g.types.is_void(self.g.elab.resolve(*to)) {
					return Ok(ctor.clone());
				}
				let value = self.lower(value)?;
				let value = match boxed {
					true => quote!(Box::new($value)),
					false => value,
				};
				layout::call(ctor.clone(), vec![value])
			}
			("option", [scrutinee, Expr::Pattern(mir::Pattern::Bind(name, _)), found, missing]) => {
				let option = self.g.elab.resolve(scrutinee.ty().expect("elaborated"));
				let local = bind_local(name);
				let boxed = self.g.names.boxed(option, &Ident::new(VALUE));
				quote! {
					match $(self.lower_ref(scrutinee)?) {
						None => $(self.lower(missing)?),
						Some($(&local)) => {
							$(if boxed => let $(&local) = &**$(&local);)
							$(self.lower(found)?)
						}
					}
				}
			}
			("for", [list, Expr::Pattern(mir::Pattern::Bind(name, _)), value]) => quote! {
				{
					let mut items = Vec::new();
					$(self.looped(list, name, value)?)
					items
				}
			},
			("packets", items) => {
				let sends = |e: &Expr| {
					matches!(e, Expr::Match { .. })
						|| matches!(called_rule(e), Some("for" | "custom" | "option"))
				};
				if !items.iter().any(sends) {
					let items = items.iter().map(|e| self.lower(e)).collect::<Result<_>>()?;
					return Ok(layout::array("vec![", items));
				}
				let pushes = items
					.iter()
					.map(|e| match e {
						Expr::Call(_, args, _) if called_rule(e) == Some("for") => match args.as_slice() {
							[list, Expr::Pattern(mir::Pattern::Bind(name, _)), value] => {
								self.looped(list, name, value)
							}
							_ => unreachable!("built by each"),
						},
						Expr::Call(_, args, _) if called_rule(e) == Some("custom") => {
							let [Expr::Const(mir::Value::String(f)), value] = args.as_slice() else {
								unreachable!("built by custom");
							};
							let value = self.lower_ref(value)?;
							Ok(quote!(items.extend($(self.g.custom(f))($value, cx)?);))
						}
						e => Ok(pushed(e, self.lower(e)?)),
					})
					.collect::<Result<Vec<_>>>()?;
				quote! {
					{
						let mut items = Vec::new();
						$(for p in pushes join($['\r']) => $p)
						items
					}
				}
			}
			_ => bail!("{f} was not evaluated"),
		})
	}

	fn fills(&self, value: &Expr, to: TypeId) -> bool {
		self.is_option(to) && !value.ty().is_some_and(|ty| self.is_option(ty))
	}

	fn filled(&self, option: TypeId, value: rust::Tokens) -> rust::Tokens {
		match self.g.names.boxed(self.g.elab.resolve(option), &Ident::new(VALUE)) {
			true => quote!(Some(Box::new($value))),
			false => quote!(Some($value)),
		}
	}

	fn looped(&self, list: &Expr, name: &Ident, value: &Expr) -> Result<rust::Tokens> {
		let code = self.lower(value)?;
		Ok(quote! {
			for $(bind_local(name)) in $(self.lower_ref(list)?) {
				$(pushed(value, code))
			}
		})
	}
}

impl LocalCalls for Rule<'_, '_> {
	fn call(&self, name: &str, ty: Option<TypeId>, args: &[Expr]) -> Result<Option<Expr>> {
		if name == "entries" {
			return self.entries_as(args, ty).map(Some);
		}
		if name == "option" {
			return self.option(args, ty).map(Some);
		}
		if name == functions::RESTORED {
			let value = &args[0];
			let own = value.ty().expect("elaborated");
			let kind = |id: TypeId| (self.g.elab.resolve(id), self.g.types.nominal(id));
			let number = |id: TypeId| {
				scalar_of(self.g.types, self.g.elab.resolve(id)).is_some_and(|s| s.is_number())
			};
			return Ok(Some(match ty {
				Some(ty) if kind(own) != kind(ty) && number(ty) => {
					self.elab().elaborate(Expr::Cast(Box::new(value.clone()), ty))?
				}
				_ => value.clone(),
			}));
		}
		let Some(ty) = ty else {
			return Ok(None);
		};
		match name {
			"converted" => return self.converted_as(args, false, ty).map(Some),
			"converted_or_skip" => return self.converted_as(args, true, ty).map(Some),
			"tagged" => return self.tagged(&args[0], ty).map(Some),
			"for" => {
				let element = self.g.element(self.g.elab.resolve(ty)).ok_or_else(|| {
					anyhow!("`for` makes a list, not {}", full_name(self.g.types, ty))
				})?;
				return self.each_as(args, element, ty).map(Some);
			}
			"default" => {
				let arm = self.place.arm.expect("checked where it was read");
				ensure!(
					self.g.elab.resolve(ty) == self.g.elab.resolve(arm.to),
					"`default` is only a result for a whole arm"
				);
			}
			"custom" if self.place.arm.is_some() => {
				bail!("`custom` makes whole packets, not a part of one")
			}
			_ => {}
		}
		Ok(Some(call(RULE, name, args.to_vec(), ty)))
	}
}
