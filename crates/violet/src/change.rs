//! How the files of a library change: every step is recorded before it is made, journaled at
//! the end and rolled back when it does not get there.

use std::fs;
use std::path::{Path, PathBuf};

use uuid::Uuid;
use violet_core::{Action, Entry, Index, Library, Pending, Sidecar, Step, hash, naming};

use crate::auth::{self, Actor};
use crate::{App, Error, Result};

pub fn extension_of(path: &Path) -> String {
	naming::extension(&path.file_name().unwrap_or_default().to_string_lossy()).unwrap_or_default()
}

/// `wanted`, or the next free ` (n)` name when a document or sidecar is already there.
pub fn free_path(library: &Library, wanted: &Path, own: Option<&Path>) -> PathBuf {
	let root = library.library_dir();
	naming::deconflict(wanted, |candidate| {
		if own == Some(candidate) {
			return false;
		}
		let path = root.join(candidate);
		path.exists() || Library::sidecar_path(&path).exists()
	})
}

/// Name under `.originals/` for content with this hash that came from `path`.
pub fn original_name(sha256: &str, path: &Path) -> String {
	Library::original_name(sha256, path)
}

pub fn record(
	app: &App,
	actor: impl Into<Actor>,
	action: Action,
	summary: String,
) -> Result<Entry> {
	let actor: Actor = actor.into();
	let entry = Entry {
		id: Uuid::new_v4(),
		at: app.now(),
		actor: actor.actor.clone(),
		on_behalf_of: actor.on_behalf_of.clone(),
		action,
		summary,
	};
	app.journal().append(&entry)?;
	tracing::info!(entry = %entry.id, %actor, summary = entry.summary, "journal");
	Ok(entry)
}

/// One change to the library. Each step is recorded in `.pending.json` before it is made. The
/// journal entry is appended by `commit`; dropped before that, the steps made so far are
/// rolled back, and those of a process that died are rolled back when the library is opened
/// next.
pub struct Change<'a> {
	pub(crate) app: &'a App,
	index: &'a mut Index,
	pending: Pending,
	committed: bool,
}

impl<'a> Change<'a> {
	pub fn begin(app: &'a App, index: &'a mut Index) -> Result<Self> {
		if let Some(pending) = app.journal().pending()? {
			settle(app, index, &pending).map_err(|error| {
				Error::Conflict(format!(
					"an earlier change did not finish and could not be rolled back: {error}"
				))
			})?;
		}
		Ok(Self {
			app,
			index,
			pending: Pending {
				entry: Uuid::new_v4(),
				steps: Vec::new(),
			},
			committed: false,
		})
	}

	pub fn index(&mut self) -> &mut Index {
		self.index
	}

	pub(crate) fn step(&mut self, step: Step) -> Result<()> {
		self.pending.steps.push(step);
		Ok(self.app.journal().set_pending(&self.pending)?)
	}

	/// Writes a new document at `path`, which must be free.
	pub fn create(&mut self, path: &Path, bytes: &[u8], sidecar: &Sidecar) -> Result<()> {
		self.step(Step::Create {
			document: (sidecar.id, path.to_path_buf()),
		})?;
		self.app.library.write_document(path, bytes, sidecar)?;
		self.index.upsert(path, sidecar)?;
		Ok(())
	}

	/// Moves a document into `.originals/` and returns its name there.
	pub fn remove(&mut self, path: &Path, sidecar: &Sidecar) -> Result<String> {
		let sha256 = hash::sha256_file(&self.app.library.library_dir().join(path))?;
		let original = original_name(&sha256, path);
		self.step(Step::Remove {
			original: original.clone(),
			document: (sidecar.id, path.to_path_buf()),
			sidecar: Box::new(sidecar.clone()),
		})?;
		self.app.library.stash_original(path)?;
		self.index.remove(sidecar.id)?;
		Ok(original)
	}

	/// Rewrites a document in place; `original` already holds the bytes it had.
	pub(crate) fn replace(
		&mut self,
		path: &Path,
		bytes: &[u8],
		sidecar: &Sidecar,
		before: &Sidecar,
		original: String,
	) -> Result<()> {
		self.step(Step::Replace {
			original,
			document: (sidecar.id, path.to_path_buf()),
			before: Box::new(before.clone()),
		})?;
		self.app.library.write_document(path, bytes, sidecar)?;
		self.index.upsert(path, sidecar)?;
		Ok(())
	}

	pub(crate) fn relocate(
		&mut self,
		from: &Path,
		to: &Path,
		sidecar: &Sidecar,
		before: &Sidecar,
	) -> Result<()> {
		self.step(Step::Move {
			document: sidecar.id,
			from: from.to_path_buf(),
			to: to.to_path_buf(),
			before: Box::new(before.clone()),
		})?;
		self.app.library.move_document(from, to)?;
		self.app.library.write_sidecar(to, sidecar)?;
		self.index.upsert(to, sidecar)?;
		Ok(())
	}

