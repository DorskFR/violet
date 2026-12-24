use serde::{Deserialize, Serialize};
use time::OffsetDateTime;

use crate::LibraryState;
use crate::store::{Row, values};

/// Work queue of a library. A job is keyed by `(kind, key)`, so enqueueing the same
/// file twice is a no-op, and a job claimed by a process that died is reclaimed on `recover`.
pub struct JobQueue {
	state: LibraryState,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum JobKind {
	/// `key` is the inbox file's sha256, `payload` `{"path": "<inbox-relative>"}`.
	Ingest,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum JobState {
	Pending,
	Running,
	Done,
	Failed,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct Job {
	pub id: i64,
	pub kind: JobKind,
	pub key: String,
	#[cfg_attr(feature = "ts", ts(type = "{ path?: string, [key: string]: unknown }"))]
	pub payload: serde_json::Value,
	pub state: JobState,
	pub attempts: u32,
	pub error: Option<String>,
	#[serde(with = "time::serde::rfc3339")]
	#[cfg_attr(feature = "ts", ts(type = "string"))]
	pub updated_at: OffsetDateTime,
}

const SECOND: i64 = 1_000_000_000;
const FIRST_RETRY: i64 = 60 * SECOND;
const LAST_RETRY: i64 = 30 * 60 * SECOND;
/// With these waits, about a day.
const MAX_RETRIES: u32 = 52;

/// How often the process may stop while it works a job before the job is given up.
pub const MAX_CRASHES: u32 = 3;

const COLUMNS: &str = "id, kind, key, payload, state, attempts, error, updated_at";
const STATES: [JobState; 4] = [
	JobState::Pending,
	JobState::Running,
	JobState::Done,
	JobState::Failed,
];

impl JobKind {
	fn as_str(self) -> &'static str {
		match self {
			Self::Ingest => "ingest",
		}
	}
	fn parse(value: &str) -> Option<Self> {
		match value {
			"ingest" => Some(Self::Ingest),
			_ => None,
		}
	}
}

impl JobState {
	fn as_str(self) -> &'static str {
		match self {
			Self::Pending => "pending",
			Self::Running => "running",
			Self::Done => "done",
			Self::Failed => "failed",
		}
	}
	fn parse(value: &str) -> Option<Self> {
		STATES.into_iter().find(|state| state.as_str() == value)
	}
}

impl JobQueue {
	pub(crate) fn new(state: LibraryState) -> Self {
		Self { state }
	}

	fn change(&self, sql: &str, mut given: Vec<crate::store::Value>) -> crate::Result<u64> {
		given.insert(0, (&self.state.library).into());
		self.state.store.write(|tx| tx.execute(sql, given))
	}

