use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use genco::lang::{Rust, rust};
use genco::prelude::*;
use pds2_core::lang::{JavaScript, js};

use pds2_core::ast::{self, Ident};
use pds2_core::generator::layout;
use pds2_core::hir::{self, HirSpecializerCtx, TypeId};
use pds2_core::mir::{self, Construction, Expr};
use pds2_core::specializer::eval::{Args, Target, Val, int_of};
use pds2_core::specializer::expr::{Elaborator, ValueModel, describe};
use pds2_core::specializer::reflect::{list_of, use_of, variant_of};
use pds2_core::specializer::{
	CodecCx, AstHir, BoxCost, Embed, FunctionCodegen, LowerCx, Names, StructCodegen,
	NativeLayout, SlotVisitor, VALUE, ViewPolicy, construct_vec, into_view_vec, vec_of_value, view_vec,
	visit_specialization, RustRepr, RustCx, RustCodecCx, RustWireCodec,
};
use pds2_specializer_bytes::{Encoder, Encoding, Input};
use pds2_specializer_protodef::upgrade::{NativeSig, NativeSigVariant, Upgrade, UpgradeCtx};

pub struct EntityMetadataLoop;

pub struct TopBitSetTerminatedArray;

impl NativeLayout for TopBitSetTerminatedArray {
	fn visit(&self, native: &mir::NativeType, v: &mut dyn SlotVisitor) {
		visit_specialization(native, VALUE, Embed::Indirect, v);
	}
}

impl<R: RustRepr> StructCodegen<Rust, R> for TopBitSetTerminatedArray {
	fn construct(
		&self,
		cx: &LowerCx<Rust>,
		_id: TypeId,
		_native: &mir::NativeType,
		c: &mir::Construction,
	) -> Result<rust::Tokens> {
		construct_vec(cx, c)
	}
	fn inline_ty(
		&self,
		_id: TypeId,
		native: &mir::NativeType,
		names: &dyn Names<Rust>,
	) -> Option<rust::Tokens> {
		vec_of_value(native, names)
	}
	fn view_policy(&self) -> ViewPolicy {
		ViewPolicy::Composite
	}
	fn view_take(&self, _native: &mir::NativeType) -> bool {
		true
	}
	fn view_heap(&self, _native: &mir::NativeType) -> bool {
		true
	}
	fn into_view(&self, ctx: &RustCx) -> Result<Option<rust::Tokens>> {
		let value = ctx
			.core
			.specialization("Value")
			.context("topBitSetTerminatedArray value")?;
		Ok(Some(into_view_vec(ctx, value)))
	}
	fn declare(&self, ctx: &RustCx) -> Result<rust::Tokens> {
		self.declaration(ctx)
	}
}

impl<R: RustRepr, C: RustWireCodec<R>> FunctionCodegen<Rust, C, R> for TopBitSetTerminatedArray {
	fn functions(&self, ctx: &RustCx) -> Result<rust::Tokens> {
		self.codec_functions(&ctx.of_codec::<C, R>())
	}
}

impl TopBitSetTerminatedArray {
	fn declaration(&self, ctx: &RustCx) -> Result<rust::Tokens> {
		let value_use = ctx
			.core
			.specialization_use("Value")
			.context("topBitSetTerminatedArray value")?;
		let value = value_use.target;
		let ty = vec_of_value(ctx.core.native, ctx.core.names).context("topBitSetTerminatedArray type")?;
		let this = &ctx.this();
		Ok(quote! {
			$((ctx.code.args_struct)())

			pub type $this = $ty;

			$(if ctx.converts => $(view_vec(ctx, value)))
		})
	}
	fn codec_functions(&self, ctx: &RustCodecCx) -> Result<rust::Tokens> {
		let value_use = ctx
			.core
			.specialization_use("Value")
			.context("topBitSetTerminatedArray value")?;
		let value = value_use.target;
		let (_, poutput, presult) = ctx.io();
		let (poutput, presult) = (&poutput, &presult);
		let lt = &ctx.lt();
		let this = &ctx.this();
		let scratch = ctx.scratch_output()?;
		Ok(quote! {
			pub fn $(ctx.func("serialize"))$lt$(ctx.ser_generics())(_0: &$this, output: &mut $poutput) -> $presult<()>$(ctx.ser_where()) {
				if _0.is_empty() {
					return Err($(ctx.core.thrown("EmptyArray")?) {}.into());
				}
				for (i, e) in _0.iter().enumerate() {
					let mut item = $scratch;
					$(ctx.core.names.serialize(value))(e, &mut item)?;
					let mut item = item.into_inner();
					let Some(first) = item.first_mut() else {
						return Err($(ctx.core.thrown("ElementTopBitSet")?) {}.into());
					};
					if *first & 0x80 != 0 {
						return Err($(ctx.core.thrown("ElementTopBitSet")?) {}.into());
					}
					if i + 1 < _0.len() {
						*first |= 0x80;
					}
					output.write(&item);
				}
				Ok(())
			}

			pub fn $(ctx.func("deserialize"))$lt$(ctx.de_generics())$(ctx.de_params(quote!(input: &mut $(ctx.input())))) -> $presult<$this>$(ctx.de_where()) {
				let mut out = Vec::new();
				loop {
					let more = input.peek()? & 0x80 != 0;
					input.mask_next(0x7f);
					out.push($(ctx.deserialize_call(value_use))?);
					if !more {
						return Ok(out);
					}
				}
			}

			pub fn $(ctx.func("size_of"))$lt$(ctx.size_generics())(_0: &$this$(ctx.size_context())) -> usize$(ctx.size_where()) {
				let mut n = 0;
				for e in _0.iter() {
					n += $(ctx.core.names.sized(value, quote!(e)));
				}
				n
			}
		})
	}
}

