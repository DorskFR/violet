//! The state of one library in the [`Store`]: which mails and remote documents were handled,
//! and where the files waiting in the inbox came from.

use std::collections::HashSet;

use serde::{Deserialize, Serialize};
use serde_json::{Map, Value as Json, json};
use time::OffsetDateTime;

use crate::store::{Row, Store, Tx, values};
use crate::{ConnectorStore, Error, JobQueue};

/// A library by its name in the store; the empty name is a library opened on its own.
#[derive(Clone)]
pub struct LibraryState {
	pub(crate) store: Store,
	pub(crate) library: String,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "ts", derive(ts_rs::TS), ts(rename = "ProcessedMailStatus"))]
pub enum MailStatus {
	/// Its files were written to the inbox.
	Ingested,
	/// Nothing in it to take, or already taken from another folder.
	Skipped,
	Failed,
}

impl MailStatus {
	fn as_str(self) -> &'static str {
		match self {
			Self::Ingested => "ingested",
			Self::Skipped => "skipped",
			Self::Failed => "failed",
		}
	}
	fn parse(value: &str) -> Self {
		match value {
			"ingested" => Self::Ingested,
			"skipped" => Self::Skipped,
			_ => Self::Failed,
		}
	}
}

/// A mail in an account: its folder, UIDVALIDITY and UID.
pub type MailKey = (String, u32, u32);

/// A mail to remember as handled.
#[derive(Debug, Clone)]
pub struct MailRecord {
	pub account: String,
	pub folder: String,
	pub uidvalidity: u32,
	pub uid: u32,
	pub message_id: Option<String>,
	pub sender: Option<String>,
	pub subject: Option<String>,
	/// RFC 3339, when the server received it.
	pub received: Option<String>,
	pub status: MailStatus,
	pub files: u32,
	pub detail: Option<String>,
	pub error: Option<String>,
	/// What the rule that looked at it takes, on one line: a skipped mail is held back from
	/// rules that take the same, and from no other.
	pub takes: String,
	/// When the run looked at it, which the wait before the next try counts from.
	pub at: OffsetDateTime,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ProcessedMail {
	pub id: i64,
	pub account: String,
	pub folder: String,
	pub uidvalidity: u32,
	pub uid: u32,
	pub message_id: Option<String>,
	pub sender: Option<String>,
	pub subject: Option<String>,
	pub received: Option<String>,
	pub status: MailStatus,
	pub files: u32,
	pub detail: Option<String>,
	pub error: Option<String>,
	#[serde(with = "time::serde::rfc3339")]
	#[cfg_attr(feature = "ts", ts(type = "string"))]
	pub processed_at: OffsetDateTime,
	/// From when on a failed mail is tried again.
	#[serde(with = "time::serde::rfc3339::option")]
	#[cfg_attr(feature = "ts", ts(type = "string | null"))]
	pub retry_at: Option<OffsetDateTime>,
}

/// What the pipeline records about an inbox file that came from a mail.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct MailHint {
	pub mail: crate::MailSource,
	pub area: Option<String>,
	pub tags: Vec<String>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub enum ConnectorItemStatus {
	Ingested,
	Skipped,
	Failed,
}

impl ConnectorItemStatus {
	fn as_str(self) -> &'static str {
		match self {
			Self::Ingested => "ingested",
			Self::Skipped => "skipped",
			Self::Failed => "failed",
		}
	}

	fn parse(value: &str) -> Self {
		match value {
			"ingested" => Self::Ingested,
			"skipped" => Self::Skipped,
			_ => Self::Failed,
		}
	}
}

/// A remote document to remember as handled.
#[derive(Debug, Clone)]
pub struct ConnectorItemRecord {
	pub connector: String,
	pub remote_id: String,
	pub sha256: Option<String>,
	pub title: Option<String>,
	pub date: Option<String>,
	pub status: ConnectorItemStatus,
	pub detail: Option<String>,
	pub error: Option<String>,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(feature = "ts", derive(ts_rs::TS))]
pub struct ConnectorItem {
	pub id: i64,
	pub connector: String,
	pub remote_id: String,
	pub sha256: Option<String>,
	pub title: Option<String>,
	pub date: Option<String>,
	pub status: ConnectorItemStatus,
	pub detail: Option<String>,
	pub error: Option<String>,
	#[serde(with = "time::serde::rfc3339")]
	#[cfg_attr(feature = "ts", ts(type = "string"))]
	pub fetched_at: OffsetDateTime,
}

/// What the pipeline records about an inbox file that a connector fetched.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct ConnectorHint {
	pub connector: crate::ConnectorSource,
	pub area: Option<String>,
	pub tags: Vec<String>,
}

const MAIL_COLUMNS: &str = "id, account, folder, uidvalidity, uid, message_id, sender, subject, \
	received, status, files, detail, error, processed_at, retry_at";
/// How long a mail waits after its first, second … failure before it is fetched again, so that
/// one which can never be taken is not downloaded at every run.
const MAIL_WAITS: [i64; 4] = [10 * 60, 60 * 60, 6 * 60 * 60, 24 * 60 * 60];
const WAITS: &str = "waits to be fetched again";
const GONE: &str = "no rule finds it in the mailbox any more";
const ITEM_COLUMNS: &str =
	"id, connector, remote_id, sha256, title, date, status, detail, error, fetched_at";

