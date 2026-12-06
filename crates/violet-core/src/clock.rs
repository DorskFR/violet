use std::sync::{Mutex, PoisonError};

use time::{Duration, OffsetDateTime};

/// Where the code reads the current time, so that tests can set it.
pub trait Clock: Send + Sync {
	fn now(&self) -> OffsetDateTime;
}

pub struct SystemClock;

impl Clock for SystemClock {
	fn now(&self) -> OffsetDateTime {
		OffsetDateTime::now_utc()
	}
}

/// A clock that only moves when told to.
pub struct FakeClock(Mutex<OffsetDateTime>);

impl FakeClock {
	pub fn new(at: OffsetDateTime) -> Self {
		Self(Mutex::new(at))
	}

	pub fn advance(&self, by: Duration) {
		*self.0.lock().unwrap_or_else(PoisonError::into_inner) += by;
	}

	pub fn set(&self, at: OffsetDateTime) {
		*self.0.lock().unwrap_or_else(PoisonError::into_inner) = at;
	}
}

impl Clock for FakeClock {
	fn now(&self) -> OffsetDateTime {
		*self.0.lock().unwrap_or_else(PoisonError::into_inner)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_fake_clock_moves_only_when_told() {
		let start = OffsetDateTime::UNIX_EPOCH + Duration::days(20_000);
		let clock = FakeClock::new(start);
		assert_eq!(clock.now(), start);
		clock.advance(Duration::seconds(90));
		assert_eq!(clock.now(), start + Duration::seconds(90));
		clock.set(start);
		assert_eq!(clock.now(), start);
	}
}
