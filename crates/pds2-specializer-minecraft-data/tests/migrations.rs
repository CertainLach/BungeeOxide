use std::collections::BTreeMap;
use std::path::PathBuf;

use anyhow::Result;
use pds2_core::ast::builder::ItemArgsBuilder;
use pds2_core::ast::{Block, Ident, Item, ItemArgs, Statement, Value};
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
	compile_ast(ast::parse(schema)?)
}

fn compile_ast(schema: ast::Block) -> Result<BTreeMap<PathBuf, String>> {
	let reg = registry();
	let program = parse_program(
		&ModuleSpec::File("schema.pds".to_owned()),
		Some(schema),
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

fn block(statements: impl IntoIterator<Item = Statement>) -> Block {
	Block {
		statements: statements.into_iter().collect(),
		..Default::default()
	}
}

fn statement(name: &str, args: ItemArgsBuilder, body: Block) -> Statement {
	Statement::simple(
		Item::simple_builder(name)
			.argsb(args)
			.block(body)
			.build_values(),
	)
}

fn name(name: &str) -> ItemArgsBuilder {
	ItemArgs::builder().arg(Value::new_simple_item(name))
}

const ID_USES: &str = "
@encoding bytes::be @scalar i16 def_native(i16);
@specializer protodef::array
def_native(array) {
	type(Value);
	variant(inline) { type(Count); };
};
def(entity) => container { field(item) => ItemId; field(list) => array(Count: varint) => ItemId; };
namespace(play) {
	namespace(toClient) {
		def(packet) => union(Tag: varint) {
			variant(move, match: 0) => entity;
			variant(held, match: 1) => ItemId;
		};
	};
};
";

fn id_package(package: &str, protocol: i128, repr: &str) -> Statement {
	let mut body = block(
		[NATIVES, ID_USES]
			.into_iter()
			.flat_map(|s| ast::parse(s).unwrap().statements),
	);
	body.attributes.insert(
		Ident::new("protocol"),
		vec![Value::List(vec![Value::Int(protocol)])],
	);
	body.statements.push(Statement::simple(
		Item::simple_builder("def")
			.argsb(name("ItemId"))
			.block(block([
				statement("derive", name("Copy"), Block::default()),
				Statement::simple(vec![Value::new_simple_item("nominal")]),
			]))
			.then(vec![Value::new_simple_item(repr)]),
	));
	statement("package", name(package), body)
}

fn id_rule(up: &str, down: &str) -> Statement {
	let custom = |f: &str| Value::Item(Item::simple_builder("custom").argsb(name(f)).build());
	statement(
		"updated",
		name("ItemId")
			.named("up", custom(up))
			.named("down", custom(down)),
		Block::default(),
	)
}

#[test]
fn a_rule_on_an_id_type_reaches_every_use() {
	let convert = |v1: &str, step: Vec<Statement>| {
		let version = |package: &str, label: &str, rules: Vec<Statement>| {
			statement(
				"version",
				name(package).named("name", Value::new_string(label.to_owned())),
				block(rules),
			)
		};
		let migrations = statement(
			"migrations",
			ItemArgs::builder(),
			block([
				version("v1", "1", vec![]),
				version("v2", "2", step),
				version("v3", "3", vec![]),
				statement(
					"every",
					ItemArgs::builder(),
					block([id_rule("remap_item", "remap_item")]),
				),
			]),
		);
		let mut schema = block([
			id_package("v1", 1, v1),
			id_package("v2", 2, "varint"),
			id_package("v3", 3, "varint"),
			statement("package", name("convert"), block([migrations])),
		]);
		schema.attributes.insert(
			Ident::new("deduplicate"),
			vec![Value::new_simple_item("true")],
		);
		schema.root = true;
		compile_ast(schema).map(|o| o[&PathBuf::from("/host/src/convert.rs")].clone())
	};
	let out = convert("i16", vec![id_rule("flatten_item", "remap_item")]).unwrap();
	insta::assert_snapshot!(&out[out.find("pub fn up_v1_2").unwrap()..]);
	let e = format!("{:#}", convert("f64", vec![]).unwrap_err());
	assert!(e.contains("fits i32"), "{e}");
}

const SPLIT_ITEM_VERSION: &str = r#"
import("specializer:bytes", i8, i16be, varint, void);
import("specializer:protodef", container, union);
def(LegacyItem) => container { field(id) => i16be; field(damage) => i16be; };
def(slot) => union(Tag: i16be) {
	variant(empty, match: -1);
	default(value: ./item/id) => container {
		field(count) => i8;
		virtual_field(damage, value: ./item/damage) => i16be;
		computed_field(item, value: (id: ../$tag, damage: ./damage)) => LegacyItem;
	};
};
namespace(play) {
	namespace(toClient) {
		def(packet) => union(Tag: varint) { variant(set_slot, match: 0) => slot; };
	};
	namespace(toServer) {
		def(packet) => union(Tag: varint) { variant(set_slot, match: 0) => slot; };
	};
};
"#;

#[test]
fn a_rule_reaches_items_split_on_the_wire() {
	let versions = [("v1", 1), ("v2", 2)].map(|(package, protocol)| {
		let mut body = ast::parse(SPLIT_ITEM_VERSION).unwrap();
		body.root = false;
		body.attributes.insert(
			Ident::new("protocol"),
			vec![Value::List(vec![Value::Int(protocol)])],
		);
		statement("package", name(package), body)
	});
	let custom = Value::Item(
		Item::simple_builder("custom")
			.argsb(name("item"))
			.build(),
	);
	let rule = statement(
		"updated",
		name("LegacyItem")
			.named("up", custom.clone())
			.named("down", custom),
		Block::default(),
	);
	let version = |package: &str, label: &str| {
		statement(
			"version",
			name(package).named("name", Value::new_string(label.to_owned())),
			Block::default(),
		)
	};
	let migrations = statement(
		"migrations",
		ItemArgs::builder(),
		block([
			version("v1", "1"),
			version("v2", "2"),
			statement("every", ItemArgs::builder(), block([rule])),
		]),
	);
	let mut schema = block(versions);
	schema
		.statements
		.push(statement("package", name("convert"), block([migrations])));
	schema.attributes.insert(
		Ident::new("deduplicate"),
		vec![Value::new_simple_item("true")],
	);
	schema.root = true;
	let out = compile_ast(schema).unwrap();
	let code = &out[&PathBuf::from("/host/src/convert.rs")];
	insta::assert_snapshot!(&code[code.find("pub fn up_v1_2").unwrap()..]);
}

#[test]
fn required_context_comes_from_the_session() {
	let schema = schema(CONVERT_X)
		.replace(
			"def_native(void)",
			r#"def_native(keyed) {
				repr(rust::default) { codec(bytes) { input("crate::Keys"); output("crate::Marks"); }; };
			};
			def_native(void)"#,
		)
		.replace(
			"namespace(play) {",
			r#"output() { repr(rust::default) { codec(bytes) { namespace(login::toClient); namespace(play::toClient); }; }; };
			namespace(login) { namespace(toClient) { def(packet) => union(Tag: varint) { variant(key, match: 0) => keyed; }; }; };
			namespace(play) {"#,
		);
	let out = compile(&schema).unwrap();
	let convert = &out[&PathBuf::from("/host/src/convert.rs")];
	let part = |from: &str, to: &str| {
		let start = convert.find(from).unwrap();
		&convert[start..start + convert[start..].find(to).unwrap()]
	};
	insta::assert_snapshot!(format!(
		"{}{}",
		part("impl Packet", "pub fn name"),
		part("pub fn carry", "pub mod")
	));
}

#[test]
fn packets_a_step_leaves_alone_stay_bytes() {
	let version = |name: &str, protocol: i32, x: &str, tag: &str, arms: &str| {
		format!(
			r#"package({name}) {{
	@!protocol [{protocol}]
	{NATIVES}
	def_native(keyed) {{ repr(rust::default) {{ codec(bytes) {{ output("crate::Marks"); }}; }}; }};
	output() {{ repr(rust::default) {{ codec(bytes) {{ namespace(login::toClient); namespace(play::toClient); }}; }}; }};
	def(entity) => container {{ field(id) => i32; field(x) => {x}; }};
	def(holder) => container {{ field(inner) => entity; }};
	@scalar string def_native(text);
	def(older) => container {{ field(n) => u8; }};
	namespace(login) {{ namespace(toClient) {{ def(packet) => union(Tag: {tag}) {{ variant(key, match: 0) => u8; }}; }}; }};
	namespace(play) {{ namespace(toClient) {{ def(packet) => union(Tag: varint) {{ {arms} }}; }}; }};
}};
"#
		)
	};
	let rules = r#"
		updated(entity) { converted(x, up: f64(./x), down: i32(./x)); };
		updated(older, down: custom(older));
		namespace(play) { namespace(toClient) { updated(packet) {
			added(extra, down: drop);
			renamed(bell, to: chime);
			converted(swapped, up: custom(swap), down: custom(swap));
			hooked(beep, down: custom(quiet));
		}; }; };
	"#;
	let every = r#"every {
		hook(translate, when: bytes(mentions));
		namespace(play) { namespace(toClient) { updated(packet) {
			hooked(said, up: custom(translate), down: custom(translate));
		}; }; };
	};"#;
	let schema = format!(
		"@!deduplicate true\n{}{}package(convert) {{ migrations {{ version(v1, name: \"1\"); version(v2, name: \"2\") {{ {rules} }}; {every} }}; }};\n",
		version(
			"v1",
			1,
			"i32",
			"u8",
			"variant(move, match: 0) => entity;
			variant(ping, match: 1) => u8;
			variant(pong, match: 2) => u8;
			variant(empty, match: 3);
			variant(inside, match: 4) => holder;
			variant(marked, match: 5) => keyed;
			variant(bell, match: 6) => u8;
			variant(swapped, match: 7) => u8;
			variant(beep, match: 8) => u8;
			variant(said, match: 10) => text;
			variant(aged, match: 12) => older;
			default;",
		),
		version(
			"v2",
			2,
			"f64",
			"varint",
			"variant(move, match: 0) => entity;
			variant(extra, match: 1) => u8;
			variant(ping, match: 2) => u8;
			variant(pong, match: 3) => u8;
			variant(empty, match: 4);
			variant(inside, match: 5) => holder;
			variant(marked, match: 6) => keyed;
			variant(chime, match: 9) => u8;
			variant(swapped, match: 7) => u8;
			variant(beep, match: 8) => u8;
			variant(said, match: 11) => text;
			variant(aged, match: 13) => older;
			default;",
		),
	);
	let out = compile(&schema).unwrap();
	let convert = &out[&PathBuf::from("/host/src/convert.rs")];
	let part = |from: &str, to: &str| {
		let start = convert.find(from).unwrap();
		&convert[start..start + convert[start..].find(to).unwrap()]
	};
	insta::assert_snapshot!(format!(
		"{}{}",
		part("pub fn passed", "pub fn step"),
		part("fn numbering", "fn bytes(")
	));
}