fn at(seconds: i64) -> OffsetDateTime {
	OffsetDateTime::from_unix_timestamp(seconds).unwrap_or(OffsetDateTime::UNIX_EPOCH)
}

fn mail(row: &Row) -> crate::Result<ProcessedMail> {
	Ok(ProcessedMail {
		id: row.int(0)?,
		account: row.text(1)?,
		folder: row.text(2)?,
		uidvalidity: row.u32(3)?,
		uid: row.u32(4)?,
		message_id: row.opt_text(5)?,
		sender: row.opt_text(6)?,
		subject: row.opt_text(7)?,
		received: row.opt_text(8)?,
		status: MailStatus::parse(&row.text(9)?),
		files: row.u32(10)?,
		detail: row.opt_text(11)?,
		error: row.opt_text(12)?,
		processed_at: at(row.int(13)?),
		retry_at: row.opt_int(14)?.map(at),
	})
}

fn item(row: &Row) -> crate::Result<ConnectorItem> {
	Ok(ConnectorItem {
		id: row.int(0)?,
		connector: row.text(1)?,
		remote_id: row.text(2)?,
		sha256: row.opt_text(3)?,
		title: row.opt_text(4)?,
		date: row.opt_text(5)?,
		status: ConnectorItemStatus::parse(&row.text(6)?),
		detail: row.opt_text(7)?,
		error: row.opt_text(8)?,
		fetched_at: at(row.int(9)?),
	})
}

fn now() -> i64 {
	OffsetDateTime::now_utc().unix_timestamp()
}

impl Store {
	pub fn library(&self, name: &str) -> LibraryState {
		LibraryState {
			store: self.clone(),
			library: name.to_owned(),
		}
	}
}

impl LibraryState {
	pub fn jobs(&self) -> JobQueue {
		JobQueue::new(self.clone())
	}

	pub fn connectors(&self) -> ConnectorStore {
		ConnectorStore::new(self.clone())
	}

	/// Of `uids`, the ones in this folder at this UIDVALIDITY that a rule taking `takes` has no
	/// business with any more: taken, or skipped by a rule that takes the same. A failed mail is
	/// not one of them.
	pub fn mail_handled(
		&self,
		account: &str,
		folder: &str,
		uidvalidity: u32,
		takes: &str,
		uids: &[u32],
	) -> crate::Result<HashSet<u32>> {
		let known: HashSet<u32> = self
			.store
			.read(|tx| {
				tx.query(
					"SELECT uid, status, skipped_by FROM mail_processed WHERE library = ?1
					 AND account = ?2 AND folder = ?3 AND uidvalidity = ?4",
					values![&self.library, account, folder, uidvalidity],
				)
			})?
			.iter()
			.filter_map(|row| match held(row, takes) {
				Ok(true) => Some(row.u32(0)),
				Ok(false) => None,
				Err(error) => Some(Err(error)),
			})
			.collect::<Result<_, _>>()?;
		Ok(uids
			.iter()
			.copied()
			.filter(|uid| known.contains(uid))
			.collect())
	}

	/// Whether a mail with this Message-ID was taken, from any folder of any of `accounts`.
	pub fn mail_message_taken(&self, message_id: &str, accounts: &[String]) -> crate::Result<bool> {
		let handled = self.store.read(|tx| {
			tx.query(
				"SELECT DISTINCT account FROM mail_processed
				 WHERE library = ?1 AND message_id = ?2 AND status = 'ingested'",
				values![&self.library, message_id],
			)
		})?;
		for row in &handled {
			if accounts.contains(&row.text(0)?) {
				return Ok(true);
			}
		}
		Ok(false)
	}

	/// Records a handled mail that put nothing in the inbox. Returns the row id. A failed mail
	/// that another rule skips stays failed until [`mail_settle`](Self::mail_settle), so that
	/// every rule gets to look at it.
	pub fn mail_record(
		&self,
		record: &MailRecord,
		hints: &[(String, MailHint)],
	) -> crate::Result<i64> {
		self.mail_deliver(record, hints, None)
	}