impl Upgrade for TopBitSetTerminatedArray {
	fn name(&self) -> String {
		"topBitSetTerminatedArray".to_owned()
	}
	fn sig(&self) -> NativeSig {
		NativeSig {
			specializer: Some("minecraft_data::topBitSetTerminatedArray".to_owned()),
			default: NativeSigVariant {
				value_generic: true,
				..Default::default()
			},
			..Default::default()
		}
	}
}

fn upgrade_registry_holder(
	name: &str,
	obj: &serde_json::Value,
	ctx: &mut UpgradeCtx,
) -> Result<Vec<ast::Value>> {
	let obj = obj
		.as_object()
		.ok_or_else(|| anyhow!("{name} needs an object"))?;
	let mut args = ast::ItemArgs::builder();
	if let Some(base_name) = obj.get("baseName").and_then(serde_json::Value::as_str) {
		args = args.named("baseName", ast::Value::new_string(base_name.to_owned()));
	}
	let mut statements = Vec::new();
	if let Some(base) = obj.get("base").and_then(serde_json::Value::as_object) {
		statements.push(ctx.upgrade_named_field(base)?);
	}
	if let Some(otherwise) = obj.get("otherwise").and_then(serde_json::Value::as_object) {
		statements.push(ctx.upgrade_named_field(otherwise)?);
	}
	Ok(ast::Item::simple_builder(name)
		.args(args.build())
		.block(ast::Block {
			attributes: Default::default(),
			statements,
			root: false,
		})
		.build_values())
}

/// Project a use-site body of `field(name) => type` statements into typed fields.
fn body_fields(ctx: &HirSpecializerCtx) -> Result<Vec<(Ident, hir::TypeKind)>> {
	let mut out = Vec::new();
	for f in ctx.body {
		ensure!(
			f.kind.as_str() == "field",
			"unexpected body statement {:?}",
			f.kind
		);
		let name = f.expect_name()?;
		let ty =
			f.ty.clone()
				.ok_or_else(|| anyhow!("body field {name:?} needs a type"))?;
		out.push((name.clone(), ty));
	}
	Ok(out)
}

pub struct RegistryEntryHolder;

impl AstHir for RegistryEntryHolder {
	fn fields(&self, ctx: &HirSpecializerCtx) -> Result<Vec<(Ident, hir::TypeKind)>> {
		body_fields(ctx)
	}
}

impl NativeLayout for RegistryEntryHolder {
	fn visit(&self, native: &mir::NativeType, v: &mut dyn SlotVisitor) {
		if let Some((name, ty)) = native.fields.first() {
			v.slot(name, ty.target, Embed::Boxable(BoxCost::Low));
		}
	}
}