#[test]
fn chunks_convert_their_palettes() {
	let version = |v: &str, protocol: i32, padded: bool, format: &str, cells: u32, bits: u32| {
		format!(
			r#"package({v}) {{
	@!protocol [{protocol}]
	import("specializer:bytes", i16be as i16, varint);
	import("specializer:minecraft_data", biomeContainer, chunkColumn, chunkSections, palettedContainer);
	import("specializer:protodef", container, union);
	output() {{ repr(rust::default) {{ codec(bytes) {{ namespace(play::toClient); }}; }}; }};
	def(BlockState) {{ nominal; }} => varint;
	def(BiomeId) {{ nominal; }} => varint;
	def(ChunkSection) => container {{
		field(blockCount) => i16;
		field(states) => palettedContainer(entries: 4096, bits: {bits}, format: "{format}") => BlockState;
		field(biomes) => biomeContainer(entries: {cells}, format: "{format}") => BiomeId;
	}};
	namespace(play) {{
		namespace(toClient) {{
			def(packet) => union(Tag: varint) {{
				variant(column, match: 0) => chunkColumn(bits: 14, format: "counted") => BlockState;
				variant(map_chunk, match: 1) => chunkSections(Count: varint, padded: {padded}) => ChunkSection;
			}};
		}};
	}};
}};
"#
		)
	};
	let schema = |cells: u32, rule: &str| {
		format!(
			"@!deduplicate true\n{}{}package(convert) {{ migrations {{ version(v1, name: \"1\"); version(v2, name: \"2\") {{ {rule} }}; every {{ updated(BlockState, up: custom(block_state), down: custom(block_state)); }}; }}; }};\n",
			version("v1", 1, true, "single", 64, 14),
			version("v2", 2, false, "bare", cells, 15),
		)
	};
	let out = compile(&schema(64, "")).unwrap();
	let convert = &out[&PathBuf::from("/host/src/convert.rs")];
	let file = |name: &str| &out[&PathBuf::from(format!("mc-v1/src/{name}.rs"))];
	insta::assert_snapshot!(format!(
		"{}\n=== chunk_section_states ===\n{}\n=== chunk_section_biomes ===\n{}\n=== packet_column ===\n{}\n=== packet_map_chunk ===\n{}",
		&convert[convert.find("pub fn up_v1_2").unwrap()..],
		file("chunk_section_states"),
		file("chunk_section_biomes"),
		file("play/to_client/packet_column"),
		file("play/to_client/packet_map_chunk"),
	));
	let e = format!("{:#}", compile(&schema(4096, "")).unwrap_err());
	assert!(e.contains("64 entries became 4096"), "{e}");
	let rule = "updated(ChunkSection) { updated(biomes, up: custom(finer), down: custom(coarser)); };";
	compile(&schema(4096, rule)).unwrap();
}

#[test]
fn every_step_overrides_the_rule_of_a_field_type() {
	let version = |v: &str, protocol: i32| {
		format!(
			r#"package({v}) {{
	@!protocol [{protocol}]
	import("specializer:bytes", i8, varint);
	import("specializer:protodef", container, union);
	def(Item) => container {{ field(id) => i8; }};
	namespace(play) {{
		namespace(toClient) {{
			def(packet_cooldown) => container {{ field(item) => Item; }};
			def(packet) => union(Tag: varint) {{ variant(cooldown, match: 0) => packet_cooldown; }};
		}};
		namespace(toServer) {{
			def(packet) => union(Tag: varint) {{ variant(cooldown, match: 0) => Item; }};
		}};
	}};
}};
"#
		)
	};
	let convert = |rule: &str| {
		compile(&format!(
			"@!deduplicate true\n{}{}package(convert) {{ migrations {{ version(v1, name: \"1\"); version(v2, name: \"2\"); every {{ updated(Item, down: custom(item)); namespace(play) {{ namespace(toClient) {{ {rule} }}; }}; }}; }}; }};\n",
			version("v1", 1),
			version("v2", 2),
		))
	};
	let nested = "updated(item, down: custom(plain_item));";
	let out = convert(&format!("updated(packet_cooldown) {{ {nested} }};")).unwrap();
	let code = &out[&PathBuf::from("/host/src/convert.rs")];
	for f in ["plain_item", "item"] {
		let call = format!("custom::{f}(v, Version::V2, Version::V1, cx)");
		assert_eq!(code.matches(&call).count(), 1, "{code}");
	}
	let out = convert(&format!(
		"updated(packet) {{ updated(cooldown) {{ {nested} }}; }};"
	))
	.unwrap();
	let code = &out[&PathBuf::from("/host/src/convert.rs")];
	assert_eq!(code.matches("custom::plain_item(v,").count(), 1, "{code}");
}

