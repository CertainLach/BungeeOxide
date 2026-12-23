use std::cell::{Cell, RefCell};
use std::collections::BTreeMap;

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use genco::lang::rust;
use genco::prelude::*;
use pds2_core::ast::{FieldRefSegment, Ident, Item, ItemArgs, Value};
use pds2_core::generator::common::{bind_local, scalar_of};
use pds2_core::generator::layout;
use pds2_core::hir::{Pattern, TypeId, match_arms};
use pds2_core::mir::{self, Expr, FieldItem, RustExpr};
use pds2_core::specializer::expr::Elaborator;
use pds2_core::specializer::{Function, Scalar, VALUE};

use pds2_specializer_protodef::union::{self, ArmMatch};

use super::super::functions;
use super::super::rules::{Action, Rules};
use super::{Conv, Dir, Gen, Step, full_name, kind_of, stored_fields};

const RULE: &str = "rule";
const BUILT_IN: &[&str] = &[
	"converted", "custom", "floor", "ceil", "round", "sqrt", "abs", "min", "max", "clamp", "strip",
	"size", "tagged",
	functions::RESTORED,
];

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

#[derive(Clone)]
enum Part {
	Converted(Value, Option<Value>),
	Drop,
	Default,
	Unsupported,
	Custom(String),
	Restored(Expr),
	Text(rust::Tokens, Vec<Ident>),
	Size(Expr),
	Tagged(Expr),
	Each(Value, Item),
	Option(Expr, Item),
	Packets(Value),
}

