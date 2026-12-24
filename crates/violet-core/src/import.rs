//! Takes over what an earlier violet kept in SQLite files of their own, once. The files are
//! only read, so that version can still be started on them.

use std::path::Path;

use rusqlite::{Connection, OpenFlags};
use time::OffsetDateTime;

use crate::store::{Row, Store, Tx, Value, values};
use crate::{Error, LibraryState};

struct Table {
	name: &'static str,
	columns: &'static [&'static str],
	order: &'static str,
}

const INDEX: &[Table] = &[
	Table {
		name: "jobs",
		columns: &[
			"kind",
			"key",
			"payload",
			"state",
			"attempts",
			"crashes",
			"error",
			"updated_at",
		],
		order: "id",
	},
	Table {
		name: "mail_processed",
		columns: &[
			"account",
			"folder",
			"uidvalidity",
			"uid",
			"message_id",
			"sender",
			"subject",
			"received",
			"status",
			"files",
			"detail",
			"error",
			"processed_at",
		],
		order: "id",
	},
	Table {
		name: "mail_files",
		columns: &["sha256", "hint"],
		order: "sha256",
	},
	Table {
		name: "connector_items",
		columns: &[
			"connector",
			"remote_id",
			"sha256",
			"title",
			"date",
			"status",
			"detail",
			"error",
			"fetched_at",
		],
		order: "id",
	},
	Table {
		name: "connector_files",
		columns: &["sha256", "hint"],
		order: "sha256",
	},
];

const CONNECTORS: &[Table] = &[Table {
	name: "connectors",
	columns: &[
		"name",
		"removed",
		"kind",
		"owner",
		"username",
		"password",
		"schedule",
		"utc_offset",
		"area",
		"tags",
		"options",
		"state",
		"last_run",
		"last_success",
		"last_error",
		"last_report",
		"needs_login",
	],
	order: "rowid",
}];

const SESSIONS: &[Table] = &[Table {
	name: "sessions",
	columns: &[
		"hash",
		"account",
		"credential",
		"csrf",
		"created",
		"last_seen",
		"expires",
		"label",
		"signed_in",
	],
	order: "rowid",
}];

const NUMBERS: &[&str] = &[
	"attempts",
	"crashes",
	"updated_at",
	"uidvalidity",
	"uid",
	"files",
	"processed_at",
	"fetched_at",
	"removed",
	"last_run",
	"last_success",
	"needs_login",
	"created",
	"last_seen",
	"expires",
	"signed_in",
];