const RULES: &str = r#"
@!deduplicate true
package(v1) {
	@!protocol [1]
	import("specializer:bytes", f32be as f32, f64be as f64, i32be as i32, bool, u8, varint, void);
	import("specializer:protodef", array, container, option, pstring, union);
	def(string) => pstring(Count: varint);
	def(BlockState) { derive(Copy); nominal; } => varint;
	def(Item) => container { field(id) => varint; field(count) => u8; };
	namespace(play) { namespace(toClient) {
		def(packet_event) => container { field(kind) => varint; field(data) => varint; };
		def(packet_open) => container { field(kind) => varint; field(slot) => Item; field(title) => option => string; };
		def(packet_many) => container { field(entity) => varint; field(items) => array(Count: varint) => Item; };
		def(packet_values) => container {
			field(speed) => i32; field(hand) => varint; field(command) => string; field(angle) => f32;
			field(kind) => string; field(items) => array(Count: varint) => Item;
		};
		def(packet) => union(Tag: varint) {
			variant(event, match: 0) => packet_event;
			variant(open, match: 1) => packet_open;
			variant(many, match: 2) => packet_many;
			variant(values, match: 3) => packet_values;
			variant(old, match: 4) => varint;
			variant(single, match: 5) => container { field(entity) => varint; field(item) => Item; };
			default;
		};
	}; };
};
package(v2) {
	@!protocol [2]
	import("specializer:bytes", f32be as f32, f64be as f64, i32be as i32, bool, u8, varint, void);
	import("specializer:protodef", array, container, option, pstring, union);
	def(string) => pstring(Count: varint);
	def(BlockState) { derive(Copy); nominal; } => varint;
	def(Item) => container { field(id) => varint; field(count) => varint; };
	namespace(play) { namespace(toClient) {
		def(packet_event) => container { field(kind) => varint; field(data) => varint; };
		def(packet_open) => container { field(kind) => varint; field(slot) => Item; field(title) => string; };
		def(packet_values) => container {
			field(speed) => f64; field(hand) => union(Tag: varint) { variant(main, match: 0); variant(off, match: 1); default; };
			field(command) => string; field(angle) => i32; field(kind) => string; field(items) => array(Count: varint) => Item;
		};
		def(packet) => union(Tag: varint) {
			variant(event, match: 0) => packet_event;
			variant(open, match: 1) => packet_open;
			variant(single, match: 2) => container { field(entity) => varint; field(item) => Item; };
			variant(values, match: 3) => packet_values;
			variant(total, match: 4) => varint;
			default;
		};
	}; };
};
package(convert) { migrations {
	fn(half, n) => n / 2;
	version(v1, name: "1");
	version(v2, name: "2") { RULES };
	every(from: "1") {
		updated(BlockState, both: custom(block_state));
		namespace(play) { namespace(toClient) { updated(packet_event) {
			converted(data, both: match(./kind) { [3, 5] => converted(BlockState(./data)); _ => ./data; });
		}; }; };
	};
}; };
"#;

const STEP: &str = r#"
	updated(Item) { converted(count); };
	namespace(play) { namespace(toClient) {
		updated(packet) {
			converted(open, up: match(./kind) {
				7 => [converted(self), (total: half(./kind) + 1)];
				9 => drop;
				_ => converted(self);
			});
			removed(many, up: [for(./items) { $i => (single: (entity: ./entity, item: converted(./$i))); }]);
			removed(old, up: match(self) { 0 => drop; 1 => default; _ => (total: self); });
			added(total, down: unsupported);
		};
		updated(packet_open) { converted(title, up: match(./title) { none => ""; $t => "[" .. ./$t .. "]"; }, down: ./title); };
		updated(packet_values) {
			converted(speed, up: f64(./speed) / 32.0, down: inverse);
			converted(hand, up: match(./hand) { 0 => main; 1 => off; $v => (default: ./$v); }, down: varint(./hand));
			converted(command, up: "/" .. ./command, down: strip(./command, "/"));
			converted(angle, up: i32(floor(./angle * 2.0)), down: f32(./angle));
			converted(kind, down: match(strip(./kind, "minecraft:")) { "is_fire" => "fire"; _ => drop; });
			converted(items, up: for(./items) { (count: 0, ..) => drop; $i => converted(./$i); });
		};
	}; };
"#;

#[test]
fn rule_expressions_convert_parts_and_drop() {
	let out = compile(&RULES.replace("RULES", STEP)).unwrap();
	let convert = &out[&PathBuf::from("/host/src/convert.rs")];
	insta::assert_snapshot!(&convert[convert.find("pub fn up_v1_2").unwrap()..]);
}

fn registries(rules: &str, last: &str) -> Result<BTreeMap<PathBuf, String>> {
	let text = schema_with(rules, ["", "", ""]);
	let mut text = text.replacen("version(v3, name: \"3\");", "version(v3, name: \"3\") { registry(item) { removed(\"record.13\", up: drop); }; };", 1);
	for (package, entries) in [
		("v1", "[air, stone, grass, 5, shovel, \"record.13\"]"),
		("v2", "[air, stone, granite, 5, shovel, short_grass, \"record.13\"]"),
		("v3", last),
	] {
		let at = text.find(&format!("package({package}) {{")).unwrap();
		let at = at + text[at..].find(NATIVES).unwrap();
		text.insert_str(at, &format!("registry(item) => {entries};\n"));
	}
	compile(&text)
}

#[test]
fn registries_convert_ids_step_by_step() {
	let rules = format!(
		"{CONVERT_X} registry(item) {{ added(granite, down: stone); renamed(grass, to: short_grass); }};"
	);
	let last = "[air, stone, granite, 5, shovel, short_grass]";
	let out = registries(&rules, last).unwrap();
	let mut shown = String::new();
	for (path, text) in &out {
		if path.ends_with("registry.rs") {
			shown += &format!("// {}\n{text}\n", path.display());
		}
	}
	let code = &out[&PathBuf::from("/host/src/convert.rs")];
	shown += &code[code.find("pub enum RegistryKey").unwrap()..];
	insta::assert_snapshot!(shown);

	let e = format!("{:#}", registries(CONVERT_X, last).unwrap_err());
	for problem in [
		"1 -> 2: registry(item): add `removed(grass, up: ...);`",
		"1 -> 2: registry(item): add `added(granite, down: ...);`",
		"1 -> 2: registry(item): add `added(short_grass, down: ...);`",
	] {
		assert!(e.contains(problem), "{e}");
	}
	let e = format!("{:#}", registries(&rules.replace("down: stone", "down: rock"), last).unwrap_err());
	assert!(e.contains("there is no rock to use instead"), "{e}");
	let e = format!("{:#}", registries(&rules, "[air, stone, granite, 5, shovel, short_grass, \"record.13\"]").unwrap_err());
	assert!(e.contains("record.13 is in both versions"), "{e}");
	let e = format!("{:#}", registries(&rules, "[air, stone, 1, shovel]").unwrap_err());
	assert!(e.contains("both have id 1"), "{e}");
}

fn block_registries(rules: &str) -> Result<BTreeMap<PathBuf, String>> {
	let mut text = schema(&format!("{CONVERT_X} registry(block) {{ {rules} }};"));
	for (package, entries) in [
		("v1", "[air, wall(east: [true, false], up: [true, false], default: (east: false)), cauldron(level: [0, 1, 2]), fence(east: [true, false])]"),
		("v2", "[air, stone, wall(east: [none, low, tall], up: [true, false]), cauldron, water_cauldron(level: [1, 2]), fence(east: [true, false])]"),
		("v3", "[air, stone, wall(east: [none, low, tall], up: [true, false]), cauldron, water_cauldron(level: [1, 2]), fence(east: [true, false])]"),
	] {
		let at = text.find(&format!("package({package}) {{")).unwrap();
		let at = at + text[at..].find(NATIVES).unwrap();
		text.insert_str(at, &format!("registry(block) => {entries};\n"));
	}
	compile(&text)
}

#[test]
fn states_follow_their_properties() {
	let rules = "added(stone, down: air); added(water_cauldron, down: cauldron);
		converted(east, up: (true: low, false: none), down: (none: false, low: true, tall: true));
		converted(cauldron(level: 1), up: water_cauldron(level: 1));
		converted(cauldron(level: 2), up: water_cauldron(level: 2));";
	let out = block_registries(rules).unwrap();
	let mut shown = String::new();
	for path in ["mc-root/src/registry.rs", "mc-v2/src/registry.rs"] {
		shown += &out[&PathBuf::from(path)];
	}
	let code = &out[&PathBuf::from("/host/src/convert.rs")];
	shown += &code[code.find("pub enum RegistryKey").unwrap()..];
	insta::assert_snapshot!(shown);

	let error = |rules: &str| format!("{:#}", block_registries(rules).unwrap_err());
	for (broken, problem) in [
		(
			rules.replace("(true: low, false: none)", "(true: low)"),
			"wall: east has no false, add `converted(east, up: (false: ...));`",
		),
		(
			rules.replace("water_cauldron(level: 2)", "water_cauldron(level: 3)"),
			"water_cauldron has no level: 3",
		),
		(
			rules.replace("cauldron(level: 2), up", "cauldron(level: 7), up"),
			"converted(cauldron(level: 7), up) matches no state",
		),
		(
			format!("{rules} converted(up, up: (true: false));"),
			"converted(up, up) is not needed",
		),
	] {
		let e = error(&broken);
		assert!(e.contains(problem), "{e}");
	}
}

