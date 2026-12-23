use genco::lang::rust;
use genco::prelude::*;
use pds2_core::generator::common::scalar_of;
use pds2_core::generator::layout;
use pds2_core::hir::TypeId;
use pds2_core::specializer::Scalar;

use super::super::Dir;
use super::super::rules::TagRule;
use super::{Gen, kind_of, native, stored_fields};
use crate::registries::variant;

type List = (TypeId, [String; 2]);

enum Shape {
	Groups(TypeId, [String; 2]),
	Fields(Vec<(String, String, List)>),
}

impl Gen<'_> {
	fn pair(&self, list: TypeId) -> Option<[(String, TypeId); 2]> {
		let list = self.resolve(list);
		let counted = native(self.types, list)?.ref_args.is_empty();
		let item = self.resolve(self.element(list)?);
		let fields = stored_fields(self.types, item)?;
		(kind_of(self.types, list) == Some("array") && counted).then_some(())?;
		<[_; 2]>::try_from(fields).ok().filter(|[(_, name), _]| self.is_text(*name))
	}

	fn tag_list(&self, list: TypeId) -> Option<List> {
		let [(name, _), (entries, ids)] = self.pair(list)?;
		let id = self.element(self.resolve(ids))?;
		let ints = kind_of(self.types, self.resolve(ids)) == Some("array")
			&& scalar_of(self.types, id) == Some(Scalar::I32);
		let item = self.resolve(self.element(self.resolve(list))?);
		let found = (item, [name, entries]);
		ints.then(|| self.tag_types.borrow_mut().insert(found.clone()))?;
		Some(found)
	}

	fn tag_shape(&self, id: TypeId, rule: &TagRule) -> Option<Shape> {
		if let Some([(registry, _), (tags, list)]) = self.pair(id) {
			let list = self.tag_list(list)?;
			let item = self.resolve(self.element(id)?);
			let names = [registry, tags];
			self.tag_groups.borrow_mut().insert((item, names.clone(), list.0));
			return Some(Shape::Groups(item, names));
		}
		let fields = stored_fields(self.types, id)?.into_iter().map(|(name, list)| {
			let registry = rule.fields.get(&name)?.clone();
			Some((name, registry, self.tag_list(list)?))
		});
		Some(Shape::Fields(fields.collect::<Option<_>>()?))
	}

	pub(super) fn converted_tags(
		&self,
		step: usize,
		dir: Dir,
		from: TypeId,
		to: TypeId,
		rule: &TagRule,
		at: &str,
	) -> Option<rust::Tokens> {
		let [Some(old), Some(new)] = [from, to].map(|id| self.tag_shape(id, rule)) else {
			self.error(format!(
				"{at}: `tags` convert lists of a registry's name and its tags, or a container of tags whose registries `tags(field: registry)` names, a tag being a name and a list of ids"
			));
			return None;
		};
		let versions = match dir {
			Dir::Up => [step, step + 1],
			Dir::Down => [step + 1, step],
		};
		for (_, registry, _) in [&old, &new].into_iter().flat_map(Shape::fields) {
			if versions.iter().any(|v| self.id_lists.entries(*v, registry).is_none()) {
				self.error(format!("{at}: there is no registry({registry}) in both versions"));
				return None;
			}
		}
		let [a, b] = versions.map(|v| quote!(Version::$(&self.version_variants[v])));
		let key = |registry: &str| quote!(RegistryKey::$(variant(registry)));
		let field = |id: TypeId, name: &str| self.names.field(id, name);
		let ty = |id: TypeId| self.names.ty(id);
		let converted = |tags: rust::Tokens, registry: &str| {
			layout::call(
				quote!(converted_tags),
				vec![tags, key(registry), a.clone(), b.clone(), quote!(cx)],
			)
		};
		Some(match (old, new) {
			(old, Shape::Groups(..)) => {
				let groups = match old {
					Shape::Groups(item, [registry, tags]) => layout::chain(
						quote!(v),
						vec![
							quote!(.into_iter()),
							quote!(.map(|g| (g.$(field(item, &registry)), g.$(field(item, &tags))))),
						],
						quote!(),
					),
					Shape::Fields(fields) => {
						let groups = fields.iter().map(|(name, registry, _)| {
							let registry = format!("minecraft:{registry}");
							quote!(($(quoted(registry)).to_owned(), v.$(field(from, name))))
						});
						quote!($(layout::array("[", groups.collect())).into_iter())
					}
				};
				let complete = quote!($(rule.complete.to_string()));
				let call = layout::call(quote!(tag_groups), vec![quote!(groups), a, b, complete, quote!(cx)]);
				quote! {
					let groups = $groups;
					Ok($call)
				}
			}
			(Shape::Fields(old), Shape::Fields(new)) => {
				let fields = new.iter().map(|(name, registry, (item, _))| {
					let tags = match old.iter().find(|(_, r, _)| r == registry) {
						Some((name, ..)) => quote!(v.$(field(from, name))),
						None => quote!(Vec::<$(ty(*item))>::new()),
					};
					layout::field(&field(to, name), converted(tags, registry))
				});
				layout::call(quote!(Ok), vec![layout::record(ty(to), fields.collect())])
			}
			(Shape::Groups(item, [name, tags]), Shape::Fields(new)) => {
				let fields = new.iter().map(|(name, registry, _)| {
					let tags = quote!(taken($(key(registry)).name()));
					layout::field(&field(to, name), converted(tags, registry))
				});
				quote! {
					let mut v = v;
					let mut taken = |registry: &str| {
						let named = v.iter_mut().rfind(|g| bare(&g.$(field(item, &name))) == registry);
						named.map(|g| std::mem::take(&mut g.$(field(item, &tags)))).unwrap_or_default()
					};
					$(layout::call(quote!(Ok), vec![layout::record(ty(to), fields.collect())]))
				}
			}
		})
	}

	pub(super) fn tag_impls(&self) -> Vec<rust::Tokens> {
		let implement = |of: &str, id: TypeId, [name, list]: &[String; 2], items: rust::Tokens, kind: rust::Tokens| {
			let [name, list] = [name, list].map(|f| self.names.field(id, f));
			let ty = self.names.ty(id);
			let made = |field: &str, given: &str| match field == given {
				true => quote!($field),
				false => quote!($field: $given),
			};
			let new = quote! {
				fn new(name: String, list: Vec<$(&items)>) -> Self {
					$(&ty) { $(made(&name, "name")), $(made(&list, "list")) }
				}
			};
			let parts = quote! {
				fn parts(self) -> (String, Vec<$items>) {
					(self.$name, self.$list)
				}
			};
			quote! {
				impl $of for $ty {
					$(layout::paragraphs([kind, new, parts]))
				}
			}
		};
		let tags = self.tag_types.borrow();
		let groups = self.tag_groups.borrow();
		let tags = tags.iter().map(|(id, names)| implement("Tag", *id, names, quote!(i32), quote!()));
		let groups = groups.iter().map(|(id, names, tag)| {
			let tag = self.names.ty(*tag);
			implement("TagGroup", *id, names, tag.clone(), quote!(type Tag = $tag;))
		});
		tags.chain(groups).collect()
	}
}

impl Shape {
	fn fields(&self) -> &[(String, String, List)] {
		match self {
			Shape::Groups(..) => &[],
			Shape::Fields(fields) => fields,
		}
	}
}
