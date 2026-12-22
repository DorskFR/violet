use serde::Serialize;
use violet_core::Entry;

#[derive(Debug, Clone, Serialize)]
pub struct ActivityItem {
	pub entry: Entry,
	pub undone: bool,
	pub undoable: bool,
}
