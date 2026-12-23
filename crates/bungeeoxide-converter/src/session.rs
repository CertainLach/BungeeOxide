use std::any::{Any, TypeId};
use std::collections::HashMap;

use crate::generated::convert::{EntityTypeName, Known, RegistryKey, Version};
use crate::registry::session::Registries;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Kind {
	Player,
	Mob(u8),
	Object(u8),
}

#[derive(Debug)]
pub struct Outgoing {
	pub root: crate::generated::convert::Root,
	pub version: Version,
	pub data: Vec<u8>,
}

#[derive(Default)]
pub struct Session {
	outgoing: Vec<Outgoing>,
	versions: Option<(Version, Version)>,
	teleport_id: i32,
	vehicles: HashMap<i32, i32>,
	passengers: HashMap<i32, Vec<i32>>,
	states: HashMap<TypeId, Box<dyn Any + Send>>,
	pub registries: Registries,
	pub known: Known,
}

impl Session {
	pub fn new() -> Self {
		Self::default()
	}

	pub fn set_versions(&mut self, server: Version, client: Version) {
		self.versions = Some((server, client));
	}

	pub fn server_version(&self) -> Option<Version> {
		self.versions.map(|(s, _)| s)
	}

	pub fn client_version(&self) -> Option<Version> {
		self.versions.map(|(_, c)| c)
	}

	pub fn next_teleport_id(&mut self) -> i32 {
		self.teleport_id = self.teleport_id.wrapping_add(1);
		self.teleport_id
	}

	pub fn entity(&self, version: Version, id: i32) -> &'static str {
		let name = self.known.entities.get(id, version);
		name.map_or("", EntityTypeName::name)
	}

	pub fn kind(&self, version: Version, entity: i32) -> Option<Kind> {
		let id = |key: RegistryKey, name| Some(key.list(version)?.id(name)? as u8);
		match self.known.entities.get(entity, version)?.name() {
			"player" => Some(Kind::Player),
			"painting" => Some(Kind::Object(83)),
			name if name.ends_with("minecart") => Some(Kind::Object(10)),
			name => match id(RegistryKey::Object, name) {
				Some(id) => Some(Kind::Object(id)),
				None => id(RegistryKey::EntityType, name).map(Kind::Mob),
			},
		}
	}

	pub fn passengers(&self, vehicle: i32) -> Vec<i32> {
		self.passengers.get(&vehicle).cloned().unwrap_or_default()
	}

	pub fn mount(&mut self, passenger: i32, vehicle: i32) {
		self.vehicles.insert(passenger, vehicle);
		self.passengers.entry(vehicle).or_default().push(passenger);
	}

	pub fn dismount(&mut self, passenger: i32) -> Option<i32> {
		let vehicle = self.vehicles.remove(&passenger)?;
		if let Some(list) = self.passengers.get_mut(&vehicle) {
			list.retain(|p| *p != passenger);
		}
		Some(vehicle)
	}

	pub(crate) fn forget(&mut self, entity: i32) {
		self.dismount(entity);
		for passenger in self.passengers.remove(&entity).unwrap_or_default() {
			self.vehicles.remove(&passenger);
		}
	}

	pub fn state<T: Default + Send + 'static>(&mut self) -> &mut T {
		self.states
			.entry(TypeId::of::<T>())
			.or_insert_with(|| Box::new(T::default()))
			.downcast_mut()
			.expect("states are keyed by their type")
	}

	pub fn peek<T: 'static>(&self) -> Option<&T> {
		self.states.get(&TypeId::of::<T>())?.downcast_ref()
	}

	pub fn send(
		&mut self,
		root: crate::generated::convert::Root,
		version: Version,
		packet: impl Into<crate::generated::convert::Packet>,
	) -> crate::pds::convert::Result<()> {
		let data = packet.into().encode()?;
		self.outgoing.push(Outgoing {
			root,
			version,
			data,
		});
		Ok(())
	}

	pub fn take_outgoing(&mut self) -> Vec<Outgoing> {
		std::mem::take(&mut self.outgoing)
	}

	pub fn reset(&mut self) {
		*self = Self {
			teleport_id: self.teleport_id,
			versions: self.versions,
			..Self::default()
		};
	}
}
