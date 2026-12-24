use std::collections::{BTreeMap, BTreeSet};

use genco::lang::rust;
use genco::prelude::*;
use pds2_core::ast::{Ident, Value};
use pds2_core::generator::layout;
use pds2_core::hir::TypeId;
use pds2_core::mir;
use pds2_specializer_protodef::union;

use super::super::state::{Effect, Operation, State};
use super::super::{Dir, Every};
use super::expr::Place as Rule;
use super::{Gen, Step, native};

pub(super) struct Observed {
	pub functions: Vec<rust::Tokens>,
	pub dispatch: Vec<rust::Tokens>,
	pub watched: Vec<rust::Tokens>,
}

type Arms<'a> = BTreeMap<String, Vec<&'a Effect>>;

fn known(v: &Value) -> Option<&Ident> {
	match v {
		Value::Bind(name) => Some(name),
		_ => None,
	}
}

impl Gen<'_> {
	fn effects_of(&self, version: usize, used: &mut BTreeSet<(usize, usize)>) -> BTreeMap<String, Arms<'_>> {
		let mut out: BTreeMap<String, Arms> = BTreeMap::new();
		let holds = |e: &&Every| e.from <= version && version <= e.until;
		let every = self.data.every.iter().enumerate().filter(|(_, e)| holds(e));
		for (i, every) in every {
			for (n, (path, effect)) in every.migration.effects.iter().enumerate() {
				let Some((root, arm)) = path.split_once('/').filter(|(_, arm)| !arm.contains('/')) else {
					self.error(format!("{path}: effects on a state stand under an arm of a packet"));
					continue;
				};
				let root = self.type_named(root, version).map(|id| self.resolve(id));
				let Some(u) = root.and_then(|id| union::view(native(self.types, id)?)) else {
					continue;
				};
				if !u.arms.iter().any(|(_, name, _)| name.as_str() == arm) {
					continue;
				}
				used.insert((i, n));
				let root = path.split_once('/').expect("checked").0;
				let arms = out.entry(root.to_owned()).or_default();
				arms.entry(arm.to_owned()).or_default().push(effect);
			}
		}
		out
	}

	pub(super) fn observed(
		&self,
		packets: &BTreeMap<TypeId, String>,
		root_variant: impl Fn(&str) -> String,
	) -> Observed {
		let mut out = Observed {
			functions: vec![],
			dispatch: vec![],
			watched: vec![],
		};
		let mut used = BTreeSet::new();
		let mut same: BTreeMap<(TypeId, String), Vec<usize>> = BTreeMap::new();
		let mut arms_of = BTreeMap::new();
		for version in 0..self.tags.len() {
			for (root, arms) in self.effects_of(version, &mut used) {
				let id = self.resolve(self.type_named(&root, version).expect("it has arms"));
				if !packets.contains_key(&id) {
					continue;
				}
				let u = native(self.types, id).and_then(union::view).expect("it has arms");
				let mut numbers: Vec<i64> = u
					.arms
					.iter()
					.filter(|(_, name, _)| arms.contains_key(name.as_str()))
					.filter_map(|(tag, ..)| match tag {
						union::ArmMatch::Const(mir::Value::Signed(n)) => i64::try_from(*n).ok(),
						_ => None,
					})
					.collect();
				numbers.sort_unstable();
				let numbers = numbers.into_iter().map(|n| quote!($n)).collect();
				let at = quote!((Root::$(root_variant(root.trim_end_matches("::packet"))), Version::$(&self.version_variants[version])));
				out.watched.push(layout::arm(at, vec![], layout::array("&[", numbers), 2));
				let key = (id, format!("{arms:?}"));
				same.entry(key.clone()).or_default().push(version);
				arms_of.entry(key).or_insert((root, arms));
			}
		}
		for (i, every) in self.data.every.iter().enumerate() {
			for (n, (path, effect)) in every.migration.effects.iter().enumerate() {
				if !used.contains(&(i, n)) {
					self.error(format!("every step: {path}: no version has it, {} never changes there", effect.state));
				}
			}
		}
		for (key, versions) in &same {
			let (root, arms) = &arms_of[key];
			let first = versions[0];
			let name = format!(
				"observe_{}_{}",
				root_variant(root.trim_end_matches("::packet")).to_lowercase(),
				self.tags[first]
			);
			let ty = self.names.ty(key.0);
			self.observed_in.replace(versions.clone());
			let arms: Vec<rust::Tokens> = arms
				.iter()
				.filter_map(|(arm, effects)| self.observed_arm(first, key.0, arm, effects))
				.collect();
			out.functions.push(quote! {
				fn $(&name)(
					packet: &$ty,
					version: Version,
					before: Option<Version>,
					cx: &mut crate::Session,
				) -> crate::pds::convert::Result<()> {
					match packet {
						$(for a in arms join($['\r']) => $a)
						_ => {}
					}
					Ok(())
				}
			});
			let at = versions.iter().map(|v| quote!(Version::$(&self.version_variants[*v])));
			let at = layout::binary(at.collect(), "|", 0, quote!());
			out.dispatch.push(quote! {
				(Packet::$(&packets[&key.0])(p), $at) => $name(p, version, before, cx),
			});
		}
		out
	}

	fn observed_arm(&self, version: usize, root: TypeId, arm: &str, effects: &[&Effect]) -> Option<rust::Tokens> {
		let u = union::view(native(self.types, root)?)?;
		let (_, name, ty) = u.arms.iter().find(|(_, name, _)| name.as_str() == arm)?;
		let rules = BTreeMap::new();
		let registries = BTreeMap::new();
		let (dir, index) = match version + 1 < self.tags.len() {
			true => (Dir::Up, version),
			false => (Dir::Down, version - 1),
		};
		let step = Step {
			index,
			name: String::new(),
			label: String::new(),
			rules: &rules,
			registries: &registries,
			kept: BTreeSet::new(),
		};
		let at = format!("version {}: {arm}", self.data.versions[version].name);
		let place = Rule {
			step: &step,
			dir,
			src: ty.target,
			owner: None,
			rules: None,
			root: false,
			arm: None,
			at: &at,
		};
		let mut code = Vec::new();
		for effect in effects {
			let Some(state) = self.data.states.iter().find(|s| s.name == effect.state) else {
				self.error(format!("{at}: there is no state({})", effect.state));
				continue;
			};
			code.push(self.effect(&place, version, state, effect)?);
		}
		let void = self.types.is_void(self.resolve(ty.target));
		let pattern = quote!($(self.names.ty(root))::$(self.names.variant(root, arm)));
		let text: String = code.iter().map(|c| layout::text(c)).collect();
		let reads = super::mentions_self(&text);
		Some(match (void, reads, self.names.boxed(root, name)) {
			(true, ..) => quote!($pattern => $(layout::block(code))),
			(_, false, _) => quote!($pattern(_) => $(layout::block(code))),
			(_, _, true) => {
				code.insert(0, quote!(let value = &**p;));
				quote!($pattern(p) => $(layout::block(code)))
			}
			(_, _, false) => {
				code.insert(0, quote!(let value = p;));
				quote!($pattern(p) => $(layout::block(code)))
			}
		})
	}

	fn effect(&self, place: &Rule, version: usize, state: &State, effect: &Effect) -> Option<rust::Tokens> {
		let name = &state.name;
		let wrong = |what: &str| {
			self.error(format!("{}: state({name}) {what}", place.at));
			None
		};
		if state.key.is_some() != effect.key.is_some() && !matches!(effect.operation, Operation::Clear) {
			return wrong(match state.key.is_some() {
				true => "needs a key",
				false => "has no key",
			});
		}
		let number = |ty: &str| self.type_named(ty, version).filter(|id| self.small(*id));
		let key_type = match state.key.as_ref().or(state.value.as_ref()) {
			Some(ty) => match number(ty) {
				Some(id) => id,
				None => return wrong(&format!("holds {ty}, which is no number that fits i32")),
			},
			None => return None,
		};
		let keyed = |code: rust::Tokens| -> Option<rust::Tokens> {
			let key = effect.key.as_ref().expect("checked");
			if let Some(other) = known(key) {
				if !self.data.states.iter().any(|s| s.name == other.as_str() && s.key.is_none()) {
					return wrong(&format!("has the key ${}, which is no state with one value", other.as_str()));
				}
				return Some(quote! {
					if let Some(key) = cx.known.$(other.as_str()).get(version) {
						$code
					}
				});
			}
			if let Some(list) = self.rule_list(place, key) {
				return Some(quote! {
					for key in $list {
						let key = *key as i32;
						$code
					}
				});
			}
			let key = self.rule_number(place, key, key_type)?;
			Some(quote! {
				let key = $key as i32;
				$code
			})
		};
		match &effect.operation {
			Operation::Clear => Some(quote! {
				if before.is_none() {
					cx.known.$name.clear();
				}
			}),
			Operation::Forget => keyed(quote!(cx.known.$name.forget(key);)),
			Operation::Set(value) if state.key.is_some() => {
				let value = self.rule_entry(place, value, key_type)?;
				keyed(quote! {
					let name = EntityTypeName::at($value);
					cx.known.$name.set(key, version, before, name);
				})
			}
			Operation::Set(value) => {
				let value = self.rule_number(place, value, key_type)?;
				Some(quote! {
					cx.known.$name.set(version, before, $value as i32);
				})
			}
		}
	}

	pub(super) fn known(&self) -> rust::Tokens {
		let fields = self.data.states.iter().map(|s| match s.key {
			Some(_) => quote!(pub $(&s.name): Entries,),
			None => quote!(pub $(&s.name): Single,),
		});
		quote! {
			#[derive(Default)]
			pub struct Known $(layout::block(fields.collect()))

			#[derive(Default)]
			pub struct Single(Vec<(Version, i32)>);

			impl Single {
				pub fn get(&self, version: Version) -> Option<i32> {
					let (server, _) = self.0.first()?;
					let known = |at: Version| match version < *server {
						true => at >= version,
						false => at <= version,
					};
					let found = self.0.iter().filter(|(at, _)| known(*at));
					let (_, value) = found.min_by_key(|(at, _)| at.index().abs_diff(version.index()))?;
					Some(*value)
				}

				fn set(&mut self, version: Version, before: Option<Version>, value: i32) {
					if before.is_none() {
						self.0.clear();
					}
					if self.get(version) != Some(value) {
						self.0.retain(|(at, _)| *at != version);
						self.0.push((version, value));
					}
				}

				fn clear(&mut self) {
					self.0.clear();
				}
			}

			pub struct Entries {
				at: BTreeMap<(i32, Version), EntityTypeName>,
				server: Version,
			}

			impl Default for Entries {
				fn default() -> Self {
					Self {
						at: BTreeMap::new(),
						server: Version::FIRST,
					}
				}
			}

			impl Entries {
				pub fn len(&self) -> usize {
					self.at.len()
				}

				pub fn is_empty(&self) -> bool {
					self.at.is_empty()
				}

				pub fn get(&self, key: i32, version: Version) -> Option<EntityTypeName> {
					let back = version < self.server;
					let (first, last) = match back {
						true => (version, self.server),
						false => (self.server, version),
					};
					let mut found = self.at.range((key, first)..=(key, last));
					let ((_, at), name) = if back { found.next() } else { found.next_back() }?;
					Some(name.renamed(*at, version))
				}

				pub fn target(&self, key: i32, from: Version, to: Version) -> Option<EntityTypeName> {
					match self.at.get(&(key, to)) {
						Some(name) => Some(*name),
						None => self.get(key, from)?.next(from, to),
					}
				}

				pub fn became(&mut self, key: i32, from: Version, to: Version, name: EntityTypeName) {
					self.set(key, to, Some(from), Some(name));
				}

				fn set(
					&mut self,
					key: i32,
					version: Version,
					before: Option<Version>,
					name: Option<EntityTypeName>,
				) {
					match before {
						None => {
							self.forget(key);
							self.server = version;
						}
						Some(before) => {
							if self.get(key, version) == name && self.target(key, before, version) == name {
								return;
							}
						}
					}
					if let Some(name) = name {
						self.at.insert((key, version), name);
					}
				}

				fn forget(&mut self, key: i32) {
					let all = (key, Version::FIRST)..=(key, Version::LATEST);
					while let Some(at) = self.at.range(all.clone()).next().map(|(at, _)| *at) {
						self.at.remove(&at);
					}
				}

				fn clear(&mut self) {
					self.at.clear();
				}
			}

			fn entry(cx: &crate::Session, version: Version, registry: &str, id: i32) -> i32 {
				let name = cx.registries.name(version, registry, id).and_then(EntityTypeName::of);
				name.map_or(-1, |name| name as i32)
			}
		}
	}
}