#[test]
fn metadata_picks_variants_and_is_carried_over() {
	let compile = |rules: &str| {
		let mut text = schema(&format!("{CONVERT_X} registry(block) {{ {rules} }};"));
		for (package, list) in [
			("v1", "registry(block, metadata: true) => [air, stone, 17, log, 44, slab];"),
			("v2", "registry(block, metadata: true) => [air, stone, 17, log, 44, slab, 126, wooden_slab, 162, log2, barrier];"),
			("v3", "registry(block, metadata: true) => [air, stone, 17, log, 44, slab, 126, wooden_slab, 162, log2, barrier];"),
		] {
			let at = text.find(&format!("package({package}) {{")).unwrap();
			let at = at + text[at..].find(NATIVES).unwrap();
			text.insert_str(at, &format!("{list}\n"));
		}
		compile(&text)
	};
	let rules = "added(barrier, down: drop);
		added(log2, down: log(metadata: ./metadata / 4 * 4));
		added(wooden_slab, down: slab(metadata: ./metadata / 8 * 8 + 2));
		added(stone(metadata: [1..6, 9]), down: stone);";
	let out = compile(rules).unwrap();
	let code = &out[&PathBuf::from("/host/src/convert.rs")];
	insta::assert_snapshot!(&code[code.find("pub fn remap_metadata").unwrap()..]);
	let error = |rules: &str| format!("{:#}", compile(rules).unwrap_err());
	for (broken, problem) in [
		(
			rules.replace("./metadata / 4", "./meta / 4"),
			"expected numbers and `./metadata`",
		),
		(rules.replace("1..6", "6..1"), "the range 6..1 is empty"),
		(
			rules.replace("added(stone(", "added(dirt("),
			"added(dirt): there is no such entry",
		),
	] {
		let e = error(&broken);
		assert!(e.contains(problem), "{e}");
	}
}

#[test]
fn contents_of_entries_are_shared_between_versions() {
	let compile = |first: &str| {
		let mut text = schema(CONVERT_X);
		for (package, list) in [
			("v1", first),
			("v2", r#"registry(jukebox_song) => ("13": (length: 178.0, on: true), cat: (length: f64(1), list: [1, 2], "minecraft:x/y": ints(0, -1)), new: ());"#),
		] {
			let at = text.find(&format!("package({package}) {{")).unwrap();
			let at = at + text[at..].find(NATIVES).unwrap();
			text.insert_str(at, &format!("{list}\n"));
		}
		compile(&text)
	};
	let first = r#"registry(jukebox_song) => [2, "13", 5, cat]; registry(jukebox_song) => ("13": (length: 178.0, on: true), cat: (time: i64(5000000000)));"#;
	let out = compile(first).unwrap();
	let mut shown = String::new();
	for path in ["mc-v1/src/registry.rs", "mc-v2/src/registry.rs"] {
		shown += &format!("{}\n", out[&PathBuf::from(path)]);
	}
	insta::assert_snapshot!(shown);
	let error = |first: &str| format!("{:#}", compile(first).unwrap_err());
	for (broken, problem) in [
		(
			first.replace("5, cat]", "5, dog]"),
			"cat is not in its list",
		),
		(
			first.replace("i64(5000000000)", "5000000000"),
			"time: ",
		),
		(
			first.replace("on: true", "on: [1, true]"),
			"a list holds values of one type",
		),
	] {
		let e = error(&broken);
		assert!(e.contains(problem), "{e}");
	}
}

#[test]
fn registries_lose_their_metadata_in_steps_of_their_own() {
	let compile = |potions: [&str; 3], blocks: [&str; 3], older: &str, newer: &str| {
		let mut text = schema(&format!("{CONVERT_X} {older}"));
		for (i, (potion, block)) in potions.into_iter().zip(blocks).enumerate() {
			let at = text.find(&format!("package(v{}) {{", i + 1)).unwrap();
			let at = at + text[at..].find(NATIVES).unwrap();
			text.insert_str(at, &format!("registry(potion{potion}; registry(block{block};\n"));
		}
		let step = "version(v3, name: \"3\")";
		assert!(text.contains(&format!("{step};")));
		compile(&text.replace(&format!("{step};"), &format!("{step} {{ {newer} }};")))
	};
	let old_blocks = ", metadata: true) => [air, stone]";
	let old_potions = ", metadata: true) => [potion]";
	let potions = ") => [empty, healing, leaping, luck]";
	let blocks = [old_blocks, old_blocks, ") => [air, stone, granite]"];
	let older = "registry(potion) {
		renamed(potion(metadata: [8197, 8261]), to: healing);
		renamed(potion(metadata: 8203), to: leaping);
		added(empty, down: drop);
		added(luck, down: leaping);
	};";
	let newer = "registry(block) {
		renamed(air(metadata: 0), to: air);
		renamed(stone(metadata: 0), to: stone);
		renamed(stone(metadata: 1), to: granite);
	};";
	let out = compile([old_potions, potions, potions], blocks, older, newer).unwrap();
	let code = &out[&PathBuf::from("/host/src/convert.rs")];
	let from = code.find("pub fn flattening").unwrap();
	let to = from + code[from..].find("pub fn remap_metadata").unwrap();
	insta::assert_snapshot!(&code[from..to]);
	for (potions, older, problem) in [
		(
			[old_potions, potions, potions],
			"",
			"1 -> 2: registry(potion): add `renamed(potion(metadata: ...), to: ...);`",
		),
		(
			[potions, old_potions, old_potions],
			"",
			"1 -> 2: registry(potion): metadata can only go away, not appear",
		),
	] {
		let e = format!("{:#}", compile(potions, blocks, older, newer).unwrap_err());
		assert!(e.contains(problem), "{e}");
	}
}

#[test]
fn flattening_goes_both_ways_and_entries_carry_data() {
	let compile = |rules: &str, data: &str| {
		let mut text = schema(&format!("{CONVERT_X} registry(block) {{ {rules} }};"));
		let new = "registry(block) => [air, stone, granite, oak_log(axis: [x, y, z], default: (axis: y)), blue_ice];";
		for (package, list) in [
			("v1", "registry(block, metadata: true) => [air, stone, 17, log];"),
			("v2", new),
			("v3", &format!("{new} {data}")),
		] {
			let at = text.find(&format!("package({package}) {{")).unwrap();
			let at = at + text[at..].find(NATIVES).unwrap();
			text.insert_str(at, &format!("{list}\n"));
		}
		compile(&text)
	};
	let rules = "renamed(air(metadata: 0), to: air);
		renamed(stone(metadata: 0), to: stone);
		renamed(stone(metadata: 1), to: granite);
		renamed(log(metadata: 0), to: oak_log);
		renamed(log(metadata: 4), to: oak_log(axis: x));
		added(blue_ice, down: stone);";
	let data = "registry(block, data: true) => (stone: (hardness: 1.5));";
	let out = compile(rules, data).unwrap();
	let code = &out[&PathBuf::from("/host/src/convert.rs")];
	let from = code.find("pub fn contents").unwrap();
	let to = from + code[from..].find("pub fn remap_metadata").unwrap();
	let mut shown = code[from..to].to_owned();
	shown += &out[&PathBuf::from("mc-v3/src/registry.rs")];
	insta::assert_snapshot!(shown);
	let error = |rules: &str, data: &str| format!("{:#}", compile(rules, data).unwrap_err());
	for (rules, data, problem) in [
		(
			rules.replace("added(blue_ice, down: stone);", ""),
			data.to_owned(),
			"add `added(blue_ice, down: ...);`",
		),
		(
			rules.replace("renamed(stone(metadata: 1), to: granite);", ""),
			data.to_owned(),
			"add `added(granite, down: ...);`",
		),
		(
			rules.replace("log(metadata: 4)", "log(metadata: 0)"),
			data.to_owned(),
			"log:0 is renamed twice",
		),
		(
			rules.to_owned(),
			data.replace("stone:", "dirt:"),
			"dirt is not in its list",
		),
		(
			rules.to_owned(),
			data.replace("block", "biome"),
			"has data, but no list",
		),
	] {
		let e = error(&rules, &data);
		assert!(e.contains(problem), "{e}");
	}
}

fn id_registries(repr: &str, every: &str, step: &str) -> Result<String> {
	let version = |v: &str, protocol: i32, repr: &str, item: &str, block: &str| {
		format!(
			r#"package({v}) {{
	@!protocol [{protocol}]
	{NATIVES}
	@encoding bytes::be @scalar i16 def_native(i16);
	registry(item) => {item};
	registry(block, metadata: true) => {block};
	def(ItemId) {{ derive(Copy); nominal; }} => {repr};
	def(StateId) {{ derive(Copy); nominal; }} => varint;
	def(BlockId) {{ derive(Copy); nominal; }} => varint;
	def(Block) {{ derive(Copy); }} => container {{ field(id) => i16; field(metadata) => u8; }};
	namespace(play) {{
		namespace(toClient) {{
			def(packet) => union(Tag: varint) {{
				variant(item, match: 0) => ItemId;
				variant(state, match: 1) => StateId;
				variant(block, match: 2) => BlockId;
				variant(place, match: 3) => Block;
			}};
		}};
	}};
}};
"#
		)
	};
	let (old, new) = ("[air, lamp(lit: [true, false])]", "[air, granite, lamp(lit: [true, false])]");
	let blocks = "[air, stone]";
	let schema = format!(
		"@!deduplicate true\n{}{}{}package(convert) {{ migrations {{ version(v1, name: \"1\"); version(v2, name: \"2\") {{ registry(item) {{ added(granite, down: air); }}; {step} }}; version(v3, name: \"3\") {{ registry(block) {{ added(stone(metadata: 1), down: stone); }}; }}; every {{ {every} }}; }}; }};\n",
		version("v1", 1, repr, old, blocks),
		version("v2", 2, "varint", new, blocks),
		version("v3", 3, "varint", new, blocks),
	);
	Ok(compile(&schema)?[&PathBuf::from("/host/src/convert.rs")].clone())
}