impl<R: RustRepr> StructCodegen<Rust, R> for RegistryEntryHolder {
	fn nominal(&self) -> bool {
		true
	}
	fn construct(
		&self,
		cx: &LowerCx<Rust>,
		id: TypeId,
		native: &mir::NativeType,
		c: &mir::Construction,
	) -> Result<rust::Tokens> {
		construct_holder_rust(cx, id, native, c)
	}
	fn view_policy(&self) -> ViewPolicy {
		ViewPolicy::Composite
	}
	fn into_view(&self, ctx: &RustCx) -> Result<Option<rust::Tokens>> {
		let Some((iname, ity_use)) = ctx.core.native.fields.first() else {
			bail!("registryEntryHolder needs an inline field from its body");
		};
		let (owned, path) = (&ctx.owned_this(), &ctx.into_path());
		let inline = ctx.core.slot_new(iname, quote!($(ctx.core.names.into_view_fn(ity_use.target))(v)));
		Ok(Some(ctx.into_view_fn(quote! {
			match _0 {
				$owned::Id(id) => $path::Id(*id),
				$owned::Inline(v) => $path::Inline($inline),
			}
		})))
	}
	fn declare(&self, ctx: &RustCx) -> Result<rust::Tokens> {
		self.declaration(ctx)
	}
}

impl<R: RustRepr, C: RustWireCodec<R>> FunctionCodegen<Rust, C, R> for RegistryEntryHolder {
	fn functions(&self, ctx: &RustCx) -> Result<rust::Tokens> {
		self.codec_functions(&ctx.of_codec::<C, R>())
	}
}

impl RegistryEntryHolder {
	fn declaration(&self, ctx: &RustCx) -> Result<rust::Tokens> {
		let varint = ctx.core.specialization("Id")?;
		let owned = &ctx.owned_this();
		// the projected use-site body field is the inline (id 0) representation
		let Some((iname, ity_use)) = ctx.core.native.fields.first() else {
			bail!("registryEntryHolder needs an inline field from its body");
		};
		let ity = ity_use.target;
		let view_inline = ctx.core.slot_new(iname, quote!($(ctx.core.names.view_fn(ity))(v)));
		Ok(quote! {
			$((ctx.code.args_struct)())

			#[derive(Debug, Clone, PartialEq)]
			pub enum $(ctx.nominal()) {
				Id($(ctx.core.names.ty(varint))),
				Inline($(ctx.core.slot_ty(iname, ity))),
			}

			$(if ctx.converts =>
				pub fn view<'i>(_0: &'i $owned) -> Ty<'i> {
					match _0 {
						$owned::Id(id) => Ty::Id(*id),
						$owned::Inline(v) => Ty::Inline($view_inline),
					}
				}
			)
		})
	}
	fn codec_functions(&self, ctx: &RustCodecCx) -> Result<rust::Tokens> {
		let varint = ctx.core.specialization("Id")?;
		let (_, poutput, presult) = ctx.io();
		let (poutput, presult) = (&poutput, &presult);
		let lt = &ctx.lt();
		let this = &ctx.this();
		let Some((iname, ity_use)) = ctx.core.native.fields.first() else {
			bail!("registryEntryHolder needs an inline field from its body");
		};
		let ity = ity_use.target;
		let read_inline = ctx.core.slot_new(iname, quote!($(ctx.deserialize_call(ity_use))?));
		let inline_size = layout::arm(
			quote!(Ty::Inline(v)),
			vec![],
			quote!($(ctx.core.names.sized(varint, quote!(&0))) + $(ctx.core.names.sized(ity, quote!(v)))),
			2,
		);
		Ok(quote! {
			pub fn $(ctx.func("serialize"))$lt$(ctx.ser_generics())(_0: &$this, output: &mut $poutput) -> $presult<()>$(ctx.ser_where()) {
				match _0 {
					Ty::Id(id) => $(ctx.core.names.serialize(varint))(&(id + 1), output),
					Ty::Inline(v) => {
						$(ctx.core.names.serialize(varint))(&0, output)?;
						$(ctx.core.names.serialize(ity))(v, output)
					}
				}
			}

			pub fn $(ctx.func("deserialize"))$lt$(ctx.de_generics())$(ctx.de_params(quote!(input: &mut $(ctx.input())))) -> $presult<$this>$(ctx.de_where()) {
				let n = $(ctx.core.names.deserialize(varint))(input)?;
				Ok(if n == 0 {
					Ty::Inline($read_inline)
				} else {
					Ty::Id(n - 1)
				})
			}

			pub fn $(ctx.func("size_of"))$lt$(ctx.size_generics())(_0: &$this$(ctx.size_context())) -> usize$(ctx.size_where()) {
				match _0 {
					Ty::Id(id) => $(ctx.core.names.sized(varint, quote!(&(id + 1)))),
					$inline_size
				}
			}
		})
	}
}

impl Upgrade for RegistryEntryHolder {
	fn name(&self) -> String {
		"registryEntryHolder".to_owned()
	}

