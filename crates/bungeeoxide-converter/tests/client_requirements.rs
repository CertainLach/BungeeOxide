use bungeeoxide_converter::generated::convert::{
	Root, Version, convert, v1_0_1, v1_7, v1_8, v1_9, v1_10, v1_11, v1_12, v1_12_2, v1_14, v1_15_2,
	v1_16, v1_16_1, v1_16_2, v1_18, v1_18_2, v1_19_3, v1_20_3, v1_20_5, v1_21_1, v1_21_3, v26_2,
	v26_3,
};
use bungeeoxide_converter::pds::{Input, Output};
use bungeeoxide_converter::{Session, registry};
use bungeeoxide_nbt::Tag;

fn encode<T, E: std::fmt::Debug>(
	v: &T,
	ser: fn(&T, &mut Output) -> bungeeoxide_converter::pds::Result<(), E>,
) -> Vec<u8> {
	let mut o = Output::new();
	ser(v, &mut o).unwrap();
	o.into_inner()
}

macro_rules! run {
	($root:ident, $from:ident $fv:ident => $to:ident $tv:ident, $module:ident, $packet:expr, $cx:expr) => {
		convert(
			Root::$root,
			Version::$fv,
			Version::$tv,
			&encode(&$packet, $from::$module::serialize),
			$cx,
		)
		.unwrap()
		.iter()
		.map(|b| $to::$module::deserialize(&mut Input::new(b)).unwrap())
		.collect::<Vec<_>>()
	};
}

#[test]
fn clients_of_1_16_get_every_tag_from_servers_without_tags() {
	let login =
		v1_12_2::play_to_client_packet::Ty::Login(v1_12_2::play_to_client_packet_login::Ty {
			entity_id: 1,
			game_mode: 0,
			dimension: 0,
			difficulty: 1,
			max_players: 20,
			level_type: "flat".to_owned(),
			reduced_debug_info: false,
		});
	let out = run!(PlayToClient, v1_12_2 V1_12_2 => v1_16_2 V1_16_2, play_to_client_packet, login, &mut Session::new());
	let tags = out
		.iter()
		.find_map(|p| match p {
			v1_16_2::play_to_client_packet::Ty::Tags(t) => Some(t),
			_ => None,
		})
		.unwrap();
	for (list, names) in [
		(
			&tags.block_tags,
			&[
				"impermeable",
				"fences",
				"wither_immune",
				"crops",
				"soul_speed_blocks",
			][..],
		),
		(&tags.item_tags, &["music_discs", "arrows", "flowers"]),
		(
			&tags.entity_tags,
			&["skeletons", "raiders", "beehive_inhabitors"],
		),
	] {
		for name in names {
			assert!(
				list.iter()
					.any(|t| t.tag_name == format!("minecraft:{name}")),
				"{name}"
			);
		}
	}
}

#[test]
fn biomes_newer_than_1_15_are_replaced() {
	use v1_16::play_to_client_packet_map_chunk as chunk;
	use v1_16::play_to_client_packet_map_chunk_biomes::Ty as Biomes;
	let mut biomes = [8; 1024];
	biomes[0] = 171;
	biomes[1] = 9999;
	let chunk = v1_16::play_to_client_packet::Ty::MapChunk(chunk::Ty {
		x: 0,
		z: 0,
		ignore_old_data: false,
		bit_map: 0,
		heightmaps: bungeeoxide_nbt::Entry::new("", bungeeoxide_nbt::Payload::Compound(vec![])),
		biomes: Biomes::True(biomes.into()),
		chunk_data: vec![],
		block_entities: vec![],
	});
	let out = run!(PlayToClient, v1_16 V1_16 => v1_15_2 V1_15_2, play_to_client_packet, chunk, &mut Session::new());
	let [v1_15_2::play_to_client_packet::Ty::MapChunk(c)] = out.as_slice() else {
		panic!("{out:?}")
	};
	let v1_15_2::play_to_client_packet_map_chunk_biomes::Ty::True(b) = &c.biomes else {
		panic!()
	};
	assert_eq!((b[0], b[1], b[2]), (8, 1, 8));
}

