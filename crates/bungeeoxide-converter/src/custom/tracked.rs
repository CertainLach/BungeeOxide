use std::collections::HashMap;

pub(super) type Pos = (i32, i32, i32);

const LIMIT: usize = 1 << 18;

pub(super) struct TrackedBlocks<V> {
	chunks: HashMap<(i32, i32), HashMap<Pos, V>>,
	len: usize,
}

impl<V> Default for TrackedBlocks<V> {
	fn default() -> Self {
		Self {
			chunks: HashMap::new(),
			len: 0,
		}
	}
}

fn chunk((x, _, z): Pos) -> (i32, i32) {
	(x >> 4, z >> 4)
}

impl<V> TrackedBlocks<V> {
	pub(super) fn insert(&mut self, pos: Pos, value: V) {
		if let Some(old) = self.get_mut(pos) {
			*old = value;
		} else if self.len < LIMIT {
			self.chunks
				.entry(chunk(pos))
				.or_default()
				.insert(pos, value);
			self.len += 1;
		}
	}

	pub(super) fn get(&self, pos: Pos) -> Option<&V> {
		self.chunks.get(&chunk(pos))?.get(&pos)
	}

	pub(super) fn get_mut(&mut self, pos: Pos) -> Option<&mut V> {
		self.chunks.get_mut(&chunk(pos))?.get_mut(&pos)
	}

	pub(super) fn remove(&mut self, pos: Pos) {
		let Some(blocks) = self.chunks.get_mut(&chunk(pos)) else {
			return;
		};
		self.len -= usize::from(blocks.remove(&pos).is_some());
		if blocks.is_empty() {
			self.chunks.remove(&chunk(pos));
		}
	}

	pub(super) fn retain(&mut self, at: (i32, i32), keep: impl Fn(Pos) -> bool) {
		let Some(blocks) = self.chunks.get_mut(&at) else {
			return;
		};
		let before = blocks.len();
		blocks.retain(|pos, _| keep(*pos));
		self.len -= before - blocks.len();
		if blocks.is_empty() {
			self.chunks.remove(&at);
		}
	}

	pub(super) fn unload(&mut self, x: i32, z: i32) {
		self.retain((x, z), |_| false);
	}

	pub(super) fn chunk(&self, x: i32, z: i32) -> impl Iterator<Item = (Pos, &V)> {
		(self.chunks.get(&(x, z)).into_iter().flatten()).map(|(pos, v)| (*pos, v))
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn tracked_blocks_stop_at_the_limit_and_free_their_chunks() {
		let mut t = TrackedBlocks::default();
		for i in 0..LIMIT as i32 + 100 {
			t.insert((i, 0, 0), i);
		}
		assert_eq!(t.len, LIMIT);
		t.insert((5, 0, 0), -5);
		assert_eq!(t.get((5, 0, 0)), Some(&-5));
		assert_eq!(t.get((LIMIT as i32, 0, 0)), None);
		t.unload(0, 0);
		assert_eq!((t.len, t.chunk(0, 0).count()), (LIMIT - 16, 0));
		t.remove((16, 0, 0));
		assert_eq!(t.len, LIMIT - 17);
	}
}
