use bungeeoxide_converter::generated::convert::{inspect, passed, tested};
use bungeeoxide_converter::{Root, Session, Version, convert, step};

const ROOTS: [Root; 4] = [
	Root::PlayToClient,
	Root::PlayToServer,
	Root::ConfigurationToClient,
	Root::LoginToServer,
];

fn number(version: Version, n: i64) -> Vec<u8> {
	match version >= Version::V1_7 && n > 127 {
		true => vec![n as u8 | 128, (n >> 7) as u8],
		false => vec![n as u8],
	}
}

#[test]
fn packets_a_step_leaves_alone_are_what_decoding_gives() {
	let mut compared = 0;
	for pair in Version::ALL.windows(2) {
		for (from, to) in [(pair[0], pair[1]), (pair[1], pair[0])] {
			for root in ROOTS {
				for (first, last, new) in passed(root, from, to) {
					for n in *first..=*last {
						let head = number(from, n);
						let zeros = |len: usize| [head.clone(), vec![0; len]].concat();
						let Some(data) = (0..64)
							.map(zeros)
							.find(|data| inspect(root, from, data).is_ok())
						else {
							continue;
						};
						let kept = convert(root, from, to, &data, &mut Session::new()).unwrap();
						let decoded = step(root, from, to, &data, &mut Session::new()).unwrap();
						assert_eq!(kept, decoded, "{root:?} {from} -> {to}: {n}");
						let there = number(to, n - first + new);
						assert_eq!(kept, [[&there, &data[head.len()..]].concat()]);
						compared += 1;
					}
				}
			}
		}
	}
	assert!(compared > 10_000, "{compared}");
}

#[test]
fn packets_a_step_leaves_alone_are_not_checked() {
	let keep_alive = [0u8, 0x85, 0x00, 7];
	let mut cx = Session::new();
	let (from, to) = (Version::V1_8, Version::V1_9);
	assert!(inspect(Root::PlayToClient, from, &keep_alive).is_err());
	let out = convert(Root::PlayToClient, from, to, &keep_alive, &mut cx).unwrap();
	assert_eq!(out, [[0x1f, 0x85, 0x00, 7]]);
}

#[test]
fn packets_which_pass_a_test_are_what_decoding_gives() {
	let mut compared = 0;
	for pair in Version::ALL.windows(2) {
		for (from, to) in [(pair[0], pair[1]), (pair[1], pair[0])] {
			for root in ROOTS {
				for (old, new, tests) in tested(root, from, to) {
					let head = number(from, *old);
					let zeros = |len: usize| [head.clone(), vec![0; len]].concat();
					let Some(data) = (0..64)
						.map(zeros)
						.find(|data| inspect(root, from, data).is_ok())
					else {
						continue;
					};
					let kept = convert(root, from, to, &data, &mut Session::new()).unwrap();
					let decoded = step(root, from, to, &data, &mut Session::new()).unwrap();
					assert_eq!(kept, decoded, "{root:?} {from} -> {to}: {old}, {tests}");
					assert_eq!(kept, [[&number(to, *new), &data[head.len()..]].concat()]);
					compared += 1;
				}
			}
		}
	}
	assert!(compared > 500, "{compared}");
}

#[test]
fn chunks_are_decoded_when_the_versions_have_other_biomes() {
	let (from, to) = (Version::V1_21_6, Version::V1_21_8);
	let mut cx = Session::new();
	let biomes = |n: usize| (0..n).map(|i| (format!("biome_{i}"), None));
	let broken = [13u8, 1, 0, 0];
	cx.registries.learn(from, "worldgen/biome", biomes(3));
	let out = convert(Root::PlayToClient, from, to, &broken, &mut cx).unwrap();
	assert_eq!(out, [broken]);
	cx.registries.learn(to, "worldgen/biome", biomes(300));
	assert!(convert(Root::PlayToClient, from, to, &broken, &mut cx).is_err());
}
