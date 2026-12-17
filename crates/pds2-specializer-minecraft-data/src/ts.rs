use anyhow::{Context as _, Result, bail};
use genco::prelude::*;
use pds2_core::lang::JavaScript;

use pds2_core::generator::layout;
use pds2_core::hir::TypeId;
use pds2_core::mir;
use pds2_core::specializer::ts::{
	Ctx, Tokens, array_ty, construct_array, from_list, pds, typed_array, value_of,
};
use pds2_core::specializer::{
	CodecCx, FunctionCodegen, LowerCx, Names, StructCodegen, VALUE, TsCodecCx, TsDefault, TsWireCodec,
};

use crate::natives::{RegistryEntryHolder, RegistryEntryHolderSet, TopBitSetTerminatedArray};
use pds2_specializer_protodef::union::object_type;

impl StructCodegen<JavaScript, TsDefault> for RegistryEntryHolder {
	fn construct(
		&self,
		cx: &LowerCx<JavaScript>,
		_id: TypeId,
		_native: &mir::NativeType,
		c: &mir::Construction,
	) -> Result<Tokens> {
		let (kind, value) = crate::natives::holder_payload_js(cx, c, None)?;
		Ok(layout::record(
			quote!(),
			vec![quote!(kind: $(quoted(kind))), quote!(value: $value)],
		))
	}
	fn declare(&self, ctx: &Ctx) -> Result<Tokens> {
		self.ts_declaration(ctx)
	}
}

impl<C: TsWireCodec> FunctionCodegen<JavaScript, C, TsDefault> for RegistryEntryHolder {
	fn functions(&self, ctx: &Ctx) -> Result<Tokens> {
		self.ts_codec_functions(&ctx.of_codec::<C>())
	}
}

impl RegistryEntryHolder {
	fn ts_declaration(&self, ctx: &Ctx) -> Result<Tokens> {
		let varint = ctx.core.specialization("Id")?;
		let Some((iname, ity_use)) = ctx.core.native.fields.first() else {
			bail!("registryEntryHolder needs an inline field from its body");
		};
		let ity = ity_use.target;
		Ok(quote! {
			$((ctx.code.args_struct)())

			export type Ty =
				| $(object_type(vec![quote!(kind: "id"), quote!(value: $(ctx.core.names.ty(varint)))]))
				| $(object_type(vec![quote!(kind: "inline"), quote!(value: $(ctx.core.slot_ty(iname, ity)))]));
		})
	}
	fn ts_codec_functions(&self, ctx: &TsCodecCx) -> Result<Tokens> {
		let varint = ctx.core.specialization("Id")?;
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
					: { kind: "id", value: n - 1 };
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

impl StructCodegen<JavaScript, TsDefault> for RegistryEntryHolderSet {
	fn construct(
		&self,
		cx: &LowerCx<JavaScript>,
		_id: TypeId,
		_native: &mir::NativeType,
		c: &mir::Construction,
	) -> Result<Tokens> {
		let varint = cx
			.types
			.0
			.iter()
			.find(|(_, d)| d.name.readable_name() == "varint")
			.map(|(id, _)| *id);
		let typed = varint.and_then(|v| typed_array(cx.names, v));
		let (kind, value) = crate::natives::holder_payload_js(cx, c, typed)?;
		Ok(layout::record(
			quote!(),
			vec![quote!(kind: $(quoted(kind))), quote!(value: $value)],
		))
	}
	fn declare(&self, ctx: &Ctx) -> Result<Tokens> {
		self.ts_declaration(ctx)
	}
}

impl<C: TsWireCodec> FunctionCodegen<JavaScript, C, TsDefault> for RegistryEntryHolderSet {
	fn functions(&self, ctx: &Ctx) -> Result<Tokens> {
		self.ts_codec_functions(&ctx.of_codec::<C>())
	}
}

impl RegistryEntryHolderSet {
	fn ts_declaration(&self, ctx: &Ctx) -> Result<Tokens> {
		let varint = ctx.core.specialization("Id")?;
		let Some((nname, nty_use)) = ctx.core.native.fields.first() else {
			bail!("registryEntryHolderSet needs a named field from its body");
		};
		let nty = nty_use.target;
		let ids_ty = array_ty(ctx.core.names, varint);
		Ok(quote! {
			$((ctx.code.args_struct)())

			export type Ty =
				| $(object_type(vec![quote!(kind: "named"), quote!(value: $(ctx.core.slot_ty(nname, nty)))]))
				| $(object_type(vec![quote!(kind: "ids"), quote!(value: $(&ids_ty))]));
		})
	}
	fn ts_codec_functions(&self, ctx: &TsCodecCx) -> Result<Tokens> {
		let varint = ctx.core.specialization("Id")?;
		let Some((nname, nty_use)) = ctx.core.native.fields.first() else {
			bail!("registryEntryHolderSet needs a named field from its body");
		};
		let nty = nty_use.target;
		let read_named = ctx.core.slot_new(nname, ctx.deserialize_call(nty_use));
		let (pinput, poutput, perror) = (
			&ctx.input(),
			&ctx.output(),
			&pds(ctx.core.names, "PdsError"),
		);
		let new_ids = match typed_array(ctx.core.names, varint) {
			Some(a) => quote!(new $a(count)),
			None => quote!(new Array<$(ctx.core.names.ty(varint))>(count)),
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
							$(ctx.core.names.serialize(varint))(id, output);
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
					throw new $perror("InvalidValue", "invalid id set length");
				}
				const ids = $new_ids;
				for (let i = 0; i < count; i++) {
					ids[i] = $(ctx.core.names.deserialize(varint))(input);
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
							n += $(ctx.core.names.sized(varint, quote!(id)));
						}
						return n;
					}
				}
			}
		})
	}
}

