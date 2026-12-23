use std::collections::HashMap;
use std::net::{IpAddr, Ipv6Addr};
use std::sync::{Arc, Mutex, PoisonError};

pub struct Pending {
	total: usize,
	per_address: usize,
	open: Mutex<HashMap<IpAddr, usize>>,
}

pub struct Slot {
	pending: Arc<Pending>,
	address: IpAddr,
}

fn network(address: IpAddr) -> IpAddr {
	match address.to_canonical() {
		IpAddr::V6(v6) => Ipv6Addr::from_bits(v6.to_bits() >> 64 << 64).into(),
		v4 => v4,
	}
}

impl Pending {
	pub fn new(total: usize, per_address: usize) -> Arc<Self> {
		Arc::new(Self {
			total,
			per_address,
			open: Mutex::default(),
		})
	}

	pub fn admit(self: &Arc<Self>, address: IpAddr) -> Option<Slot> {
		let address = network(address);
		let mut open = self.open.lock().unwrap_or_else(PoisonError::into_inner);
		let full = |count: usize, limit: usize| limit != 0 && count >= limit;
		let own = open.get(&address).copied().unwrap_or(0);
		if full(own, self.per_address) || full(open.values().sum(), self.total) {
			return None;
		}
		open.insert(address, own + 1);
		Some(Slot {
			pending: self.clone(),
			address,
		})
	}
}

impl Drop for Slot {
	fn drop(&mut self) {
		let mut open = self
			.pending
			.open
			.lock()
			.unwrap_or_else(PoisonError::into_inner);
		if let Some(count) = open.get_mut(&self.address) {
			*count -= 1;
			if *count == 0 {
				open.remove(&self.address);
			}
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn slots_are_counted_per_network_and_given_back() {
		let pending = Pending::new(3, 2);
		let ip = |s: &str| s.parse::<IpAddr>().unwrap();
		let a = pending.admit(ip("10.0.0.1")).unwrap();
		let _b = pending.admit(ip("::ffff:10.0.0.1")).unwrap();
		assert!(pending.admit(ip("10.0.0.1")).is_none());
		let c = pending.admit(ip("2001:db8::1")).unwrap();
		assert!(pending.admit(ip("10.0.0.2")).is_none());
		drop(a);
		let _d = pending.admit(ip("2001:db8::2")).unwrap();
		drop(c);
		assert!(pending.admit(ip("2001:db8::3")).is_some());
		let unlimited = Pending::new(0, 0);
		let slots: Vec<_> = (0..100).map(|_| unlimited.admit(ip("10.0.0.1"))).collect();
		assert!(slots.iter().all(Option::is_some));
	}
}