const ID_RULES: &str = "
	updated(ItemId, up: registry(item, missing: 0), down: registry(item, missing: 0));
	updated(StateId, up: registry(item, states: true), down: registry(item, states: true));
	updated(BlockId, up: registry(block, missing: self), down: registry(block, missing: self));
	updated(Block, up: registry(block, missing: self), down: registry(block, missing: self));
";

#[test]
fn ids_follow_their_registry() {
	let functions = |code: &str| code[code.find("fn step_").unwrap()..code.find("pub enum RegistryKey").unwrap()].to_owned();
	let out = id_registries("i16", ID_RULES, "").unwrap();
	assert!(out.contains("(Root::PlayToClient, Version::V2, Version::V3)"), "{out}");
	assert!(!out.contains("fn up_v2_3"), "{out}");
	insta::assert_snapshot!(functions(&out));

	let own = "updated(Block, down: registry(block, missing: 1));";
	let every = ID_RULES.replace("registry(item, missing: 0)", "registry(item)");
	let error = |every: &str, step: &str| format!("{:#}", id_registries("i16", every, step).unwrap_err());
	for (every, step, problem) in [
		(every.as_str(), own, "1 -> 2: Block, down: registry(block) does not change here"),
		(&every.replace("(block,", "(rock,"), "", "no version has a registry(rock)"),
		(&every.replace("(block,", "(block, states: true,"), "", "have no states"),
		(&every.replace("missing: self", "missing: 1.5"), "", "`missing: drop`, `self`, an id"),
		(
			&every.replace("updated(Block, up: registry(block,", "updated(Block, up: registry(item,"),
			"",
			"converts a `nominal` number",
		),
		(
			&every,
			"namespace(play) { namespace(toClient) { updated(packet) { converted(item, up: registry(item)); }; }; };",
			"write it on `updated`",
		),
	] {
		let e = error(every, step);
		assert!(e.contains(problem), "{problem}: {e}");
	}
	let e = format!("{:#}", id_registries("f64", ID_RULES, "").unwrap_err());
	assert!(e.contains("fits i32"), "{e}");
}

#[test]
fn rule_expressions_report_what_is_wrong() {
	let count = "field(id) => varint; field(count) => ";
	let (v1, v2) = RULES.split_at(RULES.find("package(v2)").unwrap());
	let named = format!(
		"{}{}",
		v1.replacen("def(string)", "def(Count) => u8; def(string)", 1),
		v2.replacen("def(string)", "def(Count) => varint; def(string)", 1)
	);
	assert!(named.contains(count));
	let error = |schema: &str, from: &str, to: &str| {
		assert!(STEP.contains(from), "{from}");
		let step = STEP.replace(from, to);
		format!(
			"{:#}",
			compile(&schema.replace("RULES", &step)).unwrap_err()
		)
	};
	let item = "updated(Item) { converted(count); };";
	for (schema, from, to, expected) in [
		(
			named.as_str(),
			item,
			"updated(Item) { converted(count, up: Count(./count), down: u8(./count)); };",
			"Count is ",
		),
		(
			RULES,
			item,
			"updated(Item) { converted(count, up: gone(./count), down: u8(./count)); };",
			"gone",
		),
		(
			RULES,
			"half(./kind)",
			"half(./kind, 2)",
			"half(...) takes 1 values, got 2",
		),
		(
			RULES,
			"up: f64(./speed) / 32.0, down: inverse",
			"up: floor(f64(./speed)), down: inverse",
			"can be inverted",
		),
		(
			RULES,
			"(total: half(./kind) + 1)",
			"(absent: 1)",
			"absent",
		),
	] {
		let e = error(schema, from, to);
		assert!(e.contains(expected), "{to}: {e}");
	}
}

#[test]
fn rule_expressions_read_tags_and_send_other_packets() {
	let step = r##"
	updated(Item, both: custom(item));
	updated(BlockState, up: custom(block_state), down: custom(block_state));
	namespace(play) { namespace(toClient) {
		updated(packet) {
			converted(event, up: match(bool(./kind > 0 && ./data > 0)) {
				true => [custom(before), converted(self)];
				false => (total: ./kind);
			}, down: match(./kind) { 1 => (old: ./data); _ => converted(self); });
			removed(many, up: drop);
			removed(old, up: drop);
			added(total, down: (event: (kind: self, data: 0)));
		};
		updated(packet_event) { converted(data, both: varint(converted(BlockState(./data), missing: 7))); };
		updated(packet_open) { converted(title, up: match(./title) { none => "#" .. ./kind; $t => ./$t; }, down: ./title); };
		updated(packet_values) {
			converted(speed, up: f64(./speed), down: i32(size(./items)));
			converted(hand, up: tagged(./hand), down: match(./hand) { main => 0; (default: 4) => 5; (default: $tag) => ./$tag; off => 1; });
			converted(angle);
			converted(kind, up: "n" .. ./kind, down: strip(./kind, "n"));
		};
	}; };
"##;
	let out = compile(&RULES.replace("RULES", step)).unwrap();
	let convert = &out[&PathBuf::from("/host/src/convert.rs")];
	insta::assert_snapshot!(&convert[convert.find("pub fn up_v1_2").unwrap()..]);
}

#[test]
fn a_new_packet_leaves_other_functions_alone() {
	let functions = |rules: &str| -> Vec<String> {
		let out = compile(rules).unwrap();
		let convert = &out[&PathBuf::from("/host/src/convert.rs")];
		let functions = &convert[convert.find("pub fn up_v1_2").unwrap()..];
		let names = functions.lines().filter(|l| l.contains("fn "));
		names.map(str::to_owned).collect()
	};
	let old = RULES.replace("RULES", STEP);
	let mut new = old.clone();
	for (count, arm) in [("u8", 6), ("varint", 5)] {
		let packet = format!("def(Item) => container {{ field(id) => varint; field(count) => {count}; }};");
		assert!(new.contains(&packet));
		new = new.replace(
			&packet,
			&format!("{packet} def(Added) => container {{ field(added) => Item; }};"),
		);
		let at = new.match_indices("\t\t\tdefault;\n").nth(usize::from(arm == 5)).unwrap().0;
		new.insert_str(at, &format!("\t\t\tvariant(added, match: {arm}) => Added;\n"));
	}
	let (old, new) = (functions(&old), functions(&new));
	let added: Vec<_> = new.iter().filter(|f| !old.contains(f)).cloned().collect();
	assert_eq!(
		added.iter().map(|f| f.split('(').next().unwrap()).collect::<Vec<_>>(),
		["pub fn up_v1_2_v2_Added", "pub fn down_v1_2_v1_Added"]
	);
	let kept: Vec<_> = new.into_iter().filter(|f| !added.contains(f)).collect();
	assert_eq!(kept, old);
}

#[test]
fn arms_bind_what_only_an_operation_or_conversion_reads() {
	let arm = |value: &str| {
		let step = STEP.replace(
			"updated(packet_open)",
			&format!("updated(packet_event) {{ converted(data, up: match(./kind) {{ 1 => 2; $k => {value}; }}, down: converted(BlockState(./data))); }}; updated(packet_open)"),
		);
		let out = compile(&RULES.replace("RULES", &step)).unwrap();
		let convert = &out[&PathBuf::from("/host/src/convert.rs")];
		let from = convert.find("\t\t1_i32 => 2_i32,\n").unwrap();
		convert[from..from + convert[from..].find("\n\t}").unwrap()].to_owned()
	};
	insta::assert_snapshot!(
		[
			"abs(./$k)",
			"varint(floor(f64(./$k) / 2.0))",
			"varint(converted(BlockState(./$k)))",
			"varint(converted(BlockState(./data), missing: BlockState(./$k)))",
		]
		.map(arm)
		.join("\n")
	);
}

