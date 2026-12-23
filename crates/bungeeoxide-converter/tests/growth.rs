use bungeeoxide_converter::generated::convert::{
	Packet, RegistryKey, v1_14, v1_16, v1_18, v1_20_3, v1_20_5, v1_21_4, v1_21_5, v26_3,
};
use bungeeoxide_converter::{Root, Session, Version, convert, reachable};
use bungeeoxide_nbt::{Entry, List, ListItems, Payload, Tag, snbt};
use serde_json::{Value, json};

const KINDS: [&str; 4] = ["show_text", "show_entity", "show_item", "value"];

fn json_text(kind: &str, depth: usize) -> Value {
	(0..depth).fold(json!({ "text": "a" }), |inner, _| {
		let event = match kind {
			"show_text" => json!({ "action": "show_text", "contents": inner }),
			"show_entity" => json!({
				"action": "show_entity",
				"contents": { "type": "minecraft:pig", "id": "0-0-0-0-1", "name": inner },
			}),
			"show_item" => {
				let display = Payload::Compound(vec![Entry::new("Name", inner.to_string())]);
				let tag = Payload::Compound(vec![Entry::new("display", display)]);
				let tag = snbt::write(&tag);
				let item = json!({ "id": "minecraft:stone", "count": 1, "tag": tag });
				json!({ "action": "show_item", "contents": item })
			}
			_ => json!({ "action": "show_text", "value": inner }),
		};
		json!({ "text": "b", "extra": [{ "text": "c", "hoverEvent": event }] })
	})
}

fn compound(entries: Vec<(&str, Payload)>) -> Payload {
	let entries = entries.into_iter().map(|(k, v)| Entry::new(k, v));
	Payload::Compound(entries.collect())
}

fn nbt_text(kind: &str, depth: usize, renamed: bool) -> Payload {
	let text = |s: &str| ("text", Payload::from(s));
	(0..depth).fold(compound(vec![text("a")]), |inner, _| {
		let action = match kind {
			"value" => "show_text",
			kind => kind,
		};
		let fields = match kind {
			"show_entity" => vec![
				(if renamed { "id" } else { "type" }, "minecraft:pig".into()),
				(if renamed { "uuid" } else { "id" }, Payload::uuid(1)),
				("name", inner),
			],
			"show_item" => {
				let lore = ListItems::Compound(vec![inner.clone().into_compound().unwrap()]);
				let components = vec![("minecraft:lore", List::new(lore).into())];
				vec![
					("id", "minecraft:stone".into()),
					("count", 1i32.into()),
					("components", compound(components)),
				]
			}
			"value" => vec![("value", inner)],
			_ if renamed => vec![("value", inner)],
			_ => vec![("contents", inner)],
		};
		let mut event = vec![("action", action.into())];
		match renamed || matches!(kind, "value" | "show_text") {
			true => event.extend(fields),
			false => event.push(("contents", compound(fields))),
		}
		let key = if renamed { "hover_event" } else { "hoverEvent" };
		let part = compound(vec![text("c"), (key, compound(event))]);
		let extra = ListItems::Compound(vec![part.into_compound().unwrap()]);
		compound(vec![text("b"), ("extra", List::new(extra).into())])
	})
}

macro_rules! component_slots {
	($v:ident, $version:expr, $text:expr, $lore:expr) => {{
		use $v::slot_component::Ty as C;
		let item_id = RegistryKey::Item.id_of($version, "written_book").unwrap();
		let text: Tag = $text;
		let page = $v::item_written_book_page::Ty {
			content: text.clone(),
			filtered_content: None,
		};
		let book = $v::slot_component_written_book_content::Ty {
			raw_title: "t".to_owned(),
			filtered_title: None,
			author: "a".to_owned(),
			generation: 0,
			pages: vec![page],
			resolved: true,
		};
		let components: [C; 3] = [
			C::CustomName(text.clone()),
			C::Lore(vec![$lore(text)]),
			C::WrittenBookContent(Box::new(book)),
		];
		components.map(|c| {
			let mut item: $v::slot_default::Ty = plain!($v, item_id);
			item.components.push(c);
			slot!($v, $v::slot::Ty::Default(1, Box::new(item)))
		})
	}};
}

macro_rules! plain {
	($v:ident, $id:expr) => {
		$v::slot_default::Ty {
			item_id: $v::item_id::ItemId($id),
			components: vec![],
			remove_components: vec![],
		}
	};
}

macro_rules! slot {
	($v:ident, $item:expr) => {
		Packet::from($v::play_to_client_packet::Ty::SetSlot(
			$v::play_to_client_packet_set_slot::Ty {
				window_id: 0,
				state_id: 0,
				slot: 36,
				item: $item,
			},
		))
	};
}

macro_rules! tagged_slots {
	($v:ident, $version:expr, $text:expr, $tag:expr, $slot:expr) => {{
		let text = Payload::String($text);
		let strings = |p: &Payload| Payload::from(List::of(vec![p.clone()]));
		let tags = [
			compound(vec![("display", compound(vec![("Name", text.clone())]))]),
			compound(vec![("display", compound(vec![("Lore", strings(&text))]))]),
			compound(vec![
				("title", "t".into()),
				("author", "a".into()),
				("pages", strings(&text)),
			]),
		];
		tags.map(|tag| {
			let item = $v::slot::Ty::True(
				$v::slot_true::Ty {
					item_id: $v::item_id::ItemId(
						RegistryKey::Item.id_of($version, "written_book").unwrap(),
					),
					item_count: 1,
					nbt_data: Some($tag(tag)),
				}
				.into(),
			);
			$slot(item)
		})
	}};
}