#[test]
fn attributes_newer_than_1_15_are_left_out() {
	use v1_16::play_to_client_packet_entity_update_attributes as packet;
	use v1_16::play_to_client_packet_entity_update_attributes_properties_items as property;
	let names = [
		"minecraft:generic.max_health",
		"minecraft:generic.scale",
		"minecraft:generic.armor",
		"minecraft:horse.jump_strength",
		"minecraft:player.block_interaction_range",
	];
	let attributes = v1_16::play_to_client_packet::Ty::EntityUpdateAttributes(packet::Ty {
		entity_id: 7,
		properties: names
			.map(|key| property::Ty {
				key: key.to_owned(),
				value: 1.0,
				modifiers: vec![],
			})
			.into(),
	});
	let out = run!(PlayToClient, v1_16 V1_16 => v1_15_2 V1_15_2, play_to_client_packet, attributes, &mut Session::new());
	let [v1_15_2::play_to_client_packet::Ty::EntityUpdateAttributes(p)] = out.as_slice() else {
		panic!("{out:?}")
	};
	let keys: Vec<&str> = p.properties.iter().map(|p| p.key.as_str()).collect();
	assert_eq!(keys, ["generic.maxHealth", "generic.armor"]);
}

#[test]
fn block_entity_updates_name_the_block_entity_before_1_18() {
	use v1_18::play_to_client_packet_tile_entity_data as data;
	let update = v1_18::play_to_client_packet::Ty::TileEntityData(data::Ty {
		location: v1_18::position::Ty { x: 5, z: -6, y: 70 },
		action: v1_18::block_entity_type::BlockEntityType(registry_id(Version::V1_18, "skull")),
		nbt_data: None,
	});
	let out = run!(PlayToClient, v1_18 V1_18 => v1_8 V1_8, play_to_client_packet, update, &mut Session::new());
	let [v1_8::play_to_client_packet::Ty::TileEntityData(p)] = out.as_slice() else {
		panic!("{out:?}")
	};
	let nbt = format!("{:?}", p.nbt_data);
	for field in ["\"id\"", "Int(5)", "Int(70)", "Int(-6)"] {
		assert!(nbt.contains(field), "{nbt}");
	}
}

#[test]
fn spawners_name_an_entity_the_client_can_create() {
	use bungeeoxide_nbt::Entry;
	use v1_9::play_to_client_packet_tile_entity_data as data;
	for (new, old) in [
		("minecraft:zombie_pigman", "PigZombie"),
		("minecraft:parrot", "Pig"),
	] {
		let spawn = vec![Entry::new("id", new)];
		let update = v1_9::play_to_client_packet::Ty::TileEntityData(data::Ty {
			location: v1_9::position::Ty { x: 5, z: -6, y: 70 },
			action: 1,
			nbt_data: Some(Entry::new("", vec![Entry::new("SpawnData", spawn)])),
		});
		let out = run!(PlayToClient, v1_9 V1_9 => v1_8 V1_8, play_to_client_packet, update, &mut Session::new());
		let [v1_8::play_to_client_packet::Ty::TileEntityData(p)] = out.as_slice() else {
			panic!("{out:?}")
		};
		let nbt = &p.nbt_data.as_ref().unwrap().value;
		assert_eq!(nbt.field("EntityId").and_then(|e| e.as_str()), Some(old));
	}
}

#[test]
fn texts_are_objects_before_1_12() {
	use bungeeoxide_nbt::Entry;
	use v1_12::play_to_client_packet::Ty as P12;
	use v1_12::play_to_client_packet_tile_entity_data as data;
	let sign = Entry::new("", vec![Entry::new("Text1", "\"\"")]);
	let mut cx = Session::new();
	let mut down = |p: P12| {
		run!(PlayToClient, v1_12 V1_12 => v1_11 V1_11, play_to_client_packet, p, &mut cx).remove(0)
	};
	let v1_11::play_to_client_packet::Ty::TileEntityData(p) = down(P12::TileEntityData(data::Ty {
		location: v1_12::position::Ty { x: 5, z: -6, y: 70 },
		action: 9,
		nbt_data: Some(sign),
	})) else {
		panic!()
	};
	let text = p.nbt_data.as_ref().unwrap().value.field("Text1").cloned();
	assert_eq!(text, Some("{\"text\":\"\"}".into()));
	assert_eq!(
		down(P12::KickDisconnect("\"bye\"".to_owned())),
		v1_11::play_to_client_packet::Ty::KickDisconnect("{\"text\":\"bye\"}".to_owned())
	);
	assert_eq!(
		down(P12::KickDisconnect("[\"bye\"]".to_owned())),
		v1_11::play_to_client_packet::Ty::KickDisconnect("[\"bye\"]".to_owned())
	);
}

