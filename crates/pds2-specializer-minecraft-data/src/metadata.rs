use pds2_core::generator::common::{resolve_alias, scalar_of};
use pds2_core::mir::{self, Expr, TypeKind, Value};
use pds2_core::specializer::{Scalar, VALUE};

const KEY: &str = "key";

fn bits(types: &mir::TypeMap, id: pds2_core::hir::TypeId) -> Option<u32> {
	match scalar_of(types, id)? {
		Scalar::U8 | Scalar::I8 => Some(8),
		Scalar::U16 | Scalar::I16 => Some(16),
		_ => None,
	}
}

/// How many entries have a `key` of their own. The end marker is one of the keys when it has
/// the type of a key, and one of the headers when a key is a part of that.
pub(crate) fn keys(types: &mir::TypeMap, list: &mir::NativeType) -> Option<usize> {
	let (_, entry) = list.specialization.iter().find(|(n, _)| n.as_str() == VALUE)?;
	let TypeKind::Native(entry) = &types[resolve_alias(types, entry.target)].kind else {
		return None;
	};
	let (_, end) = list.ref_args.iter().find(|(n, _)| n.as_str() == "end")?;
	entry.fields.iter().find_map(|(name, field)| {
		let field = resolve_alias(types, field.target);
		if name.as_str() == KEY {
			let keys = 1 << bits(types, field)?;
			let is_end = end.ty().map(|end| resolve_alias(types, end)) == Some(field);
			return Some(keys - usize::from(is_end));
		}
		let TypeKind::Native(header) = &types[field].kind else {
			return None;
		};
		let key = header.body.iter().find(|item| {
			item.name.as_ref().is_some_and(|name| name.as_str() == KEY)
		})?;
		match key.arg("size")? {
			Expr::Const(Value::Signed(size)) => 1_usize.checked_shl((*size).try_into().ok()?),
			Expr::Const(Value::Unsigned(size)) => 1_usize.checked_shl((*size).try_into().ok()?),
			_ => None,
		}
	})
}
