//! What a reindex cannot rebuild: sign-in sessions, connectors with what they sign in with, the
//! job queue and which mails and remote documents were fetched. In Postgres when a database is
//! named, else in one SQLite file at the root. Every row of a library carries its name, and
//! every query of a [`LibraryState`] is limited to it.

use std::path::Path;
use std::sync::mpsc::sync_channel;
use std::sync::{Arc, Mutex, PoisonError};
use std::time::Duration;

use rusqlite::TransactionBehavior;
use sqlx::postgres::{PgPool, PgPoolOptions, PgRow};
use sqlx::{AssertSqlSafe, Column, Executor, Row as _, TypeInfo};
use tokio::runtime::RuntimeFlavor;

use crate::Error;

pub const STATE_FILE: &str = ".state.sqlite";

/// `{id}` is the type of a key the database counts up.
const MIGRATIONS: &[&str] = &[
	"
	CREATE TABLE sessions (
		hash TEXT PRIMARY KEY,
		account TEXT NOT NULL,
		credential TEXT NOT NULL,
		csrf TEXT NOT NULL,
		created BIGINT NOT NULL,
		last_seen BIGINT NOT NULL,
		expires BIGINT NOT NULL,
		label TEXT NOT NULL,
		signed_in BIGINT NOT NULL
	);
	CREATE INDEX sessions_account ON sessions (lower(account));
	CREATE TABLE connectors (
		id {id},
		library TEXT NOT NULL,
		name TEXT NOT NULL,
		removed BIGINT NOT NULL DEFAULT 0,
		kind TEXT,
		owner TEXT,
		username TEXT,
		password TEXT,
		schedule TEXT,
		utc_offset TEXT,
		area TEXT,
		tags TEXT,
		options TEXT,
		state TEXT,
		last_run BIGINT,
		last_success BIGINT,
		last_error TEXT,
		last_report TEXT,
		needs_login BIGINT NOT NULL DEFAULT 0,
		UNIQUE (library, name)
	);
	CREATE TABLE jobs (
		id {id},
		library TEXT NOT NULL,
		kind TEXT NOT NULL,
		key TEXT NOT NULL,
		payload TEXT NOT NULL,
		state TEXT NOT NULL,
		attempts BIGINT NOT NULL DEFAULT 0,
		crashes BIGINT NOT NULL DEFAULT 0,
		error TEXT,
		updated_at BIGINT NOT NULL,
		UNIQUE (library, kind, key)
	);
	CREATE INDEX jobs_state ON jobs (library, state, id);
	CREATE TABLE mail_processed (
		id {id},
		library TEXT NOT NULL,
		account TEXT NOT NULL,
		folder TEXT NOT NULL,
		uidvalidity BIGINT NOT NULL,
		uid BIGINT NOT NULL,
		message_id TEXT,
		sender TEXT,
		subject TEXT,
		received TEXT,
		status TEXT NOT NULL,
		files BIGINT NOT NULL,
		detail TEXT,
		error TEXT,
		processed_at BIGINT NOT NULL,
		UNIQUE (library, account, folder, uidvalidity, uid)
	);
	CREATE TABLE mail_files (
		library TEXT NOT NULL,
		sha256 TEXT NOT NULL,
		hint TEXT NOT NULL,
		PRIMARY KEY (library, sha256)
	);
	CREATE TABLE connector_items (
		id {id},
		library TEXT NOT NULL,
		connector TEXT NOT NULL,
		remote_id TEXT NOT NULL,
		sha256 TEXT,
		title TEXT,
		date TEXT,
		status TEXT NOT NULL,
		detail TEXT,
		error TEXT,
		fetched_at BIGINT NOT NULL,
		UNIQUE (library, connector, remote_id)
	);
	CREATE TABLE connector_files (
		library TEXT NOT NULL,
		sha256 TEXT NOT NULL,
		hint TEXT NOT NULL,
		PRIMARY KEY (library, sha256)
	);
	CREATE TABLE imports (
		source TEXT PRIMARY KEY,
		counts TEXT NOT NULL,
		at BIGINT NOT NULL
	);
",
	"
	ALTER TABLE mail_processed ADD COLUMN skipped_by TEXT;
	ALTER TABLE mail_processed ADD COLUMN failures BIGINT NOT NULL DEFAULT 0;
	ALTER TABLE mail_processed ADD COLUMN retry_at BIGINT;
	ALTER TABLE jobs ADD COLUMN retries BIGINT NOT NULL DEFAULT 0;
	ALTER TABLE jobs ADD COLUMN retry_at BIGINT;
",
	"
	CREATE TABLE filings (
		library TEXT NOT NULL,
		number TEXT NOT NULL,
		state TEXT NOT NULL,
		digest TEXT NOT NULL,
		documents BIGINT NOT NULL,
		pages BIGINT NOT NULL,
		at BIGINT NOT NULL,
		PRIMARY KEY (library, number)
	);
",
];

