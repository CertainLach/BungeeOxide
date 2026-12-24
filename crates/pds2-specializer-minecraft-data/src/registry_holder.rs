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

pds2_core::delegate_rust_codec_ir!(RegistryEntryHolder);
pds2_core::delegate_rust_codec_ir!(RegistryEntryHolderSet);
pds2_core::delegate_ts_codec_ir!(RegistryEntryHolder);
pds2_core::delegate_ts_codec_ir!(RegistryEntryHolderSet);

