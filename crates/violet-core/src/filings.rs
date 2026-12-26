//! What became of the filings a page numbered: a number files once, and can be cancelled before
//! it did.

use crate::store::{Tx, values};
use crate::{Error, LibraryState};

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Filing {
	/// Its files were on their way into the inbox when violet stopped: they may be there.
	Placing {
		digest: String,
	},
	Filed {
		digest: String,
		documents: u32,
		pages: u32,
	},
	Cancelled,
}

impl LibraryState {
	fn filing_in(&self, tx: &mut Tx<'_>, number: &str) -> crate::Result<Option<Filing>> {
		tx.first(
			"SELECT state, digest, documents, pages FROM filings WHERE library = ?1 AND number = ?2",
			values![&self.library, number],
		)?
		.map(|row| {
			Ok(match row.text(0)?.as_str() {
				"placing" => Filing::Placing {
					digest: row.text(1)?,
				},
				"filed" => Filing::Filed {
					digest: row.text(1)?,
					documents: row.u32(2)?,
					pages: row.u32(3)?,
				},
				"cancelled" => Filing::Cancelled,
				other => return Err(Error::Corrupt(format!("a filing is {other:?}"))),
			})
		})
		.transpose()
	}

	pub fn filing(&self, number: &str) -> crate::Result<Option<Filing>> {
		self.store.read(|tx| self.filing_in(tx, number))
	}

	/// Notes that the files of `number` go into the inbox now, unless something is known of it.
	pub fn filing_begin(
		&self,
		number: &str,
		digest: &str,
		at: i64,
	) -> crate::Result<Option<Filing>> {
		self.store.write(|tx| {
			let known = self.filing_in(tx, number)?;
			if known.is_none() {
				tx.execute(
					"INSERT INTO filings (library, number, state, digest, documents, pages, at)
					 VALUES (?1, ?2, 'placing', ?3, 0, 0, ?4)",
					values![&self.library, number, digest, at],
				)?;
			}
			Ok(known)
		})
	}

	pub fn filing_done(&self, number: &str, documents: u32, pages: u32) -> crate::Result<()> {
		self.store.write(|tx| {
			tx.execute(
				"UPDATE filings SET state = 'filed', documents = ?3, pages = ?4
				 WHERE library = ?1 AND number = ?2",
				values![&self.library, number, documents, pages],
			)?;
			Ok(())
		})
	}

	/// Forgets a filing none of whose files entered the inbox.
	pub fn filing_undone(&self, number: &str) -> crate::Result<()> {
		self.store.write(|tx| {
			tx.execute(
				"DELETE FROM filings WHERE library = ?1 AND number = ?2 AND state = 'placing'",
				values![&self.library, number],
			)?;
			Ok(())
		})
	}

	/// Refuses `number` from now on, unless something is known of it. Returns what is known then.
	pub fn filing_cancel(&self, number: &str, at: i64) -> crate::Result<Filing> {
		self.store.write(|tx| {
			if let Some(known) = self.filing_in(tx, number)? {
				return Ok(known);
			}
			tx.execute(
				"INSERT INTO filings (library, number, state, digest, documents, pages, at)
				 VALUES (?1, ?2, 'cancelled', '', 0, 0, ?3)",
				values![&self.library, number, at],
			)?;
			Ok(Filing::Cancelled)
		})
	}
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_number_is_known_in_its_own_library_only_and_never_changes_its_end() {
		let dir = tempfile::tempdir().unwrap();
		let store = crate::store::testing::store(dir.path());
		let (sam, alex) = (store.library("sam"), store.library("alex"));
		assert_eq!(sam.filing("n").unwrap(), None);
		assert_eq!(sam.filing_begin("n", "d", 1).unwrap(), None);
		let placing = Filing::Placing { digest: "d".into() };
		assert_eq!(
			sam.filing_begin("n", "other", 2).unwrap(),
			Some(placing.clone())
		);
		assert_eq!(sam.filing_cancel("n", 2).unwrap(), placing);
		sam.filing_done("n", 1, 3).unwrap();
		let filed = Filing::Filed {
			digest: "d".into(),
			documents: 1,
			pages: 3,
		};
		sam.filing_undone("n").unwrap();
		assert_eq!(sam.filing_cancel("n", 3).unwrap(), filed);

		assert_eq!(alex.filing("n").unwrap(), None);
		assert_eq!(alex.filing_cancel("n", 4).unwrap(), Filing::Cancelled);
		assert_eq!(
			alex.filing_begin("n", "d", 5).unwrap(),
			Some(Filing::Cancelled)
		);
		assert_eq!(sam.filing("n").unwrap(), Some(filed));
	}
}
