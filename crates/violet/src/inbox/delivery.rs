//! Files that enter the inbox together: all of them or none.

use std::path::{Path, PathBuf};

use uuid::Uuid;
use violet_core::hash;

use crate::{App, Error, Result};

struct File {
	name: String,
	sha256: String,
	temp: PathBuf,
}

/// Files written next to the inbox's own under hidden names, which the watcher skips, until
/// [`place`](Self::place) gives them theirs. Dropped before that, it leaves nothing behind.
pub struct Delivery<'a> {
	app: &'a App,
	files: Vec<File>,
}

/// Why a delivery did not go in.
#[derive(Debug)]
pub struct Undelivered {
	pub error: Error,
	/// One of its files could not be taken out of the inbox again, and may be filed.
	pub left: bool,
}

impl From<Error> for Undelivered {
	fn from(error: Error) -> Self {
		Self { error, left: false }
	}
}

impl From<Undelivered> for Error {
	fn from(undelivered: Undelivered) -> Self {
		undelivered.error
	}
}

fn failed(name: &str, error: impl std::fmt::Display) -> Error {
	Error::Internal(format!("cannot write {name} to the inbox: {error}"))
}

impl<'a> Delivery<'a> {
	pub fn new(app: &'a App) -> Self {
		Self {
			app,
			files: Vec::new(),
		}
	}

	/// Returns the sha256 of the content.
	pub fn write(&mut self, name: &str, bytes: &[u8]) -> Result<String> {
		let temp = self
			.app
			.library
			.inbox()
			.join(format!(".delivery-{}.part", Uuid::new_v4().simple()));
		let sha256 = hash::sha256(bytes);
		self.files.push(File {
			name: name.to_string(),
			sha256: sha256.clone(),
			temp: temp.clone(),
		});
		std::fs::write(&temp, bytes)
			.and_then(|()| std::fs::File::open(&temp)?.sync_all())
			.map_err(|error| failed(name, error))?;
		Ok(sha256)
	}

	/// Gives every file its name in the inbox. When one cannot have it, those before it are
	/// taken out again.
	pub fn place(self) -> Result<(), Undelivered> {
		let library = &self.app.library;
		let mut placed: Vec<(PathBuf, &str)> = Vec::new();
		for file in &self.files {
			match library.into_inbox(&file.temp, Path::new(&file.name)) {
				Ok(path) => placed.push((path, &file.sha256)),
				Err(error) => {
					let mut left = false;
					for (path, sha256) in placed {
						let out = library.release_inbox(&path, sha256);
						if !matches!(out, Ok(true)) {
							left = true;
							tracing::warn!(?out, "a file of a failed delivery stays in the inbox");
						}
					}
					return Err(Undelivered {
						error: failed(&file.name, error),
						left,
					});
				}
			}
		}
		Ok(())
	}
}

impl Drop for Delivery<'_> {
	fn drop(&mut self) {
		for file in &self.files {
			let _ = std::fs::remove_file(&file.temp);
		}
	}
}

#[cfg(test)]
mod tests {
	use std::time::Duration;

	use violet_core::{
		ConnectorHint, ConnectorItemRecord, ConnectorItemStatus, ConnectorSource, MailHint,
		MailRecord, MailSource, MailStatus,
	};

	use super::*;
	use crate::Models;
	use crate::mail::mime::Picked;

	fn open() -> (tempfile::TempDir, std::sync::Arc<App>) {
		let dir = tempfile::tempdir().unwrap();
		let app = App::open(dir.path().join("root"), Models::default()).unwrap();
		(dir, app)
	}

	fn inbox(app: &App) -> Vec<String> {
		let mut names: Vec<String> = std::fs::read_dir(app.library.inbox())
			.unwrap()
			.map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
			.collect();
		names.sort();
		names
	}