#[test]
fn hovered_entities_of_old_servers_have_valid_types() {
	let message = r#"{"text":"a","extra":[{"text":"b","hoverEvent":{"action":"show_entity","value":"{name:\"Wither\",id:\"1\",type:\"WitherBoss\"}"}}]}"#;
	let kick = v1_8::play_to_client_packet::Ty::KickDisconnect(message.to_owned());
	let out = run!(PlayToClient, v1_8 V1_8 => v1_20_3 V1_20_3, play_to_client_packet, kick, &mut Session::new());
	let out = format!("{out:?}");
	assert!(out.contains("minecraft:wither"), "{out}");
	assert!(!out.contains("WitherBoss"));
}

#[test]
fn a_new_world_of_1_8_is_followed_by_its_spawn_position() {
	use v1_8::play_to_client_packet::Ty as P8;
	use v1_9::play_to_client_packet::Ty as P9;
	let mut cx = Session::new();
	let at = v1_8::position::Ty { x: 5, z: -6, y: 70 };
	let _ = run!(PlayToClient, v1_8 V1_8 => v1_9 V1_9, play_to_client_packet, P8::SpawnPosition(at), &mut cx);
	let respawn = P8::Respawn(v1_8::play_to_client_packet_respawn::Ty {
		dimension: -1,
		difficulty: 1,
		gamemode: 0,
		level_type: "flat".to_owned(),
	});
	let out = run!(PlayToClient, v1_8 V1_8 => v1_9 V1_9, play_to_client_packet, respawn, &mut cx);
	assert!(
		matches!(&out[..], [P9::Respawn(_), P9::SpawnPosition(p)] if (p.x, p.y, p.z) == (5, 70, -6)),
		"{out:?}"
	);
}

#[test]
fn clients_get_no_attributes_newer_than_themselves() {
	macro_rules! keys {
		($from:ident $fv:ident => $to:ident $tv:ident) => {{
			use $from::play_to_client_packet_entity_update_attributes as attributes;
			let property = |key: &str| $from::play_to_client_packet_entity_update_attributes_properties_items::Ty {
				key: key.to_owned(),
				value: 1.0,
				modifiers: vec![],
			};
			let update =
				$from::play_to_client_packet::Ty::EntityUpdateAttributes(attributes::Ty {
					entity_id: 5,
					properties: ["generic.flyingSpeed", "generic.attackKnockback", "generic.armor"]
						.map(property)
						.to_vec(),
				});
			let out = run!(PlayToClient, $from $fv => $to $tv, play_to_client_packet, update, &mut Session::new());
			let [$to::play_to_client_packet::Ty::EntityUpdateAttributes(p)] = out.as_slice() else {
				panic!("{out:?}")
			};
			p.properties.iter().map(|p| p.key.clone()).collect::<Vec<_>>()
		}};
	}
	assert_eq!(
		keys!(v1_14 V1_14 => v1_12_2 V1_12_2),
		["generic.flyingSpeed", "generic.armor"]
	);
	assert_eq!(keys!(v1_14 V1_14 => v1_11 V1_11), ["generic.armor"]);
}

fn registry_id(version: Version, name: &str) -> i32 {
	use bungeeoxide_converter::generated::convert::RegistryKey;
	RegistryKey::BlockEntityType.id_of(version, name).unwrap()
}

macro_rules! commands {
	($from:ident, $($parser:literal $properties:expr),*) => {{
		use $from::command_node_extra_node_data::Ty as Data;
		use $from::command_node_extra_node_data_v2_suggestion_type::Ty as Suggestion;
		let nodes = vec![$(
			$from::command_node::Ty {
				flags: $from::command_node_flags::Ty {
					unused: 0,
					has_custom_suggestions: 0,
					has_redirect_node: 0,
					has_command: 0,
					command_node_type: 2,
				},
				children: vec![],
				redirect_node: $from::command_node_redirect_node::Ty::Default(0),
				extra_node_data: Data::V2(Box::new($from::command_node_extra_node_data_v2::Ty {
					name: "argument".to_owned(),
					parser: $parser.to_owned(),
					properties: $properties,
					suggestion_type: Suggestion::Default(0),
				})),
			}
		),*];
		$from::play_to_client_packet::Ty::DeclareCommands(
			$from::play_to_client_packet_declare_commands::Ty { nodes, root_index: 0 },
		)
	}};
}

