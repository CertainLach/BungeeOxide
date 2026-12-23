use bungeeoxide_converter::Session;
use bungeeoxide_converter::generated::convert::{
	Root, Version, convert, v1_12_2, v1_15_2, v1_16, v1_16_1, v1_16_2, v1_18, v1_18_2, v1_19_3,
};
use bungeeoxide_converter::pds::{Input, Output};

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
