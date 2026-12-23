use anyhow::{Context as _, Result, anyhow, bail, ensure};
use genco::lang::{Rust, rust};
use genco::prelude::*;
use pds2_core::ast::Ident;
use pds2_core::codec::{CodecError, CodecIr, CodecLowering, LoweringCx};
use pds2_core::generator::layout;
use pds2_core::hir::{TypeId, Value};
use pds2_core::mir::{self, TypeKind};
use pds2_core::specializer::reflect::use_of;
use pds2_core::specializer::{
	AstHir,
	CodecCx, Direction, Embed, Facets, FunctionCodegen, NativeCx, NativeLayout, RustCx,
	RustDefault, RustRepr, RustShared, RustView, RustWireCodec, SlotVisitor, StructCodegen, VALUE,
	Element, WorkModel, WorkShape,
};
use pds2_specializer_bytes::Bytes;

const CONTEXT: &str = "crate::pds_native::ChunkContext";

pub(crate) const PALETTED: [&str; 3] = ["palettedContainer", "biomeContainer", "chunkColumn"];
const SECTIONS: &str = "chunkSections";

#[derive(Clone, Copy)]
struct Paletted {
	ty: &'static str,
	min: u32,
}

#[derive(Clone, Copy)]
struct Sections;

fn argument<'a>(native: &'a mir::NativeType, name: &str) -> Result<&'a Value> {
	native
		.const_args
		.iter()
		.find(|(n, _)| n.as_str() == name)
		.map(|(_, v)| v)
		.ok_or_else(|| anyhow!("`{name}` has to be a constant"))
}

fn number<T: TryFrom<i128>>(native: &mir::NativeType, name: &str) -> Result<T> {
	match argument(native, name)? {
		Value::Number(n) => (*n).try_into().ok(),
		_ => None,
	}
	.ok_or_else(|| anyhow!("`{name}` has to be a number that fits"))
}

pub(crate) fn entries(native: &mir::NativeType) -> Result<u16> {
	match native.const_args.iter().any(|(n, _)| n.as_str() == "entries") {
		true => number(native, "entries"),
		false => Ok(4096),
	}
}

fn wrap(cx: &NativeCx<Rust>, id: TypeId) -> Result<(rust::Tokens, rust::Tokens)> {
	let ty = cx.names.ty(id);
	let scalar = cx.names.scalar(id);
	ensure!(
		scalar.is_some_and(|s| s.is_number()),
		"a paletted container holds numbers, not {}",
		cx.types[id].name.readable_name()
	);
	Ok(match (&cx.types[id].kind, cx.types[id].nominal) {
		(TypeKind::Alias(t), true) => {
			let inner = cx.names.ty(t.target);
			(quote!(|id| $ty(id as $inner)), quote!(|v| v.0 as u32))
		}
		_ => (quote!(|id| id as $ty), quote!(|v| *v as u32)),
	})
}

fn value_slot(native: &mir::NativeType, v: &mut dyn SlotVisitor) {
	if let Ok(t) = use_of(native, VALUE) {
		v.slot(&Ident::new(VALUE), t.target, Embed::Indirect);
	}
}

const ID: u64 = 4;
const SECTION: u64 = 112;

fn varint_work() -> WorkShape {
	WorkShape::Seq(vec![WorkShape::Read(1), WorkShape::Read(1).many()])
}

fn format(native: &mir::NativeType) -> Result<&str> {
	match argument(native, "format")? {
		Value::String(format) => Ok(format),
		_ => bail!("`format` has to be a string"),
	}
}

fn paletted_work(native: &mir::NativeType) -> Result<WorkShape> {
	let entries = u64::from(entries(native)?);
	let format = format(native)?;
	let bare = format == "bare";
	let words = entries.div_ceil(64);
	let indirect = if entries == 64 { 3 } else { 8 };
	let single = WorkShape::Seq(vec![
		varint_work(),
		WorkShape::Alloc(ID),
		WorkShape::Take.optional(),
	]);
	let palette = WorkShape::Seq(vec![
		varint_work(),
		WorkShape::Steps(1),
	]);
	let palette = palette.collect(Element::Bytes(2 * ID));
	let packed = |bits: u64, unpacked: Vec<WorkShape>| {
		let words = bits * words;
		WorkShape::Seq(vec![
			WorkShape::Seq(vec![varint_work(), palette.clone()]).optional(),
			match bare {
				true => WorkShape::Skip,
				false => varint_work(),
			},
			WorkShape::Read(8 * words),
			WorkShape::Alloc(8 * words),
			WorkShape::Steps(words + 2 * entries),
			WorkShape::Seq(unpacked),
			WorkShape::Read(8).many(),
			WorkShape::Take,
		])
	};
	let indices = WorkShape::Alloc(2 * entries);
	let distinct = WorkShape::Grow {
		count: entries,
		size: ID,
	};
	let mut arms = vec![
		packed(1, vec![indices.clone()]),
		packed(indirect + 1, vec![indices, distinct.clone(), distinct]),
		WorkShape::Fail,
	];
	if bare || format == "single" {
		arms.push(single);
	}
	Ok(WorkShape::Seq(vec![WorkShape::Read(1), WorkShape::Any(arms)]))
}