/// Any two servers on one database take the same lock before they look at the schema.
const SCHEMA_LOCK: i64 = 0x76_69_6f_6c_65_74;
const CONNECTIONS: u32 = 4;
const TIMEOUT: Duration = Duration::from_secs(5);
/// For one statement: a host that vanished never closes its connection.
const ANSWER: Duration = Duration::from_secs(20);
/// How often the first connection is tried, as both may start at the same time.
const FIRST_TRIES: u32 = 12;

/// A value of a statement or a row. The type stays known for a null, which Postgres asks for.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Value {
	Int(Option<i64>),
	Text(Option<String>),
}

macro_rules! value {
	($($from:ty => $kind:ident($given:ident) $make:expr;)*) => {$(
		impl From<$from> for Value {
			fn from($given: $from) -> Self {
				Self::$kind($make)
			}
		}
	)*};
}
value! {
	i64 => Int(v) Some(v);
	u32 => Int(v) Some(v.into());
	bool => Int(v) Some(v.into());
	Option<i64> => Int(v) v;
	&str => Text(v) Some(v.to_owned());
	&String => Text(v) Some(v.clone());
	String => Text(v) Some(v);
	Option<&str> => Text(v) v.map(str::to_owned);
	&Option<String> => Text(v) v.clone();
	Option<String> => Text(v) v;
}

macro_rules! values {
	($($value:expr),* $(,)?) => { vec![$($crate::store::Value::from($value)),*] };
}
pub(crate) use values;

pub(crate) struct Row(Vec<Value>);

impl Row {
	pub fn opt_int(&self, column: usize) -> crate::Result<Option<i64>> {
		match self.0.get(column) {
			Some(Value::Int(value)) => Ok(*value),
			// SQLite gives a null no type.
			Some(Value::Text(None)) => Ok(None),
			_ => Err(Error::Corrupt(format!("column {column} is not a number"))),
		}
	}

	pub fn int(&self, column: usize) -> crate::Result<i64> {
		self.opt_int(column)?
			.ok_or_else(|| Error::Corrupt(format!("column {column} is null")))
	}

	pub fn u32(&self, column: usize) -> crate::Result<u32> {
		u32::try_from(self.int(column)?)
			.map_err(|_| Error::Corrupt(format!("column {column} is out of range")))
	}

	pub fn opt_text(&self, column: usize) -> crate::Result<Option<String>> {
		match self.0.get(column) {
			Some(Value::Text(value)) => Ok(value.clone()),
			_ => Err(Error::Corrupt(format!("column {column} is not text"))),
		}
	}

	pub fn text(&self, column: usize) -> crate::Result<String> {
		self.opt_text(column)?
			.ok_or_else(|| Error::Corrupt(format!("column {column} is null")))
	}

	pub(crate) fn sqlite(row: &rusqlite::Row<'_>, columns: usize) -> rusqlite::Result<Self> {
		use rusqlite::types::ValueRef;
		(0..columns)
			.map(|column| {
				Ok(match row.get_ref(column)? {
					ValueRef::Null => Value::Text(None),
					ValueRef::Integer(value) => Value::Int(Some(value)),
					_ => Value::Text(Some(row.get(column)?)),
				})
			})
			.collect::<rusqlite::Result<_>>()
			.map(Self)
	}

