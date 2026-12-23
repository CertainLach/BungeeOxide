use crate::Session;
use crate::generated::convert::{Root, Version, packet_name};
use crate::pds::{Input, Result};
use crate::pds_native::pds_varint::deserialize as varint;

fn int(input: &mut Input) -> Result<i32> {
	Ok(i32::from_be_bytes(input.exact()?))
}

fn destroyed(version: Version, data: &[u8]) -> Result<Vec<i32>> {
	let input = &mut Input::new(data);
	match version {
		Version::V1_17 => {
			varint(input)?;
			Ok(vec![varint(input)?])
		}
		_ if version >= Version::V1_8 => {
			varint(input)?;
			(0..varint(input)?).map(|_| varint(input)).collect()
		}
		_ if version >= Version::V1_3_2 => {
			input.read()?;
			(0..input.read()?).map(|_| int(input)).collect()
		}
		_ => {
			input.read()?;
			Ok(vec![int(input)?])
		}
	}
}

pub(crate) fn forget_destroyed(version: Version, data: &[u8], cx: &mut Session) {
	let Some("entity_destroy" | "destroy_entity") = packet_name(Root::PlayToClient, version, data)
	else {
		return;
	};
	for id in destroyed(version, data).unwrap_or_default() {
		cx.forget(id);
		super::rewind::forget(cx, id);
		super::prenetty::forget(cx, id);
		super::v1_17_1_to_1_19_4::forget(cx, id);
		super::v1_19_4_to_1_20_5::forget(cx, id);
		super::v1_21_4_to_26_1::forget(cx, id);
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn destroyed_entities_are_read_in_every_format() {
		for (version, data, ids) in [
			(Version::V1_0_1, vec![29, 0, 0, 1, 2], vec![258]),
			(
				Version::V1_6_4,
				vec![29, 2, 0, 0, 0, 7, 0, 0, 1, 0],
				vec![7, 256],
			),
			(
				Version::V1_7,
				vec![19, 2, 0, 0, 0, 7, 0, 0, 1, 0],
				vec![7, 256],
			),
			(Version::V1_8, vec![19, 2, 7, 0x80, 2], vec![7, 256]),
			(Version::V1_17, vec![58, 0x80, 2], vec![256]),
			(Version::V1_17_1, vec![58, 2, 7, 0x80, 2], vec![7, 256]),
		] {
			assert_eq!(destroyed(version, &data).unwrap(), ids, "{version}");
			let name = packet_name(Root::PlayToClient, version, &data);
			assert!(
				matches!(name, Some("entity_destroy" | "destroy_entity")),
				"{version} {name:?}"
			);
		}
	}

	#[test]
	fn destroyed_entities_are_forgotten() {
		let mut cx = Session::new();
		let (old, new) = (Version::V1_8, Version::V1_9);
		for id in [7, 8] {
			let mut boat = vec![14, id, 1];
			boat.resize(21, 0);
			crate::convert(Root::PlayToClient, old, new, &boat, &mut cx).unwrap();
		}
		cx.mount(8, 7);
		crate::convert(Root::PlayToClient, old, new, &[19, 1, 7], &mut cx).unwrap();
		assert_eq!((cx.entity(new, 7), cx.entity(new, 8)), ("", "boat"));
		assert!(cx.passengers(7).is_empty() && cx.dismount(8).is_none());
	}
}