#[test]
fn an_arm_of_the_payload_wins_over_a_packet() {
	let hand = "union(Tag: varint) { variant(main, match: 0); default; }";
	let schema = RULES.replace("variant(old, match: 4) => varint;", "variant(old, match: 4) => varint; variant(book, match: 6) => varint;")
		.replace("variant(total, match: 4) => varint;", &format!("variant(total, match: 4) => varint; variant(book, match: 6) => {hand};"));
	let book = "converted(book, up: match(self) { 0 => main; $v => (default: ./$v); }, down: drop);";
	let step = STEP.replace("added(total, down: unsupported);", &format!("added(total, down: unsupported); {book}"));
	let out = compile(&schema.replace("RULES", &step)).unwrap();
	let convert = &out[&PathBuf::from("/host/src/convert.rs")];
	assert!(convert.contains("PacketBook::Default(*b_v)"), "{convert}");
	assert!(!convert.contains("Packet::Default(*b_v)"), "{convert}");
}

const HOLDERS: &str = r##"
@!deduplicate true
package(v1) {
	@!protocol [1]
	import("specializer:bytes", f32be as f32, varint, void);
	import("specializer:protodef", array, container, option, pstring, union);
	import("specializer:minecraft_data", registryEntryHolder, registryEntryHolderSet);
	def(string) => pstring(Count: varint);
	def(ItemId) { derive(Copy); nominal; } => varint;
	def(Items) => registryEntryHolderSet(Id: ItemId) { field(name) => string; };
	def(Tag) => registryEntryHolderSet { field(name) => string; };
	def(Sound) => registryEntryHolder { field(event) => container { field(name) => string; field(range) => option => f32; }; };
	def(Song) => registryEntryHolder(Id: ItemId) { field(name) => string; };
	registry(item) => [air, stone, dirt];
	registry(sound) => [hit, step];
	namespace(play) { namespace(toClient) {
		def(packet_use) => container { field(items) => Items; field(sound) => Sound; field(song) => Song; };
		def(packet_tag) => container { field(tag) => string; };
		def(packet_block) => container { field(state) => varint; };
		def(packet) => union(Tag: varint) {
			variant(use, match: 0) => packet_use;
			variant(tag, match: 1) => packet_tag;
			variant(block, match: 2) => packet_block;
			default;
		};
	}; };
};
package(v2) {
	@!protocol [2]
	import("specializer:bytes", f32be as f32, varint, void);
	import("specializer:protodef", array, container, option, pstring, union);
	import("specializer:minecraft_data", registryEntryHolder, registryEntryHolderSet);
	def(string) => pstring(Count: varint);
	def(ItemId) { derive(Copy); nominal; } => varint;
	def(Items) => registryEntryHolderSet(Id: ItemId) { field(name) => string; };
	def(Tag) => registryEntryHolderSet { field(name) => string; };
	def(Sound) => registryEntryHolder { field(event) => container { field(name) => string; field(range) => option => f32; }; };
	def(Song) => registryEntryHolder(Id: ItemId) { field(name) => string; };
	registry(item) => [air, stone, clay, dirt];
	registry(sound) => SOUNDS;
	namespace(play) { namespace(toClient) {
		def(packet_use) => container { field(items) => Items; field(sound) => Sound; field(song) => Song; };
		def(packet_tag) => container { field(tag) => Tag; };
		def(packet_block) => container { field(state) => varint; };
		def(packet) => union(Tag: varint) {
			variant(use, match: 0) => packet_use;
			variant(tag, match: 1) => packet_tag;
			variant(block, match: 2) => packet_block;
			default;
		};
	}; };
};
package(convert) { migrations {
	version(v1, name: "1");
	version(v2, name: "2") {
		registry(item) { added(clay, down: drop); };
		registry(sound) { RULES };
		namespace(play) { namespace(toClient) { updated(packet_tag) {
			converted(tag, up: (name: strip(./tag, "#")), down: match(./tag) { (name: $name) => ./$name; _ => drop; });
		}; }; };
	};
	every {
		updated(ItemId, both: registry(item, missing: 0));
		updated(Sound, both: registry(sound, missing: (name: "minecraft:" .. ./$name, range: none)));
	};
	every { namespace(play) { namespace(toClient) { updated(packet_block) {
		converted(state, both: match(./state) {
			0 => converted(ItemId(./state), missing: drop);
			1 => converted(ItemId(./state), missing: 2);
			_ => varint(converted(ItemId(./state / 16))) * 16 + ./state % 16;
		});
	}; }; }; };
}; };
"##;

#[test]
fn holders_convert_their_ids() {
	let schema = |sounds: &str, rules: &str| {
		compile(&HOLDERS.replace("SOUNDS", sounds).replace("RULES", rules)).unwrap()
	};
	let out = schema("[break, hit]", "removed(step, up: drop); added(break, down: drop);");
	let convert = &out[&PathBuf::from("/host/src/convert.rs")];
	insta::assert_snapshot!(&convert[convert.find("pub fn up_v1_2").unwrap()..]);
}

#[test]
fn rules_of_every_step_rest_where_their_ids_stay() {
	let schema = HOLDERS
		.replace("SOUNDS", "[hit, step]")
		.replace("RULES", "");
	let (from, to) = (
		schema.find("package(v2)").unwrap(),
		schema.find("package(convert)").unwrap(),
	);
	let third = schema[from..to].replace("v2", "v3").replace("[2]", "[3]");
	let schema = format!("{}{third}{}", &schema[..to], &schema[to..]);
	let schema = schema
		.replace("	every {\n		updated(ItemId", "	version(v3, name: \"3\");\n	every {\n		updated(ItemId")
		.replace("	updated(Sound, both: registry(sound, missing: (name: \"minecraft:\" .. ./$name, range: none)));", "");
	let out = compile(&schema).unwrap();
	let convert = &out[&PathBuf::from("/host/src/convert.rs")];
	assert!(convert.contains("fn up_v1_2_v1_play_toClient_packet_block"), "{convert}");
	assert!(!convert.contains("fn up_v2_3_v1_play_toClient_packet_block"), "{convert}");
	assert!(!convert.contains("fn up_v2_3_v1_ItemId"), "{convert}");
}

#[test]
fn metadata_keys_are_checked() {
	let compile = |[k1, k2, k3]: [&str; 3]| {
		let mut text = schema(CONVERT_X);
		for (package, keys) in [("v1", k1), ("v2", k2), ("v3", k3)] {
			let at = text.find(&format!("package({package}) {{")).unwrap();
			let at = at + text[at..].find(NATIVES).unwrap();
			let data = match keys.is_empty() {
				true => String::new(),
				false => format!("registry(entity_type, keys: true) => ({keys});"),
			};
			text.insert_str(at, &format!("registry(entity_type) => [pig];\n{data}\n"));
		}
		compile(&text)
	};
	let v1 = "entity: (flags: byte, air: short), mob: (extends: entity, no_ai: byte(15)), pig: (extends: mob, age: byte(12))";
	assert_eq!(
		compile([v1, "pig: (extends: mob, baby: byte(12))", ""]).unwrap(),
		compile(["", "", ""]).unwrap()
	);
	let error = |keys: [&str; 3]| format!("{:#}", compile(keys).unwrap_err());
	for (keys, problem) in [
		([v1, "", "pig: cow"], "3: cow has no metadata keys"),
		(["entity: ()", "", ""], "1: pig has no metadata keys"),
		([v1, "entity: mob", ""], "2: entity is its own parent"),
		([v1, "mob: (extends: entity, air: byte(15))", ""], "2: mob has two keys air"),
		([v1, "mob: (extends: entity, no_ai: byte(1))", ""], "2: mob: air and no_ai both have the key 1"),
		([v1, "mob: (no_ai: byte(1, 2))", ""], "no_ai: a type takes only the index of the key"),
	] {
		let error = error(keys);
		assert!(error.contains(problem), "{error}");
	}
}

const TAG_VERSION: &str = r#"package(NAME) {
	@!protocol [PROTOCOL]
	import("specializer:bytes", varint);
	import("specializer:protodef", array, container, pstring, union);
	def(string) => pstring(Count: varint);
	def(tags) => array(Count: varint) => container { field(tagName) => string; field(entries) => array(Count: varint) => varint; };
	LISTS
	namespace(play) { namespace(toClient) {
		def(packet_tags) => PACKET;
		def(packet) => union(Tag: varint) { variant(tags, match: 0) => packet_tags; };
	}; };
};
"#;