	fn postgres(row: &PgRow) -> Result<Self, sqlx::Error> {
		row.columns()
			.iter()
			.map(|column| match column.type_info().name() {
				"INT8" => row.try_get(column.ordinal()).map(Value::Int),
				_ => row.try_get(column.ordinal()).map(Value::Text),
			})
			.collect::<Result<_, _>>()
			.map(Self)
	}
}

/// Where the state is kept.
#[derive(Clone)]
pub struct Database {
	pub url: String,
	/// The Postgres schema of the tables, created when missing; that of the user when none.
	pub schema: Option<String>,
}

impl std::fmt::Debug for Database {
	fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
		f.write_str("Database(..)")
	}
}

enum Backend {
	Sqlite(Mutex<rusqlite::Connection>),
	Postgres(Postgres),
}

#[derive(Clone)]
pub struct Store(Arc<Backend>);

impl Store {
	/// Opens the database, or the file at `root` without one, and brings its schema up to date.
	pub fn open(root: &Path, database: Option<&Database>) -> crate::Result<Self> {
		let backend = match database {
			Some(database) => Backend::Postgres(Postgres::connect(database)?),
			None => {
				let conn = rusqlite::Connection::open(root.join(STATE_FILE))?;
				conn.busy_timeout(TIMEOUT)?;
				conn.pragma_update(None, "journal_mode", "WAL")?;
				conn.pragma_update(None, "synchronous", "NORMAL")?;
				Backend::Sqlite(Mutex::new(conn))
			}
		};
		let left = root.join(STATE_FILE);
		let elsewhere = database.is_some() && left.exists();
		let store = Self(Arc::new(backend));
		store.write(|tx| {
			if migrate(tx)? && elsewhere {
				return Err(Error::Invalid(format!(
					"the database is empty and {} holds the state of this library: move that \
					 file away to start without it, or go on without a database",
					left.display()
				)));
			}
			Ok(())
		})?;
		Ok(store)
	}

	/// Whether the database answers.
	pub fn ping(&self) -> crate::Result<()> {
		self.read(|tx| {
			tx.query("SELECT version FROM state_schema", vec![])
				.map(drop)
		})
	}

	/// The libraries that hold a connector, or a record of what one fetched.
	pub fn libraries(&self) -> crate::Result<Vec<String>> {
		self.read(|tx| {
			tx.query(
				"SELECT library FROM connectors WHERE removed = 0
				 UNION SELECT library FROM mail_processed
				 UNION SELECT library FROM connector_items",
				vec![],
			)
		})?
		.iter()
		.map(|row| row.text(0))
		.collect()
	}