	/// Records a handled mail with the provenance and the owner of the files it puts in the
	/// inbox, keyed by their sha256: all of it or nothing. Returns the row id.
	pub fn mail_deliver(
		&self,
		record: &MailRecord,
		hints: &[(String, MailHint)],
		owner: Option<&str>,
	) -> crate::Result<i64> {
		self.store.write(|tx| {
			let before = tx.first(
				"DELETE FROM mail_processed WHERE library = ?1 AND account = ?2 AND folder = ?3
				 AND uidvalidity = ?4 AND uid = ?5 
				 RETURNING status, skipped_by, error, failures, retry_at",
				values![
					&self.library,
					&record.account,
					&record.folder,
					record.uidvalidity,
					record.uid
				],
			)?;
			let skipped_by = skipped_by(before.as_ref(), record)?;
			let still_failed = match &before {
				Some(row) if record.status == MailStatus::Skipped => {
					MailStatus::parse(&row.text(0)?) == MailStatus::Failed
				}
				_ => false,
			};
			let (status, error) = if still_failed {
				let error = before.as_ref().map(|row| row.opt_text(2)).transpose()?;
				(MailStatus::Failed, error.flatten())
			} else {
				(record.status, record.error.clone())
			};
			let (failures, retry_at) = next_try(before.as_ref(), status, record)?;
			let row = tx.first(
				"INSERT INTO mail_processed (library, account, folder, uidvalidity, uid,
				 message_id, sender, subject, received, status, files, detail, error, processed_at,
				 skipped_by, failures, retry_at)
				 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14, ?15, ?16, ?17)
				 RETURNING id",
				values![
					&self.library,
					&record.account,
					&record.folder,
					record.uidvalidity,
					record.uid,
					&record.message_id,
					&record.sender,
					&record.subject,
					&record.received,
					status.as_str(),
					record.files,
					&record.detail,
					error,
					now(),
					skipped_by,
					failures,
					retry_at
				],
			)?;
			for (sha256, hint) in hints {
				self.set_hint(tx, "mail_files", sha256, &serde_json::to_string(hint)?)?;
				if let Some(owner) = owner {
					self.put_uploader(tx, sha256, owner)?;
				}
			}
			inserted(row)
		})
	}

	fn set_hint(
		&self,
		tx: &mut Tx<'_>,
		table: &str,
		sha256: &str,
		hint: &str,
	) -> crate::Result<()> {
		tx.execute(
			&format!(
				"INSERT INTO {table} (library, sha256, hint) VALUES (?1, ?2, ?3)
				 ON CONFLICT (library, sha256) DO UPDATE SET hint = excluded.hint"
			),
			values![&self.library, sha256, hint],
		)?;
		Ok(())
	}

	fn hint(&self, tx: &mut Tx<'_>, table: &str, sha256: &str) -> crate::Result<Option<Json>> {
		tx.first(
			&format!("SELECT hint FROM {table} WHERE library = ?1 AND sha256 = ?2"),
			values![&self.library, sha256],
		)?
		.map(|row| Ok(serde_json::from_str(&row.text(0)?)?))
		.transpose()
	}

	/// Drops the hints whose value at `pointer` is `name`.
	fn forget_hints(
		&self,
		tx: &mut Tx<'_>,
		table: &str,
		pointer: &str,
		name: &str,
	) -> crate::Result<()> {
		let rows = tx.query(
			&format!("SELECT sha256, hint FROM {table} WHERE library = ?1"),
			values![&self.library],
		)?;
		for row in rows {
			let hint: Json = serde_json::from_str(&row.text(1)?)?;
			if hint.pointer(pointer).and_then(Json::as_str) == Some(name) {
				tx.execute(
					&format!("DELETE FROM {table} WHERE library = ?1 AND sha256 = ?2"),
					values![&self.library, row.text(0)?],
				)?;
			}
		}
		Ok(())
	}

	pub fn mail_set_error(&self, id: i64, error: &str) -> crate::Result<()> {
		self.store.write(|tx| {
			tx.execute(
				"UPDATE mail_processed SET error = ?3 WHERE library = ?1 AND id = ?2",
				values![&self.library, id, error],
			)
		})?;
		Ok(())
	}

	/// The newest handled mails, of one account or all.
	pub fn mail_processed(
		&self,
		account: Option<&str>,
		limit: usize,
	) -> crate::Result<Vec<ProcessedMail>> {
		self.store
			.read(|tx| {
				tx.query(
					&format!(
						"SELECT {MAIL_COLUMNS} FROM mail_processed
						 WHERE library = ?1 AND (?2 IS NULL OR account = ?2)
						 ORDER BY processed_at DESC, id DESC LIMIT ?3"
					),
					values![&self.library, account, limit as i64],
				)
			})?
			.iter()
			.map(mail)
			.collect()
	}

	/// How many mails of an account ended in each status.
	pub fn mail_counts(&self, account: &str) -> crate::Result<Vec<(MailStatus, u64)>> {
		self.counts("mail_processed", "account", account)?
			.iter()
			.map(|row| Ok((MailStatus::parse(&row.text(0)?), row.int(1)?.unsigned_abs())))
			.collect()
	}

	fn counts(&self, table: &str, column: &str, name: &str) -> crate::Result<Vec<Row>> {
		self.store.read(|tx| {
			tx.query(
				&format!(
					"SELECT status, COUNT(*) FROM {table} WHERE library = ?1 AND {column} = ?2
					 GROUP BY status"
				),
				values![&self.library, name],
			)
		})
	}

	pub fn mail_item(&self, id: i64) -> crate::Result<Option<ProcessedMail>> {
		self.store
			.read(|tx| {
				tx.first(
					&format!(
						"SELECT {MAIL_COLUMNS} FROM mail_processed WHERE library = ?1 AND id = ?2"
					),
					values![&self.library, id],
				)
			})?
			.map(|row| mail(&row))
			.transpose()
	}

	/// Whether any mail of the account was handled.
	pub fn mail_known(&self, account: &str) -> crate::Result<bool> {
		Ok(!self.mail_processed(Some(account), 1)?.is_empty())
	}

	/// Forgets every handled mail of an account and the provenance of its files still waiting
	/// in the inbox.
	pub fn mail_forget_all(&self, account: &str) -> crate::Result<()> {
		self.store.write(|tx| {
			tx.execute(
				"DELETE FROM mail_processed WHERE library = ?1 AND account = ?2",
				values![&self.library, account],
			)?;
			self.forget_hints(tx, "mail_files", "/mail/account", account)
		})
	}

	/// The mails of this folder at this UIDVALIDITY that failed or were asked for again.
	pub fn mail_failed(
		&self,
		account: &str,
		folder: &str,
		uidvalidity: u32,
	) -> crate::Result<Vec<u32>> {
		self.store
			.read(|tx| {
				tx.query(
					"SELECT uid FROM mail_processed WHERE library = ?1 AND account = ?2
					 AND folder = ?3 AND uidvalidity = ?4 AND status = 'failed' ORDER BY uid",
					values![&self.library, account, folder, uidvalidity],
				)
			})?
			.iter()
			.map(|row| row.u32(0))
			.collect()
	}

	/// The failed mails of an account, those that wait to be fetched again among them.
	pub fn mail_open(&self, account: &str) -> crate::Result<Vec<MailKey>> {
		self.store
			.read(|tx| {
				tx.query(
					"SELECT folder, uidvalidity, uid FROM mail_processed WHERE library = ?1
					 AND account = ?2 AND status = 'failed'",
					values![&self.library, account],
				)
			})?
			.iter()
			.map(|row| Ok((row.text(0)?, row.u32(1)?, row.u32(2)?)))
			.collect()
	}

	/// The failed mails of an account whose next try is not due at `now`.
	pub fn mail_resting(
		&self,
		account: &str,
		now: OffsetDateTime,
	) -> crate::Result<HashSet<MailKey>> {
		self.store
			.read(|tx| {
				tx.query(
					"SELECT folder, uidvalidity, uid FROM mail_processed WHERE library = ?1
					 AND account = ?2 AND status = 'failed' AND retry_at > ?3",
					values![&self.library, account, now.unix_timestamp()],
				)
			})?
			.iter()
			.map(|row| Ok((row.text(0)?, row.u32(1)?, row.u32(2)?)))
			.collect()
	}

	/// Ends a run in which every rule of the account did its search. Of the mails that were
	/// `open` when it began, those it `skipped` are skipped ones now, and so are those that
	/// still wait because no rule found them. The latter are held back from no rule.
	pub fn mail_settle(
		&self,
		account: &str,
		open: &[MailKey],
		skipped: &[MailKey],
	) -> crate::Result<()> {
		if open.is_empty() {
			return Ok(());
		}
		self.store.write(|tx| {
			for mail in open {
				let (folder, uidvalidity, uid) = mail;
				let key = values![&self.library, account, folder, *uidvalidity, *uid];
				if skipped.contains(mail) {
					tx.execute(
						"UPDATE mail_processed SET status = 'skipped', error = NULL, retry_at = NULL,
						 failures = 0,
						 skipped_by = COALESCE(skipped_by, '')
						 WHERE library = ?1 AND account = ?2 AND folder = ?3 AND uidvalidity = ?4
						 AND uid = ?5 AND status = 'failed'",
						key,
					)?;
				} else {
					let mut values = key;
					values.extend(values![WAITS, GONE]);
					tx.execute(
						"UPDATE mail_processed SET status = 'skipped', error = NULL, retry_at = NULL,
						 failures = 0, detail = ?7,
						 skipped_by = COALESCE(skipped_by, '')
						 WHERE library = ?1 AND account = ?2 AND folder = ?3 AND uidvalidity = ?4
						 AND uid = ?5 AND status = 'failed' AND error = ?6",
						values,
					)?;
				}
			}
			Ok(())
		})
	}

	/// Marks a mail that was not taken as one to look at again, and forgets one that was.
	/// Returns the row as it was.
	pub fn mail_retry(&self, id: i64) -> crate::Result<Option<ProcessedMail>> {
		let Some(before) = self.mail_item(id)? else {
			return Ok(None);
		};
		if before.status == MailStatus::Ingested {
			return self.mail_forget(id);
		}
		self.store.write(|tx| {
			tx.execute(
				"UPDATE mail_processed SET status = 'failed', skipped_by = NULL, detail = NULL,
				 failures = 0, retry_at = NULL, error = ?3 WHERE library = ?1 AND id = ?2",
				values![&self.library, id, WAITS],
			)
		})?;
		Ok(Some(before))
	}

	/// Forgets a handled mail so the next sync takes it again. Returns the row.
	pub fn mail_forget(&self, id: i64) -> crate::Result<Option<ProcessedMail>> {
		self.store
			.write(|tx| {
				tx.first(
					&format!(
						"DELETE FROM mail_processed WHERE library = ?1 AND id = ?2
						 RETURNING {MAIL_COLUMNS}"
					),
					values![&self.library, id],
				)
			})?
			.map(|row| mail(&row))
			.transpose()
	}

	/// The provenance of an inbox file that came from a mail.
	pub fn mail_hint(&self, sha256: &str) -> crate::Result<Option<MailHint>> {
		let hint = self
			.store
			.read(|tx| self.hint(tx, "mail_files", sha256))?
			.filter(|hint| !hint["mail"].is_null());
		Ok(hint.map(serde_json::from_value).transpose()?)
	}

	/// Records who put a file with this content in the inbox, next to its mail provenance.
	pub fn set_uploader(&self, sha256: &str, user: &str) -> crate::Result<()> {
		self.store.write(|tx| self.put_uploader(tx, sha256, user))
	}

	fn put_uploader(&self, tx: &mut Tx<'_>, sha256: &str, user: &str) -> crate::Result<()> {
		let mut hint = match self.hint(tx, "mail_files", sha256)? {
			Some(Json::Object(hint)) => hint,
			_ => Map::new(),
		};
		hint.insert("uploader".into(), json!(user));
		self.set_hint(tx, "mail_files", sha256, &serde_json::to_string(&hint)?)
	}

	/// Forgets where a file with this content came from and who put it in the inbox.
	pub fn forget_file(&self, sha256: &str) -> crate::Result<()> {
		self.store.write(|tx| {
			for table in ["mail_files", "connector_files"] {
				tx.execute(
					&format!("DELETE FROM {table} WHERE library = ?1 AND sha256 = ?2"),
					values![&self.library, sha256],
				)?;
			}
			Ok(())
		})
	}

	/// Who put a file with this content in the inbox, when known.
	pub fn uploader(&self, sha256: &str) -> crate::Result<Option<String>> {
		let hint = self.store.read(|tx| self.hint(tx, "mail_files", sha256))?;
		Ok(hint.and_then(|hint| Some(hint["uploader"].as_str()?.to_owned())))
	}

	/// The remote ids of a connector that need no fetch: every one recorded, except the failed.
	pub fn connector_handled(&self, connector: &str) -> crate::Result<HashSet<String>> {
		self.store
			.read(|tx| {
				tx.query(
					"SELECT remote_id FROM connector_items
					 WHERE library = ?1 AND connector = ?2 AND status != 'failed'",
					values![&self.library, connector],
				)
			})?
			.iter()
			.map(|row| row.text(0))
			.collect()
	}

	/// Records a handled remote document that put nothing in the inbox. Returns the row id.
	pub fn connector_record(
		&self,
		record: &ConnectorItemRecord,
		hint: Option<&ConnectorHint>,
	) -> crate::Result<i64> {
		self.connector_deliver(record, hint, None)
	}

	/// Records a handled remote document and, when it puts a file in the inbox, the provenance
	/// and the owner of that file keyed by its sha256: all of it or nothing. Returns the row id.
	pub fn connector_deliver(
		&self,
		record: &ConnectorItemRecord,
		hint: Option<&ConnectorHint>,
		owner: Option<&str>,
	) -> crate::Result<i64> {
		self.store.write(|tx| {
			tx.execute(
				"DELETE FROM connector_items
				 WHERE library = ?1 AND connector = ?2 AND remote_id = ?3",
				values![&self.library, &record.connector, &record.remote_id],
			)?;
			let row = tx.first(
				"INSERT INTO connector_items (library, connector, remote_id, sha256, title, date,
				 status, detail, error, fetched_at)
				 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10) RETURNING id",
				values![
					&self.library,
					&record.connector,
					&record.remote_id,
					&record.sha256,
					&record.title,
					&record.date,
					record.status.as_str(),
					&record.detail,
					&record.error,
					now()
				],
			)?;
			if let (Some(sha256), Some(hint)) = (&record.sha256, hint) {
				self.set_hint(tx, "connector_files", sha256, &serde_json::to_string(hint)?)?;
				if let Some(owner) = owner {
					self.put_uploader(tx, sha256, owner)?;
				}
			}
			inserted(row)
		})
	}

	/// The newest handled remote documents, of one connector or all.
	pub fn connector_items(
		&self,
		connector: Option<&str>,
		limit: usize,
	) -> crate::Result<Vec<ConnectorItem>> {
		self.store
			.read(|tx| {
				tx.query(
					&format!(
						"SELECT {ITEM_COLUMNS} FROM connector_items
						 WHERE library = ?1 AND (?2 IS NULL OR connector = ?2)
						 ORDER BY fetched_at DESC, id DESC LIMIT ?3"
					),
					values![&self.library, connector, limit as i64],
				)
			})?
			.iter()
			.map(item)
			.collect()
	}

	/// How many remote documents of a connector ended in each status.
	pub fn connector_counts(
		&self,
		connector: &str,
	) -> crate::Result<Vec<(ConnectorItemStatus, u64)>> {
		self.counts("connector_items", "connector", connector)?
			.iter()
			.map(|row| {
				Ok((
					ConnectorItemStatus::parse(&row.text(0)?),
					row.int(1)?.unsigned_abs(),
				))
			})
			.collect()
	}

	/// Forgets every remote document a connector handled and where its files waiting in the
	/// inbox came from.
	pub fn connector_forget_all(&self, connector: &str) -> crate::Result<()> {
		self.store.write(|tx| {
			tx.execute(
				"DELETE FROM connector_items WHERE library = ?1 AND connector = ?2",
				values![&self.library, connector],
			)?;
			self.forget_hints(tx, "connector_files", "/connector/name", connector)
		})
	}

	pub fn connector_item(&self, id: i64) -> crate::Result<Option<ConnectorItem>> {
		self.store
			.read(|tx| {
				tx.first(
					&format!(
						"SELECT {ITEM_COLUMNS} FROM connector_items WHERE library = ?1 AND id = ?2"
					),
					values![&self.library, id],
				)
			})?
			.map(|row| item(&row))
			.transpose()
	}

	/// Forgets a handled remote document so the next run fetches it again. Returns the row.
	pub fn connector_forget(&self, id: i64) -> crate::Result<Option<ConnectorItem>> {
		self.store
			.write(|tx| {
				tx.first(
					&format!(
						"DELETE FROM connector_items WHERE library = ?1 AND id = ?2
						 RETURNING {ITEM_COLUMNS}"
					),
					values![&self.library, id],
				)
			})?
			.map(|row| item(&row))
			.transpose()
	}

	/// The provenance of an inbox file that a connector fetched.
	pub fn connector_hint(&self, sha256: &str) -> crate::Result<Option<ConnectorHint>> {
		let hint = self
			.store
			.read(|tx| self.hint(tx, "connector_files", sha256))?;
		Ok(hint.map(serde_json::from_value).transpose()?)
	}
}