impl WorkModel for Paletted {
	fn decode(&self, native: &mir::NativeType) -> Result<WorkShape> {
		if self.ty == "Paletted" {
			return paletted_work(native);
		}
		let nibbles = WorkShape::Seq(vec![WorkShape::Read(2048), WorkShape::Alloc(2048)]);
		let light = WorkShape::Seq(vec![nibbles.clone(), nibbles.optional()]);
		let section = WorkShape::Seq(vec![
			WorkShape::Read(2).optional(),
			paletted_work(native)?,
			light.optional(),
		]);
		let numbers = WorkShape::Seq(vec![
			WorkShape::Read(1024),
			WorkShape::Steps(256),
			WorkShape::Alloc(1024),
		]);
		let bytes = WorkShape::Seq(vec![
			WorkShape::Read(256),
			WorkShape::Steps(256),
			WorkShape::Alloc(1024),
		]);
		let biomes = WorkShape::Any(vec![WorkShape::Skip, numbers, bytes, WorkShape::Fail]);
		let column = WorkShape::Seq(vec![section.collect(Element::Bytes(SECTION)), biomes]);
		Ok(WorkShape::Seq(vec![varint_work(), column.twice()]))
	}
}

impl WorkModel for Sections {
	fn decode(&self, native: &mir::NativeType) -> Result<WorkShape> {
		let value = use_of(native, VALUE)?.target;
		let sections = WorkShape::Type(value).collect(Element::Type(value));
		Ok(WorkShape::Seq(vec![
			WorkShape::Type(use_of(native, "Count")?.target),
			sections.sub(),
		]))
	}
}

struct Constant;

impl AstHir for Constant {}

struct RuntimeOnly;

impl CodecLowering for RuntimeOnly {
	fn lower(&self, cx: &LoweringCx) -> Result<CodecIr> {
		let message = "chunk data is only read and written at runtime";
		let mut enc = cx.block();
		enc.fail(CodecError::message(message));
		let mut dec = cx.block();
		dec.fail(CodecError::message(message));
		Ok(cx.ir(enc.finish_unit(), dec.finish_unit()))
	}
}

impl NativeLayout for Paletted {
	fn visit(&self, native: &mir::NativeType, v: &mut dyn SlotVisitor) {
		value_slot(native, v);
	}
}

impl NativeLayout for Sections {
	fn visit(&self, native: &mir::NativeType, v: &mut dyn SlotVisitor) {
		value_slot(native, v);
	}
}

impl<R: RustRepr> StructCodegen<Rust, R> for Paletted {
	fn declare(&self, ctx: &RustCx) -> Result<rust::Tokens> {
		let value = ctx.core.names.ty(ctx.core.specialization(VALUE)?);
		Ok(quote!(pub type Ty = crate::pds_native::$(self.ty)<$value>;))
	}
}

impl<R: RustRepr> StructCodegen<Rust, R> for Sections {
	fn declare(&self, ctx: &RustCx) -> Result<rust::Tokens> {
		let value = ctx.core.specialization(VALUE)?;
		Ok(quote!(pub type Ty = Vec<$(ctx.core.names.ty(value))>;))
	}
}

impl<R: RustRepr, C: RustWireCodec<R>> FunctionCodegen<Rust, C, R> for Paletted {
	fn functions(&self, cx: &RustCx) -> Result<rust::Tokens> {
		let ctx = &cx.of_codec::<C, R>();
		let native = ctx.core.native;
		let (new, id) = &wrap(&ctx.core, ctx.core.specialization(VALUE)?)?;
		let synced = !ctx.requirements.output.is_empty();
		let bits = match synced {
			true => 0,
			false => number::<u8>(native, "bits")?,
		};
		let mut format = format(native)?.to_owned();
		format[..1].make_ascii_uppercase();
		let ty = quote!(crate::pds_native::PaletteLayout);
		let layout = &layout::record(
			ty,
			[
				("entries", quote!($(entries(native)?))),
				("bits", quote!($bits)),
				("min", quote!($(self.min))),
				("format", quote!(crate::pds_native::PaletteFormat::$format)),
			]
			.map(|(name, value)| quote!($name: $value))
			.into(),
		);
		let (_, poutput, presult) = ctx.io();
		let this = &ctx.this();
		Ok(quote! {
			pub const LAYOUT: crate::pds_native::PaletteLayout = $layout;

			pub fn $(ctx.func("serialize"))$(ctx.ser_generics())(_0: &$this, output: &mut $poutput) -> $(&presult)<()>$(ctx.ser_where()) {
				let layout = $(if synced { LAYOUT.synced(output.sink()) } else { LAYOUT });
				Ok(_0.write(layout, $id, output)?)
			}

			pub fn $(ctx.func("deserialize"))$(ctx.de_generics())$(ctx.de_params(quote!(input: &mut $(ctx.input())))) -> $(&presult)<$this>$(ctx.de_where()) {
				Ok(crate::pds_native::$(self.ty)::read(LAYOUT, $new, input)?)
			}

			pub fn $(ctx.func("size_of"))$(ctx.size_generics())(_0: &$this$(ctx.size_context())) -> usize$(ctx.size_where()) {
				_0.size($(if synced { LAYOUT.synced(context) } else { LAYOUT }), $id)
			}
		})
	}
}