	pub(crate) fn read<T>(
		&self,
		work: impl FnOnce(&mut Tx<'_>) -> crate::Result<T>,
	) -> crate::Result<T> {
		self.transaction(TransactionBehavior::Deferred, work)
	}

	/// Runs `work` in one transaction, undone when it fails.
	pub(crate) fn write<T>(
		&self,
		work: impl FnOnce(&mut Tx<'_>) -> crate::Result<T>,
	) -> crate::Result<T> {
		self.transaction(TransactionBehavior::Immediate, work)
	}

	fn transaction<T>(
		&self,
		behavior: TransactionBehavior,
		work: impl FnOnce(&mut Tx<'_>) -> crate::Result<T>,
	) -> crate::Result<T> {
		match &*self.0 {
			Backend::Sqlite(conn) => {
				let mut conn = conn.lock().unwrap_or_else(PoisonError::into_inner);
				let tx = conn.transaction_with_behavior(behavior)?;
				let done = work(&mut Tx::Sqlite(&tx))?;
				tx.commit()?;
				Ok(done)
			}
			Backend::Postgres(postgres) => {
				let pool = postgres.pool.clone();
				let open = postgres.wait(async move { pool.begin().await })?;
				let mut tx = Tx::Postgres(PgTx {
					postgres,
					open: Some(open),
				});
				let done = work(&mut tx)?;
				tx.commit()?;
				Ok(done)
			}
		}
	}
}

pub(crate) enum Tx<'a> {
	Sqlite(&'a rusqlite::Transaction<'a>),
	Postgres(PgTx<'a>),
}

impl Tx<'_> {
	/// Runs a statement whose parameters are `?1`, `?2`; returns how many rows it changed.
	pub fn execute(&mut self, sql: &str, values: Vec<Value>) -> crate::Result<u64> {
		match self {
			Self::Sqlite(tx) => Ok(tx
				.prepare_cached(sql)?
				.execute(rusqlite::params_from_iter(values))?
				as u64),
			Self::Postgres(tx) => tx.run(
				|tx, sql| {
					Box::pin(
						async move { Ok(tx.execute(bound(sql, values)).await?.rows_affected()) },
					)
				},
				sql,
			),
		}
	}

	pub fn query(&mut self, sql: &str, values: Vec<Value>) -> crate::Result<Vec<Row>> {
		match self {
			Self::Sqlite(tx) => {
				let mut statement = tx.prepare_cached(sql)?;
				let columns = statement.column_count();
				let rows = statement
					.query_map(rusqlite::params_from_iter(values), |row| {
						Row::sqlite(row, columns)
					})?
					.collect::<Result<_, _>>()?;
				Ok(rows)
			}
			Self::Postgres(tx) => tx.run(
				|tx, sql| {
					Box::pin(async move {
						let rows = tx.fetch_all(bound(sql, values)).await?;
						rows.iter().map(Row::postgres).collect()
					})
				},
				sql,
			),
		}
	}

	pub fn first(&mut self, sql: &str, values: Vec<Value>) -> crate::Result<Option<Row>> {
		Ok(self.query(sql, values)?.into_iter().next())
	}

	fn script(&mut self, sql: &str) -> crate::Result<()> {
		match self {
			Self::Sqlite(tx) => {
				let sql = sql.replace("{id}", "INTEGER PRIMARY KEY AUTOINCREMENT");
				Ok(tx.execute_batch(&sql)?)
			}
			Self::Postgres(tx) => {
				let sql = sql.replace(
					"{id}",
					"BIGINT GENERATED BY DEFAULT AS IDENTITY PRIMARY KEY",
				);
				tx.run(
					|tx, sql| {
						Box::pin(async move {
							tx.execute(sqlx::raw_sql(AssertSqlSafe(sql))).await?;
							Ok(())
						})
					},
					&sql,
				)
			}
		}
	}

	fn commit(self) -> crate::Result<()> {
		if let Self::Postgres(mut tx) = self {
			let open = tx.open.take().ok_or_else(over)?;
			tx.postgres.wait(open.commit())?;
		}
		Ok(())
	}
}

/// Whether the tables are new.
fn migrate(tx: &mut Tx<'_>) -> crate::Result<bool> {
	if matches!(tx, Tx::Postgres(_)) {
		tx.query(
			"SELECT 1::bigint FROM (SELECT pg_advisory_xact_lock(?1)) AS held",
			values![SCHEMA_LOCK],
		)?;
	}
	tx.script("CREATE TABLE IF NOT EXISTS state_schema (version BIGINT NOT NULL)")?;
	let found = match tx.first("SELECT version FROM state_schema", vec![])? {
		Some(row) => row.int(0)?,
		None => {
			tx.execute("INSERT INTO state_schema (version) VALUES (0)", vec![])?;
			0
		}
	};
	let done = usize::try_from(found).unwrap_or(usize::MAX);
	if done > MIGRATIONS.len() {
		return Err(Error::Invalid(format!(
			"state schema {found} is newer than this binary ({})",
			MIGRATIONS.len()
		)));
	}
	for sql in &MIGRATIONS[done..] {
		tx.script(sql)?;
	}
	tx.execute(
		"UPDATE state_schema SET version = ?1",
		values![MIGRATIONS.len() as i64],
	)?;
	Ok(done == 0)
}

impl rusqlite::ToSql for Value {
	fn to_sql(&self) -> rusqlite::Result<rusqlite::types::ToSqlOutput<'_>> {
		match self {
			Self::Int(value) => value.to_sql(),
			Self::Text(value) => value.to_sql(),
		}
	}
}

type PgQuery = sqlx::query::Query<'static, sqlx::Postgres, sqlx::postgres::PgArguments>;

fn bound(sql: String, values: Vec<Value>) -> PgQuery {
	let mut query = sqlx::query(AssertSqlSafe(sql));
	for value in values {
		query = match value {
			Value::Int(value) => query.bind(value),
			// Postgres keeps no NUL in a text; a mail or a site can send one.
			Value::Text(value) => query.bind(value.map(|text| text.replace('\0', "\u{fffd}"))),
		};
	}
	query
}

/// The pool with the runtime its connections live on, so that the synchronous callers, on a
/// thread of the server's runtime or not, can wait for it.
struct Postgres {
	pool: PgPool,
	runtime: Option<tokio::runtime::Runtime>,
}

impl Postgres {
	fn connect(database: &Database) -> crate::Result<Self> {
		let runtime = tokio::runtime::Builder::new_multi_thread()
			.worker_threads(1)
			.thread_name("violet-postgres")
			.enable_all()
			.build()?;
		let options: sqlx::postgres::PgConnectOptions = database
			.url
			.parse()
			// The error of the parser can quote the URL, which holds the password.
			.map_err(|_| Error::Invalid("the database URL cannot be read".into()))?;
		let schema = database.schema.clone();
		let pool = unlimited(&runtime, async move {
			let mut pool = PgPoolOptions::new()
				.max_connections(CONNECTIONS)
				.acquire_timeout(TIMEOUT);
			let mut options = options
				.application_name("violet")
				.options([("client_min_messages", "warning")]);
			if let Some(schema) = schema {
				let quoted = format!("\"{}\"", schema.replace('"', "\"\""));
				pool = pool.after_connect(move |conn, _| {
					let sql = format!(
						"CREATE SCHEMA IF NOT EXISTS {quoted}; SET search_path TO {quoted}"
					);
					Box::pin(async move {
						conn.execute(sqlx::raw_sql(AssertSqlSafe(sql))).await?;
						Ok(())
					})
				});
				options = options.statement_cache_capacity(0);
			}
			let mut tried = 1;
			loop {
				match pool.clone().connect_with(options.clone()).await {
					Err(_) if tried < FIRST_TRIES => tried += 1,
					connected => return connected,
				}
				tokio::time::sleep(Duration::from_secs(1)).await;
			}
		})?;
		Ok(Self {
			pool,
			runtime: Some(runtime),
		})
	}

