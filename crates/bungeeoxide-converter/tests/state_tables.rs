use bungeeoxide_converter::Version;
use bungeeoxide_converter::generated::convert::RegistryKey;
use bungeeoxide_converter::registry;

#[test]
fn states_follow_every_step_between_versions() {
	for (from, state, to, expected) in [
		(
			Version::V1_13,
			"cobblestone_wall[east=true,north=false,south=true,up=false,waterlogged=true,west=false]",
			Version::V1_16,
			"cobblestone_wall[east=low,north=none,south=low,up=false,waterlogged=true,west=none]",
		),
		(
			Version::V26_1,
			"cobblestone_wall[east=tall,north=none,south=low,up=true,waterlogged=false,west=none]",
			Version::V1_13,
			"cobblestone_wall[east=true,north=false,south=true,up=true,waterlogged=false,west=false]",
		),
		(
			Version::V1_14,
			"jigsaw[facing=up]",
			Version::V1_20,
			"jigsaw[orientation=up_north]",
		),
		(
			Version::V1_20,
			"jigsaw[orientation=west_up]",
			Version::V1_14,
			"jigsaw[facing=west]",
		),
		(
			Version::V1_13,
			"cauldron[level=2]",
			Version::V1_17,
			"water_cauldron[level=2]",
		),
		(
			Version::V1_13,
			"cauldron[level=0]",
			Version::V1_17,
			"cauldron",
		),
		(
			Version::V1_17,
			"lava_cauldron",
			Version::V1_13,
			"cauldron[level=3]",
		),
		(
			Version::V1_17,
			"powder_snow_cauldron[level=1]",
			Version::V1_16_2,
			"cauldron[level=1]",
		),
		(
			Version::V1_14,
			"note_block[instrument=banjo,note=7,powered=true]",
			Version::V1_13,
			"note_block[instrument=chime,note=7,powered=true]",
		),
		(
			Version::V1_21_3,
			"creaking_heart[axis=y,creaking=active]",
			Version::V26_1,
			"creaking_heart[axis=y,creaking_heart_state=awake,natural=false]",
		),
		(
			Version::V26_1,
			"creaking_heart[axis=x,creaking_heart_state=awake,natural=true]",
			Version::V1_21_3,
			"creaking_heart[axis=x,creaking=active]",
		),
		(
			Version::V1_19_4,
			"torchflower_crop[age=2]",
			Version::V1_20,
			"torchflower",
		),
	] {
		let blocks = RegistryKey::Block;
		let id = blocks.parse_state(from, state).unwrap();
		assert_eq!(
			blocks.describe(from, id).unwrap(),
			format!("minecraft:{state}")
		);
		let mapped = registry::remap_state(from, to, id);
		assert_eq!(
			blocks.describe(to, mapped).unwrap(),
			format!("minecraft:{expected}"),
			"{from} -> {to}"
		);
	}
}
