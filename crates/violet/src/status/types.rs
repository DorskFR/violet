use serde::Serialize;
use violet_core::Job;

use crate::app::ModelStatus;

#[derive(Debug, Clone, Default, Serialize)]
pub struct JobCounts {
	pub pending: u64,
	pub running: u64,
	pub done: u64,
	pub failed: u64,
}

#[derive(Debug, Clone, Serialize)]
pub struct Status {
	pub version: &'static str,
	/// Files waiting in `inbox/`.
	pub inbox: usize,
	pub jobs: JobCounts,
	pub failed: Vec<Job>,
	pub model: ModelStatus,
	/// Why changes are refused: the journal cannot be read, or a change that did not finish
	/// could not be rolled back.
	pub journal: Option<String>,
}
