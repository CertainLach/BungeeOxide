use std::collections::BTreeMap;

use anyhow::{Result, ensure};
use pds2_core::ast::{Attributes, Item, Value};
use pds2_core::definition::{Definition, DefinitionUse, ExtraModule, LowerCtx, Lowered};
use pds2_core::generator::layout;
use pds2_core::generator::rust::DefinitionRustCtx;

mod functions;
mod lower;
mod metadata;
mod rules;
mod rust;
mod state;

pub use rules::{IdRule, Migration, RegistryRules};
pub use state::{Effect, State};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub(crate) enum Dir {
	Up,
	Down,
}

impl Dir {
	pub(crate) fn name(self) -> &'static str {
		match self {
			Dir::Up => "up",
			Dir::Down => "down",
		}
	}
}

pub struct Version {
	pub package: String,
	pub name: String,
	pub protocols: Vec<i32>,
	pub legacy: Vec<i32>,
	pub snapshots: Vec<(i32, String)>,
}

pub struct Every {
	pub from: usize,
	pub until: usize,
	pub migration: Migration,
}

pub struct MigrationsData {
	pub versions: Vec<Version>,
	pub steps: Vec<Option<Migration>>,
	pub every: Vec<Every>,
	pub states: Vec<State>,
	pub base: BTreeMap<String, String>,
	pub imports: BTreeMap<String, String>,
	pub aliases: BTreeMap<String, String>,
}

impl MigrationsData {
	pub(crate) fn variants(&self) -> Vec<String> {
		self.versions
			.iter()
			.map(|v| format!("V{}", v.name.replace(['.', '-'], "_")))
			.collect()
	}

	pub(crate) fn step_label(&self, step: usize) -> String {
		let [old, new] = [step, step + 1].map(|v| self.versions[v].package.as_str());
		format!("{old}_{}", new.trim_start_matches('v'))
	}
}

pub struct Migrations;

impl Definition for Migrations {
	fn lower(
		&self,
		attributes: Attributes,
		item: Item,
		chain: Vec<Value>,
		ctx: &LowerCtx,
	) -> Result<Lowered> {
		lower::lower(attributes, item, chain, ctx)
	}
	fn generate_rust(
		&self,
		uses: &[&DefinitionUse],
		ctx: &DefinitionRustCtx,
	) -> Result<Vec<ExtraModule>> {
		ensure!(
			uses.len() == 1,
			"a schema holds one migrations definition, found {}",
			uses.len()
		);
		let u = uses[0];
		let data: &MigrationsData = u.data()?;
		let tokens = rust::generate(data, ctx, &u.namespace)?;
		let registries = crate::registries::steps(data, ctx, &u.namespace)?;
		Ok(vec![ExtraModule {
			namespace: u.namespace.clone(),
			tokens: match registries {
				Some(registries) => layout::paragraphs(vec![tokens, registries]),
				None => tokens,
			},
			file: None,
		}])
	}
}
