//! What happened to a library, and taking it back.

use std::collections::{HashMap, HashSet};
use std::fs;
use std::path::{Path, PathBuf};

use uuid::Uuid;
use violet_core::{Action, Entry, Index, Sidecar, hash};

use super::types::ActivityItem;
use crate::auth::User;
use crate::change::{
	Change, free_path, known_settings, original_bytes, original_sidecar, preserve, record,
	settings_path, unchanged,
};
use crate::documents::local;
use crate::{App, Error, Result};

fn touched(action: &Action) -> Vec<Uuid> {
	match action {
		Action::Ingest { documents, .. } => documents.iter().map(|(id, _)| *id).collect(),
		Action::Split { from, into, .. } => std::iter::once(from.0)
			.chain(into.iter().map(|(id, _)| *id))
			.collect(),
		Action::Merge { originals, into } => originals
			.iter()
			.map(|(_, id, _)| *id)
			.chain([into.0])
			.collect(),
		Action::EditPages { document, .. } | Action::Delete { document, .. } => vec![document.0],
		Action::Update { document, .. } | Action::Replace { document, .. } => vec![*document],
		Action::NotDuplicate { documents, .. } => documents.iter().map(|(id, _)| *id).collect(),
		Action::Duplicate { .. } | Action::Undo { .. } | Action::Settings { .. } => Vec::new(),
	}
}

fn settings_file(action: &Action) -> Option<&str> {
	match action {
		Action::Settings { file, .. } => Some(file),
		_ => None,
	}
}

/// Whether `by` may see an entry of their library: every one, but changes of the settings only
/// when they are an admin.
fn sees_entry(by: &User, entries: &HashMap<Uuid, &Entry>, entry: &Entry) -> bool {
	match &entry.action {
		Action::Settings { .. } => by.is_admin(),
		Action::Undo { entry: target } => entries.get(target).is_some_and(|target| {
			!matches!(target.action, Action::Undo { .. }) && sees_entry(by, entries, target)
		}),
		_ => true,
	}
}

pub(crate) fn undone(entries: &[Entry]) -> HashSet<Uuid> {
	entries
		.iter()
		.filter_map(|entry| match entry.action {
			Action::Undo { entry } => Some(entry),
			_ => None,
		})
		.collect()
}

/// The first later change, not undone, to a document that entry `position` touched.
fn blocker<'a>(entries: &'a [Entry], undone: &HashSet<Uuid>, position: usize) -> Option<&'a Entry> {
	let ids = touched(&entries[position].action);
	let file = settings_file(&entries[position].action);
	entries[position + 1..].iter().find(|later| {
		!undone.contains(&later.id)
			&& (touched(&later.action).iter().any(|id| ids.contains(id))
				|| (file.is_some() && settings_file(&later.action) == file))
	})
}

/// Newest first; an entry is undoable until it is undone or a later change builds on it.
pub fn activity(app: &App, limit: usize) -> Result<Vec<ActivityItem>> {
	activity_as(app, &local(app)?, limit)
}

/// The entries `by` may see, newest first; undoable only by those who may undo them.
pub fn activity_as(app: &App, by: &User, limit: usize) -> Result<Vec<ActivityItem>> {
	let entries = app.journal().entries()?;
	let undone = undone(&entries);
	let by_id: HashMap<Uuid, &Entry> = entries.iter().map(|entry| (entry.id, entry)).collect();
	let mut items = Vec::new();
	for position in (0..entries.len()).rev() {
		if items.len() >= limit {
			break;
		}
		let entry = &entries[position];
		if !sees_entry(by, &by_id, entry) {
			continue;
		}
		let is_undone = undone.contains(&entry.id);
		let undoable = !is_undone
			&& !matches!(entry.action, Action::Undo { .. })
			&& blocker(&entries, &undone, position).is_none()
			&& settings_file(&entry.action).is_none_or(known_settings);
		items.push(ActivityItem {
			entry: entry.clone(),
			undone: is_undone,
			undoable,
		});
	}
	Ok(items)
}

/// The documents as they are now, refusing when any changed since it was filed.
fn filed(
	app: &App,
	index: &Index,
	documents: &[(Uuid, PathBuf)],
) -> Result<Vec<(PathBuf, Sidecar)>> {
	documents
		.iter()
		.map(|(id, _)| unchanged(app, index, *id))
		.collect()
}

fn remove_all(change: &mut Change, current: &[(PathBuf, Sidecar)]) -> Result<()> {
	for (path, sidecar) in current {
		change.remove(path, sidecar)?;
	}
	Ok(())
}

fn restore(change: &mut Change, path: &Path, original: &str, sidecar: &Sidecar) -> Result<PathBuf> {
	let library = &change.app.library;
	let bytes = original_bytes(library, original)?;
	let target = free_path(library, path, None);
	change.create(&target, &bytes, sidecar)?;
	Ok(target)
}

/// Reverses one journal entry and appends the `undo` entry. Refused with a conflict when
/// the entry was already undone, a later change builds on it, or a file it would replace is
/// not the one it left.
pub fn undo(app: &App, entry_id: Uuid) -> Result<Entry> {
	undo_as(app, &local(app)?, entry_id)
}