	/// Returns false when a job with this kind and key exists in any state but `failed`;
	/// a failed one is reset to pending, unless it was given up for stopping the process.
	pub fn enqueue(
		&self,
		kind: JobKind,
		key: &str,
		payload: &serde_json::Value,
	) -> crate::Result<bool> {
		let changed = self.change(
			"INSERT INTO jobs (library, kind, key, payload, state, updated_at)
			 VALUES (?1, ?2, ?3, ?4, 'pending', ?5)
			 ON CONFLICT (library, kind, key) DO UPDATE
			 SET state = 'pending', payload = excluded.payload, error = NULL,
			     updated_at = excluded.updated_at, retries = 0, retry_at = NULL
			 WHERE jobs.state = 'failed' AND jobs.crashes < ?6",
			values![
				kind.as_str(),
				key,
				serde_json::to_string(payload)?,
				now(),
				MAX_CRASHES
			],
		)?;
		Ok(changed > 0)
	}
	/// A done job back to pending, for a file dropped again after it was processed. Returns
	/// false when no job with this kind and key is done.
	pub fn reopen(
		&self,
		kind: JobKind,
		key: &str,
		payload: &serde_json::Value,
	) -> crate::Result<bool> {
		let changed = self.change(
			"UPDATE jobs SET state = 'pending', payload = ?4, error = NULL, updated_at = ?5
			 WHERE library = ?1 AND kind = ?2 AND key = ?3 AND state = 'done'",
			values![kind.as_str(), key, serde_json::to_string(payload)?, now()],
		)?;
		Ok(changed > 0)
	}
	pub fn state(&self, kind: JobKind, key: &str) -> crate::Result<Option<JobState>> {
		let row = self.state.store.read(|tx| {
			tx.first(
				"SELECT state FROM jobs WHERE library = ?1 AND kind = ?2 AND key = ?3",
				values![&self.state.library, kind.as_str(), key],
			)
		})?;
		Ok(row
			.map(|row| row.text(0))
			.transpose()?
			.as_deref()
			.and_then(JobState::parse))
	}
	/// Oldest pending job that does not wait for its next try, marked running.
	pub fn claim(&self) -> crate::Result<Option<Job>> {
		self.state
			.store
			.write(|tx| {
				tx.first(
					&format!(
						"UPDATE jobs SET state = 'running', attempts = attempts + 1,
						 updated_at = ?2
						 WHERE id = (SELECT id FROM jobs WHERE library = ?1 AND state = 'pending'
						 AND (retry_at IS NULL OR retry_at <= ?2) ORDER BY id LIMIT 1)
						 RETURNING {COLUMNS}"
					),
					values![&self.state.library, now()],
				)
			})?
			.map(|row| job(&row))
			.transpose()
	}
	pub fn complete(&self, id: i64) -> crate::Result<()> {
		self.finish(id, JobState::Done, None)
	}
	pub fn fail(&self, id: i64, error: &str) -> crate::Result<()> {
		self.finish(id, JobState::Failed, Some(error))
	}
	/// A job back to pending that could not be done for now, such as while a model is away. It
	/// waits a minute before the next try, then twice as long each time, up to half an hour,
	/// and after about a day it fails. Returns whether it is tried again.
	pub fn postpone(&self, id: i64, error: &str) -> crate::Result<bool> {
		let waits = self.state.store.write(|tx| {
			let Some(row) = tx.first(
				"SELECT retries FROM jobs WHERE library = ?1 AND id = ?2",
				values![&self.state.library, id],
			)?
			else {
				return Ok(None);
			};
			let retries = row.u32(0)?;
			if retries >= MAX_RETRIES {
				return Ok(Some(false));
			}
			let doublings = retries.min(16);
			let wait = (FIRST_RETRY << doublings).min(LAST_RETRY);
			tx.execute(
				"UPDATE jobs SET state = 'pending', error = ?3, updated_at = ?4, crashes = 0,
				 retries = retries + 1, retry_at = ?5 WHERE library = ?1 AND id = ?2",
				values![&self.state.library, id, error, now(), now() + wait],
			)?;
			Ok(Some(true))
		})?;
		match waits {
			Some(true) => Ok(true),
			Some(false) => self.fail(id, error).map(|()| false),
			None => Err(crate::Error::NotFound(format!("job {id}"))),
		}
	}
	/// Jobs a dead process left running back to pending, at startup. One that was running each
	/// of the last [`MAX_CRASHES`] times fails instead: it is what stops the process. Returns
	/// how many are pending again, and how many were given up.
	pub fn recover(&self) -> crate::Result<(usize, usize)> {
		let given_up = self.change(
			"UPDATE jobs SET state = 'failed', crashes = crashes + 1, updated_at = ?2,
			 error = 'violet stopped ' || (crashes + 1) || ' times while reading this file'
			 WHERE library = ?1 AND state = 'running' AND crashes + 1 >= ?3",
			values![now(), MAX_CRASHES],
		)?;
		let pending = self.change(
			"UPDATE jobs SET state = 'pending', crashes = crashes + 1, updated_at = ?2
			 WHERE library = ?1 AND state = 'running'",
			values![now()],
		)?;
		Ok((pending as usize, given_up as usize))
	}
	/// Running jobs back to pending when the process stops on purpose.
	pub fn put_back(&self) -> crate::Result<usize> {
		Ok(self.change(
			"UPDATE jobs SET state = 'pending', updated_at = ?2
			 WHERE library = ?1 AND state = 'running'",
			values![now()],
		)? as usize)
	}
	/// Counts per state, every state listed.
	pub fn counts(&self) -> crate::Result<Vec<(JobState, u64)>> {
		let mut counts: Vec<(JobState, u64)> = STATES.into_iter().map(|state| (state, 0)).collect();
		let rows = self.state.store.read(|tx| {
			tx.query(
				"SELECT state, COUNT(*) FROM jobs WHERE library = ?1 GROUP BY state",
				values![&self.state.library],
			)
		})?;
		for row in rows {
			let state = row.text(0)?;
			if let Some(slot) = counts.iter_mut().find(|(known, _)| known.as_str() == state) {
				slot.1 = row.int(1)?.unsigned_abs();
			}
		}
		Ok(counts)
	}
	/// Most recent failed jobs.
	pub fn failed(&self, limit: u32) -> crate::Result<Vec<Job>> {
		self.state
			.store
			.read(|tx| {
				tx.query(
					&format!(
						"SELECT {COLUMNS} FROM jobs WHERE library = ?1 AND state = 'failed'
						 ORDER BY updated_at DESC, id DESC LIMIT ?2"
					),
					values![&self.state.library, limit],
				)
			})?
			.iter()
			.map(job)
			.collect()
	}

