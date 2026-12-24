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
	received, status, files, detail, error, processed_at";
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

	/// Of `uids`, the ones already handled in this folder at this UIDVALIDITY.
	pub fn mail_handled(
		&self,
		account: &str,
		folder: &str,
		uidvalidity: u32,
		uids: &[u32],
	) -> crate::Result<HashSet<u32>> {
		let known: HashSet<u32> = self
			.store
			.read(|tx| {
				tx.query(
					"SELECT uid FROM mail_processed WHERE library = ?1 AND account = ?2
					 AND folder = ?3 AND uidvalidity = ?4",
					values![&self.library, account, folder, uidvalidity],
				)
			})?
			.iter()
			.map(|row| row.u32(0))
			.collect::<Result<_, _>>()?;
		Ok(uids
			.iter()
			.copied()
			.filter(|uid| known.contains(uid))
			.collect())
	}

	/// Whether a mail with this Message-ID was handled, in any folder of any of `accounts`.
	pub fn mail_message_handled(
		&self,
		message_id: &str,
		accounts: &[String],
	) -> crate::Result<bool> {
		let handled = self.store.read(|tx| {
			tx.query(
				"SELECT DISTINCT account FROM mail_processed WHERE library = ?1 AND message_id = ?2",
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

	/// Records a handled mail that put nothing in the inbox. Returns the row id.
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
			tx.execute(
				"DELETE FROM mail_processed WHERE library = ?1 AND account = ?2 AND folder = ?3
				 AND uidvalidity = ?4 AND uid = ?5",
				values![
					&self.library,
					&record.account,
					&record.folder,
					record.uidvalidity,
					record.uid
				],
			)?;
			let row = tx.first(
				"INSERT INTO mail_processed (library, account, folder, uidvalidity, uid,
				 message_id, sender, subject, received, status, files, detail, error, processed_at)
				 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, ?12, ?13, ?14) RETURNING id",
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
					record.status.as_str(),
					record.files,
					&record.detail,
					&record.error,
					now()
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
		}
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

		let handled = state.mail_handled("home", "INBOX", 7, &[2, 3, 4]).unwrap();
		assert_eq!(handled, HashSet::from([3, 4]));
		assert!(
			state
				.mail_handled("home", "INBOX", 8, &[3])
				.unwrap()
				.is_empty()
		);
		assert!(
			state
				.mail_handled("home", "Archive", 7, &[3])
				.unwrap()
				.is_empty()
		);
		let handled = |state: &LibraryState, message_id: &str, accounts: &[&str]| {
			let accounts: Vec<String> = accounts.iter().map(ToString::to_string).collect();
			state.mail_message_handled(message_id, &accounts).unwrap()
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
			state.mail_handled("home", "INBOX", 7, &[3, 4]).unwrap(),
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
