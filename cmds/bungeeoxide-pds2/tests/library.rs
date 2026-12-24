use anyhow::Result;
use pds2_core::generator::{GeneratorOutput, rust, typescript};
use pds2_core::mir::{self, TypeMap};
use pds2_core::{ast, hir};

fn compile(text: &str) -> Result<TypeMap> {
	let reg = bungeeoxide_pds2::registry();
	mir::from_hir(&hir::parse_ast(ast::parse(text)?, &reg)?, &reg)
}

#[test]
fn prelude_aliases_generate_under_their_names() {
	let reg = bungeeoxide_pds2::registry();
	let types = compile(
		r#"import("specializer:minecraft_data", registryEntryHolder, registryEntryHolderSet);
		import("specializer:protodef", container, pstring);
		import("specializer:bytes", u8, varint);
		def(Msg) => container {
			field(holder) => registryEntryHolder(baseName: "id") { field(data) => u8; };
			field(set) => registryEntryHolderSet(baseName: "ids") { field(name) => pstring(Count: varint); };
		};"#,
	)
	.unwrap();
	let mut rust = GeneratorOutput::new();
	rust::generate(&types, &mut rust, &reg, None, &[]).unwrap();
	let mut files: Vec<String> = rust
		.keys()
		.map(|p| p.to_string_lossy().into_owned())
		.collect();
	files.sort();
	insta::assert_snapshot!(files.join("\n"));
	let mut ts = GeneratorOutput::new();
	typescript::generator(&types, &mut ts, &reg).unwrap();
}

#[test]
fn a_keyed_loop_ends_with_its_keys() {
	let entries = |n: usize| {
		let schema = format!(
			r#"
import("specializer:bytes", deserialized, u8);
import("specializer:protodef", container);
import("specializer:minecraft_data", entityMetadataLoop);
def(Entry) => container {{ field(key) => u8; }};
def(Keyed) => entityMetadataLoop(end: u8(255)) => Entry;
const(c) => Keyed(deserialized(b"{}\xff"));"#,
			"\\x01".repeat(n)
		);
		compile(&schema).map(|_| ()).map_err(|e| format!("{e:#}"))
	};
	entries(255).unwrap();
	assert!(entries(256).unwrap_err().contains("more items than keys"));
}

#[test]
fn the_prelude_compiles() {
	let reg = bungeeoxide_pds2::registry();
	let block = ast::parse(reg.prelude("minecraft_data").unwrap()).unwrap();
	let names: Vec<&str> = block
		.statements
		.iter()
		.filter_map(|s| {
			let head = s.head()?;
			matches!(head.head_name(), Some("def_native" | "def")).then_some(())?;
			match head.args.positional().first()? {
				ast::Value::Item(i) => Some(i.name.item.as_str()),
				_ => None,
			}
		})
		.collect();
	compile(&format!(
		"import(\"specializer:minecraft_data\", {});",
		names.join(", ")
	))
	.unwrap();
}
