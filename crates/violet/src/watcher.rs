//! Finds files in `inbox/`, queues them once they stop changing, and works the queue one job
//! at a time.

use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::Arc;
use std::time::{Duration, Instant, SystemTime};

use notify::Watcher;
use serde_json::json;
use violet_core::{Job, JobKind, JobState, Library, hash};

use crate::app::{blocking, insist};
use crate::pipeline::{self, Outcome};
use crate::{App, Error, Result};

const TEMP_EXTENSIONS: [&str; 7] = [
	"part",
	"partial",
	"tmp",
	"temp",
	"crdownload",
	"download",
	"swp",
];
const DEBOUNCE: Duration = Duration::from_millis(100);
const IDLE_POLL: Duration = Duration::from_secs(5);
const RECHECK_SETTLES: u32 = 5;

#[derive(Debug, Clone, Copy)]
pub struct Settings {
	/// How long a file's size and modification time must stay the same before it is queued.
	pub settle: Duration,
	/// How often the inbox is listed even without a file event.
	pub rescan: Duration,
}

impl Default for Settings {
	fn default() -> Self {
		Self {
			settle: Duration::from_secs(2),
			rescan: Duration::from_secs(10),
		}
	}
}

fn ignored(name: &str) -> bool {
	let lower = name.to_lowercase();
	name.starts_with('.')
		|| name.ends_with('~')
		|| lower
			.rsplit_once('.')
			.is_some_and(|(_, ext)| TEMP_EXTENSIONS.contains(&ext))
}

/// `name` for a file that enters the inbox finished: without the endings of a temporary file,
/// which the watcher would skip for ever.
pub fn finished_name(name: &str) -> String {
	let mut name = name.trim().trim_start_matches('.');
	while ignored(name) {
		name = match name.strip_suffix('~') {
			Some(rest) => rest,
			None => name.rsplit_once('.').map_or("", |(stem, _)| stem),
		}
		.trim_end();
	}
	name.to_string()
}

/// Files in `inbox/` and its folders, as paths relative to it, without hidden and temporary
/// ones.
pub fn inbox_files(library: &Library) -> Vec<(PathBuf, fs::Metadata)> {
	let root = library.inbox();
	let mut files = Vec::new();
	let mut pending = vec![root.clone()];
	while let Some(dir) = pending.pop() {
		let Ok(entries) = fs::read_dir(&dir) else {
			continue;
		};
		for entry in entries.flatten() {
			if ignored(&entry.file_name().to_string_lossy()) {
				continue;
			}
			let Ok(metadata) = entry.metadata() else {
				continue;
			};
			let path = entry.path();
			if metadata.is_dir() {
				pending.push(path);
			} else if metadata.is_file()
				&& let Ok(relative) = path.strip_prefix(&root)
			{
				files.push((relative.to_path_buf(), metadata));
			}
		}
	}
	files.sort_by(|a, b| a.0.cmp(&b.0));
	files
}

/// Queues an ingest of an inbox file, keyed by its content. Returns false when that content
/// is already queued or running.
pub fn enqueue(app: &App, relative: &Path) -> Result<bool> {
	Ok(requeue(app, relative, true)? == Queued::Now)
}

#[derive(Debug, PartialEq, Eq)]
enum Queued {
	Now,
	/// The same content is pending or running, maybe under another name.
	Busy,
	/// The same content already has a job that failed, and `retry_failed` was false.
	Failed,
}

fn requeue(app: &App, relative: &Path, retry_failed: bool) -> Result<Queued> {
	let sha256 = hash::sha256_file(&app.library.inbox().join(relative))?;
	let payload = json!({ "path": relative });
	let queue = app.state.jobs();
	if (retry_failed && queue.enqueue(JobKind::Ingest, &sha256, &payload)?)
		|| queue.reopen(JobKind::Ingest, &sha256, &payload)?
	{
		return Ok(Queued::Now);
	}
	Ok(match queue.state(JobKind::Ingest, &sha256)? {
		Some(JobState::Pending | JobState::Running) => Queued::Busy,
		_ => Queued::Failed,
	})
}

