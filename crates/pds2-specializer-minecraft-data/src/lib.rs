use pds2_core::specializer::{Facets, Registry};
use pds2_specializer_bytes::register_encoder;
use pds2_specializer_protodef::UpgradeRegistry;

pub mod migrations;
mod natives;
mod ts;

use natives::*;

fn register_facets(reg: &mut Facets) {
	pds2_specializer_generic::register_terminated(reg, "entityMetadataLoop");

	reg.register_layout("topBitSetTerminatedArray", TopBitSetTerminatedArray);
	reg.register_codegen::<pds2_core::specializer::RustDefault>("topBitSetTerminatedArray", TopBitSetTerminatedArray);
	reg.register_codegen::<pds2_core::specializer::RustShared>("topBitSetTerminatedArray", TopBitSetTerminatedArray);
	reg.register_codegen::<pds2_core::specializer::RustView>("topBitSetTerminatedArray", TopBitSetTerminatedArray);
	reg.register_functions::<pds2_specializer_bytes::Bytes, pds2_core::specializer::RustDefault>("topBitSetTerminatedArray", TopBitSetTerminatedArray);
	reg.register_functions::<pds2_specializer_bytes::Bytes, pds2_core::specializer::RustShared>("topBitSetTerminatedArray", TopBitSetTerminatedArray);
	reg.register_functions::<pds2_specializer_bytes::Bytes, pds2_core::specializer::RustView>("topBitSetTerminatedArray", TopBitSetTerminatedArray);
	reg.register_codegen::<pds2_core::specializer::TsDefault>("topBitSetTerminatedArray", TopBitSetTerminatedArray);
	reg.register_functions::<pds2_specializer_bytes::Bytes, pds2_core::specializer::TsDefault>("topBitSetTerminatedArray", TopBitSetTerminatedArray);
	reg.register_value("topBitSetTerminatedArray", TopBitSetTerminatedArray);
	register_encoder(reg, "topBitSetTerminatedArray", TopBitSetTerminatedArray);

	reg.register_asthir("registryEntryHolder", RegistryEntryHolder);
	reg.register_layout("registryEntryHolder", RegistryEntryHolder);
	reg.register_codegen::<pds2_core::specializer::RustDefault>("registryEntryHolder", RegistryEntryHolder);
	reg.register_codegen::<pds2_core::specializer::RustShared>("registryEntryHolder", RegistryEntryHolder);
	reg.register_codegen::<pds2_core::specializer::RustView>("registryEntryHolder", RegistryEntryHolder);
	reg.register_functions::<pds2_specializer_bytes::Bytes, pds2_core::specializer::RustDefault>("registryEntryHolder", RegistryEntryHolder);
	reg.register_functions::<pds2_specializer_bytes::Bytes, pds2_core::specializer::RustShared>("registryEntryHolder", RegistryEntryHolder);
	reg.register_functions::<pds2_specializer_bytes::Bytes, pds2_core::specializer::RustView>("registryEntryHolder", RegistryEntryHolder);
	reg.register_codegen::<pds2_core::specializer::TsDefault>("registryEntryHolder", RegistryEntryHolder);
	reg.register_functions::<pds2_specializer_bytes::Bytes, pds2_core::specializer::TsDefault>("registryEntryHolder", RegistryEntryHolder);
	reg.register_value("registryEntryHolder", RegistryEntryHolder);
	register_encoder(reg, "registryEntryHolder", RegistryEntryHolder);

	reg.register_asthir("registryEntryHolderSet", RegistryEntryHolderSet);
	reg.register_layout("registryEntryHolderSet", RegistryEntryHolderSet);
	reg.register_codegen::<pds2_core::specializer::RustDefault>("registryEntryHolderSet", RegistryEntryHolderSet);
	reg.register_codegen::<pds2_core::specializer::RustShared>("registryEntryHolderSet", RegistryEntryHolderSet);
	reg.register_codegen::<pds2_core::specializer::RustView>("registryEntryHolderSet", RegistryEntryHolderSet);
	reg.register_functions::<pds2_specializer_bytes::Bytes, pds2_core::specializer::RustDefault>("registryEntryHolderSet", RegistryEntryHolderSet);
	reg.register_functions::<pds2_specializer_bytes::Bytes, pds2_core::specializer::RustShared>("registryEntryHolderSet", RegistryEntryHolderSet);
	reg.register_functions::<pds2_specializer_bytes::Bytes, pds2_core::specializer::RustView>("registryEntryHolderSet", RegistryEntryHolderSet);
	reg.register_codegen::<pds2_core::specializer::TsDefault>("registryEntryHolderSet", RegistryEntryHolderSet);
	reg.register_functions::<pds2_specializer_bytes::Bytes, pds2_core::specializer::TsDefault>("registryEntryHolderSet", RegistryEntryHolderSet);
	reg.register_value("registryEntryHolderSet", RegistryEntryHolderSet);
	register_encoder(reg, "registryEntryHolderSet", RegistryEntryHolderSet);
}

pub fn register(reg: &mut Registry) {
	reg.register_definition("migrations", migrations::Migrations);
	let library = reg.library("minecraft_data");
	library.set_prelude(include_str!("../prelude.pds"));
	register_facets(library);
}

pub fn register_upgraders(reg: &mut UpgradeRegistry) {
	reg.register(EntityMetadataLoop);
	reg.register(TopBitSetTerminatedArray);
	reg.register(RegistryEntryHolder);
	reg.register(RegistryEntryHolderSet);
	reg.register(UUID);
	reg.register(AnonOptionalNbt);
	reg.register(AnonymousNbt);
	reg.register(LpVec3);
	for name in [
		"nbt",
		"optionalNbt",
		"compressedNbt",
		"byte_array",
		"string",
		"entityDelta",
	] {
		reg.register(Opaque(name));
	}
}
