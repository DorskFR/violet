use violet_core::{JobQueue, JobState};

use super::types::{JobCounts, Status};
use crate::app::ModelStatus;
use crate::{App, Result};

const FAILED_JOBS_SHOWN: u32 = 20;

pub fn status(app: &App, model: ModelStatus) -> Result<Status> {
	let index = app.index();
	let queue = JobQueue::new(index.connection())?;
	let mut jobs = JobCounts::default();
	for (state, count) in queue.counts()? {
		match state {
			JobState::Pending => jobs.pending = count,
			JobState::Running => jobs.running = count,
			JobState::Done => jobs.done = count,
			JobState::Failed => jobs.failed = count,
		}
	}
	let journal = match app.journal().entries() {
		Err(error) => Some(error.to_string()),
		Ok(_) if app.holds_lock() => app.journal().pending()?.map(|pending| {
			format!(
				"a change ({} steps) did not finish and could not be rolled back",
				pending.steps.len()
			)
		}),
		Ok(_) => None,
	};
	Ok(Status {
		version: env!("CARGO_PKG_VERSION"),
		inbox: crate::watcher::inbox_files(&app.library).len(),
		jobs,
		failed: queue.failed(FAILED_JOBS_SHOWN)?,
		model,
		journal,
	})
}