	/// Moves a document written while the ones it replaces were still there to the name it
	/// wanted, now that they are gone.
	pub(crate) fn rename(
		&mut self,
		path: &Path,
		wanted: &Path,
		sidecar: &Sidecar,
	) -> Result<PathBuf> {
		let target = free_path(&self.app.library, wanted, Some(path));
		if target != path {
			self.relocate(path, &target, sidecar, sidecar)?;
		}
		Ok(target)
	}

	/// Writes the settings file `file` of the server, or sets it aside when `bytes` is
	/// none; what it held before goes to `.originals/`, whose name is returned.
	pub fn settings(&mut self, file: &str, bytes: Option<&[u8]>) -> Result<Option<String>> {
		let path = settings_path(self.app, file)?;
		let original = match fs::read(&path) {
			Ok(current) => Some(stash_settings(&self.app.library, file, &current)?),
			Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
			Err(error) => return Err(error.into()),
		};
		self.step(Step::Settings {
			file: file.to_string(),
			original: original.clone(),
		})?;
		match bytes {
			Some(bytes) => write_atomic(&path, bytes)?,
			None if original.is_some() => fs::remove_file(&path)?,
			None => {}
		}
		Ok(original)
	}

	pub fn commit(
		mut self,
		actor: impl Into<Actor>,
		action: Action,
		summary: String,
	) -> Result<Entry> {
		let actor: Actor = actor.into();
		let entry = Entry {
			id: self.pending.entry,
			at: self.app.now(),
			actor: actor.actor.clone(),
			on_behalf_of: actor.on_behalf_of.clone(),
			action,
			summary,
		};
		self.app.journal().append(&entry)?;
		self.committed = true;
		if let Err(error) = self.app.journal().clear_pending() {
			tracing::warn!(%error, "pending change left behind after its journal entry");
		}
		tracing::info!(entry = %entry.id, %actor, summary = entry.summary, "journal");
		Ok(entry)
	}
}

pub(crate) fn known_settings(file: &str) -> bool {
	file == auth::USERS_FILE
}

/// A settings file of the server, next to the libraries; only the known ones.
pub(crate) fn settings_path(app: &App, file: &str) -> Result<PathBuf> {
	if !known_settings(file) {
		return Err(Error::Conflict(format!("{file} is not a settings file")));
	}
	Ok(app.auth.root().join(file))
}

/// Keeps a version of a settings file in `.originals/` as `<sha256>.<file>`.
fn stash_settings(library: &Library, file: &str, bytes: &[u8]) -> Result<String> {
	let name = format!("{}.{}", hash::sha256(bytes), file.trim_start_matches('.'));
	let originals = library.originals();
	fs::create_dir_all(&originals)?;
	let target = originals.join(&name);
	if !target.is_file() {
		write_atomic(&target, bytes)?;
	}
	Ok(name)
}

/// Puts a settings file back as `original` left it, or sets it aside when it did not exist.
fn restore_settings(app: &App, file: &str, original: Option<&str>) -> Result<()> {
	let library = &app.library;
	let path = settings_path(app, file)?;
	match original {
		Some(original) => write_atomic(&path, &original_bytes(library, original)?),
		None => match fs::read(&path) {
			Ok(current) => {
				stash_settings(library, file, &current)?;
				Ok(fs::remove_file(&path)?)
			}
			Err(error) if error.kind() == std::io::ErrorKind::NotFound => Ok(()),
			Err(error) => Err(error.into()),
		},
	}
}

impl Drop for Change<'_> {
	fn drop(&mut self) {
		if self.committed || self.pending.steps.is_empty() {
			return;
		}
		if let Err(error) = settle(self.app, self.index, &self.pending) {
			tracing::error!(%error, entry = %self.pending.entry, "a failed change could not be rolled back");
		}
	}
}

/// Finishes a pending change: kept when its entry reached the journal, rolled back otherwise.
fn settle(app: &App, index: &mut Index, pending: &Pending) -> Result<()> {
	let journal = app.journal();
	let journaled = journal
		.entries()?
		.iter()
		.any(|entry| entry.id == pending.entry);
	if !journaled {
		for step in pending.steps.iter().rev() {
			roll_back(app, index, step)?;
		}
		tracing::warn!(entry = %pending.entry, steps = pending.steps.len(), "rolled back a change that did not finish");
	}
	Ok(journal.clear_pending()?)
}

