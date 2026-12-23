use bungeeoxide_converter::generated::convert::{Packet, v1_21_4};
use bungeeoxide_converter::{Root, Session, THREAD_STACK, Version, convert};

const CONTAINER: u8 = 62;

fn containers(levels: usize) -> Vec<u8> {
	let empty = v1_21_4::play_to_client_packet::Ty::SetCursorItem(v1_21_4::slot::Ty::V0);
	let mut data = Packet::from(empty).encode().unwrap();
	data.pop();
	for level in 0..=levels {
		data.extend([1, 1, u8::from(level < levels), 0]);
		if level < levels {
			data.extend([CONTAINER, 1]);
		}
	}
	data
}

#[test]
fn nested_items_fit_the_stack_of_a_worker() {
	let run = || {
		let mut converted = 0;
		for levels in 0..600 {
			for to in [Version::V26_1, Version::V1_20_3, Version::V1_8] {
				let out = convert(
					Root::PlayToClient,
					Version::V1_21_4,
					to,
					&containers(levels),
					&mut Session::new(),
				);
				converted += usize::from(out.is_ok());
			}
		}
		converted
	};
	let converted = std::thread::Builder::new()
		.stack_size(THREAD_STACK)
		.spawn(run)
		.unwrap()
		.join()
		.unwrap();
	assert!((10..1800).contains(&converted), "{converted}");
}