	fn sig(&self) -> NativeSig {
		NativeSig {
			specializer: Some("minecraft_data::registryEntryHolder".to_owned()),
			default: NativeSigVariant {
				args: BTreeSet::from_iter(["baseName".to_owned()]),
				accepts_body: Some("item(field) { type(Value); };"),
				..Default::default()
			},
			..Default::default()
		}
	}

	fn upgrade(&self, data: &[serde_json::Value], ctx: &mut UpgradeCtx) -> Result<Vec<ast::Value>> {
		ensure!(
			data.len() == 1,
			"registryEntryHolder should have exactly one argument"
		);
		upgrade_registry_holder("registryEntryHolder", &data[0], ctx)
	}
}

impl Upgrade for EntityMetadataLoop {
	fn name(&self) -> String {
		"entityMetadataLoop".to_owned()
	}
	fn sig(&self) -> NativeSig {
		NativeSig {
			specializer: Some("minecraft_data::entityMetadataLoop".to_owned()),
			default: NativeSigVariant {
				value_generic: true,
				accepts_body: Some(""),
				args: BTreeSet::from_iter(["end".to_owned()]),
				arg_types: BTreeMap::from_iter([("end".to_owned(), "End")]),
				generics: BTreeSet::from_iter(["End".to_owned()]),
				..Default::default()
			},
			..Default::default()
		}
	}

	// https://github.com/PrismarineJS/node-minecraft-protocol/blob/master/src/datatypes/compiler-minecraft.js
	fn upgrade(&self, data: &[serde_json::Value], ctx: &mut UpgradeCtx) -> Result<Vec<ast::Value>> {
		ensure!(
			data.len() == 1,
			"entityMetadataLoop should have exactly one argument"
		);
		let obj = data[0]
			.as_object()
			.ok_or_else(|| anyhow!("entityMetadataLoop needs an object"))?;
		let end = obj
			.get("endVal")
			.ok_or_else(|| anyhow!("entityMetadataLoop missing endVal"))?;
		let ty = obj
			.get("type")
			.ok_or_else(|| anyhow!("entityMetadataLoop missing type"))?;
		let end = ast::Item::simple_builder("u8")
			.argsb(ast::ItemArgs::builder().arg(ctx.upgrade_value(end)?))
			.build_values()
			.remove(0);
		Ok(ast::Item::simple_builder("entityMetadataLoop")
			.argsb(ast::ItemArgs::builder().named("end", end))
			.then(
				ctx.wrapped(|ctx| ctx.upgrade_type(ty.clone()))
					.context("entityMetadataLoop value")?,
			))
	}
}

#[allow(clippy::upper_case_acronyms)]
pub struct UUID;

impl Upgrade for UUID {
	fn name(&self) -> String {
		"UUID".to_owned()
	}
}

fn viewed(how: &'static str) -> NativeSig {
	NativeSig {
		view: Some(how),
		..Default::default()
	}
}