	fn finish(&self, id: i64, state: JobState, error: Option<&str>) -> crate::Result<()> {
		let changed = self.change(
			"UPDATE jobs SET state = ?3, error = ?4, updated_at = ?5, crashes = 0,
			 retries = 0, retry_at = NULL
			 WHERE library = ?1 AND id = ?2",
			values![id, state.as_str(), error, now()],
		)?;
		if changed == 0 {
			return Err(crate::Error::NotFound(format!("job {id}")));
		}
		Ok(())
	}
}

fn now() -> i64 {
	OffsetDateTime::now_utc().unix_timestamp_nanos() as i64
}

fn job(row: &Row) -> crate::Result<Job> {
	let unknown =
		|what: &str, found: &str| crate::Error::Corrupt(format!("unknown {what} {found}"));
	let (kind, state) = (row.text(1)?, row.text(4)?);
	Ok(Job {
		id: row.int(0)?,
		kind: JobKind::parse(&kind).ok_or_else(|| unknown("kind", &kind))?,
		key: row.text(2)?,
		payload: serde_json::from_str(&row.text(3)?)?,
		state: JobState::parse(&state).ok_or_else(|| unknown("state", &state))?,
		attempts: row.u32(5)?,
		error: row.opt_text(6)?,
		updated_at: OffsetDateTime::from_unix_timestamp_nanos(i128::from(row.int(7)?))
			.map_err(|error| crate::Error::Corrupt(error.to_string()))?,
	})
}

#[cfg(test)]
mod tests {
	use serde_json::json;

	use super::*;

	fn queue() -> (tempfile::TempDir, JobQueue) {
		let dir = tempfile::tempdir().unwrap();
		let queue = crate::store::testing::store(dir.path())
			.library("sam")
			.jobs();
		(dir, queue)
	}

	fn count(queue: &JobQueue, state: JobState) -> u64 {
		queue
			.counts()
			.unwrap()
			.into_iter()
			.find(|(known, _)| *known == state)
			.unwrap()
			.1
	}

	#[test]
	fn it_starts_empty() {
		let (_dir, queue) = queue();
		assert_eq!(
			queue.counts().unwrap(),
			vec![
				(JobState::Pending, 0),
				(JobState::Running, 0),
				(JobState::Done, 0),
				(JobState::Failed, 0)
			]
		);
		assert!(queue.claim().unwrap().is_none());
		assert!(queue.failed(10).unwrap().is_empty());
	}

