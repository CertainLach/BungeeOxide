use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context as _, Result, anyhow, bail, ensure};
#[cfg(not(prefer_ir))]
use genco::lang::{Rust, rust};
#[cfg(not(prefer_ir))]
use genco::prelude::*;

use pds2_core::ast::{self, Ident};
use pds2_core::codec::builder::{int, int_bin, int_cmp, not, unit};
use pds2_core::codec::{
	Block, CodecError, CodecIr, CodecLowering, CmpOp, ConstructKind, IntBinOp, IrConst, IrExpr,
	IrPattern, IrType, LoweringCx, MirScope, Op, SizeCx,
};
#[cfg(not(prefer_ir))]
use pds2_core::generator::layout;
use pds2_core::hir::{self, HirSpecializerCtx, TypeId};
use pds2_core::mir::{self, Construction, Expr};
use pds2_core::specializer::expr::{Elaborator, ValueModel};
use pds2_core::specializer::reflect::{use_of, variant_of};
use pds2_core::specializer::{AstHir, BoxCost, VALUE, ViewPolicy, specialization_use};
#[cfg(not(prefer_ir))]
use pds2_core::specializer::{
	CodecCx, FunctionCodegen, RustCodecCx, RustCx, RustRepr, RustWireCodec,
};
use pds2_core::struct_ir::{StructEnv, StructIr, StructLowering, SumRepr, Type, Variant};
use pds2_specializer_protodef::upgrade::{NativeSig, NativeSigVariant, Upgrade, UpgradeCtx};

pub struct EntityMetadataLoop;

pub struct TopBitSetTerminatedArray;

impl StructLowering for TopBitSetTerminatedArray {
	fn view_policy(&self) -> ViewPolicy {
		ViewPolicy::Composite
	}
	fn lower_struct(&self, env: &StructEnv) -> Result<StructIr> {
		let elem = specialization_use(env.native, VALUE)
			.ok_or_else(|| anyhow!("topBitSetTerminatedArray value"))?
			.target;
		Ok(StructIr::alias(Type::seq(Type::ref_indirect(
			elem,
			Some(Ident::new(VALUE)),
		))))
	}
}

pds2_core::delegate_layout_ir!(TopBitSetTerminatedArray);
pds2_core::delegate_value_model_ir!(TopBitSetTerminatedArray);
pds2_core::delegate_lean_struct_ir!(TopBitSetTerminatedArray);
pds2_core::delegate_rust_struct_ir!(TopBitSetTerminatedArray);
pds2_core::delegate_ts_struct_ir!(TopBitSetTerminatedArray);
#[cfg(prefer_ir)]
pds2_core::delegate_rust_codec_ir!(TopBitSetTerminatedArray);

#[cfg(not(prefer_ir))]
impl<R: RustRepr, C: RustWireCodec<R>> FunctionCodegen<Rust, C, R> for TopBitSetTerminatedArray {
	fn functions(&self, ctx: &RustCx) -> Result<rust::Tokens> {
		self.codec_functions(&ctx.of_codec::<C, R>())
	}
}

