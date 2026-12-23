use std::collections::{BTreeMap, BTreeSet};

use anyhow::{Context as _, Result, anyhow, ensure};
use pds2_core::ast;
use pds2_specializer_protodef::upgrade::{NativeSig, NativeSigVariant, Upgrade, UpgradeCtx};

pub struct EntityMetadataLoop;

impl Upgrade for EntityMetadataLoop {
	fn name(&self) -> String {
		"entityMetadataLoop".to_owned()
	}
	fn sig(&self) -> NativeSig {
		NativeSig {
			specializer: Some("minecraft_data::entityMetadataLoop".to_owned()),
			default: NativeSigVariant {
				value_generic: true,
				accepts_body: Some(Vec::new()),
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