struct Seen {
	size: u64,
	modified: Option<SystemTime>,
	since: Instant,
	queued: bool,
	/// Its content is already queued or running under another name: looked at again then.
	recheck: Option<Instant>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct Scanned {
	pub queued: usize,
	/// Files still changing, or not yet unchanged for long enough.
	pub unsettled: usize,
}

/// Remembers what the inbox looked like, so a file is queued once per version of it: a
/// failed job is not retried until the file changes or the process restarts.
#[derive(Default)]
pub struct Scanner {
	seen: HashMap<PathBuf, Seen>,
}

impl Scanner {
	pub fn scan(&mut self, app: &App, settle: Duration) -> Scanned {
		let files = inbox_files(&app.library);
		let now = Instant::now();
		let mut scanned = Scanned::default();
		self.seen
			.retain(|path, _| files.iter().any(|(present, _)| present == path));
		for (path, metadata) in files {
			let (size, modified) = (metadata.len(), metadata.modified().ok());
			let seen = self.seen.entry(path.clone()).or_insert(Seen {
				size,
				modified,
				since: now,
				queued: false,
				recheck: None,
			});
			if seen.size != size || seen.modified != modified {
				*seen = Seen {
					size,
					modified,
					since: now,
					queued: false,
					recheck: None,
				};
			}
			if seen.queued || seen.recheck.is_some_and(|at| now < at) {
				continue;
			}
			if size == 0 || now.duration_since(seen.since) < settle {
				scanned.unsettled += 1;
				continue;
			}
			let retry_failed = seen.recheck.is_none();
			match requeue(app, &path, retry_failed) {
				Ok(Queued::Now) => {
					seen.queued = true;
					tracing::info!(file = %path.display(), "queued");
					scanned.queued += 1;
				}
				Ok(Queued::Busy) => seen.recheck = Some(now + settle * RECHECK_SETTLES),
				Ok(Queued::Failed) => seen.queued = true,
				Err(error) => {
					tracing::warn!(file = %path.display(), %error, "cannot queue");
					scanned.unsettled += 1;
				}
			}
		}
		scanned
	}
}

/// Watches `inbox/` until the task is dropped: file events wake it at once, and it lists
/// the folder every `rescan` anyway, which also covers files present at startup and
/// filesystems without events.
pub async fn watch(app: Arc<App>, settings: Settings) {
	let waker = app.clone();
	let mut watcher = notify::recommended_watcher(move |_| waker.wake_watcher.notify_one())
		.inspect_err(|error| tracing::warn!(%error, "no file events, relying on rescans"))
		.ok();
	if let Some(watcher) = &mut watcher
		&& let Err(error) = watcher.watch(&app.library.inbox(), notify::RecursiveMode::Recursive)
	{
		tracing::warn!(%error, "no file events, relying on rescans");
	}
	let mut scanner = Scanner::default();
	let poll = (settings.settle / 4).clamp(Duration::from_millis(20), Duration::from_millis(500));
	loop {
		let scanning = app.clone();
		let scan = tokio::task::spawn_blocking(move || {
			let scanned = scanner.scan(&scanning, settings.settle);
			(scanner, scanned)
		})
		.await;
		let scanned = match scan {
			Ok((returned, scanned)) => {
				scanner = returned;
				scanned
			}
			Err(error) => {
				tracing::error!(%error, "inbox scan failed");
				scanner = Scanner::default();
				Scanned::default()
			}
		};
		if scanned.queued > 0 {
			app.wake_worker.notify_one();
		}
		let wait = if scanned.unsettled > 0 {
			poll
		} else {
			settings.rescan
		};
		tokio::select! {
			() = app.wake_watcher.notified() => tokio::time::sleep(DEBOUNCE.min(poll)).await,
			() = tokio::time::sleep(wait) => {}
		}
	}
}

/// Puts jobs that a dead process left running back in the queue, except one that keeps
/// stopping the process.
pub fn recover(app: &App) -> Result<usize> {
	let (pending, given_up) = app.state.jobs().recover()?;
	if given_up > 0 {
		tracing::error!(
			given_up,
			"a file stopped violet several times and is not read again"
		);
	}
	Ok(pending)
}

/// Puts the job that runs back in the queue, for a stop on purpose.
pub fn put_back(app: &App) -> Result<usize> {
	Ok(app.state.jobs().put_back()?)
}

fn claim(app: &App) -> Result<Option<Job>> {
	Ok(app.state.jobs().claim()?)
}

enum End {
	Done,
	/// What it needs is away; it is tried again later.
	Later(String),
	Failed(String),
}

fn finish(app: &App, id: i64, end: &End) -> violet_core::Result<()> {
	match end {
		End::Done => app.state.jobs().complete(id),
		End::Later(error) => {
			if !app.state.jobs().postpone(id, error)? {
				tracing::error!(job = id, error, "job failed");
			}
			Ok(())
		}
		End::Failed(error) => app.state.jobs().fail(id, error),
	}
}

/// Claims the oldest pending job and runs it to the end. `None` when the queue is empty.
pub async fn run_next(app: &Arc<App>) -> Result<Option<(Job, Result<Outcome>)>> {
	let _turn = app
		.jobs
		.acquire()
		.await
		.map_err(|error| Error::Internal(error.to_string()))?;
	let Some(job) = blocking(app, claim).await? else {
		return Ok(None);
	};
	let result = match job.payload["path"].as_str() {
		Some(path) => pipeline::ingest(app, Path::new(path)).await,
		None => Err(Error::Invalid("job without a path".into())),
	};
	let end = match &result {
		Ok(outcome) => {
			tracing::info!(job = job.id, ?outcome, "job done");
			End::Done
		}
		Err(error @ Error::Unavailable(_)) => {
			tracing::warn!(job = job.id, key = job.key, %error, "job put off");
			End::Later(error.to_string())
		}
		Err(error) => {
			tracing::error!(job = job.id, key = job.key, %error, "job failed");
			End::Failed(error.to_string())
		}
	};
	let (id, end) = (job.id, Arc::new(end));
	insist(app, move |app| finish(app, id, &end)).await?;
	Ok(Some((job, result)))
}

/// Runs jobs until none is pending.
pub async fn drain(app: &Arc<App>) -> Result<Vec<(Job, Result<Outcome>)>> {
	let mut done = Vec::new();
	while let Some(finished) = run_next(app).await? {
		done.push(finished);
	}
	Ok(done)
}

/// Works the queue until the task is dropped, one job at a time.
pub async fn work(app: Arc<App>) {
	loop {
		match run_next(&app).await {
			Ok(Some(_)) => continue,
			Ok(None) => {}
			Err(error) => {
				tracing::error!(%error, "worker");
				// This is the only worker, so a job still marked running is one whose claim or
				// end the database did not confirm.
				if let Err(error) = insist(&app, |app| app.state.jobs().put_back()).await {
					tracing::error!(%error, "the running job could not be put back in the queue");
				}
			}
		}
		tokio::select! {
			() = app.wake_worker.notified() => {}
			() = tokio::time::sleep(IDLE_POLL) => {}
		}
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_finished_name_is_one_the_watcher_takes() {
		for (given, expected) in [
			("scan.pdf", "scan.pdf"),
			("scan.TMP", "scan"),
			("Statement.pdf.download", "Statement.pdf"),
			("contract.pdf~", "contract.pdf"),
			("a.pdf.part.tmp~~", "a.pdf"),
			("notes (1).pdf .crdownload", "notes (1).pdf"),
			(".hidden.pdf", "hidden.pdf"),
			("my.tmp.pdf", "my.tmp.pdf"),
			("tmp", "tmp"),
			(".tmp", "tmp"),
			("~", ""),
			("", ""),
		] {
			let name = finished_name(given);
			assert_eq!(name, expected, "{given}");
			assert!(name.is_empty() || !ignored(&name), "{given}");
		}
	}
}
