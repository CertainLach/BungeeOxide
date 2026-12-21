use pds2_core::specializer::{Facets, Registry};
use pds2_specializer_protodef::UpgradeRegistry;

pub mod migrations;
mod registry_holder;
mod top_bit_set;
mod upgraders;

use registry_holder::{RegistryEntryHolder, RegistryEntryHolderSet};
use top_bit_set::TopBitSetTerminatedArray;
use upgraders::{AnonOptionalNbt, AnonymousNbt, EntityMetadataLoop, LpVec3, Opaque, UUID};

fn register_facets(reg: &mut Facets) {
	pds2_specializer_generic::register_terminated(reg, "entityMetadataLoop");

	reg.register_struct_lowering("topBitSetTerminatedArray", TopBitSetTerminatedArray);
	reg.register_rust_functions::<pds2_specializer_bytes::Bytes>("topBitSetTerminatedArray", TopBitSetTerminatedArray);
	reg.register_functions::<pds2_specializer_bytes::Bytes, pds2_core::specializer::TsDefault>("topBitSetTerminatedArray", TopBitSetTerminatedArray);
	reg.register_codec_lowering("topBitSetTerminatedArray", "bytes", TopBitSetTerminatedArray);

	reg.register_asthir("registryEntryHolder", RegistryEntryHolder);
	reg.register_struct_lowering("registryEntryHolder", RegistryEntryHolder);
	reg.register_rust_functions::<pds2_specializer_bytes::Bytes>("registryEntryHolder", RegistryEntryHolder);
	reg.register_functions::<pds2_specializer_bytes::Bytes, pds2_core::specializer::TsDefault>("registryEntryHolder", RegistryEntryHolder);
	reg.register_value("registryEntryHolder", RegistryEntryHolder);
	reg.register_codec_lowering("registryEntryHolder", "bytes", RegistryEntryHolder);

	reg.register_asthir("registryEntryHolderSet", RegistryEntryHolderSet);
	reg.register_struct_lowering("registryEntryHolderSet", RegistryEntryHolderSet);
	reg.register_rust_functions::<pds2_specializer_bytes::Bytes>("registryEntryHolderSet", RegistryEntryHolderSet);
	reg.register_functions::<pds2_specializer_bytes::Bytes, pds2_core::specializer::TsDefault>("registryEntryHolderSet", RegistryEntryHolderSet);
	reg.register_value("registryEntryHolderSet", RegistryEntryHolderSet);
	reg.register_codec_lowering("registryEntryHolderSet", "bytes", RegistryEntryHolderSet);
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
