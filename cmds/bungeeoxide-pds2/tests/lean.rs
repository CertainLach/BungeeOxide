use std::collections::BTreeMap;
use std::io::Write;
use std::path::PathBuf;
use std::process::{Command, Stdio};

use anyhow::Result;
use pds2_core::generator::GeneratorOutput;
use pds2_core::mir;
use pds2_core::module::{ModuleSpec, parse_program};

fn generated(schema: &str) -> Result<GeneratorOutput> {
	let reg = bungeeoxide_pds2::registry();
	let files: BTreeMap<String, String> = [("root.pds".to_owned(), schema.to_owned())].into();
	let program = parse_program(&ModuleSpec::File("root.pds".to_owned()), None, &files, &reg)?;
	let types = mir::from_hir(&program.ns, &reg)?;
	let mut out = GeneratorOutput::new();
	pds2_core::generator::lean::generate(&types, &mut out, &reg)?;
	Ok(out)
}

fn model(schema: &str) -> Result<String> {
	Ok(generated(schema)?[&PathBuf::from("./model/Model.lean")].clone())
}

fn table(schema: &str) -> Result<(String, String)> {
	let mut out = generated(schema)?;
	let mut file = |name: &str| out.remove(&PathBuf::from("./model").join(name)).unwrap();
	Ok((file("Model.lean"), file("Memory.txt")))
}

fn check_lean(code: &str) {
	let mut child = match Command::new("lean")
		.arg("--stdin")
		.stdin(Stdio::piped())
		.stdout(Stdio::piped())
		.stderr(Stdio::piped())
		.spawn()
	{
		Ok(child) => child,
		Err(e) if e.kind() == std::io::ErrorKind::NotFound => return,
		Err(e) => panic!("failed to spawn lean: {e}"),
	};
	child
		.stdin
		.take()
		.unwrap()
		.write_all(code.as_bytes())
		.unwrap();
	let output = child.wait_with_output().unwrap();
	assert!(
		output.status.success(),
		"lean typecheck failed:\nstdout:\n{}\nstderr:\n{}\n--- code ---\n{code}",
		String::from_utf8_lossy(&output.stdout),
		String::from_utf8_lossy(&output.stderr),
	);
}

fn without_work_prelude(code: &str) -> &str {
	code.split_once("\nend Work\n")
		.map_or(code, |(_, rest)| rest.trim_start_matches('\n'))
}

#[test]
fn work_covers_chunk_data() {
	let model = model(
		r#"import("specializer:bytes", i16be, varint);
		import("specializer:protodef", container);
		import("specializer:minecraft_data", biomeContainer, chunkColumn, chunkSections, palettedContainer);
		output(model) { repr(lean::model) { codec(work) { def(Chunk); def(OldChunk); }; }; };
		def(Section) => container {
			field(blockCount) => i16be;
			field(states) => palettedContainer(entries: 4096, bits: 15, format: "bare") => varint;
			field(biomes) => biomeContainer(entries: 64, format: "single") => varint;
		};
		def(Chunk) => chunkSections(Count: varint, padded: true) => Section;
		def(OldChunk) => chunkColumn(bits: 13, format: "listed") => varint;"#,
	)
	.unwrap();
	check_lean(&model);
	insta::assert_snapshot!(without_work_prelude(&model));
}

#[test]
fn memory_covers_chunks() {
	let (model, table) = table(
		r#"import("specializer:bytes", i16be, varint);
		import("specializer:protodef", container);
		import("specializer:minecraft_data", biomeContainer, chunkColumn, chunkSections, palettedContainer);
		output(model) { repr(lean::model) { codec(memory) { def(Chunk); def(OldChunk); }; }; };
		def(Section) => container {
			field(blockCount) => i16be;
			field(states) => palettedContainer(entries: 4096, bits: 15, format: "bare") => varint;
			field(biomes) => biomeContainer(entries: 64, format: "single") => varint;
		};
		def(Chunk) => chunkSections(Count: varint, padded: true) => Section;
		def(OldChunk) => chunkColumn(bits: 13, format: "listed") => varint;"#,
	)
	.unwrap();
	check_lean(&model);
	insta::assert_snapshot!("memory_of_chunks", table);
}

#[test]
fn a_loop_with_keys_allocates_no_more_than_for_all_of_them() {
	let schema = |key: &str| {
		format!(
			r#"import("specializer:bytes", u8, i64be);
			import("specializer:minecraft_data", entityMetadataLoop);
			import("specializer:protodef", container, option);
			output(model) {{ repr(lean::model) {{ codec(memory) {{ def(Entries); }}; }}; }};
			def(Entries) => entityMetadataLoop(end: u8(255)) => container {{
				field({key}) => u8;
				field(value) => option => i64be;
			}};"#
		)
	};
	let (model, bounded) = table(&schema("key")).unwrap();
	check_lean(&model);
	let (_, unbounded) = table(&schema("slot")).unwrap();
	insta::assert_snapshot!("memory_of_a_loop", format!("{bounded}\n{unbounded}"));
}