impl StructCodegen<JavaScript, TsDefault> for TopBitSetTerminatedArray {
	fn construct(
		&self,
		cx: &LowerCx<JavaScript>,
		_id: TypeId,
		native: &mir::NativeType,
		c: &mir::Construction,
	) -> Result<Tokens> {
		construct_array(cx, native, c)
	}
	fn inline_ty(
		&self,
		_id: TypeId,
		native: &mir::NativeType,
		names: &dyn Names<JavaScript>,
	) -> Option<Tokens> {
		Some(array_ty(names, value_of(native)?))
	}
	fn declare(&self, ctx: &Ctx) -> Result<Tokens> {
		self.ts_declaration(ctx)
	}
}

impl<C: TsWireCodec> FunctionCodegen<JavaScript, C, TsDefault> for TopBitSetTerminatedArray {
	fn functions(&self, ctx: &Ctx) -> Result<Tokens> {
		self.ts_codec_functions(&ctx.of_codec::<C>())
	}
}

impl TopBitSetTerminatedArray {
	fn ts_declaration(&self, ctx: &Ctx) -> Result<Tokens> {
		ctx.core
			.specialization_use(VALUE)
			.context("topBitSetTerminatedArray value")?;
		let ty = self
			.inline_ty(ctx.core.id, ctx.core.native, ctx.core.names)
			.context("topBitSetTerminatedArray type")?;
		Ok(quote! {
			$((ctx.code.args_struct)())

			export type Ty = $ty;
		})
	}
	fn ts_codec_functions(&self, ctx: &TsCodecCx) -> Result<Tokens> {
		let value_use = ctx
			.core
			.specialization_use(VALUE)
			.context("topBitSetTerminatedArray value")?;
		let value = value_use.target;
		let (pinput, poutput, perror) = (
			&ctx.input(),
			&ctx.output(),
			&pds(ctx.core.names, "PdsError"),
		);
		Ok(quote! {
			export function $(ctx.func("serialize"))(_0: Ty, output: $poutput): void {
				if (_0.length === 0) {
					throw $(layout::call(quote!(new $perror), vec![quote!("InvalidValue"), quote!("top bit terminated array cannot be empty")]));
				}
				for (let i = 0; i < _0.length; i++) {
					const item = new $(pds(ctx.core.names, "Output"))();
					$(ctx.core.names.serialize(value))(_0[i], item);
					const bytes = item.into_inner();
					if (bytes.length === 0 || (bytes[0] & 0x80) !== 0) {
						throw $(layout::call(quote!(new $perror), vec![quote!("InvalidValue"), quote!("element must start with a 7-bit byte")]));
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