pub struct Opaque(pub &'static str);

impl Upgrade for Opaque {
	fn name(&self) -> String {
		self.0.to_owned()
	}
	fn sig(&self) -> NativeSig {
		match self.0 {
			"nbt" | "optionalNbt" => viewed("take"),
			_ => NativeSig::default(),
		}
	}
}

pub struct AnonOptionalNbt;

impl Upgrade for AnonOptionalNbt {
	fn name(&self) -> String {
		"anonOptionalNbt".to_owned()
	}
	fn sig(&self) -> NativeSig {
		viewed("take")
	}
}

pub struct AnonymousNbt;

impl Upgrade for AnonymousNbt {
	fn name(&self) -> String {
		"anonymousNbt".to_owned()
	}
	fn sig(&self) -> NativeSig {
		viewed("take")
	}
}

pub struct LpVec3;

impl Upgrade for LpVec3 {
	fn name(&self) -> String {
		"lpVec3".to_owned()
	}
	fn sig(&self) -> NativeSig {
		viewed("borrow")
	}
}

pub struct RegistryEntryHolderSet;

impl AstHir for RegistryEntryHolderSet {
	fn fields(&self, ctx: &HirSpecializerCtx) -> Result<Vec<(Ident, hir::TypeKind)>> {
		body_fields(ctx)
	}
}

impl NativeLayout for RegistryEntryHolderSet {
	fn visit(&self, native: &mir::NativeType, v: &mut dyn SlotVisitor) {
		if let Some((name, ty)) = native.fields.first() {
			v.slot(name, ty.target, Embed::Boxable(BoxCost::Low));
		}
	}
}

impl<R: RustRepr> StructCodegen<Rust, R> for RegistryEntryHolderSet {
	fn nominal(&self) -> bool {
		true
	}
	fn construct(
		&self,
		cx: &LowerCx<Rust>,
		id: TypeId,
		native: &mir::NativeType,
		c: &mir::Construction,
	) -> Result<rust::Tokens> {
		construct_holder_rust(cx, id, native, c)
	}
	fn view_policy(&self) -> ViewPolicy {
		ViewPolicy::Composite
	}
	fn view_heap(&self, _native: &mir::NativeType) -> bool {
		true
	}
	fn view_moves(&self) -> bool {
		true
	}
	fn into_view(&self, ctx: &RustCx) -> Result<Option<rust::Tokens>> {
		let Some((nname, nty_use)) = ctx.core.native.fields.first() else {
			bail!("registryEntryHolderSet needs a named field from its body");
		};
		let (owned, path) = (&ctx.owned_this(), &ctx.into_path());
		let named = ctx.core.slot_new(nname, quote!($(ctx.core.names.into_view_fn(nty_use.target))(v)));
		Ok(Some(ctx.into_view_fn(quote! {
			match _0 {
				$owned::Named(v) => $path::Named($named),
				$owned::Ids(ids) => $path::Ids(::core::mem::take(ids)),
			}
		})))
	}
	fn declare(&self, ctx: &RustCx) -> Result<rust::Tokens> {
		self.declaration(ctx)
	}
}

impl<R: RustRepr, C: RustWireCodec<R>> FunctionCodegen<Rust, C, R> for RegistryEntryHolderSet {
	fn functions(&self, ctx: &RustCx) -> Result<rust::Tokens> {
		self.codec_functions(&ctx.of_codec::<C, R>())
	}
}

impl RegistryEntryHolderSet {
	fn declaration(&self, ctx: &RustCx) -> Result<rust::Tokens> {
		let varint = ctx.core.specialization("Id")?;
		let owned = &ctx.owned_this();
		let Some((nname, nty_use)) = ctx.core.native.fields.first() else {
			bail!("registryEntryHolderSet needs a named field from its body");
		};
		let nty = nty_use.target;
		let view_named = ctx.core.slot_new(nname, quote!($(ctx.core.names.view_fn(nty))(v)));
		Ok(quote! {
			$((ctx.code.args_struct)())

			#[derive(Debug, Clone, PartialEq)]
			pub enum $(ctx.nominal()) {
				Named($(ctx.core.slot_ty(nname, nty))),
				Ids(Vec<$(ctx.core.names.ty(varint))>),
			}

			$(if ctx.converts =>
				pub fn view<'i>(_0: &'i $owned) -> Ty<'i> {
					match _0 {
						$owned::Named(v) => Ty::Named($view_named),
						$owned::Ids(ids) => Ty::Ids(ids.clone()),
					}
				}
			)
		})
	}
	fn codec_functions(&self, ctx: &RustCodecCx) -> Result<rust::Tokens> {
		let varint = ctx.core.specialization("Id")?;
		let (_, poutput, presult) = ctx.io();
		let (poutput, presult) = (&poutput, &presult);
		let lt = &ctx.lt();
		let this = &ctx.this();
		let Some((nname, nty_use)) = ctx.core.native.fields.first() else {
			bail!("registryEntryHolderSet needs a named field from its body");
		};
		let nty = nty_use.target;
		let read_named = ctx.core.slot_new(nname, quote!($(ctx.deserialize_call(nty_use))?));
		let write_len = layout::call(
			ctx.core.names.serialize(varint),
			vec![
				quote!(&(ids.len() + 1).try_into().map_err(|_| $(ctx.core.thrown("LengthOverflow")?) {})?),
				quote!(output),
			],
		);
		let read_len = layout::chain(
			quote!($(ctx.core.names.deserialize(varint))(input)?),
			vec![
				quote!(.try_into()),
				quote!(.map_err(|_| $(rust::import("crate::pds", "Error"))::from($(rust::import("crate::pds", "InvalidLength")) {}))?),
			],
			quote!(;),
		);
		let mut len_args = vec![quote!(&(ids.len() + 1).try_into().unwrap_or_default())];
		if ctx.core.names.sized_in_context(varint) {
			len_args.push(quote!(context));
		}
		let len_size = layout::call(ctx.core.names.size_of(varint), len_args);
		Ok(quote! {
			pub fn $(ctx.func("serialize"))$lt$(ctx.ser_generics())(_0: &$this, output: &mut $poutput) -> $presult<()>$(ctx.ser_where()) {
				match _0 {
					Ty::Named(v) => {
						$(ctx.core.names.serialize(varint))(&0, output)?;
						$(ctx.core.names.serialize(nty))(v, output)
					}
					Ty::Ids(ids) => {
						$write_len?;
						for id in ids.iter() {
							$(ctx.core.names.serialize(varint))(id, output)?;
						}
						Ok(())
					}
				}
			}

			pub fn $(ctx.func("deserialize"))$lt$(ctx.de_generics())$(ctx.de_params(quote!(input: &mut $(ctx.input())))) -> $presult<$this>$(ctx.de_where()) {
				let n: usize = $read_len
				Ok(if n == 0 {
					Ty::Named($read_named)
				} else {
					let mut ids = Vec::with_capacity((n - 1).min(input.remaining()));
					for _ in 0..n - 1 {
						ids.push($(ctx.core.names.deserialize(varint))(input)?);
					}
					Ty::Ids(ids)
				})
			}

			pub fn $(ctx.func("size_of"))$lt$(ctx.size_generics())(_0: &$this$(ctx.size_context())) -> usize$(ctx.size_where()) {
				match _0 {
					Ty::Named(v) => 1 + $(ctx.core.names.sized(nty, quote!(v))),
					Ty::Ids(ids) => {
						let mut n = $len_size;
						for id in ids.iter() {
							n += $(ctx.core.names.sized(varint, quote!(id)));
						}
						n
					}
				}
			}
		})
	}
}