macro_rules! parsers {
	($from:ident $fv:ident => $to:ident $tv:ident, $($parser:literal $properties:expr),*) => {{
		let commands = commands!($from, $($parser $properties),*);
		let out = run!(PlayToClient, $from $fv => $to $tv, play_to_client_packet, commands, &mut Session::new());
		let [$to::play_to_client_packet::Ty::DeclareCommands(p)] = out.as_slice() else {
			panic!("{out:?}")
		};
		p.nodes
			.iter()
			.map(|n| match &n.extra_node_data {
				$to::command_node_extra_node_data::Ty::V2(a) => a.parser.clone(),
				_ => panic!(),
			})
			.collect::<Vec<_>>()
	}};
}

#[test]
fn registries_a_client_lacks_are_only_named_going_up() {
	use v1_19_3::command_node_extra_node_data_v2_properties::Ty as P;
	let commands = |registry: &str| {
		let tree = commands!(v1_18_2, "minecraft:resource" v1_18_2::command_node_extra_node_data_v2_properties::Ty::MinecraftResource(registry.to_owned()));
		let out = run!(PlayToClient, v1_18_2 V1_18_2 => v1_19_3 V1_19_3, play_to_client_packet, tree, &mut Session::new());
		let [v1_19_3::play_to_client_packet::Ty::DeclareCommands(p)] = out.as_slice() else {
			panic!("{out:?}")
		};
		match &p.nodes[0].extra_node_data {
			v1_19_3::command_node_extra_node_data::Ty::V2(a) => a.properties.clone(),
			_ => panic!(),
		}
	};
	let attribute = "minecraft:attribute".to_owned();
	assert_eq!(commands(&attribute), P::MinecraftResource(attribute));
	let feature = "minecraft:worldgen/configured_structure_feature".to_owned();
	assert_eq!(commands(&feature), P::MinecraftResourceKey(feature));
}

#[test]
fn argument_types_a_client_lacks_are_replaced() {
	use v1_16_2::command_node_extra_node_data_v2_properties::Ty as P16;
	use v1_18_2::command_node_extra_node_data_v2_properties::Ty as P18;
	assert_eq!(
		parsers!(
			v1_18_2 V1_18_2 => v1_18 V1_18,
			"minecraft:resource" P18::MinecraftResource("minecraft:attribute".to_owned()),
			"minecraft:resource_or_tag" P18::MinecraftResourceOrTag("minecraft:worldgen/biome".to_owned())
		),
		["minecraft:resource_location"; 2]
	);
	assert_eq!(
		parsers!(v1_16_2 V1_16_2 => v1_16_1 V1_16_1, "minecraft:angle" P16::MinecraftAngle),
		["brigadier:string"]
	);
}

#[test]
fn appended_biome_attributes_are_plain_before_26_3() {
	use bungeeoxide_nbt::Entry;
	use v26_2::configuration_to_client_packet::Ty as P2;
	use v26_3::configuration_to_client_packet::Ty as P3;
	use v26_3::configuration_to_client_packet_registry_data as packet;
	use v26_3::configuration_to_client_packet_registry_data_entries_items as entry;
	let particles = vec![Entry::new("probability", 0.5f32)];
	let appended = vec![
		Entry::new("modifier", "append"),
		Entry::new("argument", particles.clone()),
	];
	let attribute = |value| vec![Entry::new("minecraft:visual/ambient_particles", value)];
	let biome = P3::RegistryData(packet::Ty {
		id: "minecraft:worldgen/biome".to_owned(),
		entries: vec![entry::Ty {
			key: "minecraft:plains".to_owned(),
			value: Some(Tag::new(vec![Entry::new(
				"attributes",
				attribute(appended),
			)])),
		}],
	});
	let out = run!(ConfigurationToClient, v26_3 V26_3 => v26_2 V26_2, configuration_to_client_packet, biome, &mut Session::new());
	let [P2::RegistryData(p)] = out.as_slice() else {
		panic!("{out:?}")
	};
	let expected = Tag::new(vec![Entry::new("attributes", attribute(particles))]);
	assert_eq!(p.entries[0].value, Some(expected));
}