	#[test]
	fn enqueue_is_keyed_by_kind_and_key() {
		let (_dir, queue) = queue();
		assert!(
			queue
				.enqueue(JobKind::Ingest, "aaa", &json!({"path": "a.pdf"}))
				.unwrap()
		);
		assert!(
			!queue
				.enqueue(JobKind::Ingest, "aaa", &json!({"path": "copy.pdf"}))
				.unwrap()
		);
		assert!(
			queue
				.enqueue(JobKind::Ingest, "bbb", &json!({"path": "b.pdf"}))
				.unwrap()
		);
		assert_eq!(count(&queue, JobState::Pending), 2);
	}

	#[test]
	fn state_follows_the_job() {
		let (_dir, queue) = queue();
		assert_eq!(queue.state(JobKind::Ingest, "aaa").unwrap(), None);
		queue
			.enqueue(JobKind::Ingest, "aaa", &json!({"path": "a.pdf"}))
			.unwrap();
		assert_eq!(
			queue.state(JobKind::Ingest, "aaa").unwrap(),
			Some(JobState::Pending)
		);
		let job = queue.claim().unwrap().unwrap();
		assert_eq!(
			queue.state(JobKind::Ingest, "aaa").unwrap(),
			Some(JobState::Running)
		);
		queue.fail(job.id, "boom").unwrap();
		assert_eq!(
			queue.state(JobKind::Ingest, "aaa").unwrap(),
			Some(JobState::Failed)
		);
	}

	#[test]
	fn claim_takes_the_oldest_pending_job() {
		let (_dir, queue) = queue();
		queue
			.enqueue(JobKind::Ingest, "aaa", &json!({"path": "a.pdf"}))
			.unwrap();
		queue
			.enqueue(JobKind::Ingest, "bbb", &json!({"path": "b.pdf"}))
			.unwrap();

		let first = queue.claim().unwrap().unwrap();
		assert_eq!(first.key, "aaa");
		assert_eq!(first.kind, JobKind::Ingest);
		assert_eq!(first.payload, json!({"path": "a.pdf"}));
		assert_eq!(first.state, JobState::Running);
		assert_eq!(first.attempts, 1);
		assert_eq!(first.error, None);
		assert!(first.updated_at.year() >= 2024);

		assert_eq!(queue.claim().unwrap().unwrap().key, "bbb");
		assert!(queue.claim().unwrap().is_none());
		assert_eq!(count(&queue, JobState::Running), 2);
		assert!(!queue.enqueue(JobKind::Ingest, "aaa", &json!({})).unwrap());
	}

	#[test]
	fn completed_jobs_are_not_enqueued_again() {
		let (_dir, queue) = queue();
		queue.enqueue(JobKind::Ingest, "aaa", &json!({})).unwrap();
		let job = queue.claim().unwrap().unwrap();
		queue.complete(job.id).unwrap();
		assert_eq!(count(&queue, JobState::Done), 1);
		assert!(!queue.enqueue(JobKind::Ingest, "aaa", &json!({})).unwrap());
		assert!(queue.claim().unwrap().is_none());
	}

	#[test]
	fn reopen_requeues_only_done_jobs() {
		let (_dir, queue) = queue();
		let again = json!({"path": "again.pdf"});
		assert!(!queue.reopen(JobKind::Ingest, "aaa", &again).unwrap());
		queue
			.enqueue(JobKind::Ingest, "aaa", &json!({"path": "a.pdf"}))
			.unwrap();
		assert!(!queue.reopen(JobKind::Ingest, "aaa", &again).unwrap());
		let job = queue.claim().unwrap().unwrap();
		assert!(!queue.reopen(JobKind::Ingest, "aaa", &again).unwrap());
		queue.complete(job.id).unwrap();
		assert!(queue.reopen(JobKind::Ingest, "aaa", &again).unwrap());
		assert_eq!(count(&queue, JobState::Pending), 1);
		let job = queue.claim().unwrap().unwrap();
		assert_eq!(job.payload, again);
		assert_eq!(job.attempts, 2);
	}