impl<R: RustRepr, C: RustWireCodec<R>> FunctionCodegen<Rust, C, R> for Sections {
	fn functions(&self, cx: &RustCx) -> Result<rust::Tokens> {
		let ctx = &cx.of_codec::<C, R>();
		let value_use = ctx.core.specialization_use(VALUE)?;
		let value = value_use.target;
		let count = ctx.core.specialization("Count")?;
		let padded = match argument(ctx.core.native, "padded")? {
			Value::Bool(b) => b.to_string(),
			e => bail!("`padded` is `true` or `false`, not {e:?}"),
		};
		let names = ctx.core.names;
		let (_, poutput, presult) = ctx.io();
		let (this, presult) = (&ctx.this(), &presult);
		Ok(quote! {
			pub fn $(ctx.func("serialize"))$(ctx.ser_generics())(_0: &$this, output: &mut $poutput) -> $presult<()>$(ctx.ser_where()) {
				let start = output.len();
				for e in _0 {
					$(names.serialize(value))(e, output)?;
				}
				let mut count = $(rust::import("crate::pds", "Output"))::new();
				$(names.serialize(count))(&((output.len() - start) as _), &mut count)?;
				output.insert(start, count.as_slice());
				Ok(())
			}

			pub fn $(ctx.func("deserialize"))$(ctx.de_generics())$(ctx.de_params(quote!(input: &mut $(ctx.input())))) -> $presult<$this>$(ctx.de_where()) {
				let count = $(names.deserialize(count))(input)?;
				let mut sections = crate::pds_native::Sections::new(input.take(count as usize)?, $padded);
				let mut out = Vec::new();
				while let Some(input) = sections.next()? {
					out.push($(ctx.deserialize_call(value_use))?);
				}
				Ok(out)
			}

			pub fn $(ctx.func("size_of"))$(ctx.size_generics())(_0: &$this$(ctx.size_context())) -> usize$(ctx.size_where()) {
				let mut n = 0;
				for e in _0 {
					n += $(names.sized(value, quote!(e)));
				}
				n + $(names.sized(count, quote!(&(n as _))))
			}
		})
	}
}

fn require<R: RustRepr>(reg: &mut Facets, name: &str, direction: Direction)
where
	Bytes: RustWireCodec<R>,
{
	reg.register_requirement::<Bytes, R>(name, direction, |_| quote!($CONTEXT));
}

pub(crate) fn register(reg: &mut Facets) {
	for (name, ty, min) in [
		(PALETTED[0], "Paletted", 4),
		(PALETTED[1], "Paletted", 1),
		(PALETTED[2], "ChunkColumn", 4),
	] {
		let paletted = Paletted { ty, min };
		reg.register_asthir(name, Constant);
		reg.register_layout(name, paletted);
		reg.register_work_model(name, paletted);
		reg.register_rust_codegen(name, paletted);
		reg.register_rust_functions::<Bytes>(name, paletted);
		reg.register_codec_lowering(name, "bytes", RuntimeOnly);
	}
	reg.register_asthir(SECTIONS, Constant);
	reg.register_layout(SECTIONS, Sections);
	reg.register_work_model(SECTIONS, Sections);
	reg.register_rust_codegen(SECTIONS, Sections);
	reg.register_rust_functions::<Bytes>(SECTIONS, Sections);
	reg.register_codec_lowering(SECTIONS, "bytes", RuntimeOnly);
	for (name, direction) in [
		(PALETTED[1], Direction::Output),
		(PALETTED[1], Direction::Size),
		(SECTIONS, Direction::Input),
	] {
		require::<RustDefault>(reg, name, direction);
		require::<RustShared>(reg, name, direction);
		require::<RustView>(reg, name, direction);
	}
}