const TAG_RULES: &str = "updated(packet_tags, both: tags(blockTags: block, itemTags: item, complete: true));";

fn tagged(lists: [&str; 4], step: &str, rule: &str) -> Result<String> {
	let fields = "container { field(blockTags) => tags; field(itemTags) => tags; }";
	let groups = "array(Count: varint) => container { field(tagType) => string; field(tags) => tags; }";
	let packages: String = lists
		.iter()
		.zip([fields, groups, groups, groups])
		.zip(1..)
		.map(|((lists, packet), i)| {
			TAG_VERSION
				.replace("NAME", &format!("v{i}"))
				.replace("PROTOCOL", &i.to_string())
				.replace("LISTS", lists)
				.replace("PACKET", packet)
		})
		.collect();
	let schema = format!(
		"@!deduplicate true\n{packages}package(convert) {{ migrations {{ version(v1, name: \"1\"); version(v2, name: \"2\") {{ {step} }}; version(v3, name: \"3\"); version(v4, name: \"4\"); every {{ namespace(play) {{ namespace(toClient) {{ {rule} }}; }}; }}; }}; }};\n"
	);
	Ok(compile(&schema)?[&PathBuf::from("/host/src/convert.rs")].clone())
}

const TAG_LISTS: [&str; 4] = [
	"registry(block) => [air, wool, log]; registry(item) => [stick]; tags(block) => (carpets: [wool], burns: [\"#logs\", wool], logs: [log]);",
	"registry(block) => [air, cloth, stone, log]; registry(item) => [stick]; tags(block) => (carpets: drop, wool_carpets: [cloth], burns: (added: [cloth], removed: [wool]), hard: [stone]);",
	"registry(block) => [air, cloth, stone, log]; registry(item) => [stick]; tags(item) => (sticks: [stick]);",
	"registry(block) => [air, cloth, stone, log]; registry(item) => [stick];",
];
const TAG_STEP: &str = "registry(block) { removed(wool, up: cloth); added(cloth, down: wool); added(stone, down: log); }; tags(block) { renamed(carpets, to: wool_carpets); }; namespace(play) { namespace(toClient) { updated(packet) { converted(tags, up: [custom(seen), converted(self)]); }; }; };";

#[test]
fn tags_follow_their_registries() {
	let out = tagged(TAG_LISTS, TAG_STEP, TAG_RULES).unwrap();
	assert!(out.contains("(Root::PlayToClient, Version::V3, Version::V4)"), "{out}");
	assert!(!out.contains("fn up_v3_4"), "{out}");
	insta::assert_snapshot!(&out[out.find("pub fn up_v1_2").unwrap()..out.find("pub trait Tag ").unwrap()]);
}

#[test]
fn tags_state_only_what_changes() {
	let error = |version: usize, find: &str, with: &str| {
		let mut lists = TAG_LISTS.map(str::to_owned);
		assert!(lists[version].contains(find));
		lists[version] = lists[version].replace(find, with);
		format!("{:#}", tagged(std::array::from_fn(|i| lists[i].as_str()), TAG_STEP, TAG_RULES).unwrap_err())
	};
	for (version, find, with, problem) in [
		(0, "logs: [log]", "logs: [twig]", "version 1: tags(block): logs: there is no twig"),
		(0, "[\"#logs\", wool]", "[\"#twigs\"]", "burns: there is no \"#twigs\""),
		(0, "logs: [log]", "logs: [\"#burns\"]", "holds itself"),
		(0, "logs: [log]", "logs: [log, log]", "an entry is listed twice"),
		(1, "hard: [stone]", "logs: [log]", "tags(block): logs: the version before has the same"),
		(1, "hard: [stone]", "hard: (added: [stone])", "the version before has no such tag"),
		(1, "hard: [stone]", "hard: drop", "the version before has the same"),
		(1, "removed: [wool]", "removed: [air]", "it had no air"),
		(2, "tags(item)", "tags(fluid)", "version 3: tags(fluid): there is no registry(fluid)"),
	] {
		let e = error(version, find, with);
		assert!(e.contains(problem), "{problem}: {e}");
	}
	for (step, rule, problem) in [
		(&*TAG_STEP.replace("to: wool_carpets", "to: rugs"), TAG_RULES, "tags(block)/renamed(carpets): version 2 has no rugs"),
		(TAG_STEP, "updated(packet_tags, both: tags(blockTags: block));", "`tags` convert lists of a registry's name"),
		(TAG_STEP, "updated(packet_tags, both: tags(blockTags: block, itemTags: rock));", "there is no registry(rock) in both versions"),
	] {
		let e = format!("{:#}", tagged(TAG_LISTS, step, rule).unwrap_err());
		assert!(e.contains(problem), "{problem}: {e}");
	}
}

const ENTITY_VERSION: &str = r#"package(NAME) {
	@!protocol [PROTOCOL]
	import("specializer:bytes", i32be as i32, u8, varint);
	import("specializer:protodef", array, container, union);
	def(EntityType) { derive(Copy); nominal; } => varint;
	def(BlockState) { derive(Copy); nominal; } => varint;
	LISTS
	namespace(play) { namespace(toClient) {
		def(packet_login) => container { field(id) => i32; };
		def(packet_spawn) => container { field(id) => varint; field(type) => EntityType; field(data) => varint; };
		def(packet_cart) => container { field(id) => varint; field(moving) => union(Tag: i32) { variant(no, match: 0); default => u8; }; };
		def(packet) => union(Tag: varint) {
			variant(login, match: 0) => packet_login;
			variant(spawn, match: 1) => packet_spawn;
			variant(cart, match: 2) => packet_cart;
			variant(destroy, match: 3) => array(Count: varint) => varint;
			variant(respawn, match: 4);
		};
	}; };
};
"#;

const ENTITY_LISTS: [&str; 3] = [
	"registry(entity_type) => [arrow, cow, pigman]; registry(object) => [10, cart, chest_cart]; registry(entity_type, keys: true) => (thing: (flags: u8), arrow: thing, cow: thing, pigman: thing, cart: thing, chest_cart: thing, player: thing);",
	"registry(entity_type) => [arrow, cow, fox, piglin]; registry(object) => [10, cart, chest_cart]; registry(entity_type, keys: true) => (fox: thing, piglin: thing);",
	"registry(entity_type) => [arrow, cow, fox, piglin, player]; registry(object) => [10, cart, chest_cart];",
];

const ENTITY_STEP: &str = "registry(entity_type) { added(fox, down: cow); renamed(pigman, to: piglin); };";

const ENTITY_STATE: &str = r#"
	state(player) => varint;
	state(entities, key: varint) => registry(entity_type);
	every {
		updated(EntityType, both: registry(entity_type));
		updated(BlockState, both: custom(block_state));
		namespace(play) { namespace(toClient) {
			updated(packet) {
				updated(login) { clears(entities); sets(player, ./id); sets(entities(./id), player); };
				updated(respawn) { clears(entities); sets(entities($player), player); };
				updated(spawn) { sets(entities(./id), entry(entity_type, ./type)); };
				updated(cart) { sets(entities(./id), match(./moving/$tag) { 2 => chest_cart; _ => entry(object, 10); }); };
				updated(destroy) { forgets(entities(self)); };
			};
			updated(packet_spawn) {
				converted(data, both: match(entities(./id)) { [arrow, cow] => converted(BlockState(./data)); _ => ./data; });
			};
		}; };
	};
"#;

fn with_entities(step: &str, rules: &str) -> Result<String> {
	let packages: String = ENTITY_LISTS
		.iter()
		.zip(1..)
		.map(|(lists, i)| {
			ENTITY_VERSION
				.replace("NAME", &format!("v{i}"))
				.replace("PROTOCOL", &i.to_string())
				.replace("LISTS", lists)
		})
		.collect();
	let schema = format!(
		"@!deduplicate true\n{packages}package(convert) {{ migrations {{ version(v1, name: \"1\"); version(v2, name: \"2\") {{ {step} }}; version(v3, name: \"3\") {{ registry(entity_type) {{ added(player, down: drop); }}; }}; {rules} }}; }};\n"
	);
	Ok(compile(&schema)?[&PathBuf::from("/host/src/convert.rs")].clone())
}