struct Rule<'r, 'g> {
	g: &'r Gen<'g>,
	place: &'r Place<'r>,
	parts: RefCell<Vec<(Part, Env)>>,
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

fn pushed(value: rust::Tokens) -> rust::Tokens {
	match layout::text(&value).contains("break 'item") {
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
		self.ruled(place, |rule| rule.packets(v, &Env::default()).map(|(code, _)| code))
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
		several(v) && !(matches!(v, Value::List(_)) && payload.is_some_and(list))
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
			parts: RefCell::default(),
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

	fn child(&self, ty: TypeId, name: &str) -> Option<TypeId> {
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
		self.g.names.lower(&self.elab().coerce(self.expr(v, env)?, to)?)
	}

	fn part(&self, part: Part, env: &Env) -> Expr {
		let mut parts = self.parts.borrow_mut();
		parts.push((part, env.clone()));
		self.call(parts.len() as i128 - 1)
	}

	fn call(&self, n: i128) -> Expr {
		Expr::Call(
			mir::Callee {
				library: None,
				name: Ident::new(RULE),
			},
			vec![Expr::Const(mir::Value::Signed(n))],
		)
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

	fn is_string(&self, id: TypeId) -> bool {
		self.g.is_text(id)
	}

	fn typed(&self, code: rust::Tokens, ty: TypeId, uses: Vec<Ident>) -> Expr {
		Expr::Rust(Box::new(RustExpr { code, ty, uses }))
	}

	fn uses(&self, e: &Expr) -> Vec<Ident> {
		let mut used = Vec::new();
		e.walk(&mut |e| match e {
			Expr::Field(f) => {
				if let Some(FieldItem {
					segment: FieldRefSegment::Arg(name),
					..
				}) = f.0.first()
				{
					used.push(name.clone());
				}
			}
			Expr::Rust(r) => used.extend(r.uses.iter().cloned()),
			_ => {}
		});
		used
	}

	fn function(&self, name: &str, args: &[Value], env: &Env) -> Result<Option<Expr>> {
		let env = env.part();
		let elab = self.elab();
		let typed = |v: &Value| {
			let e = elab.elaborate(self.expr(v, &env)?)?;
			let ty = e.ty().ok_or_else(|| anyhow!("{name}(...) needs a typed value"))?;
			Ok::<_, anyhow::Error>((e, ty))
		};
		let number = |ty: TypeId, float: bool| {
			let scalar = scalar_of(self.g.types, self.g.elab.resolve(ty));
			let fits = scalar.is_some_and(|s| match float {
				true => matches!(s, Scalar::F32 | Scalar::F64),
				false => s.is_number(),
			});
			ensure!(
				fits,
				"{name}(...) takes a {}, got {}",
				if float { "float" } else { "number" },
				full_name(self.g.types, ty)
			);
			Ok(())
		};
		let method = |e: &Expr, method: &str, rest: Vec<rust::Tokens>| {
			let this = self.g.names.lower(e)?;
			Ok::<_, anyhow::Error>(quote!(($this).$method($(for a in rest join (, ) => $a))))
		};
		Ok(Some(match (name, args) {
			("floor" | "ceil" | "round" | "sqrt", [x]) => {
				let (e, ty) = typed(x)?;
				number(ty, true)?;
				self.typed(method(&e, name, vec![])?, ty, self.uses(&e))
			}
			("abs", [x]) => {
				let (e, ty) = typed(x)?;
				number(ty, false)?;
				self.typed(method(&e, name, vec![])?, ty, self.uses(&e))
			}
			("min" | "max", [x, y]) => {
				let (e, ty) = typed(x)?;
				number(ty, false)?;
				let y = elab.coerce(self.expr(y, &env)?, ty)?;
				let uses = [self.uses(&e), self.uses(&y)].concat();
				self.typed(method(&e, name, vec![self.g.names.lower(&y)?])?, ty, uses)
			}
			("clamp", [x, lo, hi]) => {
				let (e, ty) = typed(x)?;
				number(ty, false)?;
				let lo = elab.coerce(self.expr(lo, &env)?, ty)?;
				let hi = elab.coerce(self.expr(hi, &env)?, ty)?;
				let bounds = vec![self.g.names.lower(&lo)?, self.g.names.lower(&hi)?];
				let uses = [self.uses(&e), self.uses(&lo), self.uses(&hi)].concat();
				self.typed(method(&e, name, bounds)?, ty, uses)
			}
			("size", [x]) => {
				let (e, ty) = typed(x)?;
				ensure!(
					self.g.element(self.g.elab.resolve(ty)).is_some() || self.is_string(ty),
					"size(...) takes a list or a text"
				);
				self.part(Part::Size(e), &env)
			}
			("tagged", [x]) => {
				let (e, _) = typed(x)?;
				self.part(Part::Tagged(e), &env)
			}
			("strip", [x, Value::String { string, .. }]) => {
				let (e, ty) = typed(x)?;
				ensure!(self.is_string(ty), "strip(...) takes a text");
				let text = self.g.names.lower_ref(&e)?;
				let links = vec![
					quote!(.strip_prefix($(quoted(string.as_str())))),
					quote!(.unwrap_or($(&text))),
					quote!(.to_owned()),
				];
				let code = layout::chain(quote!(($(&text))), links, quote!());
				self.typed(code, ty, self.uses(&e))
			}
			_ => return Ok(None),
		}))
	}

	fn concat(&self, items: &[Value], env: &Env) -> Result<Expr> {
		let env = env.part();
		let mut ty = None;
		let mut format = String::new();
		let mut args = Vec::new();
		let mut uses = Vec::new();
		for item in items {
			if let Value::String { string, .. } = item {
				format.push_str(&string.replace('{', "{{").replace('}', "}}"));
				continue;
			}
			let e = self.elab().elaborate(self.expr(item, &env)?)?;
			let own = e.ty().ok_or_else(|| anyhow!("`..` needs typed text"))?;
			let text = self.is_string(own);
			let whole = scalar_of(self.g.types, self.g.elab.resolve(own))
				.is_some_and(|s| s.is_number() && !matches!(s, Scalar::F32 | Scalar::F64));
			ensure!(
				text || whole,
				"`..` joins text and whole numbers, got {}",
				full_name(self.g.types, own)
			);
			if text {
				ty.get_or_insert(own);
			}
			format.push_str("{}");
			uses.extend(self.uses(&e));
			args.push(self.g.names.lower_ref(&e)?);
		}
		let code = quote!(format!($(quoted(format)), $(for a in args join (, ) => $a)));
		Ok(match ty {
			Some(ty) => self.typed(code, ty, uses),
			None => self.part(Part::Text(code, uses), &env),
		})
	}

	fn matched(&self, item: &Item, env: &Env) -> Result<Expr> {
		let (scrutinee, arms) = arms(item)?;
		let scrutinee = self
			.expr(&scrutinee, &env.part())
			.and_then(|e| self.elab().elaborate(e))
			.context("match scrutinee")?;
		let ty = scrutinee
			.ty()
			.ok_or_else(|| anyhow!("match scrutinee has no type"))?;
		if kind_of(self.g.types, self.g.elab.resolve(ty)) == Some("option") {
			return Ok(self.part(Part::Option(scrutinee, item.clone()), env));
		}
		self.arms(scrutinee, ty, &arms, env)
	}

	fn arms(
		&self,
		scrutinee: Expr,
		ty: TypeId,
		arms: &[(Pattern, Value)],
		env: &Env,
	) -> Result<Expr> {
		let elab = &self.g.elab;
		let arms = arms
			.iter()
			.map(|(pat, rhs)| {
				let pat = mir::Pattern::from_hir(pat);
				let mut env = env.clone();
				let bound = elab.elaborate_pattern(pat.clone(), ty)?.1;
				env.locals.extend(bound);
				Ok((pat, self.expr(rhs, &env)?))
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
		Ok(Expr::Field(mir::Field(items)))
	}

	fn expr(&self, v: &Value, env: &Env) -> Result<Expr> {
		if let Some(item) = block(v, "match") {
			return self.matched(item, env);
		}
		if let Some(item) = block(v, "for") {
			let list: Value = item.args.arg(0, "list")?;
			return Ok(self.part(Part::Each(list, item.clone()), env));
		}
		match called(v, "converted") {
			Some([value]) => return self.converted(value, missing(v)?, env),
			Some(_) => bail!("`converted` takes one value"),
			None => {}
		}
		if let Some([Value::Int(n)]) = called(v, RULE) {
			let part = &mut self.parts.borrow_mut()[*n as usize];
			part.1.locals.extend(env.locals.clone());
			return Ok(self.call(*n));
		}
		if let Some([name]) = called(v, "custom") {
			let name = word(name).ok_or_else(|| anyhow!("`custom` needs a name"))?;
			return Ok(self.part(Part::Custom(name.to_owned()), env));
		}
		if let Some([value]) = called(v, functions::RESTORED) {
			let value = self.elab().elaborate(self.expr(value, &env.part())?)?;
			return Ok(self.part(Part::Restored(value), env));
		}
		if let Value::Item(item) = v
			&& item.block.is_empty()
			&& let Some(name) = item.head_name()
			&& let args @ [_, ..] = item.args.positional()
			&& let Some(e) = self.function(name, args, env)?
		{
			return Ok(e);
		}
		let nested = env.part();
		let nested = &nested;
		Ok(match v {
			Value::Int(n) => Expr::Const(mir::Value::Signed(*n)),
			Value::Float(f) => Expr::Const(mir::Value::Float(f.0)),
			Value::String { string, .. } => Expr::Const(mir::Value::String(string.clone())),
			Value::Bytes(b) => Expr::Const(mir::Value::Bytes(b.clone())),
			Value::Concat(items) => self.concat(items, env)?,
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
				let value = self.expr(&item.args.positional()[0], nested)?;
				if let Some(flag) = self.flag(&value, ty)? {
					return Ok(flag);
				}
				Expr::Cast(Box::new(value), ty)
			}
			Value::Item(item) if item.args.is_empty() => match item.name.item.as_str() {
				"true" => Expr::Const(mir::Value::Bool(true)),
				"false" => Expr::Const(mir::Value::Bool(false)),
				"self" => Expr::Var(Ident::new("_0"), self.g.resolve(self.place.src)),
				"drop" => self.part(Part::Drop, env),
				"unsupported" => self.part(Part::Unsupported, env),
				"default" if self.place.arm.is_some_and(|a| a.default.is_some()) => {
					self.part(Part::Default, env)
				}
				_ => Expr::Const(mir::Value::UnionDescriminator(item.name.item.clone())),
			},
			v => bail!("unsupported rule expression {v:?}"),
		})
	}

	fn flag(&self, value: &Expr, ty: TypeId) -> Result<Option<Expr>> {
		let number = |id: TypeId| {
			scalar_of(self.g.types, self.g.elab.resolve(id))
				.is_some_and(|s| s.is_number() && !matches!(s, Scalar::F32 | Scalar::F64))
		};
		if !number(ty) || !matches!(value, Expr::Field(_)) {
			return Ok(None);
		}
		let e = self.elab().elaborate(value.clone())?;
		let from = e.ty().map(|t| self.g.elab.resolve(t));
		if from.and_then(|t| scalar_of(self.g.types, t)) != Some(Scalar::Bool) {
			return Ok(None);
		}
		let plain = self.g.elab.resolve(ty);
		let code = quote!($(self.g.names.ty(plain))::from($(self.g.names.lower(&e)?)));
		Ok(Some(self.typed(code, plain, self.uses(&e))))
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
				false => self.part(Part::Drop, &Env::default()),
			};
			arms.push((mir::Pattern::Const(tag.clone()), value));
		}
		let ty = tag.ty().ok_or_else(|| anyhow!("`tagged` needs a typed number"))?;
		let other = self.local("tag");
		let rest = match view.default {
			Some((name, ty)) if empty(ty.target) => {
				Expr::Record(vec![(name.clone(), self.read(&other, tag.ty().unwrap_or_default()))])
			}
			_ => self.part(Part::Drop, &Env::default()),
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
			..env.part()
		};
		if let Value::Item(item) = value
			&& item.block.is_empty()
			&& let [inner] = item.args.positional()
			&& let Some(from) = self.g.type_named(&item.name.readable_name(), self.version(true))
			&& let Some(to) = self.g.type_named(&item.name.readable_name(), self.version(false))
		{
			let e = Expr::Cast(Box::new(self.expr(inner, &source)?), from);
			let e = self.elab().elaborate(e)?;
			let value = self.g.names.lower(&e)?;
			let place = self.place;
			let rules = missing.and_then(|_| self.g.dropping(place.step, place.dir, to));
			let missing = missing
				.map(|v| self.lowered(v, to, &env.clone()))
				.transpose()?;
			let code = self.conversion(from, to, rules.as_ref(), value, missing, env)?;
			return Ok(self.part(Part::Restored(self.typed(code, to, self.uses(&e))), env));
		}
		Ok(self.part(Part::Converted(value.clone(), missing.cloned()), env))
	}

	fn conversion(
		&self,
		from: TypeId,
		to: TypeId,
		rules: Option<&Rules>,
		value: rust::Tokens,
		missing: Option<rust::Tokens>,
		env: &Env,
	) -> Result<rust::Tokens> {
		let place = self.place;
		let conv = self
			.g
			.convert(place.step, place.dir, from, to, rules, false, place.at);
		Ok(match conv {
			Conv::Identity => value,
			Conv::Call(f) if let Some(missing) = missing => quote! {
				match $f($value, cx) {
					Err($(dropped())) => $missing,
					r => r?,
				}
			},
			Conv::Call(f) if env.item => quote! {
				match $f($value, cx) {
					Err($(dropped())) => break $("'item"),
					r => r?,
				}
			},
			Conv::Call(f) => quote!($f($value, cx)?),
		})
	}

	fn owned(&self, v: &Value, e: &Expr, env: &Env) -> Result<rust::Tokens> {
		match &self.place.owner {
			Some(owner) if !env.inner && word(v) == Some("self") => Ok(owner.clone()),
			_ => self.g.names.lower(e),
		}
	}

	fn converted_as(
		&self,
		value: &Value,
		missing: Option<&Value>,
		to: TypeId,
		env: &Env,
	) -> Result<Expr> {
		let source = Env {
			source: true,
			..env.clone()
		};
		let e = self.elab().elaborate(self.expr(value, &source)?)?;
		let from = e
			.ty()
			.ok_or_else(|| anyhow!("the converted value has no type"))?;
		let option = |id: TypeId| kind_of(self.g.types, self.g.elab.resolve(id)) == Some("option");
		if option(to) && !option(from) {
			let element = self
				.g
				.element(self.g.elab.resolve(to))
				.ok_or_else(|| anyhow!("option without a value"))?;
			let rules = self.nested(value);
			let given = self.owned(value, &e, env)?;
			let place = self.place;
			let conv = self
				.g
				.convert(place.step, place.dir, from, element, rules, false, place.at);
			let missing = match missing {
				Some(v) => self.lowered(v, to, &env.part())?,
				None => quote!(None),
			};
			let boxed = self.g.names.boxed(self.g.elab.resolve(to), &Ident::new(VALUE));
			let some = |v: rust::Tokens| match boxed {
				true => quote!(Some(Box::new($v))),
				false => quote!(Some($v)),
			};
			let code = match conv {
				Conv::Identity => some(given),
				Conv::Call(f) => quote! {
					match $f($given, cx) {
						Ok(v) => $(some(quote!(v))),
						Err($(dropped())) => $missing,
						Err(e) => return Err(e),
					}
				},
			};
			return Ok(self.typed(code, to, self.uses(&e)));
		}
		let nested = self.nested(value);
		let missing = missing
			.map(|v| self.lowered(v, to, &env.part()))
			.transpose()?;
		let code =
			self.conversion(from, to, nested, self.owned(value, &e, env)?, missing, env)?;
		Ok(self.typed(code, to, self.uses(&e)))
	}

	fn nested(&self, value: &Value) -> Option<&Rules> {
		match value {
			_ if word(value) == Some("self") => self.place.rules,
			Value::FieldRef(r) => match r.path.0.as_slice() {
				[FieldRefSegment::Down { to, .. }] if self.place.arm.is_none() => {
					self.place.rules.and_then(|r| r.updated.get(to.as_str()))
				}
				_ => None,
			},
			_ => None,
		}
	}

	fn item(&self, scrutinee: rust::Tokens, name: &Ident, boxed: bool) -> rust::Tokens {
		let local = bind_local(name);
		match boxed {
			true => quote!(let $local = &**$scrutinee;),
			false => quote!(let $local = $scrutinee;),
		}
	}

	fn each(
		&self,
		list: &Value,
		item: &Item,
		to: TypeId,
		env: &Env,
		packets: bool,
	) -> Result<(rust::Tokens, Vec<Ident>)> {
		let (_, arms) = arms(item)?;
		let list = self.elab().elaborate(self.expr(list, &env.part())?)?;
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
		let value = self.arms(self.read(&name, from), from, &arms, &inner)?;
		let value = match packets {
			true => self.packet(value, false)?,
			false => self.elab().coerce(value, to)?,
		};
		let uses = [self.uses(&list), self.uses(&value)].concat();
		let (list, value) = (self.g.names.lower_ref(&list)?, self.g.names.lower(&value)?);
		let code = quote! {
			for $(bind_local(&name)) in $list {
				$(pushed(value))
			}
		};
		Ok((code, uses))
	}

	fn packet(&self, value: Expr, wrap: bool) -> Result<Expr> {
		let arm = self
			.place
			.arm
			.ok_or_else(|| anyhow!("only a packet can become several packets"))?;
		match (&arm.payload, wrap) {
			(Some((ty, ctor, boxed)), true) => {
				let value = self.elab().coerce(value, *ty)?;
				let uses = self.uses(&value);
				let code = match self.g.types.is_void(self.g.elab.resolve(*ty)) {
					true => ctor.clone(),
					false => {
						let value = self.g.names.lower(&value)?;
						let value = match boxed {
							true => quote!(Box::new($value)),
							false => value,
						};
						layout::call(ctor.clone(), vec![value])
					}
				};
				Ok(self.typed(code, arm.to, uses))
			}
			_ => self.elab().coerce(value, arm.to),
		}
	}

	fn packets(&self, v: &Value, env: &Env) -> Result<(rust::Tokens, Vec<Ident>)> {
		let arm = self
			.place
			.arm
			.ok_or_else(|| anyhow!("only a packet can become several packets"))?;
		if word(v) == Some("drop") {
			return Ok((quote!(return Ok(vec![])), vec![]));
		}
		if let Some([name]) = called(v, "custom") {
			let name = word(name).ok_or_else(|| anyhow!("`custom` needs a name"))?;
			let owned = self.owned(
				&Value::new_simple_item("self"),
				&Expr::Var(Ident::new("_0"), self.g.resolve(self.place.src)),
				env,
			)?;
			return Ok((quote!($(self.g.custom(name))($owned, cx)?), vec![]));
		}
		if let Some(item) = block(v, "match") {
			let mut item = item.clone();
			let results = item.block.statements.iter_mut().filter_map(|s| s.items.last_mut());
			for rhs in results {
				let mut parts = self.parts.borrow_mut();
				parts.push((Part::Packets(rhs.clone()), env.clone()));
				let n = parts.len() as i128 - 1;
				*rhs = Item::simple_builder(RULE)
					.argsb(ItemArgs::builder().arg(Value::Int(n)))
					.build()
					.into();
			}
			let e = self.elab().coerce(self.matched(&item, env)?, arm.to)?;
			let uses = self.uses(&e);
			return Ok((self.g.names.lower(&e)?, uses));
		}
		let items = match v {
			Value::List(items) => items.as_slice(),
			_ => {
				let payload = arm.payload.as_ref().map(|(ty, _, _)| *ty);
				let own = !self.g.names_packet(v, arm.to, payload);
				let e = self.packet(self.expr(v, env)?, own)?;
				let uses = self.uses(&e);
				return Ok((layout::array("vec![", vec![self.g.names.lower(&e)?]), uses));
			}
		};
		let mut uses = Vec::new();
		let mut pushes = Vec::new();
		let mut plain = Vec::new();
		for item in items {
			if let Some(each) = block(item, "for") {
				let list: Value = each.args.arg(0, "list")?;
				let (code, used) = self.each(&list, each, arm.to, env, true)?;
				uses.extend(used);
				pushes.push(code);
				plain.clear();
				continue;
			}
			if let Some([name]) = called(item, "custom") {
				let name = word(name).ok_or_else(|| anyhow!("`custom` needs a name"))?;
				let whole = Value::new_simple_item("self");
				let from = Expr::Var(Ident::new("_0"), self.g.resolve(self.place.src));
				let given = self.owned(&whole, &from, &env.part())?;
				pushes.push(quote!(items.extend($(self.g.custom(name))($given, cx)?);));
				plain.clear();
				continue;
			}
			let drops = block(item, "match").is_some();
			let inner = Env {
				item: drops,
				..env.part()
			};
			let whole = called(item, "converted").is_some_and(|a| word(&a[0]) == Some("self"));
			let e = self.packet(self.expr(item, &inner)?, whole)?;
			uses.extend(self.uses(&e));
			let code = self.g.names.lower(&e)?;
			plain.push(code.clone());
			pushes.push(pushed(code));
		}
		let simple = plain.len() == items.len()
			&& items.iter().all(|i| block(i, "match").is_none());
		let code = match simple {
			true => layout::array("vec![", plain),
			false => quote! {
				{
					let mut items = Vec::new();
					$(for p in pushes join($['\r']) => $p)
					items
				}
			},
		};
		Ok((code, uses))
	}

	fn option(
		&self,
		scrutinee: &Expr,
		item: &Item,
		to: Option<TypeId>,
		env: &Env,
	) -> Result<Expr> {
		let ty = scrutinee.ty().expect("elaborated");
		let option = self.g.elab.resolve(ty);
		let element = self
			.g
			.element(option)
			.ok_or_else(|| anyhow!("option without a value"))?;
		let (_, arms) = arms(item)?;
		let none = |p: &Pattern| {
			matches!(p, Pattern::Const(pds2_core::hir::Value::UnionDescriminator(n)) if n.as_str() == "none")
		};
		let missing = arms
			.iter()
			.find(|(p, _)| none(p) || matches!(p, Pattern::Wildcard))
			.ok_or_else(|| anyhow!("match on an option needs a `none` or `_` arm"))?;
		let some: Vec<_> = arms.iter().filter(|(p, _)| !none(p)).cloned().collect();
		let elab = self.elab();
		let coerced = |e: Expr, to: Option<TypeId>| match to {
			Some(ty) => elab.coerce(e, ty),
			None => elab.elaborate(e),
		};
		let name = self.local("some");
		let found = match some.as_slice() {
			[] => bail!("match on an option needs an arm for its value"),
			some => coerced(self.arms(self.read(&name, element), element, some, env)?, to)?,
		};
		let missing = coerced(self.expr(&missing.1, env)?, to.or(found.ty()))?;
		let result = to
			.or(found.ty())
			.or(missing.ty())
			.ok_or_else(|| anyhow!("match expression has no result type"))?;
		let uses = [self.uses(scrutinee), self.uses(&found), self.uses(&missing)].concat();
		let boxed = self.g.names.boxed(option, &Ident::new(VALUE));
		let names = &self.g.names;
		let local = bind_local(&name);
		let code = quote! {
			match $(names.lower_ref(scrutinee)?) {
				None => $(names.lower(&missing)?),
				Some($(&local)) => {
					$(if boxed => $(self.item(quote!($(&local)), &name, true)))
					$(names.lower(&found)?)
				}
			}
		};
		Ok(self.typed(code, result, uses))
	}
}

impl Function for Rule<'_, '_> {
	fn call(&self, _: &Elaborator, ty: Option<TypeId>, args: &[Expr]) -> Result<Option<Expr>> {
		let [Expr::Const(mir::Value::Signed(n))] = args else {
			bail!("unknown function {RULE}");
		};
		let (part, env) = self.parts.borrow()[*n as usize].clone();
		if let Part::Option(scrutinee, item) = &part {
			return self.option(scrutinee, item, ty, &env).map(Some);
		}
		if let Part::Restored(value) = &part {
			let own = value.ty().expect("typed");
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
		let code = match &part {
			Part::Option(..) | Part::Restored(..) => unreachable!("handled above"),
			Part::Converted(value, missing) => {
				return self.converted_as(value, missing.as_ref(), ty, &env).map(Some);
			}
			Part::Drop if env.item => quote!(break $("'item")),
			Part::Drop if self.place.root => quote!(return Ok(vec![])),
			Part::Drop => quote!(return Err($(dropped()))),
			Part::Default => {
				let arm = self.place.arm.expect("checked where it was read");
				ensure!(
					self.g.elab.resolve(ty) == self.g.elab.resolve(arm.to),
					"`default` is only a result for a whole arm"
				);
				arm.default.clone().expect("checked where it was read")
			}
			Part::Size(list) => {
				let plain = self.g.elab.resolve(ty);
				ensure!(
					scalar_of(self.g.types, plain).is_some_and(|s| s.is_number()),
					"size(...) is a number, not {}",
					full_name(self.g.types, ty)
				);
				let list_code = self.g.names.lower_ref(list)?;
				let code = quote!((($list_code).len() as $(self.g.names.ty(plain))));
				return Ok(Some(self.typed(code, ty, self.uses(list))));
			}
			Part::Tagged(tag) => return self.tagged(tag, ty).map(Some),
			Part::Text(code, uses) => {
				ensure!(
					self.is_string(ty),
					"`..` makes a text, not {}",
					full_name(self.g.types, ty)
				);
				return Ok(Some(self.typed(code.clone(), ty, uses.clone())));
			}
			Part::Unsupported => self.g.unsupported(self.place.at),
			Part::Custom(f) => {
				let f = self.g.custom(f);
				match self.place.arm {
					Some(_) => bail!("`custom` makes whole packets, not a part of one"),
					None => quote!($f(_0, cx)?),
				}
			}
			Part::Each(list, item) => {
				let to = self.g.element(self.g.elab.resolve(ty)).ok_or_else(|| {
					anyhow!("`for` makes a list, not {}", full_name(self.g.types, ty))
				})?;
				let (code, uses) = self.each(list, item, to, &env, false)?;
				let code = quote! {
					{
						let mut items = Vec::new();
						$code
						items
					}
				};
				return Ok(Some(self.typed(code, ty, uses)));
			}
			Part::Packets(value) => {
				let (code, uses) = self.packets(value, &env)?;
				return Ok(Some(self.typed(code, ty, uses)));
			}
		};
		Ok(Some(self.typed(code, ty, vec![])))
	}
}