	#[test]
	fn failed_jobs_are_listed_and_can_be_retried() {
		let (_dir, queue) = queue();
		for key in ["aaa", "bbb", "ccc"] {
			queue
				.enqueue(JobKind::Ingest, key, &json!({"path": key}))
				.unwrap();
		}
		let a = queue.claim().unwrap().unwrap();
		let b = queue.claim().unwrap().unwrap();
		queue.fail(a.id, "model timed out").unwrap();
		queue.fail(b.id, "bad pdf").unwrap();

		let failed = queue.failed(10).unwrap();
		assert_eq!(
			failed
				.iter()
				.map(|job| job.key.as_str())
				.collect::<Vec<_>>(),
			["bbb", "aaa"]
		);
		assert_eq!(failed[0].state, JobState::Failed);
		assert_eq!(failed[0].error.as_deref(), Some("bad pdf"));
		assert_eq!(queue.failed(1).unwrap().len(), 1);

		assert!(
			queue
				.enqueue(JobKind::Ingest, "aaa", &json!({"path": "again"}))
				.unwrap()
		);
		assert_eq!(count(&queue, JobState::Failed), 1);
		let retried = queue.claim().unwrap().unwrap();
		assert_eq!(retried.id, a.id);
		assert_eq!(retried.payload, json!({"path": "again"}));
		assert_eq!(retried.attempts, 2);
		assert_eq!(retried.error, None);
	}

	#[test]
	fn recover_returns_running_jobs_to_pending() {
		let (_dir, queue) = queue();
		for key in ["aaa", "bbb", "ccc"] {
			queue.enqueue(JobKind::Ingest, key, &json!({})).unwrap();
		}
		let done = queue.claim().unwrap().unwrap();
		queue.complete(done.id).unwrap();
		let stuck = queue.claim().unwrap().unwrap();

		assert_eq!(queue.recover().unwrap(), (1, 0));
		assert_eq!(queue.recover().unwrap(), (0, 0));
		assert_eq!(count(&queue, JobState::Running), 0);
		assert_eq!(count(&queue, JobState::Pending), 2);
		assert_eq!(count(&queue, JobState::Done), 1);
		let again = queue.claim().unwrap().unwrap();
		assert_eq!(again.id, stuck.id);
		assert_eq!(again.attempts, 2);
	}

	#[test]
	fn a_job_that_keeps_stopping_the_process_is_given_up() {
		let (_dir, queue) = queue();
		queue.enqueue(JobKind::Ingest, "aaa", &json!({})).unwrap();
		queue.enqueue(JobKind::Ingest, "bbb", &json!({})).unwrap();
		for _ in 0..2 {
			assert_eq!(queue.claim().unwrap().unwrap().key, "aaa");
			assert_eq!(queue.recover().unwrap(), (1, 0));
		}
		for _ in 0..5 {
			assert_eq!(queue.claim().unwrap().unwrap().key, "aaa");
			assert_eq!(queue.put_back().unwrap(), 1, "a planned stop is no crash");
		}
		assert_eq!(queue.claim().unwrap().unwrap().key, "aaa");
		assert_eq!(queue.recover().unwrap(), (0, 1));
		let failed = queue.failed(10).unwrap();
		assert_eq!(
			failed[0].error.as_deref(),
			Some("violet stopped 3 times while reading this file")
		);
		assert!(!queue.enqueue(JobKind::Ingest, "aaa", &json!({})).unwrap());
		assert_eq!(queue.claim().unwrap().unwrap().key, "bbb");
	}

	#[test]
	fn crashes_are_counted_since_the_job_last_ended() {
		let (_dir, queue) = queue();
		for _ in 0..4 {
			assert!(queue.enqueue(JobKind::Ingest, "aaa", &json!({})).unwrap());
			queue.claim().unwrap().unwrap();
			assert_eq!(queue.recover().unwrap(), (1, 0));
			let job = queue.claim().unwrap().unwrap();
			queue.fail(job.id, "model timed out").unwrap();
		}
	}