impl Upgrade for RegistryEntryHolderSet {
	fn name(&self) -> String {
		"registryEntryHolderSet".to_owned()
	}
	fn sig(&self) -> NativeSig {
		NativeSig {
			specializer: Some("minecraft_data::registryEntryHolderSet".to_owned()),
			default: NativeSigVariant {
				args: BTreeSet::from_iter(["baseName".to_owned()]),
				accepts_body: Some("item(field) { type(Value); };"),
				..Default::default()
			},
			..Default::default()
		}
	}

	fn upgrade(&self, data: &[serde_json::Value], ctx: &mut UpgradeCtx) -> Result<Vec<ast::Value>> {
		ensure!(
			data.len() == 1,
			"registryEntryHolderSet should have exactly one argument"
		);
		upgrade_registry_holder("registryEntryHolderSet", &data[0], ctx)
	}
}

impl Encoder for TopBitSetTerminatedArray {
	fn encode(&self, cx: &Encoding, v: &Val, out: &mut Vec<u8>) -> Result<()> {
		let items = list_of(v.c)?;
		ensure!(
			!items.is_empty(),
			"a top-bit terminated array needs at least one item"
		);
		let value = use_of(v.native, VALUE)?;
		for (i, item) in items.iter().enumerate() {
			let mut buf = Vec::new();
			cx.encode_use(value, item, &v.scope(), &mut buf)
				.with_context(|| format!("item {i}"))?;
			let first = buf
				.first_mut()
				.ok_or_else(|| anyhow!("item {i} encodes to no bytes"))?;
			ensure!(*first & 0x80 == 0, "item {i} already sets the top bit");
			if i + 1 < items.len() {
				*first |= 0x80;
			}
			out.extend(buf);
		}
		Ok(())
	}
	fn decode(&self, cx: &Encoding, t: &Target, input: &mut Input) -> Result<Construction> {
		let value = use_of(t.native, VALUE)?;
		let mut items = Vec::new();
		loop {
			let mut masked = input.peek().to_vec();
			let first = masked.first_mut().ok_or_else(|| {
				anyhow!("byte {}: item {} is missing", input.position(), items.len())
			})?;
			let more = *first & 0x80 != 0;
			*first &= 0x7f;
			let mut item_input = Input::at(&masked, input.position());
			let item = cx
				.decode_use(value, &t.scope(), &mut item_input)
				.with_context(|| format!("item {}", items.len()))?;
			input.take(item_input.offset())?;
			items.push(item);
			if !more {
				return Ok(Construction::List(items));
			}
		}
	}
}

impl ValueModel for TopBitSetTerminatedArray {
	fn construct(
		&self,
		cx: &Elaborator,
		id: TypeId,
		native: &mir::NativeType,
		value: &Expr,
	) -> Result<Construction> {
		pds2_core::specializer::list_value(cx, id, native, value)
	}
}