/// Whether the row (status, skipped_by) keeps its mail from a rule that takes `takes`. Rows from
/// before the rules were kept name none and hold a skipped mail back from all.
fn held(row: &Row, takes: &str) -> crate::Result<bool> {
	let skipped = |rules: String| rules.lines().any(|rule| rule == takes);
	Ok(match MailStatus::parse(&row.text(1)?) {
		MailStatus::Ingested => true,
		MailStatus::Skipped => row.opt_text(2)?.is_none_or(skipped),
		MailStatus::Failed => row.opt_text(2)?.is_some_and(skipped),
	})
}

/// The rules to keep with a mail, one per line: the one that looked at it now and, when that
/// one did not take it, those that skipped it `before` (status, skipped_by).
fn skipped_by(before: Option<&Row>, record: &MailRecord) -> crate::Result<Option<String>> {
	if record.status == MailStatus::Ingested {
		return Ok(None);
	}
	let mut rules = match before {
		Some(row) => row.opt_text(1)?.unwrap_or_default(),
		None => String::new(),
	};
	if record.status == MailStatus::Skipped && !rules.lines().any(|rule| rule == record.takes) {
		if !rules.is_empty() {
			rules.push('\n');
		}
		rules.push_str(&record.takes);
	}
	Ok(Some(rules))
}

