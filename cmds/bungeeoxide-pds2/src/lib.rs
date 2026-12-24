use pds2_core::specializer::Registry;
use pds2_specializer_protodef::UpgradeRegistry;

pub mod survey;

pub fn registry() -> Registry {
	let mut reg = Registry::default();
	pds2_specializer_bytes::register(&mut reg);
	pds2_specializer_bits::register(&mut reg);
	pds2_specializer_generic::register(&mut reg);
	pds2_specializer_protodef::register(&mut reg);
	pds2_specializer_minecraft_data::register(&mut reg);
	reg
}

pub fn upgraders() -> UpgradeRegistry {
	let mut reg = UpgradeRegistry::default();
	pds2_specializer_protodef::register_upgraders(&mut reg);
	pds2_specializer_minecraft_data::register_upgraders(&mut reg);
	let specializers = registry();
	for library in ["bytes", "protodef", "minecraft_data"] {
		let prelude = specializers
			.prelude(library)
			.expect("the library is registered with a prelude");
		reg.import_from(library, prelude)
			.expect("library preludes parse");
	}
	reg
}
