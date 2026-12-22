use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::Result;
use pds2_core::generator::rust;
use pds2_core::generator::split::Split;
use pds2_core::module::{ModuleSpec, NoFiles, parse_program};
use pds2_core::specializer::Registry;
use pds2_core::{ast, mir};

const NATIVES: &str = r#"
@encoding bytes::be @scalar bool def_native(bool);
@encoding bytes::be @scalar u8 def_native(u8);
@encoding bytes::be @scalar i32 def_native(i32);
@encoding bytes::be @scalar f64 def_native(f64);
@encoding bytes::varint @scalar i32 def_native(varint);
def_native(void) { is_void; };
@specializer protodef::container
def_native(container) {
	body {
		item(field) { type(Value); };
		item(virtual_field) { argument(value); type(Value); };
	};
};
@specializer protodef::union
def_native(union) {
	body {
		item(variant) { argument(match); type(Value) => void; };
		item(default) { anonymous; type(Value) => void; };
	};
	variant(external) { argument(tag); };
	variant(inline) { type(Tag); };
};
"#;

fn registry() -> Registry {
	let mut reg = Registry::default();
	pds2_specializer_bytes::register(&mut reg);
	pds2_specializer_generic::register(&mut reg);
	pds2_specializer_protodef::register(&mut reg);
	pds2_specializer_minecraft_data::register(&mut reg);
	reg
}

fn version(name: &str, protocol: i32, x: &str, attributes: &str) -> String {
	format!(
		r#"package({name}) {{
	@!protocol [{protocol}]
	{attributes}
	{NATIVES}
	def(entity) => container {{ field(id) => i32; field(x) => {x}; }};
	namespace(play) {{
		namespace(toClient) {{
			def(packet) => union(Tag: varint) {{
				variant(move, match: 0) => entity;
				variant(ping, match: 1) => u8;
			}};
		}};
	}};
}};
"#
	)
}

fn schema(rules: &str) -> String {
	schema_with(rules, ["", "", ""])
}

fn schema_with(rules: &str, [a1, a2, a3]: [&str; 3]) -> String {
	format!(
		"@!deduplicate true\n{}{}{}package(convert) {{ migrations {{ version(v1, name: \"1\"); version(v2, name: \"2\") {{ {rules} }}; version(v3, name: \"3\"); }}; }};\n",
		version("v1", 1, "i32", a1),
		version("v2", 2, "f64", a2),
		version("v3", 3, "f64", a3),
	)
}

const CONVERT_X: &str =
	"updated(entity) { converted(x, up: f64(./x) / 32.0, down: i32(./x * 32.0)); };";

fn compile(schema: &str) -> Result<BTreeMap<PathBuf, String>> {
	let reg = registry();
	let program = parse_program(
		&ModuleSpec::File("schema.pds".to_owned()),
		Some(ast::parse(schema)?),
		&NoFiles,
		&reg,
	)?;
	let (types, uses) = (mir::from_hir(&program.ns, &reg)?, program.definitions);
	let split = Split {
		name: "mc".to_owned(),
		prelude: String::new(),
		dependencies: vec![],
		root_doc: None,
		namespace_docs: BTreeMap::new(),
		versions: BTreeMap::new(),
		packages: ["v1", "v2", "v3", "convert"].map(str::to_owned).into(),
		modules: [("convert".to_owned(), PathBuf::from("/host/src/convert.rs"))].into(),
	};
	let mut out = Default::default();
	rust::generate(&types, &mut out, &reg, Some(&split), &uses)?;
	Ok(out.into_iter().collect())
}

#[test]
fn generates_steps_into_the_module_package() {
	let out = compile(&schema(CONVERT_X)).unwrap();
	assert!(
		!out.contains_key(&PathBuf::from("convert/Cargo.toml")),
		"{:?}",
		out.keys()
	);
	assert!(
		out.contains_key(&PathBuf::from("mc-v1/src/lib.rs")),
		"{:?}",
		out.keys()
	);
	assert!(
		!out.contains_key(&PathBuf::from("mc-v3/src/entity.rs")),
		"v3 re-exports v2: {:?}",
		out.keys()
	);
	insta::assert_snapshot!(format!(
		"=== /host/src/convert.rs ===\n{}\n=== mc-v3/src/lib.rs ===\n{}\n=== mc/src/lib.rs ===\n{}",
		out[&PathBuf::from("/host/src/convert.rs")],
		out[&PathBuf::from("mc-v3/src/lib.rs")],
		out[&PathBuf::from("mc/src/lib.rs")],
	));
}

#[test]
fn rules_match_and_compare() {
	let rules = |id: &str| {
		format!(
			"updated(entity) {{ converted(id, {id}); converted(x, up: f64(./x), down: i32(./x)); }};"
		)
	};
	let out = compile(&schema(&rules(
		"up: match(bool(./id >= 7)) { true => ./id + 1; _ => ./id; }, down: match(./id) { 7 => 6; 8 => 7; $v => ./$v; }",
	)))
	.unwrap();
	let convert = &out[&PathBuf::from("/host/src/convert.rs")];
	let body = |name: &str| {
		let at = convert.find(name).unwrap();
		let end = convert[at..].find("\n}\n").unwrap();
		convert[at..at + end + 2].to_owned()
	};
	insta::assert_snapshot!(format!(
		"{}\n\n{}",
		body("pub fn up_v1_2_v2_entity"),
		body("pub fn down_v1_2_v1_entity")
	));
	for (id, error) in [
		("up: ./id >= 7", "gives a bool"),
		(
			"up: match(./id >= 7) { _ => ./id; }",
			"match scrutinee has no type",
		),
		("up: match(./id) { 1 => 2; }", "needs a `_` arm"),
		("up: match(./id) { $v => ./$w; }", "`$w` is not bound"),
		("up: ./$v", "`$v` is not bound"),
		("up: match(./id) { true => 2; _ => 1; }", "id"),
	] {
		let e = format!("{:#}", compile(&schema(&rules(id))).unwrap_err());
		assert!(e.contains(error), "{id}: {e}");
	}
}

