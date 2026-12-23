use bungeeoxide_converter::Version;
use bungeeoxide_converter::generated::convert::RegistryKey;

#[test]
fn shelf_mushrooms_have_a_shape_on_the_same_wall() {
	let block = RegistryKey::Block;
	let state = block
		.parse_state(Version::V26_3, "shelf_mushroom[age=1,facing=north]")
		.unwrap();
	let old = block.remap_state(Version::V26_3, Version::V26_2, state);
	assert_eq!(
		old.and_then(|s| block.describe(Version::V26_2, s))
			.as_deref(),
		Some("minecraft:cocoa[age=2,facing=south]")
	);
}
