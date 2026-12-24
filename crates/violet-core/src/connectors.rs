//! The connectors of a library and what they keep between runs: what each one is, what it signs
//! in with, its secret state (such as a trusted-device cookie) and its last runs. A removed
//! connector leaves its name and owner behind, so that only its owner picks up where it stopped.
//! Not library data: losing them means adding the connectors again and nothing else.

use std::fmt;

use crate::LibraryState;
use crate::store::{Row, values};

/// The last runs of one connector. Times are Unix seconds.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct ConnectorRun {
	pub last_run: Option<i64>,
	pub last_success: Option<i64>,
	pub last_error: Option<String>,
	/// JSON of what the last run did.
	pub last_report: Option<String>,
	/// The site asked for a code a scheduled run cannot give.
	pub needs_login: bool,
}

/// A connector as it was added, unchecked.
#[derive(Clone, PartialEq, Eq)]
pub struct ConnectorDefinition {
	pub name: String,
	pub kind: String,
	/// The user who added it; none for the implicit user of a library without users.
	pub owner: Option<String>,
	pub username: String,
	pub password: String,
	pub schedule: String,
	pub utc_offset: String,
	pub area: Option<String>,
	pub tags: Vec<String>,
	/// JSON of the settings of the kind.
	pub options: String,
}

impl fmt::Debug for ConnectorDefinition {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.debug_struct("ConnectorDefinition")
			.field("name", &self.name)
			.field("kind", &self.kind)
			.field("owner", &self.owner)
			.finish_non_exhaustive()
	}
}

/// What adding a connector met under its name.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum ConnectorAdded {
	/// A connector has the name; nothing was added.
	Taken,
	/// Nobody removed a connector of that name.
	New,
	/// Its owner had removed one of that name.
	Back,
	/// Someone else had removed one of that name.
	Other,
}

const DEFINITION_SELECT: &str = "SELECT name, kind, owner, username, password, schedule, utc_offset, area, tags, options \
	 FROM connectors";

fn definition(row: &Row) -> crate::Result<ConnectorDefinition> {
	Ok(ConnectorDefinition {
		name: row.text(0)?,
		kind: row.text(1)?,
		owner: row.opt_text(2)?,
		username: row.text(3)?,
		password: row.text(4)?,
		schedule: row.text(5)?,
		utc_offset: row.text(6)?,
		area: row.opt_text(7)?,
		tags: row
			.opt_text(8)?
			.and_then(|tags| serde_json::from_str(&tags).ok())
			.unwrap_or_default(),
		options: row.text(9)?,
	})
}

pub struct ConnectorStore {
	state: LibraryState,
}

impl ConnectorStore {
	pub(crate) fn new(state: LibraryState) -> Self {
		Self { state }
	}

	fn change(&self, sql: &str, mut given: Vec<crate::store::Value>) -> crate::Result<u64> {
		given.insert(0, (&self.state.library).into());
		self.state.store.write(|tx| tx.execute(sql, given))
	}

	fn one(&self, sql: &str, name: &str) -> crate::Result<Option<Row>> {
		self.state
			.store
			.read(|tx| tx.first(sql, values![&self.state.library, name]))
	}

	/// Every connector, in the order they were added.
	pub fn definitions(&self) -> crate::Result<Vec<ConnectorDefinition>> {
		self.state
			.store
			.read(|tx| {
				tx.query(
					&format!("{DEFINITION_SELECT} WHERE library = ?1 AND removed = 0 ORDER BY id"),
					values![&self.state.library],
				)
			})?
			.iter()
			.map(definition)
			.collect()
	}

	pub fn definition(&self, name: &str) -> crate::Result<Option<ConnectorDefinition>> {
		self.one(
			&format!("{DEFINITION_SELECT} WHERE library = ?1 AND name = ?2 AND removed = 0"),
			name,
		)?
		.map(|row| definition(&row))
		.transpose()
	}