#[test]
fn states_follow_the_packets_of_every_version() {
	let out = with_entities(ENTITY_STEP, ENTITY_STATE).unwrap();
	let part = |from: &str, to: &str| {
		let start = out.find(from).unwrap();
		&out[start..start + out[start..].find(to).unwrap()]
	};
	insta::assert_snapshot!(format!(
		"{}{}",
		part("pub fn convert(", "pub mod v1 "),
		part("pub fn up_v1_2_v1_play_toClient_packet_spawn(", "pub fn down_"),
	));
	for (rules, find, with, problem) in [
		(ENTITY_STATE, "entry(object, 10)", "sheep", "no version has an entity sheep"),
		(ENTITY_STATE, "2 => chest_cart", "2 => fox", "version 1 has no entity fox"),
		(ENTITY_STATE, "entry(object, 10)", "entry(item, 10)", "`entry` takes one of the registries entity_type, object"),
		(ENTITY_STATE, "forgets(entities(self))", "forgets(entities)", "`forgets` takes a key and `clears` none"),
		(ENTITY_STATE, "sets(player, ./id)", "sets(players, ./id)", "there is no state(players)"),
		(ENTITY_STATE, "sets(player, ./id)", "sets(player(./id), 1)", "state(player) has no key"),
		(ENTITY_STATE, "entities($player)", "entities($self)", "has the key $self, which is no state with one value"),
		(ENTITY_STATE, "updated(respawn)", "updated(rebirth)", "play::toClient::packet/rebirth: no version has it"),
		(ENTITY_STATE, "state(player) => varint", "state(player) => registry(entity_type)", "expected `state(name) => type;`"),
	] {
		assert!(rules.contains(find), "{find}");
		let e = format!("{:#}", with_entities(ENTITY_STEP, &rules.replace(find, with)).unwrap_err());
		assert!(e.contains(problem), "{problem}: {e}");
	}
	let step = format!("{ENTITY_STEP} namespace(play) {{ namespace(toClient) {{ updated(packet) {{ updated(respawn) {{ clears(entities); }}; }}; }}; }};");
	let e = format!("{:#}", with_entities(&step, ENTITY_STATE).unwrap_err());
	assert!(e.contains("entities belongs into `every`"), "{e}");
}

const METADATA_VERSION: &str = r#"package(NAME) {
	@!protocol [PROTOCOL]
	import("specializer:bytes", bool, f32be as f32, i8, u8, varint);
	import("specializer:generic", terminated);
	import("specializer:protodef", container, pstring, union);
	def(string) => pstring(Count: varint);
	def(BlockState) { derive(Copy); nominal; } => varint;
	LISTS
	def(entityMetadata) => terminated(end: u8(255)) => ENTRY;
	namespace(play) { namespace(toClient) {
		def(packet_spawn) => container { field(id) => varint; field(type) => varint; field(metadata) => entityMetadata; };
		def(packet_metadata) => container { field(id) => varint; field(metadata) => entityMetadata; };
		def(packet) => union(Tag: varint) {
			variant(spawn, match: 0) => packet_spawn;
			variant(metadata, match: 1) => packet_metadata;
		};
	}; };
};
"#;

const METADATA_LISTS: [&str; 3] = [
	"def(item) { argument(kind) => u8; } => union(tag: ./$kind) { variant(byte, match: 0) => i8; variant(int, match: 1) => varint; variant(string, match: 2) => string; default; };
	registry(entity_type) => [arrow, cow, zombie, cart];
	registry(entity_type, keys: true) => (thing: (flags: byte, name: string), arrow: (extends: thing, critical: byte), mob: (extends: thing, no_ai: byte(4)), ageable: (extends: mob, age: byte(6)), cow: (extends: ageable, milk: int), zombie: (extends: ageable, kind: int), cart: (extends: thing, block: int));",
	"registry(entity_type) => [arrow, cow, husk, zombie, cart];
	registry(entity_type, keys: true) => (arrow: (extends: thing, critical: boolean), mob: (extends: thing, mob_flags: byte), ageable: (extends: mob, baby: boolean), husk: ageable, thing: (flags: byte, silent: boolean, name: string));",
	"registry(entity_type) => [arrow, cow, husk, zombie, cart];",
];

const METADATA_STEP: &str = r#"
	registry(entity_type) { added(husk, down: zombie); };
	updated(entityMetadata) { updated(items) { updated(value) { added(boolean, down: (byte: i8(self))); converted(default, both: drop); }; }; };
	metadata(mob) { renamed(no_ai, to: mob_flags); converted(mob_flags, down: self % 2); };
	metadata(ageable) { renamed(age, to: baby); converted(baby, up: bool(self < 0), down: match(self) { true => -1; false => 0; }); };
	metadata(husk) { removed(kind, down: 2); converted(mob_flags, up: self % 4); };
	metadata(cow, up: custom(spots));
"#;

const METADATA_STATE: &str = r#"
	state(entities, key: varint) => registry(entity_type);
	every {
		updated(BlockState, both: custom(block_state));
		metadata(cart) { converted(block, both: converted(BlockState(self))); };
		namespace(play) { namespace(toClient) {
			updated(packet) { updated(spawn) { sets(entities(./id), entry(entity_type, ./type)); }; };
			updated(packet_spawn) { converted(metadata, both: metadata(entities(./id), first: true)); };
			updated(packet_metadata) { converted(metadata, both: metadata(entities(./id))); };
		}; };
	};
"#;

fn with_metadata(step: &str, rules: &str) -> Result<String> {
	let external = "container { field(key) => u8; field(type) => u8; field(value) => item(kind: ../type); }";
	let inline = "container { field(key) => u8; field(value) => union(Tag: varint) { variant(byte, match: 0) => i8; variant(int, match: 1) => varint; variant(boolean, match: 2) => bool; variant(string, match: 3) => string; default; }; }";
	let packages: String = METADATA_LISTS
		.iter()
		.zip([external, inline, inline])
		.zip(1..)
		.map(|((lists, entry), i)| {
			METADATA_VERSION
				.replace("NAME", &format!("v{i}"))
				.replace("PROTOCOL", &i.to_string())
				.replace("LISTS", lists)
				.replace("ENTRY", entry)
		})
		.collect();
	let schema = format!(
		"@!deduplicate true\n{packages}package(convert) {{ migrations {{ version(v1, name: \"1\"); version(v2, name: \"2\") {{ {step} }}; version(v3, name: \"3\"); {rules} }}; }};\n"
	);
	Ok(compile(&schema)?[&PathBuf::from("/host/src/convert.rs")].clone())
}

#[test]
fn metadata_follows_the_names_of_its_keys() {
	let out = with_metadata(METADATA_STEP, METADATA_STATE).unwrap();
	let part = |from: &str, to: &str| {
		let start = out.find(from).unwrap();
		&out[start..start + out[start..].find(to).unwrap()]
	};
	insta::assert_snapshot!(format!(
		"{}{}",
		part("pub enum MetadataKey", "pub mod v1 "),
		part("pub fn up_v1_2_metadata(", "pub enum RegistryKey"),
	));
}

#[test]
fn metadata_that_changes_its_type_needs_a_rule() {
	for (find, with, problem) in [
		("renamed(age, to: baby); converted(baby,", "converted(baby,", "metadata(ageable)/converted(baby) is not used"),
		("removed(kind, down: 2)", "removed(sort, down: 2)", "metadata(husk)/removed(sort): the entities have no key of this name"),
		("removed(kind, down: 2)", "removed(kind)", "metadata(husk)/removed(kind): needs `down: ...`"),
		("metadata(husk)", "metadata(fox)", "metadata(fox)/removed(kind): the entities have no key of this name"),
		("up: custom(spots)", "up: drop", "all the keys take `up: custom(...)`"),
		("metadata(cow, up: custom(spots));", "metadata(cow) { joined(milk, to: age); };", "unknown rule `joined`"),
		("converted(mob_flags, down: self % 2);", "converted(mob_flags, down: self % 2); converted(mob_flags, up: self);", "converted(mob_flags) is given twice"),
	] {
		assert!(METADATA_STEP.contains(find), "{find}");
		let e = format!("{:#}", with_metadata(&METADATA_STEP.replace(find, with), METADATA_STATE).unwrap_err());
		assert!(e.contains(problem), "{problem}: {e}");
	}
	for (find, with, problem) in [
		("metadata(entities(./id), first: true)", "metadata(entities(./id), last: true)", "expected `metadata(state(key))`"),
		("metadata(entities(./id), first: true)", "metadata(mobs(./id))", "there is no state(mobs) with a key"),
		("updated(BlockState, both: custom(block_state));", "updated(packet_metadata, both: metadata(entities(./id)));", "can only be"),
	] {
		assert!(METADATA_STATE.contains(find), "{find}");
		let e = format!("{:#}", with_metadata(METADATA_STEP, &METADATA_STATE.replace(find, with)).unwrap_err());
		assert!(e.contains(problem), "{problem}: {e}");
	}
}
