//! Files on their way into a library.

pub mod delivery;
pub mod filing;
pub mod router;

use time::{OffsetDateTime, UtcOffset};
use violet_core::naming;

/// `<what> <date> <time>.pdf` in the time of whoever files it: a document without a date of its
/// own gets this one.
pub(crate) fn stamped_name(what: &str, now: OffsetDateTime, zone: UtcOffset) -> String {
	let format = time::macros::format_description!("[year]-[month]-[day] [hour][minute][second]");
	let now = now.to_offset(zone).format(&format).unwrap_or_default();
	naming::sanitize(&format!("{what} {now}.pdf"))
}

#[cfg(test)]
mod tests {
	use time::macros::{datetime, offset};

	use super::*;

	#[test]
	fn a_name_has_the_day_of_who_files_it() {
		let now = datetime!(2026-12-26 16:55:02 UTC);
		let named = |zone| stamped_name("Scan", now, zone);
		assert_eq!(named(offset!(+9)), "Scan 2026-12-27 015502.pdf");
		assert_eq!(named(offset!(-10)), "Scan 2026-12-26 065502.pdf");
	}
}
