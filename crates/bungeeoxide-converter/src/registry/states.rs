use crate::generated::convert::Version;

type Adjusted = (String, Vec<(String, String)>);

fn wall_side(value: &str, up: bool) -> &str {
	match (up, value) {
		(true, "true") => "low",
		(true, _) => "none",
		(false, "none") => "false",
		(false, _) => "true",
	}
}

pub(super) fn adjusted(
	from: Version,
	to: Version,
	name: &str,
	values: &[(&str, &str)],
) -> Option<Adjusted> {
	let value = |key: &str, default| {
		values
			.iter()
			.find(|(k, _)| *k == key)
			.map_or(default, |(_, v)| *v)
	};
	let renamed = |name: &str, key: &str, value: String| {
		Some((name.to_owned(), vec![(key.to_owned(), value)]))
	};
	match (from, to) {
		(Version::V1_15_2, Version::V1_16) | (Version::V1_16, Version::V1_15_2)
			if name.ends_with("_wall") =>
		{
			let up = from == Version::V1_15_2;
			let sides = values.iter().map(|(k, v)| {
				let side = matches!(*k, "east" | "west" | "north" | "south");
				let v = if side { wall_side(v, up) } else { v };
				((*k).to_owned(), v.to_owned())
			});
			Some((name.to_owned(), sides.collect()))
		}
		(Version::V1_15_2, Version::V1_16) if name == "jigsaw" => {
			let orientation = match value("facing", "north") {
				facing @ ("up" | "down") => format!("{facing}_north"),
				facing => format!("{facing}_up"),
			};
			renamed(name, "orientation", orientation)
		}
		(Version::V1_16, Version::V1_15_2) if name == "jigsaw" => {
			let orientation = value("orientation", "north_up");
			let facing = orientation.split('_').next().unwrap_or("north");
			renamed(name, "facing", facing.to_owned())
		}
		(Version::V1_16_2, Version::V1_17) if name == "cauldron" => match value("level", "0") {
			"0" => Some((name.to_owned(), vec![])),
			level => renamed("water_cauldron", "level", level.to_owned()),
		},
		(Version::V1_17, Version::V1_16_2) if name == "lava_cauldron" => {
			renamed("cauldron", "level", "3".to_owned())
		}
		(Version::V1_17, Version::V1_16_2) if name.ends_with("_cauldron") => {
			renamed("cauldron", "level", value("level", "0").to_owned())
		}
		_ => None,
	}
}