/// How often a mail failed by now and when it is tried again, given its row `before` (failures
/// at 3, retry_at at 4). Two rules that fail in one run count once.
fn next_try(
	before: Option<&Row>,
	status: MailStatus,
	record: &MailRecord,
) -> crate::Result<(i64, Option<i64>)> {
	if status != MailStatus::Failed {
		return Ok((0, None));
	}
	let (failures, retry_at) = match before {
		Some(row) => (row.int(3)?, row.opt_int(4)?),
		None => (0, None),
	};
	let at = record.at.unix_timestamp();
	if record.status != MailStatus::Failed || retry_at.is_some_and(|due| due > at) {
		return Ok((failures, retry_at));
	}
	let step = usize::try_from(failures).unwrap_or(usize::MAX);
	let wait = MAIL_WAITS[step.min(MAIL_WAITS.len() - 1)];
	Ok((failures + 1, Some(at + wait)))
}

fn inserted(row: Option<Row>) -> crate::Result<i64> {
	row.ok_or_else(|| Error::Database("an insert returned no id".into()))?
		.int(0)
}

#[cfg(test)]
mod tests {
	use super::*;

	fn mail(uid: u32, message_id: &str, status: MailStatus) -> MailRecord {
		MailRecord {
			account: "home".into(),
			folder: "INBOX".into(),
			uidvalidity: 7,
			uid,
			message_id: Some(message_id.into()),
			sender: Some("billing@example.com".into()),
			subject: Some("Invoice".into()),
			received: None,
			status,
			files: 1,
			detail: None,
			error: None,
			takes: "pdf".into(),
			at: OffsetDateTime::UNIX_EPOCH,
		}
	}