	fn mail(app: &App, names: &[&str]) -> Result<i64> {
		let hint = MailHint {
			mail: MailSource {
				account: "home".into(),
				folder: "INBOX".into(),
				uidvalidity: 1,
				uid: 1,
				message_id: None,
				from: None,
				subject: None,
				date: None,
			},
			area: None,
			tags: Vec::new(),
		};
		let row = MailRecord {
			account: "home".into(),
			folder: "INBOX".into(),
			uidvalidity: 1,
			uid: 1,
			message_id: None,
			sender: None,
			subject: None,
			received: None,
			status: MailStatus::Ingested,
			files: names.len() as u32,
			detail: None,
			error: None,
			takes: String::new(),
			at: time::OffsetDateTime::UNIX_EPOCH,
		};
		let files = names
			.iter()
			.map(|name| Picked {
				name: (*name).to_string(),
				bytes: name.as_bytes().to_vec(),
			})
			.collect();
		crate::mail::deliver(app, &row, files, &hint, Some("sam"))
	}

	fn remote(app: &App, name: &str) -> Result<()> {
		let row = ConnectorItemRecord {
			connector: "site".into(),
			remote_id: "1".into(),
			sha256: Some(hash::sha256(name.as_bytes())),
			title: None,
			date: None,
			status: ConnectorItemStatus::Ingested,
			detail: None,
			error: None,
		};
		let hint = ConnectorHint {
			connector: ConnectorSource {
				name: "site".into(),
				kind: "site".into(),
				remote_id: "1".into(),
				title: None,
				date: None,
			},
			area: None,
			tags: Vec::new(),
		};
		crate::connectors::deliver(app, &row, name, name.as_bytes(), &hint, Some("sam"))
	}

	#[test]
	fn no_file_shows_before_its_owner_and_origin_are_recorded() {
		type Deliver = fn(&App);
		let deliveries: [(Deliver, &[&str]); 2] = [
			(
				|app| assert!(mail(app, &["a.pdf", "b.pdf"]).unwrap() > 0),
				&["a.pdf", "b.pdf"],
			),
			(|app| remote(app, "c.pdf").unwrap(), &["c.pdf"]),
		];
		for (deliver, names) in deliveries {
			let (_dir, app) = open();
			let recorded = |name: &str| {
				let sha256 = hash::sha256(name.as_bytes());
				assert_eq!(app.state.uploader(&sha256).unwrap().as_deref(), Some("sam"));
				assert!(
					app.state.mail_hint(&sha256).unwrap().is_some()
						|| app.state.connector_hint(&sha256).unwrap().is_some()
				);
			};
			std::thread::scope(|scope| {
				let delivering = scope.spawn(|| deliver(&app));
				let give_up = std::time::Instant::now() + Duration::from_secs(20);
				let shown = loop {
					let shown = inbox(&app).into_iter().find(|name| !name.starts_with('.'));
					if shown.is_some() || std::time::Instant::now() > give_up {
						break shown;
					}
				};
				recorded(&shown.unwrap());
				delivering.join().unwrap();
			});
			assert_eq!(inbox(&app), names);
			names.iter().for_each(|name| recorded(name));
		}
	}

	#[test]
	fn a_failed_delivery_says_when_a_file_of_it_stays() {
		let (_dir, app) = open();
		for changed in [false, true] {
			let mut delivery = Delivery::new(&app);
			delivery.write("a.pdf", b"a").unwrap();
			delivery.write(&"x".repeat(300), b"b").unwrap();
			if changed {
				// As if another program had written over it: it is not ours to take out.
				delivery.files[0].sha256 = hash::sha256(b"another");
			}
			assert_eq!(delivery.place().unwrap_err().left, changed);
			assert_eq!(inbox(&app).len(), usize::from(changed));
		}
	}

	#[test]
	fn a_delivery_that_fails_leaves_nothing_behind() {
		let (_dir, app) = open();
		let too_long = "x".repeat(300);
		assert!(mail(&app, &["a.pdf", &too_long, "b.pdf"]).is_err());
		assert!(remote(&app, &too_long).is_err());
		assert!(inbox(&app).is_empty(), "{:?}", inbox(&app));
		for name in ["a.pdf", &too_long, "b.pdf"] {
			let sha256 = hash::sha256(name.as_bytes());
			assert_eq!(app.state.uploader(&sha256).unwrap(), None);
			assert!(app.state.mail_hint(&sha256).unwrap().is_none());
			assert!(app.state.connector_hint(&sha256).unwrap().is_none());
		}
	}
}