/// Not a name a library can have.
const SESSIONS_SOURCE: &str = "/sessions";

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Imported {
	/// There was nothing to take over, or it was taken over before.
	Nothing,
	/// Rows were there already, so the files were left alone.
	NotEmpty,
	/// They were taken over before, into a database this one is not, so they are too old.
	Elsewhere,
	/// They were taken over, and an earlier violet has written to them since.
	Outdated,
	/// The rows of each table, counted again after they were written.
	Done(Vec<(&'static str, u64)>),
}

struct Found {
	table: &'static Table,
	rows: Vec<Vec<Value>>,
}

/// The name of a column in an old file, or its default; none when the table is not usable.
fn selected(column: &'static str, known: &[String]) -> Option<&'static str> {
	match column {
		"account" if known.iter().any(|name| name == "user") => Some("user"),
		column if known.iter().any(|name| name == column) => Some(column),
		"crashes" | "signed_in" => Some("0"),
		_ => None,
	}
}

fn found(path: &Path, tables: &'static [Table]) -> crate::Result<Vec<Found>> {
	if !path.is_file() {
		return Ok(Vec::new());
	}
	let conn = Connection::open_with_flags(path, OpenFlags::SQLITE_OPEN_READ_ONLY)?;
	conn.busy_timeout(std::time::Duration::from_secs(5))?;
	let mut all = Vec::new();
	for table in tables {
		let known: Vec<String> = conn
			.prepare("SELECT name FROM pragma_table_info(?1)")?
			.query_map([table.name], |row| row.get(0))?
			.collect::<Result<_, _>>()?;
		let Some(columns) = table
			.columns
			.iter()
			.map(|column| selected(column, &known))
			.collect::<Option<Vec<_>>>()
		else {
			continue;
		};
		// The state of connectors that a retired config file named, which nothing describes.
		let described = match table.name {
			"connectors" => "WHERE kind IS NOT NULL OR removed = 1",
			_ => "",
		};
		let rows = conn
			.prepare(&format!(
				"SELECT {} FROM {} {described} ORDER BY {}",
				columns.join(", "),
				table.name,
				table.order
			))?
			.query_map([], |row| Row::sqlite(row, columns.len()))?
			.map(|row| typed(table, row?))
			.collect::<crate::Result<Vec<_>>>()?;
		all.push(Found { table, rows });
	}
	Ok(all)
}

fn typed(table: &Table, row: Row) -> crate::Result<Vec<Value>> {
	table
		.columns
		.iter()
		.enumerate()
		.map(|(at, column)| {
			Ok(if NUMBERS.contains(column) {
				Value::Int(row.opt_int(at)?)
			} else {
				Value::Text(row.opt_text(at)?)
			})
		})
		.collect()
}

fn count(tx: &mut Tx<'_>, table: &str, library: Option<&str>) -> crate::Result<u64> {
	let row = match library {
		Some(library) => tx.first(
			&format!("SELECT COUNT(*) FROM {table} WHERE library = ?1"),
			values![library],
		)?,
		None => tx.first(&format!("SELECT COUNT(*) FROM {table}"), vec![])?,
	};
	Ok(row.map_or(Ok(0), |row| row.int(0))?.unsigned_abs())
}

fn take(store: &Store, library: Option<&str>, found: Vec<Found>) -> crate::Result<Imported> {
	if found.iter().all(|found| found.rows.is_empty()) {
		return Ok(Imported::Nothing);
	}
	let source = library.unwrap_or(SESSIONS_SOURCE);
	store.write(|tx| {
		for found in &found {
			if count(tx, found.table.name, library)? > 0 {
				return Ok(Imported::NotEmpty);
			}
		}
		let mut counts = Vec::new();
		for Found { table, rows } in found {
			let wanted = rows.len() as u64;
			let mut columns = table.columns.to_vec();
			if library.is_some() {
				columns.push("library");
			}
			let places: Vec<String> = (1..=columns.len()).map(|at| format!("?{at}")).collect();
			let sql = format!(
				"INSERT INTO {} ({}) VALUES ({})",
				table.name,
				columns.join(", "),
				places.join(", ")
			);
			for mut row in rows {
				row.extend(library.map(Value::from));
				tx.execute(&sql, row)?;
			}
			let written = count(tx, table.name, library)?;
			if written != wanted {
				return Err(Error::Corrupt(format!(
					"{} of {source}: {written} of {wanted} rows were taken over",
					table.name
				)));
			}
			counts.push((table.name, written));
		}
		tx.execute(
			"INSERT INTO imports (source, counts, at) VALUES (?1, ?2, ?3)",
			values![
				source,
				serde_json::to_string(&counts)?,
				OffsetDateTime::now_utc().unix_timestamp()
			],
		)?;
		Ok(Imported::Done(counts))
	})
}

/// Beside the old files: they were taken over into the database this library had then. An
/// earlier violet ignores it.
const MARKER: &str = ".state-imported";

/// Asked before the old files are read; none when they are still to be taken over. Only the
/// process that holds the library imports.
fn before(
	store: &Store,
	source: &str,
	dir: &Path,
	written_by_old: &[&Path],
) -> crate::Result<Option<Imported>> {
	let sql = "SELECT at FROM imports WHERE source = ?1";
	let Some(row) = store.read(|tx| tx.first(sql, values![source]))? else {
		return Ok(dir.join(MARKER).exists().then_some(Imported::Elsewhere));
	};
	let at = row.int(0)?;
	let changed = |path: &Path| {
		let modified = std::fs::metadata(path).and_then(|file| file.modified());
		modified.is_ok_and(|time| OffsetDateTime::from(time).unix_timestamp() > at)
	};
	Ok(Some(if written_by_old.iter().any(|path| changed(path)) {
		Imported::Outdated
	} else {
		Imported::Nothing
	}))
}

fn mark(dir: &Path, imported: Imported) -> crate::Result<Imported> {
	if matches!(imported, Imported::Done(_)) {
		std::fs::write(dir.join(MARKER), b"")?;
	}
	Ok(imported)
}

impl Store {
	/// Takes over the sign-in sessions in `file`, in the folder `dir`.
	pub fn import_sessions(&self, dir: &Path, file: &str) -> crate::Result<Imported> {
		let file = dir.join(file);
		if let Some(settled) = before(self, SESSIONS_SOURCE, dir, &[&file])? {
			return Ok(settled);
		}
		mark(dir, take(self, None, found(&file, SESSIONS)?)?)
	}
}

impl LibraryState {
	/// Takes over the jobs, mails and items in the index at `index` and the connectors in the
	/// file at `connectors`, both in the folder `dir`.
	pub fn import(&self, dir: &Path, index: &Path, connectors: &Path) -> crate::Result<Imported> {
		if let Some(settled) = before(&self.store, &self.library, dir, &[connectors])? {
			return Ok(settled);
		}
		let mut all = found(index, INDEX)?;
		all.extend(found(connectors, CONNECTORS)?);
		mark(dir, take(&self.store, Some(&self.library), all)?)
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn old(path: &Path, sql: &str) {
		Connection::open(path).unwrap().execute_batch(sql).unwrap();
	}

	#[test]
	fn a_library_is_taken_over_once_and_its_files_stay() {
		let dir = tempfile::tempdir().unwrap();
		let (index, connectors) = (dir.path().join("index"), dir.path().join("connectors"));
		old(
			&index,
			"CREATE TABLE jobs (id INTEGER PRIMARY KEY, kind TEXT, key TEXT, payload TEXT,
				state TEXT, attempts INTEGER, error TEXT, updated_at INTEGER);
			INSERT INTO jobs VALUES (7, 'ingest', 'aaa', '{}', 'failed', 2, 'bad', 5);
			CREATE TABLE mail_files (sha256 TEXT, hint TEXT);
			INSERT INTO mail_files VALUES ('f1', '{\"uploader\":\"sam\"}');",
		);
		old(
			&connectors,
			"CREATE TABLE connectors (name TEXT, state TEXT, last_run INTEGER,
				last_success INTEGER, last_error TEXT, last_report TEXT, needs_login INTEGER,
				removed INTEGER, kind TEXT, owner TEXT, username TEXT, password TEXT,
				schedule TEXT, utc_offset TEXT, area TEXT, tags TEXT, options TEXT);
			INSERT INTO connectors VALUES ('bank', '{}', NULL, 9, NULL, NULL, 1, 0, 'k', 'sam',
				'sam', 'pw', 'daily', '+09:00', NULL, '[\"a\"]', '{}');
			INSERT INTO connectors (name, removed, needs_login) VALUES ('gone', 1, 0);
			INSERT INTO connectors (name, removed, needs_login) VALUES ('config', 0, 0);",
		);
		let before = (
			std::fs::read(&index).unwrap(),
			std::fs::read(&connectors).unwrap(),
		);
		let store = crate::store::testing::store(dir.path());
		let sam = store.library("sam");
		assert_eq!(
			sam.import(dir.path(), &index, &connectors).unwrap(),
			Imported::Done(vec![("jobs", 1), ("mail_files", 1), ("connectors", 2)])
		);
		assert_eq!(
			sam.import(dir.path(), &index, &connectors).unwrap(),
			Imported::Nothing
		);
		let failed = sam.jobs().failed(5).unwrap();
		assert_eq!((failed[0].key.as_str(), failed[0].attempts), ("aaa", 2));
		assert_eq!(sam.uploader("f1").unwrap().as_deref(), Some("sam"));
		let bank = sam.connectors().definition("bank").unwrap().unwrap();
		assert_eq!((bank.password.as_str(), bank.tags.len()), ("pw", 1));
		let run = sam.connectors().run("bank").unwrap();
		assert_eq!((run.last_run, run.last_success), (None, Some(9)));
		assert_eq!(sam.connectors().removed_by("gone").unwrap(), Some(None));
		assert_eq!(sam.connectors().definition("config").unwrap(), None);
		assert_eq!(store.library("alex").uploader("f1").unwrap(), None);
		let after = (
			std::fs::read(&index).unwrap(),
			std::fs::read(&connectors).unwrap(),
		);
		assert!(before == after);
	}

	#[test]
	fn a_library_with_rows_is_left_alone() {
		let dir = tempfile::tempdir().unwrap();
		let index = dir.path().join("index");
		old(
			&index,
			"CREATE TABLE mail_files (sha256 TEXT, hint TEXT);
			INSERT INTO mail_files VALUES ('f1', '{\"uploader\":\"sam\"}');",
		);
		let store = crate::store::testing::store(dir.path());
		let sam = store.library("sam");
		sam.set_uploader("f2", "sam").unwrap();
		let none = dir.path().join("none");
		assert_eq!(
			sam.import(dir.path(), &index, &none).unwrap(),
			Imported::NotEmpty
		);
		assert_eq!(sam.uploader("f1").unwrap(), None);
	}

	#[test]
	fn sessions_from_before_sign_in_times_are_taken_over() {
		let dir = tempfile::tempdir().unwrap();
		let file = dir.path().join("sessions");
		old(
			&file,
			"CREATE TABLE sessions (hash TEXT PRIMARY KEY, user TEXT, credential TEXT, csrf TEXT,
				created INTEGER, last_seen INTEGER, expires INTEGER, label TEXT);
			INSERT INTO sessions VALUES ('old', 'Sam', 'password:aa', 'c', 1, 1, 9, 'x');",
		);
		let store = crate::store::testing::store(dir.path());
		assert_eq!(
			store.import_sessions(dir.path(), "sessions").unwrap(),
			Imported::Done(vec![("sessions", 1)])
		);
		let sessions = crate::Sessions::new(store);
		let old = sessions.get("old").unwrap().unwrap();
		assert_eq!((old.user.as_str(), old.signed_in), ("Sam", 0));
	}

	#[test]
	fn files_taken_over_once_are_not_taken_into_a_new_database() {
		let dir = tempfile::tempdir().unwrap();
		let (first, second) = (dir.path().join("first"), dir.path().join("second"));
		let index = dir.path().join("index");
		let connectors = dir.path().join("connectors");
		old(
			&index,
			"CREATE TABLE mail_files (sha256 TEXT, hint TEXT);
			INSERT INTO mail_files VALUES ('f1', '{\"uploader\":\"sam\"}');",
		);
		let import = |root: &Path| {
			std::fs::create_dir_all(root).unwrap();
			let sam = crate::store::testing::store(root).library("sam");
			let done = sam.import(dir.path(), &index, &connectors).unwrap();
			(done, sam.uploader("f1").unwrap())
		};
		assert!(matches!(import(&first).0, Imported::Done(_)));
		assert_eq!(import(&second), (Imported::Elsewhere, None));
		assert_eq!(import(&first).0, Imported::Nothing);
		std::fs::write(&connectors, b"").unwrap();
		let later = std::time::SystemTime::now() + std::time::Duration::from_secs(60);
		let file = std::fs::File::options().write(true).open(&connectors);
		file.unwrap().set_modified(later).unwrap();
		assert_eq!(import(&first).0, Imported::Outdated);
	}
}