pub fn undo_as(app: &App, by: &User, entry_id: Uuid) -> Result<Entry> {
	let _settings = app.auth.settings_lock();
	let mut index = app.index();
	let entries = app.journal().entries()?;
	let by_id: HashMap<Uuid, &Entry> = entries.iter().map(|entry| (entry.id, entry)).collect();
	let position = entries
		.iter()
		.position(|entry| entry.id == entry_id)
		.ok_or_else(|| Error::NotFound(format!("entry {entry_id}")))?;
	let entry = &entries[position];
	if !sees_entry(by, &by_id, entry) {
		return Err(Error::NotFound(format!("entry {entry_id}")));
	}
	let actor = by.actor();
	let undone = undone(&entries);
	if undone.contains(&entry_id) {
		return Err(Error::Conflict("already undone".into()));
	}
	if let Some(later) = blocker(&entries, &undone, position) {
		return Err(Error::Conflict(format!(
			"changed since: undo \"{}\" first",
			later.summary
		)));
	}
	let library = &app.library;
	let summary = format!("Undid: {}", entry.summary);
	let undo = Action::Undo { entry: entry_id };
	match &entry.action {
		Action::Undo { .. } => Err(Error::Conflict("an undo cannot be undone".into())),
		Action::Duplicate { .. } => record(app, &actor, undo, summary),
		Action::Settings {
			file,
			original,
			sha256,
		} => {
			let current = match fs::read(settings_path(app, file)?) {
				Ok(bytes) => Some(hash::sha256(&bytes)),
				Err(error) if error.kind() == std::io::ErrorKind::NotFound => None,
				Err(error) => return Err(error.into()),
			};
			if current != *sha256 {
				return Err(Error::Conflict(format!("{file} changed since")));
			}
			let before = original
				.as_deref()
				.map(|original| original_bytes(library, original))
				.transpose()?;
			let mut change = Change::begin(app, &mut index)?;
			change.settings(file, before.as_deref())?;
			change.commit(&actor, undo, summary)
		}
		Action::Ingest { documents, .. } => {
			let current = filed(app, &index, documents)?;
			let mut change = Change::begin(app, &mut index)?;
			remove_all(&mut change, &current)?;
			change.commit(&actor, undo, summary)
		}
		Action::Split {
			original,
			from,
			into,
		} => {
			let sidecar = original_sidecar(library, original, from.0)?;
			original_bytes(library, original)?;
			let current = filed(app, &index, into)?;
			let mut change = Change::begin(app, &mut index)?;
			let restored = restore(&mut change, &from.1, original, &sidecar)?;
			remove_all(&mut change, &current)?;
			change.rename(&restored, &from.1, &sidecar)?;
			change.commit(&actor, undo, summary)
		}
		Action::Merge { originals, into } => {
			let mut sidecars = Vec::with_capacity(originals.len());
			for (original, id, _) in originals {
				original_bytes(library, original)?;
				sidecars.push(original_sidecar(library, original, *id)?);
			}
			let current = filed(app, &index, std::slice::from_ref(into))?;
			let mut change = Change::begin(app, &mut index)?;
			let mut restored = Vec::with_capacity(originals.len());
			for ((original, _, path), sidecar) in originals.iter().zip(&sidecars) {
				restored.push(restore(&mut change, path, original, sidecar)?);
			}
			remove_all(&mut change, &current)?;
			for ((_, _, path), (at, sidecar)) in
				originals.iter().zip(restored.iter().zip(&sidecars))
			{
				change.rename(at, path, sidecar)?;
			}
			change.commit(&actor, undo, summary)
		}
		Action::EditPages {
			original, document, ..
		} => {
			let before = original_sidecar(library, original, document.0)?;
			let bytes = original_bytes(library, original)?;
			let (path, edited) = unchanged(app, &index, document.0)?;
			let current = fs::read(library.library_dir().join(&path))?;
			let kept = preserve(library, &path, &current, &edited)?;
			let mut change = Change::begin(app, &mut index)?;
			change.replace(&path, &bytes, &before, &edited, kept)?;
			change.commit(&actor, undo, summary)
		}
		Action::Update {
			document,
			from,
			to,
			before,
		} => {
			let (path, current) = index
				.get(*document)?
				.ok_or_else(|| Error::Conflict(format!("document {document} no longer exists")))?;
			if path != *to {
				return Err(Error::Conflict(format!("{} moved since", to.display())));
			}
			let target = free_path(library, from, Some(&path));
			let mut change = Change::begin(app, &mut index)?;
			change.relocate(&path, &target, before, &current)?;
			change.commit(&actor, undo, summary)
		}
		Action::Replace {
			original,
			document,
			from,
			to,
			before,
		} => {
			original_bytes(library, original)?;
			let (path, current) = unchanged(app, &index, *document)?;
			if path != *to {
				return Err(Error::Conflict(format!("{} moved since", to.display())));
			}
			let mut change = Change::begin(app, &mut index)?;
			change.remove(&path, &current)?;
			restore(&mut change, from, original, before)?;
			change.commit(&actor, undo, summary)
		}
		Action::NotDuplicate { documents, before } => {
			let mut current = Vec::with_capacity(documents.len());
			for (id, at) in documents {
				let (path, sidecar) = index
					.get(*id)?
					.ok_or_else(|| Error::Conflict(format!("document {id} no longer exists")))?;
				if path != *at {
					return Err(Error::Conflict(format!("{} moved since", at.display())));
				}
				current.push((path, sidecar));
			}
			let mut change = Change::begin(app, &mut index)?;
			for ((path, sidecar), before) in current.iter().zip(before) {
				change.relocate(path, path, before, sidecar)?;
			}
			change.commit(&actor, undo, summary)
		}
		Action::Delete {
			original,
			document,
			sidecar,
		} => {
			if index.get(document.0)?.is_some() {
				return Err(Error::Conflict(format!(
					"document {} exists again",
					document.0
				)));
			}
			let mut change = Change::begin(app, &mut index)?;
			restore(&mut change, &document.1, original, sidecar)?;
			change.commit(&actor, undo, summary)
		}
	}
}