fn holder_value(
	cx: &Elaborator,
	id: TypeId,
	native: &mir::NativeType,
	value: &Expr,
	list_key: &str,
	list_kind: &str,
	body_kind: &str,
) -> Result<Construction> {
	let Expr::Record(given) = value else {
		bail!(
			"{} is written as `({list_key}: ...)` or `(<field>: ...)`",
			cx.name(id)
		);
	};
	let [(key, e)] = given.as_slice() else {
		bail!(
			"{} value names one representation, got {} fields",
			cx.name(id),
			given.len()
		);
	};
	let varint = use_of(native, "Id")?.target;
	if key.as_str() == list_key {
		let payload = match list_kind {
			"ids" => {
				let Expr::List(items) = e else {
					bail!("`{list_key}` is written as a list `[...]`");
				};
				Expr::List(
					items
						.iter()
						.map(|i| cx.coerce(i.clone(), varint))
						.collect::<Result<_>>()?,
				)
			}
			_ => cx.coerce(e.clone(), varint)?,
		};
		return Ok(Construction::Variant(Ident::new(list_kind), vec![payload]));
	}
	let (name, ty) = native
		.fields
		.first()
		.ok_or_else(|| anyhow!("{} has no body field", cx.name(id)))?;
	ensure!(
		key == name,
		"{} is written as `({list_key}: ...)` or `({name:?}: ...)`, got {key:?}",
		cx.name(id)
	);
	let payload = cx
		.coerce(e.clone(), ty.target)
		.with_context(|| format!("field {name:?}"))?;
	Ok(Construction::Variant(Ident::new(body_kind), vec![payload]))
}

impl ValueModel for RegistryEntryHolder {
	fn construct(
		&self,
		cx: &Elaborator,
		id: TypeId,
		native: &mir::NativeType,
		value: &Expr,
	) -> Result<Construction> {
		holder_value(cx, id, native, value, "id", "id", "inline")
	}
	fn literal(
		&self,
		cx: &Elaborator,
		_id: TypeId,
		native: &mir::NativeType,
		c: &Construction,
	) -> Result<Expr> {
		holder_literal(cx, native, c, "id")
	}
}

fn holder_literal(
	cx: &Elaborator,
	native: &mir::NativeType,
	c: &Construction,
	list_kind: &str,
) -> Result<Expr> {
	let (kind, payload) = variant_of(c)?;
	let [value] = payload else {
		bail!("holder variant {kind:?} with {} values", payload.len());
	};
	let key = if kind.as_str() == list_kind {
		kind.clone()
	} else {
		holder_slot(native)?.clone()
	};
	Ok(Expr::Record(vec![(key, cx.literal(value)?)]))
}

impl Encoder for RegistryEntryHolder {
	fn min_size(&self, cx: &Encoding, _id: TypeId, native: &mir::NativeType) -> usize {
		pds2_core::specializer::specialization_use(native, "Id")
			.map_or(0, |id| cx.min_size(id.target))
	}
	fn encode(&self, cx: &Encoding, v: &Val, out: &mut Vec<u8>) -> Result<()> {
		let varint = use_of(v.native, "Id")?.target;
		match variant_of(v.c)? {
			(k, [id]) if k.as_str() == "id" => {
				let n = int_of(id).ok_or_else(|| anyhow!("id {} is not a number", describe(id)))?;
				cx.encode_number(varint, n + 1, out)
			}
			(_, [value]) => {
				cx.encode_number(varint, 0, out)?;
				let (_, ty) = v
					.native
					.fields
					.first()
					.ok_or_else(|| anyhow!("no body field"))?;
				cx.encode_use(ty, value, &v.scope(), out)
			}
			(k, p) => bail!("registryEntryHolder variant {k:?} with {} values", p.len()),
		}
	}
	fn decode(&self, cx: &Encoding, t: &Target, input: &mut Input) -> Result<Construction> {
		let varint = use_of(t.native, "Id")?.target;
		let n = cx.decode(varint, &Args::new(), input)?;
		match int_of(&n) {
			Some(0) => {
				let (_, ty) = t
					.native
					.fields
					.first()
					.ok_or_else(|| anyhow!("no body field"))?;
				let value = cx.decode_use(ty, &t.scope(), input)?;
				Ok(Construction::Variant(Ident::new("inline"), vec![value]))
			}
			Some(n) => Ok(Construction::Variant(
				Ident::new("id"),
				vec![cx.number(varint, n - 1)?],
			)),
			None => bail!("{} is not a number", describe(&n)),
		}
	}
}