	#[test]
	fn a_mail_that_keeps_failing_is_tried_less_and_less() {
		let dir = tempfile::tempdir().unwrap();
		let state = crate::store::testing::store(dir.path()).library("sam");
		let key: MailKey = ("INBOX".into(), 7, 1);
		let mut at = at(1_800_000_000);
		let record = |status, at| {
			let record = MailRecord {
				at,
				..mail(1, "a@example.com", status)
			};
			state.mail_record(&record, &[]).unwrap();
		};
		let resting = |at| state.mail_resting("home", at).unwrap().contains(&key);
		let minute = time::Duration::MINUTE;
		for minutes in [10, 60, 360, 1440, 1440] {
			record(MailStatus::Failed, at);
			record(MailStatus::Failed, at);
			record(MailStatus::Skipped, at);
			let due = at + minute * minutes;
			assert!(resting(due - minute) && !resting(due), "{minutes} minutes");
			let shown = &state.mail_processed(None, 1).unwrap()[0];
			assert_eq!(shown.retry_at, Some(due));
			at = due;
		}
		record(MailStatus::Failed, at);
		let id = state.mail_processed(None, 1).unwrap()[0].id;
		state.mail_retry(id).unwrap();
		assert!(!resting(at), "asked for: at once");
		record(MailStatus::Failed, at);
		assert!(!resting(at + minute * 10), "and it starts over");
		record(MailStatus::Ingested, at);
		assert_eq!(state.mail_processed(None, 1).unwrap()[0].retry_at, None);
	}

