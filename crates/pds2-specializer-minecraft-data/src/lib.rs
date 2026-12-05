use genco::lang::Rust;
use pds2_core::lang::JavaScript;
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
	reg.register_codegen::<Rust>("topBitSetTerminatedArray", TopBitSetTerminatedArray);
	reg.register_codegen::<JavaScript>("topBitSetTerminatedArray", TopBitSetTerminatedArray);
	reg.register_value("topBitSetTerminatedArray", TopBitSetTerminatedArray);
	register_encoder(reg, "topBitSetTerminatedArray", TopBitSetTerminatedArray);

	reg.register_asthir("registryEntryHolder", RegistryEntryHolder);
	reg.register_layout("registryEntryHolder", RegistryEntryHolder);
	reg.register_codegen::<Rust>("registryEntryHolder", RegistryEntryHolder);
	reg.register_codegen::<JavaScript>("registryEntryHolder", RegistryEntryHolder);
	reg.register_value("registryEntryHolder", RegistryEntryHolder);
	register_encoder(reg, "registryEntryHolder", RegistryEntryHolder);

	reg.register_asthir("registryEntryHolderSet", RegistryEntryHolderSet);
	reg.register_layout("registryEntryHolderSet", RegistryEntryHolderSet);
	reg.register_codegen::<Rust>("registryEntryHolderSet", RegistryEntryHolderSet);
	reg.register_codegen::<JavaScript>("registryEntryHolderSet", RegistryEntryHolderSet);
	reg.register_value("registryEntryHolderSet", RegistryEntryHolderSet);
	register_encoder(reg, "registryEntryHolderSet", RegistryEntryHolderSet);
}

pub fn register(reg: &mut Registry) {
	reg.register_definition("migrations", migrations::Migrations);
	register_facets(reg);
	let library = reg.library("minecraft_data");
	library
		.set_prelude(include_str!("../prelude.pds"))
		.add_helpers("registryEntryHolder", &["varint"])
		.add_helpers("registryEntryHolderSet", &["varint"]);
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