#[cfg(not(prefer_ir))]
impl TopBitSetTerminatedArray {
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

impl StructLowering for RegistryEntryHolder {
	fn is_nominal(&self) -> bool {
		true
	}
	fn view_policy(&self) -> ViewPolicy {
		ViewPolicy::Composite
	}
	fn lower_struct(&self, env: &StructEnv) -> Result<StructIr> {
		let varint = specialization_use(env.native, "Id")
			.ok_or_else(|| anyhow!("registryEntryHolder needs Id"))?
			.target;
		let (iname, ity) = env
			.native
			.fields
			.first()
			.ok_or_else(|| anyhow!("registryEntryHolder needs an inline field from its body"))?;
		Ok(StructIr::nominal(Type::sum(
			vec![
				Variant::with_payload(Ident::new("id"), Type::ref_fixed(varint, None)),
				Variant::with_payload(
					Ident::new("inline"),
					Type::ref_boxable(ity.target, iname.clone(), BoxCost::Low),
				),
			],
			SumRepr::Tagged,
		)))
	}
}

pds2_core::delegate_layout_ir!(RegistryEntryHolder);
pds2_core::delegate_lean_struct_ir!(RegistryEntryHolder);
pds2_core::delegate_rust_struct_ir!(RegistryEntryHolder);
pds2_core::delegate_ts_struct_ir!(RegistryEntryHolder);
#[cfg(prefer_ir)]
pds2_core::delegate_rust_codec_ir!(RegistryEntryHolder);

#[cfg(not(prefer_ir))]
impl<R: RustRepr, C: RustWireCodec<R>> FunctionCodegen<Rust, C, R> for RegistryEntryHolder {
	fn functions(&self, ctx: &RustCx) -> Result<rust::Tokens> {
		self.codec_functions(&ctx.of_codec::<C, R>())
	}
}

#[cfg(not(prefer_ir))]
impl RegistryEntryHolder {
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

impl StructLowering for RegistryEntryHolderSet {
	fn is_nominal(&self) -> bool {
		true
	}
	fn view_policy(&self) -> ViewPolicy {
		ViewPolicy::Composite
	}
	fn view_moves(&self) -> bool {
		true
	}
	fn lower_struct(&self, env: &StructEnv) -> Result<StructIr> {
		let varint = specialization_use(env.native, "Id")
			.ok_or_else(|| anyhow!("registryEntryHolderSet needs Id"))?
			.target;
		let (nname, nty) = env
			.native
			.fields
			.first()
			.ok_or_else(|| anyhow!("registryEntryHolderSet needs a named field from its body"))?;
		Ok(StructIr::nominal(Type::sum(
			vec![
				Variant::with_payload(
					Ident::new("named"),
					Type::ref_boxable(nty.target, nname.clone(), BoxCost::Low),
				),
				Variant::with_payload(
					Ident::new("ids"),
					Type::seq(Type::ref_indirect(varint, None)),
				),
			],
			SumRepr::Tagged,
		)))
	}
}

pds2_core::delegate_layout_ir!(RegistryEntryHolderSet);
pds2_core::delegate_lean_struct_ir!(RegistryEntryHolderSet);
pds2_core::delegate_rust_struct_ir!(RegistryEntryHolderSet);
pds2_core::delegate_ts_struct_ir!(RegistryEntryHolderSet);
#[cfg(prefer_ir)]
pds2_core::delegate_rust_codec_ir!(RegistryEntryHolderSet);

#[cfg(not(prefer_ir))]
impl<R: RustRepr, C: RustWireCodec<R>> FunctionCodegen<Rust, C, R> for RegistryEntryHolderSet {
	fn functions(&self, ctx: &RustCx) -> Result<rust::Tokens> {
		self.codec_functions(&ctx.of_codec::<C, R>())
	}
}

#[cfg(not(prefer_ir))]
impl RegistryEntryHolderSet {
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

impl CodecLowering for TopBitSetTerminatedArray {
	fn lower(&self, cx: &LoweringCx) -> Result<CodecIr> {
		let value = cx.specialization_use(VALUE)?;

		let enc_scope = MirScope::for_self(cx.id);
		let mut enc = cx.block();
		let items = enc.let_val(
			"items",
			IrType::List(Box::new(IrType::Pds(value.target))),
			IrExpr::AsList(Box::new(IrExpr::SelfVal)),
		);
		let total = enc.let_val("total", IrType::INT, IrExpr::Len(Box::new(items.clone())));
		let empty_err = match cx.thrown_id("EmptyArray") {
			Ok(ty) => CodecError::Thrown {
				ty,
				value: None,
				context: Some("a top-bit terminated array needs at least one item".to_owned()),
			},
			Err(_) => CodecError::message("a top-bit terminated array needs at least one item"),
		};
		let top_bit_err = |msg: &str| match cx.thrown_id("ElementTopBitSet") {
			Ok(ty) => CodecError::Thrown {
				ty,
				value: None,
				context: Some(msg.to_owned()),
			},
			Err(_) => CodecError::message(msg),
		};
		enc.guard(int_cmp(CmpOp::Gt, total.clone(), int(0)), empty_err);
		enc.for_each(items, "item", IrType::Pds(value.target), |b, item, idx| {
			let mut cap = b.sub();
			cx.encode_use(&mut cap, value, item, &enc_scope)?;
			let buf = b.let_(
				"buf",
				IrType::Bytes,
				Op::CaptureEncode {
					wire: pds2_core::specializer::Wire::Bytes,
					body: cap.finish_unit(),
				},
			);
			b.guard(
				int_cmp(CmpOp::Gt, IrExpr::Len(Box::new(buf.clone())), int(0)),
				top_bit_err("item encodes to no bytes"),
			);
			let first = b.let_val(
				"first",
				IrType::INT,
				IrExpr::Index {
					target: Box::new(buf.clone()),
					index: Box::new(int(0)),
				},
			);
			b.guard(
				int_cmp(
					CmpOp::Eq,
					int_bin(IntBinOp::BitAnd, first.clone(), int(0x80)),
					int(0),
				),
				top_bit_err("item already sets the top bit"),
			);
			let out_buf = IrExpr::Cond {
				cond: Box::new(int_cmp(
					CmpOp::Lt,
					int_bin(IntBinOp::Add, idx, int(1)),
					total.clone(),
				)),
				then_val: Box::new(IrExpr::WithByteAt {
					bytes: Box::new(buf.clone()),
					index: Box::new(int(0)),
					val: Box::new(int_bin(IntBinOp::BitOr, first, int(0x80))),
				}),
				else_val: Box::new(buf),
			};
			b.do_(Op::WriteBytes(out_buf));
			Ok(())
		})?;

		let dec_scope = MirScope::empty();
		let mut dec = cx.block();
		let items = dec.let_mut(
			"items",
			IrType::List(Box::new(IrType::Pds(value.target))),
			IrExpr::Const(IrConst::EmptyList(IrType::Pds(value.target))),
		);
		let mut loop_blk = dec.sub();
		let rest_var = cx.fresh_var();
		let mut peek = loop_blk.sub();
		peek.guard(
			int_cmp(
				CmpOp::Gt,
				IrExpr::Len(Box::new(IrExpr::Var(rest_var))),
				int(0),
			),
			CodecError::runtime_ctx("NotEnoughData", "top-bit terminated item is missing"),
		);
		let first = peek.let_val(
			"first",
			IrType::INT,
			IrExpr::Index {
				target: Box::new(IrExpr::Var(rest_var)),
				index: Box::new(int(0)),
			},
		);
		let more = peek.let_val(
			"more",
			IrType::Bool,
			int_cmp(
				CmpOp::Ne,
				int_bin(IntBinOp::BitAnd, first.clone(), int(0x80)),
				int(0),
			),
		);
		let masked = peek.let_val(
			"masked",
			IrType::Bytes,
			IrExpr::WithByteAt {
				bytes: Box::new(IrExpr::Var(rest_var)),
				index: Box::new(int(0)),
				val: Box::new(int_bin(IntBinOp::BitAnd, first, int(0x7f))),
			},
		);
		let mut sub = peek.sub();
		let item = cx.decode_use(&mut sub, "item", value, &dec_scope)?;
		let decoded = peek.let_(
			"decoded",
			IrType::Tuple(vec![IrType::Pds(value.target), IrType::INT]),
			Op::DecodeFrom {
				wire: pds2_core::specializer::Wire::Bytes,
				buf: masked,
				body: sub.finish(item),
			},
		);
		let item_val = IrExpr::TupleGet {
			tuple: Box::new(decoded.clone()),
			index: 0,
		};
		let consumed = IrExpr::TupleGet {
			tuple: Box::new(decoded),
			index: 1,
		};
		let step = loop_blk.let_(
			"step",
			IrType::Tuple(vec![IrType::Pds(value.target), IrType::Bool]),
			Op::PeekAndConsume {
				rest_var,
				body: peek.finish(IrExpr::Tuple(vec![
					IrExpr::Tuple(vec![item_val, more]),
					consumed,
				])),
			},
		);
		loop_blk.assign(
			items,
			IrExpr::ListPush {
				list: Box::new(IrExpr::Var(items)),
				item: Box::new(IrExpr::TupleGet {
					tuple: Box::new(step.clone()),
					index: 0,
				}),
			},
		);
		loop_blk.if_then(
			not(IrExpr::TupleGet {
				tuple: Box::new(step),
				index: 1,
			}),
			|b| {
				b.break_(unit());
				Ok(())
			},
		)?;
		dec.do_(Op::Loop {
			body: loop_blk.finish_unit(),
		});
		let ret = IrExpr::Construct {
			ty: cx.id,
			kind: ConstructKind::ListExpr(Box::new(IrExpr::Var(items))),
		};
		Ok(cx.ir(enc.finish_unit(), dec.finish(ret)))
	}
}

impl CodecLowering for RegistryEntryHolder {
	fn min_size(&self, cx: &SizeCx, _id: TypeId, native: &mir::NativeType) -> usize {
		pds2_core::specializer::specialization_use(native, "Id")
			.map_or(0, |id| cx.min_size(id.target))
	}
	fn lower(&self, cx: &LoweringCx) -> Result<CodecIr> {
		let varint = cx.specialization_use("Id")?.target;
		let (_, body_ty) = cx
			.native
			.fields
			.first()
			.ok_or_else(|| anyhow!("no body field"))?;

		let enc_scope = MirScope::for_self(cx.id);
		let mut enc = cx.block();
		let id_var = cx.fresh_var();
		let mut id_blk = enc.sub();
		cx.encode_type(
			&mut id_blk,
			varint,
			IrExpr::Number {
				ty: varint,
				val: Box::new(int_bin(
					IntBinOp::Add,
					IrExpr::AsInt(Box::new(IrExpr::Var(id_var))),
					int(1),
				)),
			},
		)?;
		let val_var = cx.fresh_var();
		let mut inline_blk = enc.sub();
		cx.encode_type(
			&mut inline_blk,
			varint,
			IrExpr::Number {
				ty: varint,
				val: Box::new(int(0)),
			},
		)?;
		cx.encode_use(&mut inline_blk, body_ty, IrExpr::Var(val_var), &enc_scope)?;
		enc.do_(Op::Match {
			scrutinee: IrExpr::SelfVal,
			arms: vec![
				(
					IrPattern::Variant {
						name: Ident::new("id"),
						payloads: vec![IrPattern::Bind(id_var, IrType::Pds(varint))],
					},
					id_blk.finish_unit(),
				),
				(
					IrPattern::Variant {
						name: Ident::new("inline"),
						payloads: vec![IrPattern::Bind(val_var, IrType::Pds(body_ty.target))],
					},
					inline_blk.finish_unit(),
				),
			],
		});

		let dec_scope = MirScope::empty();
		let mut dec = cx.block();
		let n_raw = cx.decode_type(&mut dec, "n_raw", varint)?;
		let n = dec.let_val("n", IrType::INT, IrExpr::AsInt(Box::new(n_raw)));
		let mut inline_dec = dec.sub();
		let value = cx.decode_use(&mut inline_dec, "value", body_ty, &dec_scope)?;
		let id_dec = Block::ret(IrExpr::Construct {
			ty: cx.id,
			kind: ConstructKind::Variant(
				Ident::new("id"),
				vec![IrExpr::Number {
					ty: varint,
					val: Box::new(int_bin(IntBinOp::Sub, n.clone(), int(1))),
				}],
			),
		});
		let ret = dec.let_(
			"holder",
			IrType::Pds(cx.id),
			Op::If {
				cond: int_cmp(CmpOp::Eq, n, int(0)),
				then_blk: inline_dec.finish(IrExpr::Construct {
					ty: cx.id,
					kind: ConstructKind::Variant(Ident::new("inline"), vec![value]),
				}),
				else_blk: id_dec,
			},
		);
		Ok(cx.ir(enc.finish_unit(), dec.finish(ret)))
	}
}

impl CodecLowering for RegistryEntryHolderSet {
	fn min_size(&self, cx: &SizeCx, _id: TypeId, native: &mir::NativeType) -> usize {
		pds2_core::specializer::specialization_use(native, "Id")
			.map_or(0, |id| cx.min_size(id.target))
	}
	fn lower(&self, cx: &LoweringCx) -> Result<CodecIr> {
		let varint = cx.specialization_use("Id")?.target;
		let (_, body_ty) = cx
			.native
			.fields
			.first()
			.ok_or_else(|| anyhow!("no body field"))?;

		let enc_scope = MirScope::for_self(cx.id);
		let mut enc = cx.block();
		let ids_var = cx.fresh_var();
		let mut ids_blk = enc.sub();
		let ids = ids_blk.let_val(
			"ids",
			IrType::List(Box::new(IrType::Pds(varint))),
			IrExpr::AsList(Box::new(IrExpr::Var(ids_var))),
		);
		cx.encode_type(
			&mut ids_blk,
			varint,
			IrExpr::Number {
				ty: varint,
				val: Box::new(int_bin(
					IntBinOp::Add,
					IrExpr::Len(Box::new(ids.clone())),
					int(1),
				)),
			},
		)?;
		ids_blk.for_each(ids, "id", IrType::Pds(varint), |b, id, _| {
			cx.encode_type(b, varint, id)
		})?;
		let val_var = cx.fresh_var();
		let mut named_blk = enc.sub();
		cx.encode_type(
			&mut named_blk,
			varint,
			IrExpr::Number {
				ty: varint,
				val: Box::new(int(0)),
			},
		)?;
		cx.encode_use(&mut named_blk, body_ty, IrExpr::Var(val_var), &enc_scope)?;
		enc.do_(Op::Match {
			scrutinee: IrExpr::SelfVal,
			arms: vec![
				(
					IrPattern::Variant {
						name: Ident::new("ids"),
						payloads: vec![IrPattern::Bind(
							ids_var,
							IrType::List(Box::new(IrType::Pds(varint))),
						)],
					},
					ids_blk.finish_unit(),
				),
				(
					IrPattern::Variant {
						name: Ident::new("named"),
						payloads: vec![IrPattern::Bind(val_var, IrType::Pds(body_ty.target))],
					},
					named_blk.finish_unit(),
				),
			],
		});

		let dec_scope = MirScope::empty();
		let mut dec = cx.block();
		let n_raw = cx.decode_type(&mut dec, "n_raw", varint)?;
		let n = dec.let_val("n", IrType::INT, IrExpr::AsInt(Box::new(n_raw)));
		dec.guard(
			int_cmp(CmpOp::Ge, n.clone(), int(0)),
			CodecError::runtime_ctx("InvalidLength", "count is negative"),
		);
		let mut named_dec = dec.sub();
		let value = cx.decode_use(&mut named_dec, "value", body_ty, &dec_scope)?;
		let mut ids_dec = dec.sub();
		let ids = ids_dec.let_mut(
			"ids",
			IrType::List(Box::new(IrType::Pds(varint))),
			IrExpr::Const(IrConst::EmptyList(IrType::Pds(varint))),
		);
		ids_dec.repeat(int_bin(IntBinOp::Sub, n.clone(), int(1)), |b, _| {
			let id = cx.decode_type(b, "id", varint)?;
			b.assign(
				ids,
				IrExpr::ListPush {
					list: Box::new(IrExpr::Var(ids)),
					item: Box::new(id),
				},
			);
			Ok(())
		})?;
		let ret = dec.let_(
			"set",
			IrType::Pds(cx.id),
			Op::If {
				cond: int_cmp(CmpOp::Eq, n, int(0)),
				then_blk: named_dec.finish(IrExpr::Construct {
					ty: cx.id,
					kind: ConstructKind::Variant(Ident::new("named"), vec![value]),
				}),
				else_blk: ids_dec.finish(IrExpr::Construct {
					ty: cx.id,
					kind: ConstructKind::Variant(
						Ident::new("ids"),
						vec![IrExpr::PdsList(Box::new(IrExpr::Var(ids)))],
					),
				}),
			},
		);
		Ok(cx.ir(enc.finish_unit(), dec.finish(ret)))
	}
}

fn holder_slot(native: &mir::NativeType) -> Result<&Ident> {
	native
		.fields
		.first()
		.map(|(n, _)| n)
		.ok_or_else(|| anyhow!("holder without a body field"))
}