	#[test]
	fn a_mail_is_held_back_only_by_what_became_of_it() {
		let dir = tempfile::tempdir().unwrap();
		let state = crate::store::testing::store(dir.path()).library("sam");
		let held = |takes: &str| {
			let held = state.mail_handled("home", "INBOX", 7, takes, &[1]).unwrap();
			!held.is_empty()
		};
		let record = |takes: &str, status| {
			let record = MailRecord {
				takes: takes.into(),
				..mail(1, "a@example.com", status)
			};
			state.mail_record(&record, &[]).unwrap();
		};
		record("pdf", MailStatus::Failed);
		assert!(!held("pdf"));
		record("pdf", MailStatus::Skipped);
		assert!(held("pdf") && !held("eml"));
		record("eml", MailStatus::Failed);
		assert!(held("pdf") && !held("eml"), "a failure is not a skip");
		record("txt", MailStatus::Skipped);
		assert_eq!(state.mail_failed("home", "INBOX", 7).unwrap(), [1]);
		assert!(
			!held("eml"),
			"still to be tried again by the rule it failed for"
		);
		record("eml", MailStatus::Skipped);
		assert!(held("pdf") && held("eml") && !held("both"));
		let this: MailKey = ("INBOX".into(), 7, 1);
		state
			.mail_settle("home", &[], std::slice::from_ref(&this))
			.unwrap();
		assert_eq!(
			state.mail_open("home").unwrap(),
			std::slice::from_ref(&this),
			"failed later"
		);
		state
			.mail_settle(
				"home",
				std::slice::from_ref(&this),
				std::slice::from_ref(&this),
			)
			.unwrap();
		assert!(state.mail_failed("home", "INBOX", 7).unwrap().is_empty());
		assert!(held("pdf") && held("eml") && !held("both"));
		record("both", MailStatus::Ingested);
		assert!(held("pdf") && held("eml") && held("other"));

		record("pdf", MailStatus::Skipped);
		state
			.store
			.write(|tx| tx.execute("UPDATE mail_processed SET skipped_by = NULL", vec![]))
			.unwrap();
		assert!(held("pdf") && held("eml"), "a row of an earlier violet");

		assert!(state.mail_failed("home", "INBOX", 7).unwrap().is_empty());
		let id = state.mail_processed(None, 1).unwrap()[0].id;
		assert_eq!(
			state.mail_retry(id).unwrap().unwrap().status,
			MailStatus::Skipped
		);
		assert!(!held("pdf"), "asked for again");
		assert_eq!(state.mail_failed("home", "INBOX", 7).unwrap(), [1]);
		assert!(state.mail_failed("home", "INBOX", 8).unwrap().is_empty());
		state.mail_settle("home", &[], &[]).unwrap();
		assert_eq!(state.mail_failed("home", "INBOX", 7).unwrap(), [1]);
		let open = state.mail_open("home").unwrap();
		assert_eq!(open, [this]);
		state.mail_settle("home", &open, &[]).unwrap();
		assert!(!held("pdf"), "a rule that finds it later may take it");
		let settled = state.mail_item(id).unwrap().unwrap();
		assert_eq!(
			(settled.status, settled.error, settled.detail.as_deref()),
			(MailStatus::Skipped, None, Some(GONE))
		);
		record("pdf", MailStatus::Ingested);
		let id = state.mail_processed(None, 1).unwrap()[0].id;
		state.mail_retry(id).unwrap();
		assert!(
			!state.mail_known("home").unwrap(),
			"a taken one is forgotten"
		);
	}

