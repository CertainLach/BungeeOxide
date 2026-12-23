use std::cell::Cell;

const COMPONENT_LENGTH: usize = 262144;

thread_local!(static LEFT: Cell<Option<usize>> = const { Cell::new(None) });

struct Close;

impl Drop for Close {
	fn drop(&mut self) {
		LEFT.set(None);
	}
}

pub(crate) fn scope<R>(f: impl FnOnce() -> R) -> R {
	if LEFT.get().is_some() {
		return f();
	}
	LEFT.set(Some(COMPONENT_LENGTH));
	let _close = Close;
	f()
}

pub(crate) fn take(size: usize) -> bool {
	let left = LEFT.get().unwrap_or(COMPONENT_LENGTH).checked_sub(size);
	if LEFT.get().is_some() {
		LEFT.set(Some(left.unwrap_or(0)));
	}
	left.is_some()
}

pub(crate) fn take_sized(size: impl FnOnce() -> usize) -> bool {
	take(1) && take(size())
}

#[cfg(test)]
pub(crate) fn nested(levels: usize) -> String {
	(0..levels).fold("\"AAAAAAAA\"".to_owned(), |inner, _| {
		format!("{{\"translate\":\"x\",\"fallback\":\"%1$s%1$s%1$s%1$s\",\"with\":[{inner}]}}")
	})
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_packet_shares_one_allowance() {
		scope(|| {
			assert!(scope(|| take(COMPONENT_LENGTH - 10)));
			assert!(!scope(|| take(11)));
			assert!(!take(1));
		});
		assert!(scope(|| take(COMPONENT_LENGTH)));
		assert!(!scope(|| take(COMPONENT_LENGTH + 1)));
	}

	#[test]
	fn nothing_is_measured_once_the_allowance_is_spent() {
		scope(|| {
			assert!(take_sized(|| 10));
			assert!(!take_sized(|| COMPONENT_LENGTH));
			assert!(!take_sized(|| unreachable!()));
		});
	}
}