#[test]
fn arms_gain_and_lose_their_payload() {
	let rules = |ping: &str| {
		format!(
			"{CONVERT_X} namespace(play) {{ namespace(toClient) {{ updated(packet) {{ converted(ping, {ping}); }}; }}; }};"
		)
	};
	let schema = |ping: &str| {
		schema(&rules(ping)).replacen(
			"variant(ping, match: 1) => u8;",
			"variant(ping, match: 1);",
			1,
		)
	};
	let out = compile(&schema("up: 7, down: ()")).unwrap();
	let convert = &out[&PathBuf::from("/host/src/convert.rs")];
	assert!(
		convert.contains("::mc::v2::play::to_client::Packet::Ping(7_u8)"),
		"{convert}"
	);
	assert!(
		convert.contains("::mc::v1::play::to_client::Packet::Ping]")
			|| convert.contains("::mc::v1::play::to_client::Packet::Ping)"),
		"{convert}"
	);
	let e = format!("{:#}", compile(&schema("up: 7, down: 7")).unwrap_err());
	assert!(e.contains("carries no data, write it as `()`"), "{e}");
}

#[test]
fn reports_missing_and_unused_rules() {
	let missing = format!("{:#}", compile(&schema("")).unwrap_err());
	let unused = format!(
		"{:#}",
		compile(&schema(
			"updated(entity) { converted(x, up: f64(./x), down: i32(./x)); removed(gone); };"
		))
		.unwrap_err()
	);
	insta::assert_snapshot!(format!("[missing]\n{missing}\n\n[unused]\n{unused}"));
}

fn grid(name: &str, protocol: i32, outer: &str, inner: &str) -> String {
	format!(
		r#"package({name}) {{
	@!protocol [{protocol}]
	{NATIVES}
	import("specializer:protodef", LengthMismatch, LengthOverflow);
	@specializer protodef::array
	def_native(array) {{
		type(Value);
		throws(LengthMismatch, LengthOverflow);
		variant(inline) {{ type(Count); }};
		variant(sized) {{ argument(count); virtual_field(size) => varint; }};
	}};
	namespace(play) {{
		namespace(toClient) {{
			def(packet) => union(Tag: varint) {{
				variant(grid, match: 0) => container {{
					field(w) => u8;
					field(h) => u8;
					field(cells) => array(count: ../{outer}) => array(count: ../../{inner}) => u8;
				}};
			}};
		}};
	}};
}};
"#
	)
}

fn grid_schema(rules: &str) -> String {
	format!(
		"@!deduplicate true\n{}{}package(convert) {{ migrations {{ version(v1, name: \"1\"); version(v2, name: \"2\") {{ {rules} }}; }}; }};\n",
		grid("v1", 1, "w", "h"),
		grid("v2", 2, "h", "w"),
	)
}

#[test]
fn lists_counted_differently_need_a_rule() {
	let err = format!("{:#}", compile(&grid_schema("")).unwrap_err());
	insta::assert_snapshot!(err);
	compile(&grid_schema(
		"namespace(play) { namespace(toClient) { updated(packet) { updated(grid) { updated(cells, up: unsupported, down: unsupported); }; }; }; };",
	))
	.unwrap();
}

#[test]
fn every_version_needs_a_package() {
	let schema = format!(
		"{}package(convert) {{ migrations {{ version(v1, name: \"1\"); version(v9, name: \"9\"); }}; }};",
		version("v1", 1, "i32", "")
	);
	let err = format!("{:#}", compile(&schema).unwrap_err());
	insta::assert_snapshot!(err);
}

#[test]
fn lists_snapshots_by_protocol() {
	let out = compile(&schema_with(
		CONVERT_X,
		[
			"",
			r#"@!snapshots [(protocol: 1073741826, name: "2-rc1"), (protocol: 1073741825, name: "2-pre1")]"#,
			r#"@!snapshots [(name: "3-snapshot-1", protocol: 1073741826)]"#,
		],
	))
	.unwrap();
	insta::assert_snapshot!(out[&PathBuf::from("/host/src/convert.rs")]);
}

#[test]
fn rejects_bad_snapshots() {
	let err = |attributes| {
		format!(
			"{:#}",
			compile(&schema_with(CONVERT_X, attributes)).unwrap_err()
		)
	};
	let errors = [
		("not_record", ["", "@!snapshots [1073741825]", ""]),
		(
			"missing_name",
			["", r#"@!snapshots [(protocol: 1073741825)]"#, ""],
		),
		(
			"protocol_overflow",
			[
				"",
				r#"@!snapshots [(protocol: 4294967296, name: "big")]"#,
				"",
			],
		),
		(
			"release_protocol_collision",
			["", "", r#"@!snapshots [(protocol: 1, name: "3-pre1")]"#],
		),
		(
			"duplicate_name",
			[
				"",
				r#"@!snapshots [(protocol: 1073741825, name: "twice")]"#,
				r#"@!snapshots [(protocol: 1073741826, name: "twice")]"#,
			],
		),
	]
	.into_iter()
	.map(|(label, attrs)| format!("[{label}]\n{}", err(attrs)))
	.collect::<Vec<_>>()
	.join("\n\n");
	insta::assert_snapshot!(errors);
}