fn vanilla(version: Version, id: &str) -> &'static registry::synced::Vanilla {
	registry::synced::vanilla(version)
		.iter()
		.find(|r| r.id == id)
		.unwrap()
}

macro_rules! vanilla {
	($module:ident $version:ident, $id:literal) => {{
		use $module::configuration_to_client_packet_registry_data as packet;
		use $module::configuration_to_client_packet_registry_data_entries_items as entry;
		let vanilla = vanilla(Version::$version, $id);
		$module::configuration_to_client_packet::Ty::RegistryData(packet::Ty {
			id: vanilla.id.clone(),
			entries: vanilla
				.entries
				.iter()
				.map(|(key, value)| entry::Ty {
					key: key.clone(),
					value: Some(value.clone()),
				})
				.collect(),
		})
	}};
}

#[test]
fn attributes_in_enchantments_have_the_names_of_the_client() {
	let down = run!(
		ConfigurationToClient,
		v1_21_3 V1_21_3 => v1_21_1 V1_21_1,
		configuration_to_client_packet,
		vanilla!(v1_21_3 V1_21_3, "minecraft:enchantment"),
		&mut Session::new()
	);
	let down = format!("{down:?}");
	assert!(down.contains("\"minecraft:player.sneaking_speed\""));
	assert!(!down.contains("\"minecraft:sneaking_speed\""));
	let up = run!(
		ConfigurationToClient,
		v1_21_1 V1_21_1 => v1_21_3 V1_21_3,
		configuration_to_client_packet,
		vanilla!(v1_21_1 V1_21_1, "minecraft:enchantment"),
		&mut Session::new()
	);
	let up = format!("{up:?}");
	assert!(up.contains("\"minecraft:sneaking_speed\""));
	assert!(!up.contains("\"minecraft:player.sneaking_speed\""));
}

#[test]
fn biomes_keep_their_ids_in_registries_without_ids() {
	let codec = registry::synced::codec(Version::V1_16_2).unwrap();
	let ids: Vec<(String, i32)> = codec
		.field("minecraft:worldgen/biome")
		.unwrap()
		.field("value")
		.unwrap()
		.clone()
		.values()
		.iter()
		.map(|b| {
			let name = b.field("name").and_then(|n| n.as_str()).unwrap().to_owned();
			(name, b.field("id").and_then(|i| i.to_i32()).unwrap())
		})
		.collect();
	assert!(ids.iter().any(|(_, id)| *id as usize > ids.len()));
	let data =
		v1_20_3::configuration_to_client_packet::Ty::RegistryData(bungeeoxide_nbt::Tag::new(codec));
	let out = run!(ConfigurationToClient, v1_20_3 V1_20_3 => v1_20_5 V1_20_5, configuration_to_client_packet, data, &mut Session::new());
	let biomes = out
		.iter()
		.find_map(|p| match p {
			v1_20_5::configuration_to_client_packet::Ty::RegistryData(r)
				if r.id == "minecraft:worldgen/biome" =>
			{
				Some(r)
			}
			_ => None,
		})
		.unwrap();
	for (name, id) in ids {
		assert_eq!(biomes.entries[id as usize].key, name);
	}
	for (name, _) in &vanilla(Version::V1_20_5, "minecraft:worldgen/biome").entries {
		assert!(biomes.entries.iter().any(|e| e.key == *name), "{name}");
	}
}

