//! Sign-in sessions. Not library data: losing them signs everyone out and nothing else.

use crate::store::{Row, Store, values};

/// One session. `hash` is the SHA-256 of its token; the token itself is never stored.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Session {
	pub hash: String,
	pub user: String,
	/// `password:<sha256 of the PHC string>` or `passkey:<credential id>`.
	pub credential: String,
	pub csrf: String,
	/// Unix seconds.
	pub created: i64,
	/// When its user last proved who they are with a password or a passkey; 0 when unknown.
	pub signed_in: i64,
	pub last_seen: i64,
	/// The latest it can be used, whatever its activity.
	pub expires: i64,
	pub label: String,
}

pub struct Sessions {
	store: Store,
}

const COLUMNS: &str =
	"hash, account, credential, csrf, created, last_seen, expires, label, signed_in";

fn session(row: &Row) -> crate::Result<Session> {
	Ok(Session {
		hash: row.text(0)?,
		user: row.text(1)?,
		credential: row.text(2)?,
		csrf: row.text(3)?,
		created: row.int(4)?,
		last_seen: row.int(5)?,
		expires: row.int(6)?,
		label: row.text(7)?,
		signed_in: row.int(8)?,
	})
}

impl Sessions {
	pub fn new(store: Store) -> Self {
		Self { store }
	}

	pub fn insert(&self, session: &Session) -> crate::Result<()> {
		self.store.write(|tx| {
			tx.execute(
				&format!(
					"INSERT INTO sessions ({COLUMNS})
					 VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, ?8, ?9)"
				),
				values![
					&session.hash,
					&session.user,
					&session.credential,
					&session.csrf,
					session.created,
					session.last_seen,
					session.expires,
					&session.label,
					session.signed_in
				],
			)
		})?;
		Ok(())
	}

	pub fn get(&self, hash: &str) -> crate::Result<Option<Session>> {
		self.store
			.read(|tx| {
				tx.first(
					&format!("SELECT {COLUMNS} FROM sessions WHERE hash = ?1"),
					values![hash],
				)
			})?
			.map(|row| session(&row))
			.transpose()
	}

	pub fn touch(&self, hash: &str, at: i64) -> crate::Result<()> {
		self.store.write(|tx| {
			tx.execute(
				"UPDATE sessions SET last_seen = ?2 WHERE hash = ?1",
				values![hash, at],
			)
		})?;
		Ok(())
	}

	pub fn delete(&self, hash: &str) -> crate::Result<bool> {
		let deleted = self
			.store
			.write(|tx| tx.execute("DELETE FROM sessions WHERE hash = ?1", values![hash]))?;
		Ok(deleted > 0)
	}

	/// The sessions of `user`, newest first.
	pub fn list(&self, user: &str) -> crate::Result<Vec<Session>> {
		self.store
			.read(|tx| {
				tx.query(
					&format!(
						"SELECT {COLUMNS} FROM sessions WHERE lower(account) = lower(?1)
						 ORDER BY created DESC, hash"
					),
					values![user],
				)
			})?
			.iter()
			.map(session)
			.collect()
	}

	/// Deletes the sessions that were idle since `idle_before` or ran past their end.
	pub fn prune(&self, now: i64, idle_before: i64) -> crate::Result<u64> {
		self.store.write(|tx| {
			tx.execute(
				"DELETE FROM sessions WHERE expires <= ?1 OR last_seen <= ?2",
				values![now, idle_before],
			)
		})
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	fn made(hash: &str, user: &str, created: i64) -> Session {
		Session {
			hash: hash.into(),
			user: user.into(),
			credential: "password:aa".into(),
			csrf: "c".into(),
			created,
			signed_in: created,
			last_seen: created,
			expires: created + 100,
			label: "Firefox on Linux".into(),
		}
	}

	#[test]
	fn sessions_are_stored_listed_touched_and_pruned() {
		let dir = tempfile::tempdir().unwrap();
		let sessions = Sessions::new(crate::store::testing::store(dir.path()));
		sessions.insert(&made("a", "sam", 10)).unwrap();
		sessions.insert(&made("b", "Sam", 20)).unwrap();
		sessions.insert(&made("c", "alex", 30)).unwrap();
		assert!(sessions.insert(&made("a", "sam", 40)).is_err());
		let listed: Vec<String> = sessions
			.list("SAM")
			.unwrap()
			.into_iter()
			.map(|listed| listed.hash)
			.collect();
		assert_eq!(listed, ["b", "a"]);
		sessions.touch("a", 50).unwrap();
		assert_eq!(sessions.get("a").unwrap().unwrap().last_seen, 50);
		assert!(sessions.delete("c").unwrap());
		assert!(!sessions.delete("c").unwrap());
		assert_eq!(sessions.get("c").unwrap(), None);
		drop(sessions);

		let sessions = Sessions::new(crate::store::testing::store(dir.path()));
		assert_eq!(sessions.prune(105, 45).unwrap(), 1, "b idles out");
		assert!(sessions.get("a").unwrap().is_some());
		assert_eq!(sessions.prune(110, 0).unwrap(), 1, "a runs past its end");
		assert!(sessions.list("sam").unwrap().is_empty());
	}
}