	fn wait<T: Send + 'static>(
		&self,
		work: impl Future<Output = Result<T, sqlx::Error>> + Send + 'static,
	) -> crate::Result<T> {
		match &self.runtime {
			Some(runtime) => wait(runtime, work),
			None => Err(Error::Database("closed".into())),
		}
	}
}

/// Waits however long it takes, before the server serves.
fn unlimited<T: Send + 'static>(
	runtime: &tokio::runtime::Runtime,
	work: impl Future<Output = Result<T, sqlx::Error>> + Send + 'static,
) -> crate::Result<T> {
	let (sender, receiver) = sync_channel(1);
	runtime.spawn(async move {
		let _ = sender.send(work.await);
	});
	receiver
		.recv()
		.map_err(|_| Error::Unreachable("the connection was given up".into()))?
		.map_err(failed)
}

fn wait<T: Send + 'static>(
	runtime: &tokio::runtime::Runtime,
	work: impl Future<Output = Result<T, sqlx::Error>> + Send + 'static,
) -> crate::Result<T> {
	let (sender, receiver) = sync_channel(1);
	runtime.spawn(async move {
		let done = tokio::time::timeout(ANSWER, work).await;
		let _ = sender.send(done.unwrap_or(Err(sqlx::Error::PoolTimedOut)));
	});
	let on_a_worker = tokio::runtime::Handle::try_current()
		.is_ok_and(|current| current.runtime_flavor() == RuntimeFlavor::MultiThread);
	let answer = if on_a_worker {
		tokio::task::block_in_place(|| receiver.recv())
	} else {
		receiver.recv()
	};
	answer
		.map_err(|_| Error::Unreachable("the statement was given up".into()))?
		.map_err(failed)
}

impl Drop for Postgres {
	/// A runtime dropped on a thread of another one panics unless it is let go of like this.
	fn drop(&mut self) {
		if let Some(runtime) = self.runtime.take() {
			runtime.shutdown_background();
		}
	}
}