	#[test]
	fn mail_tables_dedupe() {
		let dir = tempfile::tempdir().unwrap();
		let state = crate::store::testing::store(dir.path()).library("sam");
		let hint = MailHint {
			mail: crate::MailSource {
				account: "home".into(),
				folder: "INBOX".into(),
				uidvalidity: 7,
				uid: 3,
				message_id: Some("a@example.com".into()),
				from: None,
				subject: None,
				date: None,
			},
			area: Some("Tax".into()),
			tags: vec!["mail".into()],
		};
		let first = state
			.mail_record(
				&mail(3, "a@example.com", MailStatus::Ingested),
				&[("abc".into(), hint.clone())],
			)
			.unwrap();
		state
			.mail_record(&mail(4, "b@example.com", MailStatus::Skipped), &[])
			.unwrap();
		state.mail_set_error(first, "store refused").unwrap();

		let handled = state
			.mail_handled("home", "INBOX", 7, "pdf", &[2, 3, 4])
			.unwrap();
		assert_eq!(handled, HashSet::from([3, 4]));
		assert!(
			state
				.mail_handled("home", "INBOX", 8, "pdf", &[3])
				.unwrap()
				.is_empty()
		);
		assert!(
			state
				.mail_handled("home", "Archive", 7, "pdf", &[3])
				.unwrap()
				.is_empty()
		);
		let handled = |state: &LibraryState, message_id: &str, accounts: &[&str]| {
			let accounts: Vec<String> = accounts.iter().map(ToString::to_string).collect();
			state.mail_message_taken(message_id, &accounts).unwrap()
		};
		assert!(handled(&state, "a@example.com", &["work", "home"]));
		assert!(!handled(&state, "a@example.com", &["work"]));
		assert!(!handled(&state, "a@example.com", &[]));
		assert!(!handled(&state, "c@example.com", &["home"]));
		assert!(state.mail_known("home").unwrap() && !state.mail_known("work").unwrap());
		assert_eq!(state.mail_item(first).unwrap().unwrap().uid, 3);
		assert_eq!(state.mail_hint("abc").unwrap(), Some(hint.clone()));
		assert_eq!(state.mail_hint("def").unwrap(), None);

		let rows = state.mail_processed(Some("home"), 10).unwrap();
		assert_eq!(rows.len(), 2);
		let row = rows.iter().find(|row| row.id == first).unwrap();
		assert_eq!(row.error.as_deref(), Some("store refused"));
		assert_eq!(row.status, MailStatus::Ingested);
		assert!(state.mail_processed(Some("work"), 10).unwrap().is_empty());
		let mut counts = state.mail_counts("home").unwrap();
		counts.sort_by_key(|(status, _)| status.as_str());
		assert_eq!(
			counts,
			[(MailStatus::Ingested, 1), (MailStatus::Skipped, 1)]
		);

		assert_eq!(state.mail_forget(first).unwrap().unwrap().uid, 3);
		assert!(state.mail_forget(first).unwrap().is_none());
		assert!(!handled(&state, "a@example.com", &["home"]));
		assert_eq!(
			state
				.mail_handled("home", "INBOX", 7, "pdf", &[3, 4])
				.unwrap(),
			HashSet::from([4])
		);

		state
			.mail_record(
				&mail(5, "d@example.com", MailStatus::Ingested),
				&[("def".into(), hint)],
			)
			.unwrap();
		state.mail_forget_all("work").unwrap();
		assert!(state.mail_known("home").unwrap());
		state.mail_forget_all("home").unwrap();
		assert!(!state.mail_known("home").unwrap());
		assert_eq!(state.mail_hint("def").unwrap(), None);
	}

	#[test]
	fn connector_tables_dedupe() {
		let dir = tempfile::tempdir().unwrap();
		let state = crate::store::testing::store(dir.path()).library("sam");
		let hint = ConnectorHint {
			connector: crate::ConnectorSource {
				name: "pay".into(),
				kind: "payroll".into(),
				remote_id: "2026-10".into(),
				title: Some("October".into()),
				date: Some("2026-10-25".into()),
			},
			area: Some("Work".into()),
			tags: vec!["payroll".into()],
		};
		let item = |remote_id: &str, sha256: Option<&str>, status| ConnectorItemRecord {
			connector: "pay".into(),
			remote_id: remote_id.into(),
			sha256: sha256.map(Into::into),
			title: Some("October".into()),
			date: None,
			status,
			detail: None,
			error: (status == ConnectorItemStatus::Failed).then(|| "timed out".into()),
		};
		let first = state
			.connector_record(
				&item("2026-10", Some("abc"), ConnectorItemStatus::Ingested),
				Some(&hint),
			)
			.unwrap();
		state
			.connector_record(&item("2026-11", None, ConnectorItemStatus::Failed), None)
			.unwrap();
		state
			.connector_record(&item("2026-11", None, ConnectorItemStatus::Failed), None)
			.unwrap();

		assert_eq!(
			state.connector_handled("pay").unwrap(),
			HashSet::from(["2026-10".to_string()])
		);
		assert!(state.connector_handled("bank").unwrap().is_empty());
		assert_eq!(state.connector_hint("abc").unwrap(), Some(hint));
		assert_eq!(state.connector_hint("def").unwrap(), None);
		let rows = state.connector_items(Some("pay"), 10).unwrap();
		assert_eq!(rows.len(), 2);
		assert!(state.connector_items(Some("bank"), 10).unwrap().is_empty());
		let mut counts = state.connector_counts("pay").unwrap();
		counts.sort_by_key(|(status, _)| status.as_str());
		assert_eq!(
			counts,
			[
				(ConnectorItemStatus::Failed, 1),
				(ConnectorItemStatus::Ingested, 1)
			]
		);
		assert_eq!(
			state.connector_forget(first).unwrap().unwrap().remote_id,
			"2026-10"
		);
		assert!(state.connector_forget(first).unwrap().is_none());
		assert!(state.connector_handled("pay").unwrap().is_empty());
	}

	#[test]
	fn the_uploader_sits_next_to_the_mail_provenance() {
		let dir = tempfile::tempdir().unwrap();
		let state = crate::store::testing::store(dir.path()).library("sam");
		assert_eq!(state.uploader("aa").unwrap(), None);
		state.set_uploader("aa", "sam").unwrap();
		assert_eq!(state.uploader("aa").unwrap().as_deref(), Some("sam"));
		assert_eq!(state.mail_hint("aa").unwrap(), None);
		state.set_uploader("aa", "alex").unwrap();
		assert_eq!(state.uploader("aa").unwrap().as_deref(), Some("alex"));
	}
}