fn roll_back(app: &App, index: &mut Index, step: &Step) -> Result<()> {
	let library = &app.library;
	let exists = |path: &Path| library.library_dir().join(path).is_file();
	match step {
		Step::Create {
			document: (id, path),
		} => {
			library.discard(path, *id)?;
			index.remove(*id)?;
		}
		Step::Remove {
			original,
			document: (_, path),
			sidecar,
		} => {
			if !exists(path) {
				library.write_document(path, &original_bytes(library, original)?, sidecar)?;
			} else if !Library::sidecar_path(&library.library_dir().join(path)).is_file() {
				library.write_sidecar(path, sidecar)?;
			}
			index.upsert(path, sidecar)?;
		}
		Step::Replace {
			original,
			document: (_, path),
			before,
		} => {
			library.write_document(path, &original_bytes(library, original)?, before)?;
			index.upsert(path, before)?;
		}
		Step::Move {
			from, to, before, ..
		} => {
			if !exists(from) && exists(to) {
				library.move_document(to, from)?;
			}
			library.write_sidecar(from, before)?;
			index.upsert(from, before)?;
		}
		Step::Settings { file, original } => {
			restore_settings(app, file, original.as_deref())?;
		}
	}
	Ok(())
}

/// Rolls back a change that a process left unfinished; true when there was one.
pub fn recover(app: &App) -> Result<bool> {
	let mut index = app.index();
	let Some(pending) = app.journal().pending()? else {
		return Ok(false);
	};
	settle(app, &mut index, &pending)?;
	Ok(true)
}

/// A document of this library; the documents of other libraries do not exist here.
pub(crate) fn load(index: &Index, id: Uuid) -> Result<(PathBuf, Sidecar)> {
	index
		.get(id)?
		.ok_or_else(|| Error::NotFound(format!("document {id}")))
}

pub(crate) fn write_atomic(target: &Path, bytes: &[u8]) -> Result<()> {
	let temp = target.with_file_name(format!(".tmp-{}", Uuid::new_v4().simple()));
	let written = fs::write(&temp, bytes).and_then(|()| fs::rename(&temp, target));
	if written.is_err() {
		let _ = fs::remove_file(&temp);
	}
	Ok(written?)
}

/// Copies a document and its sidecar into `.originals/` and leaves it in place.
pub(crate) fn preserve(
	library: &Library,
	path: &Path,
	bytes: &[u8],
	sidecar: &Sidecar,
) -> Result<String> {
	let sha256 = hash::sha256(bytes);
	let name = original_name(&sha256, path);
	let originals = library.originals();
	fs::create_dir_all(&originals)?;
	let target = originals.join(&name);
	if !target.is_file() {
		write_atomic(&target, bytes)?;
	}
	library.stash_sidecar(&sha256, sidecar)?;
	Ok(name)
}

pub(crate) fn original_bytes(library: &Library, name: &str) -> Result<Vec<u8>> {
	let plain = Path::new(name).file_name().is_some_and(|file| file == name);
	if !plain {
		return Err(Error::Conflict(format!("{name} is not a stashed original")));
	}
	fs::read(library.originals().join(name))
		.map_err(|error| Error::Conflict(format!("original {name} is not available: {error}")))
}

pub(crate) fn original_sidecar(library: &Library, name: &str, id: Uuid) -> Result<Sidecar> {
	let sha256 = name.split('.').next().unwrap_or(name);
	let stashed = library.stashed_sidecars(sha256)?;
	if stashed.is_empty() {
		return Err(Error::Conflict(format!(
			"the sidecar of {name} is not available"
		)));
	}
	stashed
		.into_iter()
		.find(|sidecar| sidecar.id == id)
		.ok_or_else(|| {
			Error::Conflict(format!(
				"the stashed sidecar of {name} belongs to another document"
			))
		})
}

/// Writes or sets aside a settings file as one journaled change.
pub fn write_settings(
	app: &App,
	index: &mut Index,
	actor: &Actor,
	file: &str,
	bytes: Option<&[u8]>,
	summary: String,
) -> Result<Entry> {
	let mut change = Change::begin(app, index)?;
	let original = change.settings(file, bytes)?;
	let action = Action::Settings {
		file: file.to_string(),
		original,
		sha256: bytes.map(hash::sha256),
	};
	change.commit(actor, action, summary)
}

/// The document as the index knows it, refusing when it is gone or its file is not the one
/// the sidecar describes.
pub(crate) fn unchanged(app: &App, index: &Index, id: Uuid) -> Result<(PathBuf, Sidecar)> {
	let (path, sidecar) = index
		.get(id)?
		.ok_or_else(|| Error::Conflict(format!("document {id} no longer exists")))?;
	let absolute = app.library.library_dir().join(&path);
	let actual = hash::sha256_file(&absolute)
		.map_err(|error| Error::Conflict(format!("{}: {error}", path.display())))?;
	if actual != sidecar.sha256 {
		return Err(Error::Conflict(format!("{} changed since", path.display())));
	}
	Ok((path, sidecar))
}
