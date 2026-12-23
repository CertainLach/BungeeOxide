use std::collections::BTreeSet;

use anyhow::{Context as _, Result, anyhow, bail, ensure};
use pds2_core::ast::{self, Ident};
use pds2_core::codec::builder::{int, int_bin, int_cmp};
use pds2_core::codec::{
	Block, CodecError, CodecIr, CodecLowering, CmpOp, ConstructKind, IntBinOp, IrConst, IrExpr,
	IrPattern, IrType, LoweringCx, MirScope, Op,
};
use pds2_core::hir::{self, HirSpecializerCtx, TypeId};
use pds2_core::mir::{self, Construction, Expr};
use pds2_core::specializer::expr::{Elaborator, ValueModel};
use pds2_core::specializer::reflect::{use_of, variant_of};
use pds2_core::specializer::{AstHir, BoxCost, ViewPolicy, specialization_use};
use pds2_core::struct_ir::{StructEnv, StructIr, StructLowering, SumRepr, Type, Variant};
use pds2_specializer_protodef::upgrade::{
	NativeSig, NativeSigVariant, Upgrade, UpgradeCtx, declare,
};

fn typed_fields() -> Vec<ast::Statement> {
	vec![ast::Statement::simple(
		declare("item", "field")
			.block(ast::Block {
				statements: vec![ast::Statement::simple(declare("type", "Value").build_values())],
				..Default::default()
			})
			.build_values(),
	)]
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

fn holder_slot(native: &mir::NativeType) -> Result<&Ident> {
	native
		.fields
		.first()
		.map(|(n, _)| n)
		.ok_or_else(|| anyhow!("holder without a body field"))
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

#[derive(Clone, Copy)]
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

impl Upgrade for RegistryEntryHolder {
	fn name(&self) -> String {
		"registryEntryHolder".to_owned()
	}

	fn sig(&self) -> NativeSig {
		NativeSig {
			specializer: Some("minecraft_data::registryEntryHolder".to_owned()),
			default: NativeSigVariant {
				args: BTreeSet::from_iter(["baseName".to_owned()]),
				accepts_body: Some(typed_fields()),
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

impl ValueModel for RegistryEntryHolder {
	fn variant(&self, native: &mir::NativeType, name: &Ident) -> Option<(Ident, TypeId)> {
		let (field, body) = native.fields.first()?;
		if name == field {
			return Some((Ident::new("inline"), body.target));
		}
		if name.as_str() == "id" {
			let id = specialization_use(native, "Id")?;
			return Some((name.clone(), id.target));
		}
		None
	}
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

impl CodecLowering for RegistryEntryHolder {
	fn lower(&self, cx: &LoweringCx) -> Result<CodecIr> {
		let id_ty = cx.specialization_use("Id")?.target;
		let varint = cx.resolve(id_ty);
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
						payloads: vec![IrPattern::Bind(id_var, IrType::Pds(id_ty))],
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
					ty: id_ty,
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

#[derive(Clone, Copy)]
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

impl Upgrade for RegistryEntryHolderSet {
	fn name(&self) -> String {
		"registryEntryHolderSet".to_owned()
	}
	fn sig(&self) -> NativeSig {
		NativeSig {
			specializer: Some("minecraft_data::registryEntryHolderSet".to_owned()),
			default: NativeSigVariant {
				args: BTreeSet::from_iter(["baseName".to_owned()]),
				accepts_body: Some(typed_fields()),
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

impl ValueModel for RegistryEntryHolderSet {
	fn variant(&self, native: &mir::NativeType, name: &Ident) -> Option<(Ident, TypeId)> {
		let (field, body) = native.fields.first()?;
		if name == field {
			return Some((Ident::new("named"), body.target));
		}
		None
	}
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

impl CodecLowering for RegistryEntryHolderSet {
	fn reserves(&self) -> bool {
		true
	}
	fn lower(&self, cx: &LoweringCx) -> Result<CodecIr> {
		let id_ty = cx.specialization_use("Id")?.target;
		let varint = cx.resolve(id_ty);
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
			IrType::List(Box::new(IrType::Pds(id_ty))),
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
		ids_blk.for_each(ids, "id", IrType::Pds(id_ty), |b, id, _| {
			cx.encode_type(b, id_ty, id)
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
							IrType::List(Box::new(IrType::Pds(id_ty))),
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
			IrType::List(Box::new(IrType::Pds(id_ty))),
			IrExpr::Const(IrConst::EmptyList(IrType::Pds(id_ty))),
		);
		ids_dec.repeat(int_bin(IntBinOp::Sub, n.clone(), int(1)), |b, _| {
			let id = cx.decode_type(b, "id", id_ty)?;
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

#[cfg(prefer_ir)]
pds2_core::delegate_rust_codec_ir!(RegistryEntryHolder);
#[cfg(prefer_ir)]
pds2_core::delegate_rust_codec_ir!(RegistryEntryHolderSet);
#[cfg(prefer_ir)]
pds2_core::delegate_ts_codec_ir!(RegistryEntryHolder);
#[cfg(prefer_ir)]
pds2_core::delegate_ts_codec_ir!(RegistryEntryHolderSet);

#[cfg(not(prefer_ir))]
mod manual {
	use anyhow::{Result, bail};
	use genco::lang::{Rust, rust};
	use genco::prelude::*;
	use pds2_core::generator::common::resolve_alias;
	use pds2_core::generator::layout;
	use pds2_core::lang::JavaScript;
	use pds2_core::specializer::ts::{Ctx, Tokens, pds, typed_array};
	use pds2_core::specializer::{
		CodecCx, FunctionCodegen, RustCodecCx, RustCx, RustRepr, RustWireCodec, TsCodecCx,
		TsDefault, TsWireCodec,
	};

	use super::{RegistryEntryHolder, RegistryEntryHolderSet};

	impl<R: RustRepr, C: RustWireCodec<R>> FunctionCodegen<Rust, C, R> for RegistryEntryHolder {
		fn functions(&self, ctx: &RustCx) -> Result<rust::Tokens> {
			self.codec_functions(&ctx.of_codec::<C, R>())
		}
	}

	impl RegistryEntryHolder {
		fn codec_functions(&self, ctx: &RustCodecCx) -> Result<rust::Tokens> {
			let id_ty = ctx.core.specialization("Id")?;
			let varint = resolve_alias(ctx.core.types, id_ty);
			let nominal = ctx.core.types.nominal(id_ty).is_some();
			let raw = &quote!(id$(if nominal => .0));
			let new_id = match nominal {
				true => quote!($(ctx.core.names.ty(id_ty))(n - 1)),
				false => quote!(n - 1),
			};
			let (_, poutput, presult) = ctx.io();
			let (poutput, presult) = (&poutput, &presult);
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
				pub fn $(ctx.func("serialize"))$(ctx.ser_generics())(_0: &$this, output: &mut $poutput) -> $presult<()>$(ctx.ser_where()) {
					match _0 {
						Ty::Id(id) => $(ctx.core.names.serialize(varint))(&($raw + 1), output),
						Ty::Inline(v) => {
							$(ctx.core.names.serialize(varint))(&0, output)?;
							$(ctx.core.names.serialize(ity))(v, output)
						}
					}
				}

				pub fn $(ctx.func("deserialize"))$(ctx.de_generics())$(ctx.de_params(quote!(input: &mut $(ctx.input())))) -> $presult<$this>$(ctx.de_where()) {
					let n = $(ctx.core.names.deserialize(varint))(input)?;
					Ok(if n == 0 {
						Ty::Inline($read_inline)
					} else {
						Ty::Id($new_id)
					})
				}

				pub fn $(ctx.func("size_of"))$(ctx.size_generics())(_0: &$this$(ctx.size_context())) -> usize$(ctx.size_where()) {
					match _0 {
						Ty::Id(id) => $(ctx.core.names.sized(varint, quote!(&($raw + 1)))),
						$inline_size
					}
				}
			})
		}
	}

	impl<R: RustRepr, C: RustWireCodec<R>> FunctionCodegen<Rust, C, R> for RegistryEntryHolderSet {
		fn functions(&self, ctx: &RustCx) -> Result<rust::Tokens> {
			self.codec_functions(&ctx.of_codec::<C, R>())
		}
	}

	impl RegistryEntryHolderSet {
		fn codec_functions(&self, ctx: &RustCodecCx) -> Result<rust::Tokens> {
			let id_ty = ctx.core.specialization("Id")?;
			let varint = resolve_alias(ctx.core.types, id_ty);
			let (_, poutput, presult) = ctx.io();
			let (poutput, presult) = (&poutput, &presult);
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
				pub fn $(ctx.func("serialize"))$(ctx.ser_generics())(_0: &$this, output: &mut $poutput) -> $presult<()>$(ctx.ser_where()) {
					match _0 {
						Ty::Named(v) => {
							$(ctx.core.names.serialize(varint))(&0, output)?;
							$(ctx.core.names.serialize(nty))(v, output)
						}
						Ty::Ids(ids) => {
							$write_len?;
							for id in ids.iter() {
								$(ctx.core.names.serialize(id_ty))(id, output)?;
							}
							Ok(())
						}
					}
				}

				pub fn $(ctx.func("deserialize"))$(ctx.de_generics())$(ctx.de_params(quote!(input: &mut $(ctx.input())))) -> $presult<$this>$(ctx.de_where()) {
					let n: usize = $read_len
					Ok(if n == 0 {
						Ty::Named($read_named)
					} else {
						Ty::Ids(input.list(n - 1, 1, $(ctx.core.names.deserialize(id_ty)))?)
					})
				}

				pub fn $(ctx.func("size_of"))$(ctx.size_generics())(_0: &$this$(ctx.size_context())) -> usize$(ctx.size_where()) {
					match _0 {
						Ty::Named(v) => 1 + $(ctx.core.names.sized(nty, quote!(v))),
						Ty::Ids(ids) => {
							let mut n = $len_size;
							for id in ids.iter() {
								n += $(ctx.core.names.sized(id_ty, quote!(id)));
							}
							n
						}
					}
				}
			})
		}
	}

	impl<C: TsWireCodec> FunctionCodegen<JavaScript, C, TsDefault> for RegistryEntryHolder {
		fn functions(&self, ctx: &Ctx) -> Result<Tokens> {
			self.ts_codec_functions(&ctx.of_codec::<C>())
		}
	}

	impl RegistryEntryHolder {
		fn ts_codec_functions(&self, ctx: &TsCodecCx) -> Result<Tokens> {
			let id_ty = ctx.core.specialization("Id")?;
			let varint = resolve_alias(ctx.core.types, id_ty);
			let new_id = match ctx.core.types.nominal(id_ty) {
				Some(_) => quote!((n - 1) as $(ctx.core.names.ty(id_ty))),
				None => quote!(n - 1),
			};
			let Some((iname, ity_use)) = ctx.core.native.fields.first() else {
				bail!("registryEntryHolder needs an inline field from its body");
			};
			let ity = ity_use.target;
			let read_inline = ctx.core.slot_new(iname, ctx.deserialize_call(ity_use));
			let (pinput, poutput) = (&ctx.input(), &ctx.output());
			Ok(quote! {
				export function $(ctx.func("serialize"))(_0: Ty, output: $poutput): void {
					switch (_0.kind) {
						case "id":
							$(ctx.core.names.serialize(varint))(_0.value + 1, output);
							return;
						case "inline":
							$(ctx.core.names.serialize(varint))(0, output);
							$(ctx.core.names.serialize(ity))(_0.value, output);
							return;
					}
				}

				export function $(ctx.func("deserialize"))$(ctx.de_params(quote!(input: $pinput))): Ty {
					const n = $(ctx.core.names.deserialize(varint))(input);
					return n === 0
						? $(layout::record(quote!(), vec![quote!(kind: "inline"), quote!(value: $read_inline)]))
						: { kind: "id", value: $new_id };
				}

				export function $(ctx.func("size_of"))(_0: Ty$(ctx.size_context())): number {
					switch (_0.kind) {
						case "id":
							return $(ctx.core.names.sized(varint, quote!(_0.value + 1)));
						case "inline":
							return $(layout::fill(vec![quote!($(ctx.core.names.sized(varint, quote!(0)))), quote!($(ctx.core.names.sized(ity, quote!(_0.value))))], "+", 3 * layout::TS_TAB + 7, 3, quote!(;)))
					}
				}
			})
		}
	}

	impl<C: TsWireCodec> FunctionCodegen<JavaScript, C, TsDefault> for RegistryEntryHolderSet {
		fn functions(&self, ctx: &Ctx) -> Result<Tokens> {
			self.ts_codec_functions(&ctx.of_codec::<C>())
		}
	}

	impl RegistryEntryHolderSet {
		fn ts_codec_functions(&self, ctx: &TsCodecCx) -> Result<Tokens> {
			let id_ty = ctx.core.specialization("Id")?;
			let varint = resolve_alias(ctx.core.types, id_ty);
			let Some((nname, nty_use)) = ctx.core.native.fields.first() else {
				bail!("registryEntryHolderSet needs a named field from its body");
			};
			let nty = nty_use.target;
			let read_named = ctx.core.slot_new(nname, ctx.deserialize_call(nty_use));
			let (pinput, poutput, perror) = (
				&ctx.input(),
				&ctx.output(),
				&pds(ctx.core.names, "errors"),
			);
			let new_ids = match typed_array(ctx.core.names, id_ty) {
				Some(a) => quote!(new $a(count)),
				None => quote!(new Array<$(ctx.core.names.ty(id_ty))>(count)),
			};
			Ok(quote! {
				export function $(ctx.func("serialize"))(_0: Ty, output: $poutput): void {
					switch (_0.kind) {
						case "named":
							$(ctx.core.names.serialize(varint))(0, output);
							$(ctx.core.names.serialize(nty))(_0.value, output);
							return;
						case "ids":
							$(ctx.core.names.serialize(varint))(_0.value.length + 1, output);
							for (const id of _0.value) {
								$(ctx.core.names.serialize(id_ty))(id, output);
							}
							return;
					}
				}

				export function $(ctx.func("deserialize"))$(ctx.de_params(quote!(input: $pinput))): Ty {
					const n = $(ctx.core.names.deserialize(varint))(input);
					if (n === 0) {
						return { kind: "named", value: $read_named };
					}
					const count = n - 1;
					if (count < 0 || count > input.remaining()) {
						throw new $perror.InvalidLength.Error();
					}
					const ids = $new_ids;
					for (let i = 0; i < count; i++) {
						ids[i] = $(ctx.core.names.deserialize(id_ty))(input);
					}
					return { kind: "ids", value: ids };
				}

				export function $(ctx.func("size_of"))(_0: Ty$(ctx.size_context())): number {
					switch (_0.kind) {
						case "named":
							return 1 + $(ctx.core.names.sized(nty, quote!(_0.value)));
						case "ids": {
							let n = $(ctx.core.names.sized(varint, quote!(_0.value.length + 1)));
							for (const id of _0.value) {
								n += $(ctx.core.names.sized(id_ty, quote!(id)));
							}
							return n;
						}
					}
				}
			})
		}
	}
}
