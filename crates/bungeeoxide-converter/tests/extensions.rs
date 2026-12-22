use bungeeoxide_converter::generated::convert::{Root, Version, v1_12_2, v1_20_3, v26_4};
use bungeeoxide_converter::pds::{Input, Output, Result};
use bungeeoxide_converter::{Session, convert};
use bungeeoxide_pds_natives::{EntityMetadata, ExtensionCodec, ExtensionRegistry, WithExtensions};

struct Mana;
impl ExtensionCodec<EntityMetadata> for Mana {
	type Value = [u8; 2];
	const NAME: &'static str = "mymod:mana";

	fn serialize(value: &[u8; 2], output: &mut Output) -> Result<()> {
		output.write(value);
		Ok(())
	}
	fn deserialize(input: &mut Input) -> Result<[u8; 2]> {
		input.exact()
	}
	fn size_of(_: &[u8; 2]) -> usize {
		2
	}
}

macro_rules! round_trips {
	($name:ident, $module:path, $id:literal, $bytes:expr_2021) => {
		#[test]
		fn $name() {
			use $module as metadata;
			let bytes: &[u8] = &$bytes;
			let registry = ExtensionRegistry::new().with::<Mana>($id);
			let value =
				metadata::deserialize(&mut WithExtensions::input(bytes, &registry)).unwrap();
			assert_eq!(value.len(), 2);
			assert_eq!(metadata::size_of(&value), bytes.len());
			let mut output = Output::new();
			metadata::serialize(&value, &mut output).unwrap();
			assert_eq!(output.as_slice(), bytes);
			let unknown = metadata::deserialize(&mut Input::new(bytes)).unwrap_err();
			assert_eq!(
				unknown.to_string(),
				concat!("no codec is registered for entity metadata type ", $id)
			);
		}
	};
}

round_trips!(
	plain_tags_reach_extensions,
	v1_12_2::entity_metadata,
	256,
	[9, 0x80, 2, 255, 1, 0, 0, 42, 255]
);
round_trips!(
	union_tags_reach_extensions,
	v1_20_3::entity_metadata,
	256,
	[9, 0x80, 2, 255, 1, 0, 0, 42, 255]
);
round_trips!(
	inline_tags_reach_extensions,
	v26_4::entity_metadata,
	256,
	[9, 0x80, 2, 255, 1, 0, 0, 42, 255]
);

#[test]
fn the_converter_rejects_unregistered_types() {
	use v26_4::play_to_client_packet as packet;
	let registry = ExtensionRegistry::new().with::<Mana>(256);
	let metadata = v26_4::entity_metadata::deserialize(&mut WithExtensions::input(
		&[9, 0x80, 2, 255, 1, 255],
		&registry,
	))
	.unwrap();
	let mut output = Output::new();
	packet::serialize(
		&packet::Ty::EntityMetadata(v26_4::play_to_client_packet_entity_metadata::Ty {
			entity_id: 5,
			metadata,
		}),
		&mut output,
	)
	.unwrap();
	let error = convert(
		Root::PlayToClient,
		Version::V26_4,
		Version::V26_3,
		output.as_slice(),
		&mut Session::new(),
	)
	.unwrap_err();
	assert_eq!(
		error.to_string(),
		"can't encode: ExtensionError(Unknown { kind: \"entity metadata type\", id: \"256\" })"
	);
}