impl ValueModel for RegistryEntryHolderSet {
	fn construct(
		&self,
		cx: &Elaborator,
		id: TypeId,
		native: &mir::NativeType,
		value: &Expr,
	) -> Result<Construction> {
		holder_value(cx, id, native, value, "ids", "ids", "named")
	}
	fn literal(
		&self,
		cx: &Elaborator,
		_id: TypeId,
		native: &mir::NativeType,
		c: &Construction,
	) -> Result<Expr> {
		holder_literal(cx, native, c, "ids")
	}
}

impl Encoder for RegistryEntryHolderSet {
	fn min_size(&self, cx: &Encoding, _id: TypeId, native: &mir::NativeType) -> usize {
		pds2_core::specializer::specialization_use(native, "Id")
			.map_or(0, |id| cx.min_size(id.target))
	}
	fn encode(&self, cx: &Encoding, v: &Val, out: &mut Vec<u8>) -> Result<()> {
		let varint = use_of(v.native, "Id")?.target;
		match variant_of(v.c)? {
			(k, [Expr::List(ids)]) if k.as_str() == "ids" => {
				cx.encode_number(varint, ids.len() as i128 + 1, out)?;
				for id in ids {
					cx.encode(id, &Args::new(), out)?;
				}
				Ok(())
			}
			(_, [value]) => {
				cx.encode_number(varint, 0, out)?;
				let (_, ty) = v
					.native
					.fields
					.first()
					.ok_or_else(|| anyhow!("no body field"))?;
				cx.encode_use(ty, value, &v.scope(), out)
			}
			(k, p) => bail!(
				"registryEntryHolderSet variant {k:?} with {} values",
				p.len()
			),
		}
	}
	fn decode(&self, cx: &Encoding, t: &Target, input: &mut Input) -> Result<Construction> {
		let varint = use_of(t.native, "Id")?.target;
		let n = cx.decode(varint, &Args::new(), input)?;
		match cx.count(&n)? {
			0 => {
				let (_, ty) = t
					.native
					.fields
					.first()
					.ok_or_else(|| anyhow!("no body field"))?;
				let value = cx.decode_use(ty, &t.scope(), input)?;
				Ok(Construction::Variant(Ident::new("named"), vec![value]))
			}
			n => {
				let ids = (0..n - 1)
					.map(|i| {
						cx.decode(varint, &Args::new(), input)
							.with_context(|| format!("id {i}"))
					})
					.collect::<Result<_>>()?;
				Ok(Construction::Variant(
					Ident::new("ids"),
					vec![Expr::List(ids)],
				))
			}
		}
	}
}

fn holder_slot(native: &mir::NativeType) -> Result<&Ident> {
	native
		.fields
		.first()
		.map(|(n, _)| n)
		.ok_or_else(|| anyhow!("holder without a body field"))
}

pub fn construct_holder_rust(
	cx: &LowerCx<Rust>,
	id: TypeId,
	native: &mir::NativeType,
	c: &Construction,
) -> Result<rust::Tokens> {
	let (kind, payload) = variant_of(c)?;
	let ty = cx.names.ty(id);
	Ok(match (kind.as_str(), payload) {
		("id", [n]) => layout::call(quote!($ty::Id), vec![(cx.lower)(n)?]),
		("ids", [list]) => layout::call(quote!($ty::Ids), vec![(cx.lower)(list)?]),
		("inline", [v]) => layout::call(
			quote!($ty::Inline),
			vec![cx.names.slot_new(id, holder_slot(native)?, (cx.lower)(v)?)],
		),
		("named", [v]) => layout::call(
			quote!($ty::Named),
			vec![cx.names.slot_new(id, holder_slot(native)?, (cx.lower)(v)?)],
		),
		(k, p) => bail!("holder variant {k:?} with {} values", p.len()),
	})
}

pub fn holder_payload_js(
	cx: &LowerCx<JavaScript>,
	c: &Construction,
	typed_ids: Option<&'static str>,
) -> Result<(String, js::Tokens)> {
	let (kind, payload) = variant_of(c)?;
	let [value] = payload else {
		bail!("holder variant {kind:?} with {} values", payload.len());
	};
	let value = match (kind.as_str(), value, typed_ids) {
		("ids", Expr::List(items), Some(array)) => {
			let items = items
				.iter()
				.map(|i| (cx.lower)(i))
				.collect::<Result<Vec<_>>>()?;
			quote!(new $array($(layout::array("[", items))))
		}
		_ => (cx.lower)(value)?,
	};
	Ok((kind.as_str().to_owned(), value))
}