type Open = sqlx::Transaction<'static, sqlx::Postgres>;

pub(crate) struct PgTx<'a> {
	postgres: &'a Postgres,
	open: Option<Open>,
}

impl PgTx<'_> {
	fn run<T: Send + 'static, F>(&mut self, work: F, sql: &str) -> crate::Result<T>
	where
		F: for<'c> FnOnce(&'c mut sqlx::PgConnection, String) -> BoxFuture<'c, T> + Send + 'static,
	{
		let mut open = self.open.take().ok_or_else(over)?;
		let sql = numbered(sql);
		let (open, done) = self.postgres.wait(async move {
			let done = work(&mut open, sql).await;
			Ok((open, done))
		})?;
		self.open = Some(open);
		done.map_err(failed)
	}
}

type BoxFuture<'c, T> = std::pin::Pin<Box<dyn Future<Output = Result<T, sqlx::Error>> + Send + 'c>>;

impl Drop for PgTx<'_> {
	/// Its connection goes back to the pool on the runtime, which a drop here would not find.
	fn drop(&mut self) {
		if let Some(open) = self.open.take() {
			let _ = self.postgres.wait(open.rollback());
		}
	}
}

fn over() -> Error {
	Error::Unreachable("the transaction is over".into())
}

/// Tells a database that does not answer, or is stopping, from one that refuses a statement.
fn failed(error: sqlx::Error) -> Error {
	let refused = match &error {
		sqlx::Error::Database(answer) => {
			let code = answer.code().unwrap_or_default();
			!["08", "53", "57"]
				.iter()
				.any(|class| code.starts_with(class))
		}
		sqlx::Error::Io(_)
		| sqlx::Error::Tls(_)
		| sqlx::Error::Protocol(_)
		| sqlx::Error::PoolTimedOut
		| sqlx::Error::PoolClosed
		| sqlx::Error::WorkerCrashed => false,
		_ => true,
	};
	if refused {
		Error::Database(error.to_string())
	} else {
		Error::Unreachable(error.to_string())
	}
}

/// `?1` as Postgres writes it.
fn numbered(sql: &str) -> String {
	sql.replace('?', "$")
}

/// `VIOLET_TEST_DATABASE_URL` runs the tests on Postgres, each folder in a schema of its own.
pub mod testing {
	use std::path::Path;

	use super::Database;

	pub const URL_ENV: &str = "VIOLET_TEST_DATABASE_URL";

	#[must_use]
	pub fn database(root: &Path) -> Option<Database> {
		let url = std::env::var(URL_ENV).ok().filter(|url| !url.is_empty())?;
		let schema = crate::hash::sha256(root.as_os_str().as_encoded_bytes());
		Some(Database {
			url,
			schema: Some(format!("t{}", &schema[..24])),
		})
	}

	#[cfg(test)]
	pub(crate) fn store(root: &Path) -> super::Store {
		super::Store::open(root, database(root).as_ref()).unwrap()
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_failed_change_leaves_nothing_and_the_store_opens_again() {
		let dir = tempfile::tempdir().unwrap();
		let store = testing::store(dir.path());
		let failed: crate::Result<()> = store.write(|tx| {
			tx.execute(
				"INSERT INTO mail_files (library, sha256, hint) VALUES (?1, ?2, ?3)",
				values!["sam", "a", "{}"],
			)?;
			Err(Error::Invalid("no".into()))
		});
		assert!(failed.is_err());
		store.ping().unwrap();
		drop(store);
		let store = testing::store(dir.path());
		let rows = store
			.read(|tx| tx.query("SELECT sha256 FROM mail_files", vec![]))
			.unwrap();
		assert!(rows.is_empty());
	}

	#[tokio::test]
	async fn it_works_and_closes_on_a_thread_of_another_runtime() {
		let dir = tempfile::tempdir().unwrap();
		let store = testing::store(dir.path());
		store.library("sam").set_uploader("a", "s\0m").unwrap();
		assert!(store.library("sam").uploader("a").unwrap().is_some());
		assert!(store.library("alex").uploader("a").unwrap().is_none());
	}
}
