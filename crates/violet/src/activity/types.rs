use serde::Serialize;
use violet_core::Entry;

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ActivityItem {
	pub entry: Entry,
	pub undone: bool,
	pub undoable: bool,
}
