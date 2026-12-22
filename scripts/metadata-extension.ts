const bound = "crate::pds_native::Get<crate::pds_native::ExtensionRegistry<crate::pds_native::EntityMetadata>>";

const requires = (repr: string) => `	repr(rust::${repr}) {
		codec(bytes) {
			input("${bound}");
		};
	};`;

const natives = `def_native(ExtensionError) {
	error;
};

def_native(metadataExtension) {
	argument(type) => varint;

	throws(ExtensionError);

${requires("default")}

${requires("view")}
};
`;

for (const path of Deno.args) {
	const text = await Deno.readTextFile(path);
	if (text.includes("def_native(metadataExtension)")) continue;
	const loop = text.search(/^def\(entityMetadata\) => entityMetadataLoop\(end: u8\(255\)\)/m);
	if (loop < 0) continue;
	const item = text.search(/^def\(entityMetadata(Item|Entry)\)/m);
	if (item < 0) throw new Error(`${path}: no metadata value union`);
	const end = text.indexOf("\n};", item);
	const at = text.slice(0, end).search(/\tdefault;(?![\s\S]*\tdefault;)/);
	if (at < item) throw new Error(`${path}: the metadata value union has no default`);
	const out = `${text.slice(0, at)}\tdefault => metadataExtension(type: varint(../$tag));${text.slice(at + "\tdefault;".length)}`;
	await Deno.writeTextFile(path, `${out.trimEnd()}\n\n${natives}`);
	console.log(path);
}