#[test]
fn trim_patterns_name_items_the_client_knows() {
	let mut patterns = vanilla!(v1_20_5 V1_20_5, "minecraft:trim_pattern");
	let v1_20_5::configuration_to_client_packet::Ty::RegistryData(p) = &mut patterns else {
		panic!()
	};
	for e in &mut p.entries {
		if e.key == "minecraft:spire" {
			let value = &mut e.value.as_mut().unwrap().value;
			value.put(
				"template_item",
				bungeeoxide_nbt::Payload::from("minecraft:flow_armor_trim_smithing_template"),
			);
		}
	}
	let mut cx = Session::new();
	let _ = run!(ConfigurationToClient, v1_20_5 V1_20_5 => v1_20_3 V1_20_3, configuration_to_client_packet, patterns, &mut cx);
	let finish = v1_20_5::configuration_to_client_packet::Ty::FinishConfiguration(
		v1_20_5::configuration_to_client_packet_finish_configuration::Ty {},
	);
	let out = run!(ConfigurationToClient, v1_20_5 V1_20_5 => v1_20_3 V1_20_3, configuration_to_client_packet, finish, &mut cx);
	let out = format!("{out:?}");
	assert!(out.contains("trim_smithing_template"));
	assert!(!out.contains("flow_armor_trim_smithing_template"));
}

#[test]
fn explosions_name_their_sound_in_1_20_3() {
	use v1_18_2::play_to_client_packet_explosion as packet;
	let explosion = v1_18_2::play_to_client_packet::Ty::Explosion(packet::Ty {
		x: 1.0,
		y: 2.0,
		z: 3.0,
		radius: 4.0,
		affected_block_offsets: vec![],
		player_motion_x: 0.0,
		player_motion_y: 0.0,
		player_motion_z: 0.0,
	});
	let bytes = encode(&explosion, v1_18_2::play_to_client_packet::serialize);
	let mut cx = Session::new();
	let out = convert(
		Root::PlayToClient,
		Version::V1_18_2,
		Version::V1_20_3,
		&bytes,
		&mut cx,
	)
	.unwrap();
	let name = b"minecraft:entity.generic.explode";
	let mut end = vec![name.len() as u8];
	end.extend(name);
	end.push(0);
	assert!(out[0].ends_with(&end));
	assert_eq!(out[0][out[0].len() - end.len() - 1], 22);
	let back = convert(
		Root::PlayToClient,
		Version::V1_20_3,
		Version::V1_20_5,
		&out[0],
		&mut cx,
	)
	.unwrap();
	let again = convert(
		Root::PlayToClient,
		Version::V1_20_5,
		Version::V1_20_3,
		&back[0],
		&mut cx,
	)
	.unwrap();
	assert_eq!(again, out);
}

#[test]
fn effects_of_potions_have_byte_ids_before_1_8() {
	use bungeeoxide_nbt::{Entry, ListItems, Payload, gzip};
	use v1_0_1::legacy_item::LegacyItem;
	use v1_7::play_to_client_packet::Ty as P7;
	use v1_8::play_to_client_packet::Ty as P8;
	let tag = |id| {
		let effect = vec![
			Entry::new("Id", id),
			Entry::new("Duration", Payload::Int(200)),
		];
		let effects = ListItems::Compound(vec![effect]);
		Entry::new("", vec![Entry::new("CustomPotionEffects", effects)])
	};
	let potion = P8::SetSlot(v1_8::play_to_client_packet_set_slot::Ty {
		window_id: 0,
		slot: 5,
		item: v1_8::slot::Ty::Default(Box::new(v1_8::slot_default::Ty {
			item_count: 1,
			item: LegacyItem { id: 373, damage: 0 },
			nbt_data: Some(tag(Payload::Int(1))),
		})),
	});
	let out = run!(PlayToClient, v1_8 V1_8 => v1_7 V1_7, play_to_client_packet, potion, &mut Session::new());
	let [P7::SetSlot(p)] = out.as_slice() else {
		panic!("{out:?}")
	};
	let v1_7::slot::Ty::Default(item) = &p.item else {
		panic!()
	};
	let nbt = gzip::read(item.nbt_data.as_deref().unwrap()).unwrap();
	assert_eq!(nbt, tag(Payload::Byte(1)));
}

