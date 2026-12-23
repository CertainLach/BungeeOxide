use bungeeoxide_converter::generated::convert::{
	Packet, RegistryKey, Tag, TagGroup, v1_17, v1_18_2, v1_19_4, v1_20_3, v1_20_5, v1_21_3,
	v1_21_4, v1_21_11, v26_1, v26_3, v26_4,
};
use bungeeoxide_converter::pds::Input;
use bungeeoxide_converter::{Root, Session, Version, convert};

type Groups<'a> = &'a [(&'a str, &'a [(&'a str, &'a [&'a str])])];

fn groups<G: TagGroup>(version: Version, given: Groups) -> Vec<G> {
	given
		.iter()
		.map(|(registry, tags)| {
			let list = RegistryKey::of(registry).and_then(|key| key.list(version));
			let tags = tags.iter().map(|(name, names)| {
				let ids = names.iter().map(|n| list.unwrap().id(n).unwrap() as i32);
				Tag::new(format!("minecraft:{name}"), ids.collect())
			});
			G::new(format!("minecraft:{registry}"), tags.collect())
		})
		.collect()
}

fn names<G: TagGroup>(version: Version, groups: Vec<G>, registry: &str, tag: &str) -> Vec<String> {
	let list = RegistryKey::of(registry).unwrap().list(version).unwrap();
	let mut groups = groups.into_iter().map(G::parts);
	let (_, tags) = groups
		.find(|(name, _)| name.ends_with(registry))
		.expect("the registry is in the packet");
	let mut tags = tags.into_iter().map(Tag::parts);
	let (_, ids) = tags
		.find(|(name, _)| name.strip_prefix("minecraft:") == Some(tag))
		.expect("the tag is in the packet");
	let names = ids
		.iter()
		.map(|id| list.name(*id as u32).unwrap().to_owned());
	names.collect()
}

macro_rules! run {
	($root:ident $packet:ident: $from:ident $a:ident => $to:ident $b:ident, $given:expr) => {{
		let packet = $from::$packet::Ty::Tags(groups(Version::$a, $given));
		let data = Packet::from(packet).encode().unwrap();
		let out = convert(
			Root::$root,
			Version::$a,
			Version::$b,
			&data,
			&mut Session::new(),
		);
		let out = out.unwrap();
		let tags = out.iter().find_map(|data| {
			match $to::$packet::deserialize(&mut Input::new(data)).unwrap() {
				$to::$packet::Ty::Tags(tags) => Some(tags),
				_ => None,
			}
		});
		tags.expect("tags are sent")
	}};
}

#[test]
fn stand_ins_do_not_get_the_tags_of_what_they_replace() {
	let given: Groups = &[("block", &[("climbable", &["ladder", "cave_vines"])])];
	let out = run!(PlayToClient play_to_client_packet: v1_17 V1_17 => v1_17 V1_17_1, given);
	assert_eq!(
		names(Version::V1_17_1, out, "block", "climbable"),
		["ladder", "cave_vines"]
	);
	let given: Groups = &[("block", &[("mineable/pickaxe", &["stone", "resin_bricks"])])];
	let out = run!(PlayToClient play_to_client_packet: v1_21_4 V1_21_4 => v1_21_3 V1_21_3, given);
	assert_eq!(
		names(Version::V1_21_3, out, "block", "mineable/pickaxe"),
		["stone"]
	);
}

#[test]
fn tags_of_banners_follow_the_patterns() {
	let given: Groups = &[("banner_pattern", &[("pattern_item/globe", &["globe"])])];
	let out = run!(ConfigurationToClient configuration_to_client_packet: v1_20_3 V1_20_3 => v1_20_5 V1_20_5, given);
	assert_eq!(
		names(
			Version::V1_20_5,
			out,
			"banner_pattern",
			"pattern_item/globe"
		),
		["globe"]
	);
}

#[test]
fn renamed_tags_keep_their_entries() {
	let given: Groups = &[("block", &[("bamboo_plantable_on", &["stone"])])];
	let out = run!(ConfigurationToClient configuration_to_client_packet: v1_21_11 V1_21_11 => v26_1 V26_1, given);
	assert_eq!(
		names(Version::V26_1, out, "block", "supports_bamboo"),
		["stone"]
	);
	let given: Groups = &[("entity_type", &[("immune_to_regeneration", &["zombie"])])];
	let out = run!(PlayToClient play_to_client_packet: v26_4 V26_4 => v26_3 V26_3, given);
	assert_eq!(
		names(
			Version::V26_3,
			out,
			"entity_type",
			"ignores_poison_and_regen"
		),
		["zombie"]
	);
}

#[test]
fn new_tags_are_those_of_vanilla_and_missing_ones_empty() {
	let given: Groups = &[("block", &[("logs", &["oak_log"])])];
	let out = run!(PlayToClient play_to_client_packet: v26_3 V26_3 => v26_4 V26_4, given);
	let of = |tag| names(Version::V26_4, out.clone(), "block", tag);
	assert_eq!(of("logs"), ["oak_log"]);
	assert_eq!(of("melts_icicle_above"), ["magma_block"]);
	assert!(of("planks").is_empty());
}

#[test]
fn a_registry_the_server_leaves_alone_keeps_its_tags() {
	let given: Groups = &[("item", &[("logs", &["oak_log"])])];
	let out = run!(PlayToClient play_to_client_packet: v26_3 V26_3 => v26_4 V26_4, given);
	let registries: Vec<_> = out.into_iter().map(|g| g.parts().0).collect();
	assert_eq!(registries, ["minecraft:item"]);
	let out = run!(ConfigurationToClient configuration_to_client_packet: v26_3 V26_3 => v26_4 V26_4, given);
	assert!(out.into_iter().any(|g| g.parts().0 == "minecraft:block"));
}

#[test]
fn registries_a_client_lacks_are_left_out() {
	let given: Groups = &[("banner_pattern", &[]), ("game_event", &[])];
	let out = run!(PlayToClient play_to_client_packet: v1_19_4 V1_19_4 => v1_18_2 V1_18_2, given);
	let registries: Vec<_> = out.into_iter().map(|g| g.parts().0).collect();
	assert!(registries.contains(&"minecraft:game_event".to_owned()));
	assert!(!registries.contains(&"minecraft:banner_pattern".to_owned()));
}

#[test]
fn a_repeated_registry_is_not_filled_again() {
	let size = |n: usize| {
		let given = vec![("block", &[][..]); n];
		let out = run!(PlayToClient play_to_client_packet: v26_3 V26_3 => v26_4 V26_4, &given);
		out.len()
	};
	assert_eq!((size(1), size(1000)), (1, 1));
}
