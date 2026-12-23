use bungeeoxide_converter::generated::convert::{Packet, v1_8, v1_16};
use bungeeoxide_converter::{Root, Session, Version, convert};

fn nested(levels: usize) -> String {
	(0..levels).fold("\"AAAAAAAA\"".to_owned(), |inner, _| {
		format!("{{\"translate\":\"x\",\"fallback\":\"%1$s%1$s%1$s%1$s\",\"with\":[{inner}]}}")
	})
}

#[test]
fn sign_lines_do_not_multiply_their_arguments() {
	let sign = |lines: [String; 4]| {
		let [text1, text2, text3, text4] = lines;
		Packet::from(v1_8::play_to_server_packet::Ty::UpdateSign(
			v1_8::play_to_server_packet_update_sign::Ty {
				location: v1_8::position::Ty { x: 1, y: 64, z: 1 },
				text1,
				text2,
				text3,
				text4,
			},
		))
		.encode()
		.unwrap()
	};
	let blank = || "\"\"".to_owned();
	for to in [Version::V1_12_2, Version::V1_21_4] {
		let run = |lines| {
			let mut cx = Session::new();
			let out = convert(Root::PlayToServer, Version::V1_8, to, &sign(lines), &mut cx);
			out.unwrap().iter().map(Vec::len).sum::<usize>()
		};
		let six = run([nested(6), blank(), blank(), blank()]);
		assert!((32_768..33_000).contains(&six), "{to}: {six}");
		for levels in [10, 16, 30] {
			let one = run([nested(levels), blank(), blank(), blank()]);
			let four = run([(); 4].map(|_| nested(levels)));
			assert!(one < 300_000 && four < 300_000, "{to}: {one} {four}");
		}
	}
}

#[test]
fn chat_does_not_multiply_its_arguments() {
	for to in [Version::V1_12_2, Version::V1_7, Version::V1_6_4] {
		let chat = v1_16::play_to_client_packet::Ty::Chat(v1_16::play_to_client_packet_chat::Ty {
			message: nested(30),
			position: 0,
			sender: 0,
		});
		for p in {
			let data = Packet::from(chat).encode().unwrap();
			convert(
				Root::PlayToClient,
				Version::V1_16,
				to,
				&data,
				&mut Session::new(),
			)
		}
		.unwrap()
		{
			assert!(p.len() < 600_000, "{to}: {}", p.len());
		}
	}
}
