use std::fs;
use std::path::PathBuf;

use anyhow::{Context as _, anyhow};
use bungeeoxide_pds2::survey;
use pds2_cli::CoreCommand;
use pds2_cli::clap::{self, Parser};
use pds2_core::ast;
use pds2_specializer_minecraft_data::named::NamedTypes;
use tracing::info;

#[derive(Parser)]
enum Opts {
	#[command(flatten)]
	Core(CoreCommand),
	/// Convert protodef .json definition to code
	Upgrade {
		/// .json source code
		from: PathBuf,
		/// Where to write the generated .pds (defaults to `<from>.pds`)
		#[arg(long)]
		to: Option<PathBuf>,
		/// `@!doc` text for the top of the file
		#[arg(long)]
		doc: Option<String>,
		/// Protocol numbers served by this definition, kept as `@!protocol`
		#[arg(long, value_delimiter = ',')]
		protocol: Vec<i32>,
		/// Snapshots closest to this definition, `<name>=<protocol>`, kept as `@!snapshots`
		#[arg(long, value_delimiter = ',', value_parser = snapshot)]
		snapshot: Vec<(String, i32)>,
		/// Schema an enclosing scope includes; the natives it declares are left out
		#[arg(long)]
		natives: Option<PathBuf>,
	},
	/// Compare upgraded .pds files of consecutive protocol versions
	Survey {
		/// .pds files, oldest first
		versions: Vec<PathBuf>,
	},
	/// List definition changes between two upgraded .pds files
	Diff { old: PathBuf, new: PathBuf },
	/// Give number fields the named types a list assigns to their paths, in place
	Name {
		/// .pds file of `type(Name) => ["path", ...];` and `join(Name, as: field) => [...];` statements
		types: PathBuf,
		/// .pds files of every version, named after it; a path none of them has is an error
		#[arg(required = true)]
		versions: Vec<PathBuf>,
	},
}

fn snapshot(arg: &str) -> Result<(String, i32), String> {
	let (name, protocol) = arg
		.rsplit_once('=')
		.ok_or_else(|| format!("expected <name>=<protocol>, got {arg:?}"))?;
	let protocol = protocol.parse().map_err(|e| format!("{arg:?}: {e}"))?;
	Ok((name.to_owned(), protocol))
}

fn main() {
	pds2_cli::main(|| {
		match Opts::parse() {
			Opts::Core(cmd) => cmd.run(&bungeeoxide_pds2::registry())?,
			Opts::Upgrade {
				from,
				to,
				doc,
				protocol,
				snapshot,
				natives,
			} => {
				let data = fs::read_to_string(&from)?;
				let parsed = serde_json::from_str(&data)?;
				let mut upgraders = bungeeoxide_pds2::upgraders();
				if let Some(natives) = natives {
					let text = fs::read_to_string(&natives)
						.with_context(|| natives.display().to_string())?;
					upgraders.enclosed_by(&ast::parse(&text)?);
				}
				let mut upgraded = pds2_specializer_protodef::upgrade(parsed, &upgraders)?;
				if let Some(doc) = doc {
					upgraded.attributes.insert(
						ast::Ident::new("doc"),
						vec![ast::Value::String {
							string: doc,
							is_block: false,
						}],
					);
				}
				if !protocol.is_empty() {
					upgraded.attributes.insert(
						ast::Ident::new("protocol"),
						vec![ast::Value::List(
							protocol
								.iter()
								.map(|p| ast::Value::Int(*p as i128))
								.collect(),
						)],
					);
				}
				if !snapshot.is_empty() {
					upgraded.attributes.insert(
						ast::Ident::new("snapshots"),
						vec![ast::Value::List(
							snapshot
								.into_iter()
								.map(|(name, protocol)| {
									ast::Value::Record(vec![
										(
											ast::Ident::new("protocol"),
											ast::Value::Int(protocol.into()),
										),
										(
											ast::Ident::new("name"),
											ast::Value::String {
												string: name,
												is_block: false,
											},
										),
									])
								})
								.collect(),
						)],
					);
				}
				let to = to.unwrap_or_else(|| from.with_extension("pds"));
				fs::write(&to, ast::format(&upgraded))?;
				info!("wrote upgraded {}", to.display());
			}
			Opts::Survey { versions } => {
				let mut loaded = Vec::new();
				for path in &versions {
					let data = fs::read_to_string(path)?;
					let block =
						ast::parse(&data).map_err(|e| anyhow!("{}: {e}", path.display()))?;
					let name = path
						.file_stem()
						.map(|s| s.to_string_lossy().into_owned())
						.unwrap_or_default();
					loaded.push(survey::load(&name, &block));
				}
				print!("{}", survey::report(&loaded));
			}
			Opts::Name { types, versions } => {
				let named = fs::read_to_string(&types)
					.map_err(anyhow::Error::from)
					.and_then(|t| NamedTypes::parse(&t))
					.with_context(|| types.display().to_string())?;
				let mut out = Vec::with_capacity(versions.len());
				for path in versions {
					let text =
						fs::read_to_string(&path).with_context(|| path.display().to_string())?;
					let mut schema = ast::parse(&text)?;
					let version = path
						.file_stem()
						.and_then(|s| s.to_str())
						.ok_or_else(|| anyhow!("{} has no version in its name", path.display()))?;
					named
						.apply(version, &mut schema)
						.with_context(|| path.display().to_string())?;
					let new = ast::format(&schema);
					if new != text {
						out.push((path, new));
					}
				}
				let unused: Vec<_> = named.unused().collect();
				if !unused.is_empty() {
					return Err(anyhow!("no version has {}", unused.join(", ")));
				}
				for (path, text) in out {
					fs::write(&path, text)?;
					info!("named types in {}", path.display());
				}
			}
			Opts::Diff { old, new } => {
				let load = |path: &PathBuf| -> anyhow::Result<survey::Version> {
					let data = fs::read_to_string(path)?;
					let block =
						ast::parse(&data).map_err(|e| anyhow!("{}: {e}", path.display()))?;
					let name = path
						.file_stem()
						.map(|s| s.to_string_lossy().into_owned())
						.unwrap_or_default();
					Ok(survey::load(&name, &block))
				};
				print!("{}", survey::diff(&load(&old)?, &load(&new)?));
			}
		}
		Ok(())
	})
}
