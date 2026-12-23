use bungeeoxide_converter::generated::convert::{RegistryKey, Version};
use bungeeoxide_converter::registry;

#[test]
fn generated_registries_agree_with_the_tables() {
	let (mut checked, mut bad) = (0u64, Vec::new());
	let kinds = [
		(RegistryKey::Block, "blocks"),
		(RegistryKey::Item, "items"),
		(RegistryKey::MobEffect, "effects"),
		(RegistryKey::EntityType, "entities"),
		(RegistryKey::Object, "objects"),
		(RegistryKey::ParticleType, "particles"),
		(RegistryKey::SoundEvent, "sounds"),
		(RegistryKey::Enchantment, "enchantments"),
		(RegistryKey::WorldgenBiome, "biomes"),
	];
	for key in RegistryKey::ALL {
		let sent = Version::ALL.iter().any(|v| key.contents(*v).is_some());
		assert!(sent || kinds.iter().any(|(k, _)| k == key), "{key:?}");
	}
	for (key, kind) in kinds {
		let versions: Vec<Version> = Version::ALL
			.iter()
			.copied()
			.filter(|v| {
				let numeric = matches!(key, RegistryKey::Block | RegistryKey::Item);
				key.list(*v).is_some()
					&& key.contents(*v).is_none()
					&& !(numeric && *v < Version::V1_13)
			})
			.collect();
		for from in &versions {
			let (list, names) = (
				key.list(*from).unwrap(),
				registry::names(*from, kind).unwrap(),
			);
			assert_eq!(list.len(), names.names.len(), "{kind} of {from}");
			for (id, name) in list.iter() {
				assert_eq!(list.id(name), Some(id));
				if kind != "objects" {
					if kind != "objects" {
						assert_eq!(names.canonical_id(name), Some(id), "{name} of {from}");
					}
				}
			}
			for to in &versions {
				for (id, name) in list.iter() {
					checked += 1;
					let (new, old) = (
						key.remap(*from, *to, id),
						registry::remap_name(kind, *from, *to, id),
					);
					if new != old && bad.len() < 40 {
						let shown = |id: Option<u32>| id.and_then(|id| key.list(*to)?.name(id));
						bad.push(format!(
							"{from} -> {to} {name}: {:?}, was {:?}",
							shown(new),
							shown(old)
						));
					}
				}
			}
		}
	}
	assert!(bad.is_empty(), "{checked} checked: {bad:#?}");
	println!("{checked} checked");
}