#[test]
fn mobs_split_in_1_11_keep_their_type_and_metadata() {
	use v1_9::entity_metadata_item::Ty as M;
	use v1_9::entity_metadata_items::Ty as E;
	use v1_10::play_to_client_packet::Ty as P10;
	use v1_11::play_to_client_packet::Ty as P11;
	const HORSE: u8 = 100;
	const DONKEY: i32 = 31;
	let item = |key, r#type, value| E { key, r#type, value };
	let spawn = P10::SpawnEntityLiving(v1_10::play_to_client_packet_spawn_entity_living::Ty {
		entity_id: 7,
		entity_uuid: 1,
		r#type: HORSE,
		x: 0.0,
		y: 0.0,
		z: 0.0,
		yaw: 0,
		pitch: 0,
		head_pitch: 0,
		velocity: v1_9::vec3i16::Ty { x: 0, y: 0, z: 0 },
		metadata: vec![
			item(13, 0, M::Byte(8)),
			item(14, 1, M::Int(1)),
			item(15, 1, M::Int(0)),
			item(17, 1, M::Int(0)),
		],
	});
	let mut cx = Session::new();
	let out = run!(PlayToClient, v1_10 V1_10 => v1_11 V1_11, play_to_client_packet, spawn, &mut cx);
	let [P11::SpawnEntityLiving(p)] = out.as_slice() else {
		panic!("{out:?}")
	};
	assert_eq!(p.r#type, DONKEY);
	let donkey = vec![item(13, 0, M::Byte(0)), item(15, 6, M::Boolean(true))];
	assert_eq!(p.metadata, donkey);
	let update = P10::EntityMetadata(v1_10::play_to_client_packet_entity_metadata::Ty {
		entity_id: 7,
		metadata: vec![
			item(16, 11, M::OptionalUuid(Some(5))),
			item(17, 1, M::Int(0)),
		],
	});
	let out =
		run!(PlayToClient, v1_10 V1_10 => v1_11 V1_11, play_to_client_packet, update, &mut cx);
	let [P11::EntityMetadata(p)] = out.as_slice() else {
		panic!("{out:?}")
	};
	assert_eq!(p.metadata, vec![item(14, 11, M::OptionalUuid(Some(5)))]);
}

#[test]
fn brushable_blocks_have_no_empty_item_from_1_20_5() {
	use bungeeoxide_nbt::Entry;
	use v1_20_3::play_to_client_packet::Ty as P3;
	use v1_20_5::play_to_client_packet::Ty as P5;
	let convert = |id: &str| {
		let item = vec![Entry::new("id", id), Entry::new("Count", 1i8)];
		let tag = Tag::new(vec![Entry::new("item", item)]);
		let update = P3::TileEntityData(v1_20_3::play_to_client_packet_tile_entity_data::Ty {
			location: v1_20_3::position::Ty { x: 5, z: -6, y: 70 },
			action: v1_18::block_entity_type::BlockEntityType(registry_id(
				Version::V1_20_3,
				"brushable_block",
			)),
			nbt_data: Some(tag),
		});
		let out = run!(PlayToClient, v1_20_3 V1_20_3 => v1_20_5 V1_20_5, play_to_client_packet, update, &mut Session::new());
		let [P5::TileEntityData(p)] = out.as_slice() else {
			panic!("{out:?}")
		};
		format!("{:?}", p.nbt_data)
	};
	assert!(convert("minecraft:diamond").contains("diamond"));
	assert!(!convert("minecraft:air").contains("item"));
}

#[test]
fn potions_have_no_name_before_1_21_2() {
	macro_rules! ends {
		($module:ident) => {{
			use $module::slot_component_potion_contents as potion;
			let component = $module::slot_component::Ty::PotionContents(potion::Ty {
				potion_id: None,
				custom_color: None,
				custom_effects: vec![],
			});
			encode(&component, $module::slot_component::serialize)
		}};
	}
	assert_eq!(ends!(v1_20_5), [31, 0, 0, 0]);
	assert_eq!(ends!(v1_21_1), [31, 0, 0, 0]);
}

#[test]
fn recipe_types_have_the_ids_of_vanilla() {
	macro_rules! id {
		($module:ident) => {{
			use $module::play_to_client_packet_declare_recipes_items as recipe;
			let recipes = $module::play_to_client_packet::Ty::DeclareRecipes(vec![recipe::Ty {
				name: "r".to_owned(),
				data: $module::play_to_client_packet_declare_recipes_items_data::Ty::MinecraftStonecutting(Box::new(
					$module::play_to_client_packet_declare_recipes_items_data_minecraft_stonecutting::Ty {
						group: String::new(),
						ingredient: vec![],
						result: $module::slot::Ty::V0,
					},
				)),
			}]);
			encode(&recipes, $module::play_to_client_packet::serialize)[4]
		}};
	}
	assert_eq!((id!(v1_20_5), id!(v1_21_1)), (19, 19));
}