fn sources(kind: &str, depth: usize) -> Vec<(Version, Packet)> {
	let json = json_text(kind, depth).to_string();
	let old = Tag::new(nbt_text(kind, depth, false));
	let new = Tag::new(nbt_text(kind, depth, true));
	let mut out = Vec::new();
	let mut add = |version, packets: Vec<Packet>| {
		out.extend(packets.into_iter().map(|p| (version, p)));
	};
	let entry = |p| Entry::new("", p);
	add(
		Version::V1_16,
		vec![
			v1_16::play_to_client_packet::Ty::Chat(v1_16::play_to_client_packet_chat::Ty {
				message: json.clone(),
				position: 1,
				sender: 0,
			})
			.into(),
		],
	);
	for (version, text) in [(Version::V1_14, &json), (Version::V1_16, &json)] {
		let packets = tagged_slots!(v1_14, version, text.clone(), entry, |item| {
			v1_14::play_to_client_packet::Ty::SetSlot(v1_14::play_to_client_packet_set_slot::Ty {
				window_id: 0,
				slot: 36,
				item,
			})
			.encode_as(version)
		});
		add(version, packets.into());
	}
	let packets = tagged_slots!(v1_18, Version::V1_18, json.clone(), entry, |item| slot!(
		v1_18, item
	));
	add(Version::V1_18, packets.into());
	let packets = tagged_slots!(v1_20_3, Version::V1_20_3, json.clone(), Tag::new, |item| {
		slot!(v1_20_3, item)
	});
	add(Version::V1_20_3, packets.into());
	add(
		Version::V1_20_5,
		component_slots!(v1_20_5, Version::V1_20_5, old.clone(), Some).into(),
	);
	add(
		Version::V1_21_4,
		component_slots!(v1_21_4, Version::V1_21_4, old.clone(), Some).into(),
	);
	add(
		Version::V1_21_5,
		component_slots!(v1_21_5, Version::V1_21_5, new.clone(), |t| t).into(),
	);
	add(
		Version::V26_3,
		component_slots!(v26_3, Version::V26_3, new.clone(), |t| t).into(),
	);
	macro_rules! nbt {
		($v:ident, $version:expr, $text:expr, $line:expr) => {{
			let side = compound(vec![("messages", List::of(vec![$line; 4]).into())]);
			let sign = compound(vec![("front_text", side), ("CustomName", $line)]);
			let sign = $v::play_to_client_packet_tile_entity_data::Ty {
				location: $v::position::Ty { x: 0, z: 0, y: 0 },
				action: $v::block_entity_type::BlockEntityType(7),
				nbt_data: Some(Tag::new(sign)),
			};
			let chat = $v::play_to_client_packet_system_chat::Ty {
				content: $text.clone(),
				is_action_bar: false,
			};
			vec![
				$v::play_to_client_packet::Ty::TileEntityData(sign).into(),
				$v::play_to_client_packet::Ty::SystemChat(chat).into(),
			]
		}};
	}
	let line = Payload::String(json);
	add(
		Version::V1_20_3,
		nbt!(v1_20_3, Version::V1_20_3, old, line.clone()),
	);
	add(
		Version::V1_21_4,
		nbt!(v1_21_4, Version::V1_21_4, old, line.clone()),
	);
	add(
		Version::V1_21_5,
		nbt!(v1_21_5, Version::V1_21_5, new, new.value.clone()),
	);
	add(
		Version::V26_3,
		nbt!(v26_3, Version::V26_3, new, new.value.clone()),
	);
	out
}

trait EncodeAs {
	fn encode_as(self, version: Version) -> Packet;
}

impl EncodeAs for v1_14::play_to_client_packet::Ty {
	fn encode_as(self, version: Version) -> Packet {
		let v1_14::play_to_client_packet::Ty::SetSlot(p) = self else {
			unreachable!()
		};
		match version {
			Version::V1_16 => v1_16::play_to_client_packet::Ty::SetSlot(p).into(),
			_ => v1_14::play_to_client_packet::Ty::SetSlot(p).into(),
		}
	}
}

#[test]
fn text_does_not_grow_with_its_depth() {
	for kind in KINDS {
		let depth = if kind == "show_item" { 5 } else { 10 };
		for (from, packet) in sources(kind, depth) {
			let data = packet.encode().unwrap();
			for to in Version::ALL
				.iter()
				.copied()
				.filter(|to| reachable(from, *to))
			{
				let mut cx = Session::new();
				let out = convert(Root::PlayToClient, from, to, &data, &mut cx).unwrap();
				let size: usize = out.iter().map(Vec::len).sum();
				assert!(
					size <= 8 * data.len() + 1000,
					"{kind} from {from} to {to}: {} bytes become {size}",
					data.len()
				);
			}
		}
	}
}
