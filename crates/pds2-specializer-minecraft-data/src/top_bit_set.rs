use anyhow::{Result, anyhow};
use pds2_core::ast::Ident;
use pds2_core::codec::builder::{int, int_bin, int_cmp, not, unit};
use pds2_core::codec::{
	CodecError, CodecIr, CodecLowering, CmpOp, ConstructKind, IntBinOp, IrConst, IrExpr, IrType,
	LoweringCx, MirScope, Op,
};
use pds2_core::specializer::{VALUE, ViewPolicy, Wire, specialization_use};
use pds2_core::struct_ir::{StructEnv, StructIr, StructLowering, Type};
use pds2_specializer_protodef::upgrade::{NativeSig, NativeSigVariant, Upgrade};

#[derive(Clone, Copy)]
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
					wire: Wire::Bytes,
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
				wire: Wire::Bytes,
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

#[cfg(prefer_ir)]
pds2_core::delegate_rust_codec_ir!(TopBitSetTerminatedArray);
#[cfg(prefer_ir)]
pds2_core::delegate_ts_codec_ir!(TopBitSetTerminatedArray);

#[cfg(not(prefer_ir))]
mod manual {
	use anyhow::{Context as _, Result};
	use genco::lang::{Rust, rust};
	use genco::prelude::*;
	use pds2_core::lang::JavaScript;
	use pds2_core::specializer::ts::{Ctx, Tokens, from_list, pds};
	use pds2_core::specializer::{
		CodecCx, FunctionCodegen, RustCodecCx, RustCx, RustRepr, RustWireCodec, TsCodecCx,
		TsDefault, TsWireCodec, VALUE,
	};

	use super::TopBitSetTerminatedArray;

	impl<R: RustRepr, C: RustWireCodec<R>> FunctionCodegen<Rust, C, R> for TopBitSetTerminatedArray {
		fn functions(&self, ctx: &RustCx) -> Result<rust::Tokens> {
			self.codec_functions(&ctx.of_codec::<C, R>())
		}
	}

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

	impl<C: TsWireCodec> FunctionCodegen<JavaScript, C, TsDefault> for TopBitSetTerminatedArray {
		fn functions(&self, ctx: &Ctx) -> Result<Tokens> {
			self.ts_codec_functions(&ctx.of_codec::<C>())
		}
	}

	impl TopBitSetTerminatedArray {
		fn ts_codec_functions(&self, ctx: &TsCodecCx) -> Result<Tokens> {
			let value_use = ctx
				.core
				.specialization_use(VALUE)
				.context("topBitSetTerminatedArray value")?;
			let value = value_use.target;
			let (pinput, poutput) = (&ctx.input(), &ctx.output());
			Ok(quote! {
				export function $(ctx.func("serialize"))(_0: Ty, output: $poutput): void {
					if (_0.length === 0) {
						throw new $(ctx.core.names.item(ctx.core.thrown_id("EmptyArray")?, "Error"))();
					}
					for (let i = 0; i < _0.length; i++) {
						const item = new $(pds(ctx.core.names, "Output"))();
						$(ctx.core.names.serialize(value))(_0[i], item);
						const bytes = item.into_inner();
						if (bytes.length === 0 || (bytes[0] & 0x80) !== 0) {
							throw new $(ctx.core.names.item(ctx.core.thrown_id("ElementTopBitSet")?, "Error"))();
						}
						if (i + 1 < _0.length) {
							bytes[0] |= 0x80;
						}
						output.write(bytes);
					}
				}

				export function $(ctx.func("deserialize"))$(ctx.de_params(quote!(input: $pinput))): Ty {
					const out: Array<$(ctx.core.names.ty(value))> = [];
					while (true) {
						const more = (input.peek() & 0x80) !== 0;
						input.mask_next(0x7f);
						out.push($(ctx.deserialize_call(value_use)));
						if (!more) {
							return $(from_list(ctx, value));
						}
					}
				}

				export function $(ctx.func("size_of"))(_0: Ty$(ctx.size_context())): number {
					let n = 0;
					for (const e of _0) {
						n += $(ctx.core.names.sized(value, quote!(e)));
					}
					return n;
				}
			})
		}
	}
}