	/// Who removed a connector of that name, when one was removed and none has the name now.
	pub fn removed_by(&self, name: &str) -> crate::Result<Option<Option<String>>> {
		self.one(
			"SELECT owner FROM connectors WHERE library = ?1 AND name = ?2 AND removed = 1",
			name,
		)?
		.map(|row| row.opt_text(0))
		.transpose()
	}

	/// Adds a connector that has yet to sign in, unless one has its name.
	pub fn create(&self, definition: &ConnectorDefinition) -> crate::Result<ConnectorAdded> {
		let library = &self.state.library;
		let tags = serde_json::to_string(&definition.tags)?;
		self.state.store.write(|tx| {
			let before = tx.first(
				"SELECT removed, owner FROM connectors WHERE library = ?1 AND name = ?2",
				values![library, &definition.name],
			)?;
			let added = match before {
				None => ConnectorAdded::New,
				Some(row) if row.int(0)? == 0 => return Ok(ConnectorAdded::Taken),
				Some(row) if row.opt_text(1)? == definition.owner => ConnectorAdded::Back,
				Some(_) => ConnectorAdded::Other,
			};
			tx.execute(
				"DELETE FROM connectors WHERE library = ?1 AND name = ?2",
				values![library, &definition.name],
			)?;
			tx.execute(
				"INSERT INTO connectors (library, name, kind, owner, username, password, schedule,
					utc_offset, area, tags, options, needs_login)
				 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9, ?10, ?11, 1)",
				values![
					library,
					&definition.name,
					&definition.kind,
					&definition.owner,
					&definition.username,
					&definition.password,
					&definition.schedule,
					&definition.utc_offset,
					&definition.area,
					tags,
					&definition.options,
				],
			)?;
			Ok(added)
		})
	}

	/// Replaces what a connector is, its owner included; `sign_out` also drops its saved state,
	/// so it has to sign in again. False when there is no such connector.
	pub fn update(&self, definition: &ConnectorDefinition, sign_out: bool) -> crate::Result<bool> {
		let changed = self.change(
			"UPDATE connectors SET kind = ?3, username = ?4, password = ?5, schedule = ?6,
				utc_offset = ?7, area = ?8, tags = ?9, options = ?10,
				state = CASE WHEN ?11 = 1 THEN NULL ELSE state END,
				needs_login = CASE WHEN ?11 = 1 THEN 1 ELSE needs_login END, owner = ?12
			 WHERE library = ?1 AND name = ?2 AND removed = 0",
			values![
				&definition.name,
				&definition.kind,
				&definition.username,
				&definition.password,
				&definition.schedule,
				&definition.utc_offset,
				&definition.area,
				serde_json::to_string(&definition.tags)?,
				&definition.options,
				sign_out,
				&definition.owner,
			],
		)?;
		Ok(changed == 1)
	}

	/// Drops a connector with what it signs in with and its saved state, leaving its name and
	/// owner.
	pub fn remove(&self, name: &str) -> crate::Result<bool> {
		let removed = self.change(
			"UPDATE connectors SET removed = 1, kind = NULL, username = NULL, password = NULL,
				schedule = NULL, utc_offset = NULL, area = NULL, tags = NULL, options = NULL,
				state = NULL, last_run = NULL, last_success = NULL, last_error = NULL,
				last_report = NULL, needs_login = 0
			 WHERE library = ?1 AND name = ?2 AND removed = 0",
			values![name],
		)?;
		Ok(removed == 1)
	}

	/// The JSON a connector saved, as text.
	pub fn state(&self, name: &str) -> crate::Result<Option<String>> {
		match self.one(
			"SELECT state FROM connectors WHERE library = ?1 AND name = ?2",
			name,
		)? {
			Some(row) => row.opt_text(0),
			None => Ok(None),
		}
	}

	pub fn set_state(&self, name: &str, state: Option<&str>) -> crate::Result<()> {
		self.change(
			"UPDATE connectors SET state = ?3 WHERE library = ?1 AND name = ?2 AND removed = 0",
			values![name, state],
		)?;
		Ok(())
	}

	pub fn set_needs_login(&self, name: &str, needs_login: bool) -> crate::Result<()> {
		self.change(
			"UPDATE connectors SET needs_login = ?3
			 WHERE library = ?1 AND name = ?2 AND removed = 0",
			values![name, needs_login],
		)?;
		Ok(())
	}

	pub fn run(&self, name: &str) -> crate::Result<ConnectorRun> {
		let Some(row) = self.one(
			"SELECT last_run, last_success, last_error, last_report, needs_login
			 FROM connectors WHERE library = ?1 AND name = ?2 AND removed = 0",
			name,
		)?
		else {
			return Ok(ConnectorRun {
				needs_login: true,
				..ConnectorRun::default()
			});
		};
		Ok(ConnectorRun {
			last_run: row.opt_int(0)?,
			last_success: row.opt_int(1)?,
			last_error: row.opt_text(2)?,
			last_report: row.opt_text(3)?,
			needs_login: row.int(4)? != 0,
		})
	}

	/// Records a finished run; `error` is none when it succeeded.
	pub fn finish_run(
		&self,
		name: &str,
		at: i64,
		error: Option<&str>,
		report: Option<&str>,
	) -> crate::Result<()> {
		let success = error.is_none().then_some(at);
		self.change(
			"UPDATE connectors SET last_run = ?3, last_success = COALESCE(?4, last_success),
				last_error = ?5, last_report = COALESCE(?6, last_report)
			 WHERE library = ?1 AND name = ?2 AND removed = 0",
			values![name, at, success, error, report],
		)?;
		Ok(())
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn opened(root: &std::path::Path) -> ConnectorStore {
		crate::store::testing::store(root)
			.library("sam")
			.connectors()
	}

	fn definition(name: &str) -> ConnectorDefinition {
		ConnectorDefinition {
			name: name.into(),
			kind: "payroll".into(),
			owner: Some("sam".into()),
			username: "sam@example.com".into(),
			password: "hunter2".into(),
			schedule: "every 6h".into(),
			utc_offset: "+09:00".into(),
			area: Some("Work".into()),
			tags: vec!["payroll".into()],
			options: "{}".into(),
		}
	}

	#[test]
	fn connectors_state_and_runs_are_kept_across_a_reopen() {
		let dir = tempfile::tempdir().unwrap();
		let store = opened(dir.path());
		assert_eq!(store.state("pay").unwrap(), None);
		assert!(store.run("pay").unwrap().needs_login);
		assert_eq!(
			store.create(&definition("pay")).unwrap(),
			ConnectorAdded::New
		);
		assert_eq!(
			store.create(&definition("pay")).unwrap(),
			ConnectorAdded::Taken
		);
		assert!(store.run("pay").unwrap().needs_login);
		store.set_state("pay", Some(r#"{"device":"x"}"#)).unwrap();
		store.finish_run("pay", 100, None, Some("{}")).unwrap();
		store
			.finish_run("pay", 200, Some("timed out"), None)
			.unwrap();
		store.set_needs_login("pay", false).unwrap();
		drop(store);

		let store = opened(dir.path());
		assert_eq!(store.definitions().unwrap(), [definition("pay")]);
		assert_eq!(
			store.state("pay").unwrap().as_deref(),
			Some(r#"{"device":"x"}"#)
		);
		assert_eq!(
			store.run("pay").unwrap(),
			ConnectorRun {
				last_run: Some(200),
				last_success: Some(100),
				last_error: Some("timed out".into()),
				last_report: Some("{}".into()),
				needs_login: false,
			}
		);
	}

	#[test]
	fn an_edit_replaces_the_owner_too_and_signs_out_only_when_asked() {
		let dir = tempfile::tempdir().unwrap();
		let store = opened(dir.path());
		store.create(&definition("pay")).unwrap();
		store.set_state("pay", Some("{}")).unwrap();
		store.set_needs_login("pay", false).unwrap();

		let mut edited = definition("pay");
		edited.owner = Some("alex".into());
		edited.schedule = "daily 07:00".into();
		edited.area = None;
		edited.tags.clear();
		assert!(store.update(&edited, false).unwrap());
		let kept = store.definition("pay").unwrap().unwrap();
		assert_eq!(kept.owner.as_deref(), Some("alex"));
		assert_eq!(kept.schedule, "daily 07:00");
		assert!(kept.area.is_none() && kept.tags.is_empty());
		assert_eq!(store.state("pay").unwrap().as_deref(), Some("{}"));
		assert!(!store.run("pay").unwrap().needs_login);

		edited.password = "correct horse".into();
		assert!(store.update(&edited, true).unwrap());
		assert_eq!(store.state("pay").unwrap(), None);
		assert!(store.run("pay").unwrap().needs_login);
		assert!(!store.update(&definition("bank"), true).unwrap());
	}

	#[test]
	fn nothing_is_kept_for_a_connector_that_is_not_there() {
		let dir = tempfile::tempdir().unwrap();
		let store = opened(dir.path());
		store.create(&definition("pay")).unwrap();
		store.set_state("pay", Some("{}")).unwrap();
		assert!(store.remove("pay").unwrap());
		assert!(!store.remove("pay").unwrap());
		store.set_state("pay", Some("{}")).unwrap();
		store.set_needs_login("pay", false).unwrap();
		store.finish_run("pay", 100, None, None).unwrap();
		assert_eq!(store.state("pay").unwrap(), None);
		assert!(store.definitions().unwrap().is_empty());
		assert!(store.definition("pay").unwrap().is_none());
		assert!(format!("{:?}", definition("pay")).find("hunter2").is_none());
	}

	#[test]
	fn a_removed_connector_leaves_only_its_name_and_owner_for_who_adds_it_again() {
		let dir = tempfile::tempdir().unwrap();
		let store = opened(dir.path());
		assert_eq!(store.removed_by("pay").unwrap(), None);
		store.create(&definition("pay")).unwrap();
		store.set_state("pay", Some(r#"{"device":"x"}"#)).unwrap();
		store.finish_run("pay", 100, None, Some("{}")).unwrap();
		assert_eq!(store.removed_by("pay").unwrap(), None);
		store.remove("pay").unwrap();
		drop(store);

		let store = opened(dir.path());
		assert_eq!(store.removed_by("pay").unwrap(), Some(Some("sam".into())));
		assert!(store.definitions().unwrap().is_empty());
		let left = store
			.one(
				"SELECT kind, username, password, schedule, options, state, last_report
				 FROM connectors WHERE library = ?1 AND name = ?2",
				"pay",
			)
			.unwrap()
			.unwrap();
		assert!((0..7).all(|column| left.opt_text(column).unwrap().is_none()));

		assert_eq!(
			store.create(&definition("pay")).unwrap(),
			ConnectorAdded::Back
		);
		assert_eq!(store.state("pay").unwrap(), None);
		let run = store.run("pay").unwrap();
		assert!(run.needs_login && run.last_run.is_none());
		assert_eq!(store.removed_by("pay").unwrap(), None);

		for owner in [Some("alex".to_string()), None] {
			store.remove("pay").unwrap();
			let mut theirs = definition("pay");
			theirs.owner = owner.clone();
			assert_eq!(store.create(&theirs).unwrap(), ConnectorAdded::Other);
			assert_eq!(store.definition("pay").unwrap().unwrap().owner, owner);
		}
		store.remove("pay").unwrap();
		assert_eq!(store.removed_by("pay").unwrap(), Some(None));
		let mut nobody = definition("pay");
		nobody.owner = None;
		assert_eq!(store.create(&nobody).unwrap(), ConnectorAdded::Back);
	}
}