	#[test]
	fn a_postponed_job_waits_longer_each_time_and_holds_up_no_other() {
		let (_dir, queue) = queue();
		queue.enqueue(JobKind::Ingest, "aaa", &json!({})).unwrap();
		queue.enqueue(JobKind::Ingest, "bbb", &json!({})).unwrap();
		let store = &queue.state.store;
		let minutes = |id: i64| {
			let sql = "SELECT retry_at - updated_at FROM jobs WHERE id = ?1";
			let row = store.read(|tx| tx.first(sql, values![id])).unwrap();
			(row.unwrap().int(0).unwrap() + SECOND) / SECOND / 60
		};
		let id = queue.claim().unwrap().unwrap().id;
		for expected in [1, 2, 4, 8, 16, 30, 30] {
			queue.postpone(id, "model is away").unwrap();
			assert_eq!(minutes(id), expected);
			assert_eq!(count(&queue, JobState::Failed), 0);
		}
		assert_eq!(queue.claim().unwrap().unwrap().key, "bbb");
		assert!(queue.claim().unwrap().is_none(), "aaa waits");
		assert!(!queue.enqueue(JobKind::Ingest, "aaa", &json!({})).unwrap());

		store
			.write(|tx| tx.execute("UPDATE jobs SET retry_at = 1 WHERE id = ?1", values![id]))
			.unwrap();
		assert_eq!(queue.claim().unwrap().unwrap().id, id);
		queue.complete(id).unwrap();
		assert!(queue.reopen(JobKind::Ingest, "aaa", &json!({})).unwrap());
		assert_eq!(queue.claim().unwrap().unwrap().id, id);
		queue.postpone(id, "model is away").unwrap();
		assert_eq!(minutes(id), 1, "a finished job starts over");
		while queue.postpone(id, "model is away").unwrap() {}
		assert_eq!(count(&queue, JobState::Failed), 1, "not for ever");
	}

	#[test]
	fn finishing_an_unknown_job_is_not_found() {
		assert!(matches!(
			queue().1.postpone(42, "x"),
			Err(crate::Error::NotFound(_))
		));
		let (_dir, queue) = queue();
		assert!(matches!(queue.complete(42), Err(crate::Error::NotFound(_))));
		assert!(matches!(
			queue.fail(42, "x"),
			Err(crate::Error::NotFound(_))
		));
	}

	#[test]
	fn jobs_serialise_with_snake_case_states() {
		let (_dir, queue) = queue();
		queue
			.enqueue(JobKind::Ingest, "aaa", &json!({"path": "a.pdf"}))
			.unwrap();
		let job = serde_json::to_value(queue.claim().unwrap().unwrap()).unwrap();
		assert_eq!(job["kind"], "ingest");
		assert_eq!(job["state"], "running");
		assert_eq!(job["payload"]["path"], "a.pdf");
		assert!(job["updated_at"].as_str().unwrap().contains('T'));
	}

	#[test]
	fn a_library_sees_only_its_own_jobs() {
		let dir = tempfile::tempdir().unwrap();
		let store = crate::store::testing::store(dir.path());
		let (sam, alex) = (store.library("sam").jobs(), store.library("alex").jobs());
		assert!(sam.enqueue(JobKind::Ingest, "aaa", &json!({})).unwrap());
		assert_eq!(alex.state(JobKind::Ingest, "aaa").unwrap(), None);
		assert!(alex.claim().unwrap().is_none());
		let job = sam.claim().unwrap().unwrap();
		assert!(alex.complete(job.id).is_err());
		assert_eq!(alex.recover().unwrap(), (0, 0));
		assert_eq!(alex.put_back().unwrap(), 0);
		sam.fail(job.id, "no").unwrap();
		assert!(alex.failed(5).unwrap().is_empty());
		assert!(alex.enqueue(JobKind::Ingest, "aaa", &json!({})).unwrap());
	}
}
