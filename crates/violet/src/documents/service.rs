//! Every change a user can make to a filed document. The HTTP API and the CLI both call these.
//! Each one holds the index lock from start to end; reading a document again, which waits for
//! the model in between, is `pipeline::reanalyze`.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};

use uuid::Uuid;
use violet_core::{
	Action, DatePrecision, DuplicateCopy, Entry, Fact, Index, Library, PageText, Sidecar, Source,
	hash, naming,
};
use violet_model::{parse_amount, read_document_date};

use super::types::{Changed, DocumentView, DuplicateView, Patch, SplitResult};
use crate::auth::{Actor, User};
use crate::cache::PageKey;
use crate::change::{Change, extension_of, free_path, load, preserve, unchanged};
use crate::{App, Error, Result};

fn changed(
	app: &App,
	index: &Index,
	entry: &Entry,
	path: PathBuf,
	sidecar: Sidecar,
) -> Result<Changed<DocumentView>> {
	Ok(Changed {
		entry: Some(entry.id),
		result: view(&app.library, index, path, sidecar)?,
	})
}

pub(crate) fn local(app: &App) -> Result<User> {
	app.auth.local()
}

fn view(library: &Library, index: &Index, path: PathBuf, sidecar: Sidecar) -> Result<DocumentView> {
	let size = fs::metadata(library.library_dir().join(&path))?.len();
	let duplicates = index.duplicates_of(sidecar.id)?;
	Ok(DocumentView {
		path,
		size,
		sidecar,
		duplicates,
	})
}

fn require_pdf(path: &Path) -> Result<()> {
	if extension_of(path) == "pdf" {
		Ok(())
	} else {
		Err(Error::Invalid(format!("{} is not a PDF", path.display())))
	}
}

fn clean(text: &str) -> String {
	text.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn required(field: &str, value: &str) -> Result<String> {
	let value = clean(value);
	if value.is_empty() {
		return Err(Error::Invalid(format!("{field} must not be empty")));
	}
	Ok(value)
}

fn clean_tags(tags: &[String]) -> Vec<String> {
	let mut seen = HashSet::new();
	tags.iter()
		.map(|tag| clean(tag))
		.filter(|tag| !tag.is_empty() && seen.insert(tag.to_lowercase()))
		.collect()
}

fn clean_facts(facts: Vec<Fact>) -> Result<Vec<Fact>> {
	facts
		.into_iter()
		.map(|fact| {
			let key = required("fact key", &fact.key)?;
			let value = clean(&fact.value);
			let mut currency = fact
				.currency
				.map(|currency| clean(&currency).to_uppercase())
				.filter(|currency| !currency.is_empty());
			let mut amount_minor = fact.amount_minor;
			if amount_minor.is_none()
				&& let Some(amount) = parse_amount(&value, currency.as_deref())
			{
				amount_minor = Some(amount.minor);
				currency = Some(amount.currency);
			}
			Ok(Fact {
				key,
				value,
				amount_minor,
				currency,
			})
		})
		.collect()
}

pub fn document(app: &App, id: Uuid) -> Result<DocumentView> {
	let index = app.index();
	let (path, sidecar) = load(&index, id)?;
	view(&app.library, &index, path, sidecar)
}

/// Absolute path, library-relative path and sidecar of a document.
pub fn document_file(app: &App, id: Uuid) -> Result<(PathBuf, PathBuf, Sidecar)> {
	let (path, sidecar) = load(&app.index(), id)?;
	let absolute = app.library.library_dir().join(&path);
	if !absolute.is_file() {
		return Err(Error::NotFound(format!("file of document {id}")));
	}
	Ok((absolute, path, sidecar))
}

/// One page as PNG with its longest side `width` pixels, and a tag that changes with the
/// file.
pub fn page_png(
	app: &App,
	id: Uuid,
	page: u32,
	width: u32,
) -> Result<(std::sync::Arc<Vec<u8>>, String)> {
	let (absolute, path, sidecar) = document_file(app, id)?;
	if extension_of(&path) != "pdf" {
		return Err(Error::NotFound(format!(
			"document {id} has no pages to show"
		)));
	}
	if width == 0 || width > violet_pdf::MAX_RENDER_SIDE {
		return Err(Error::Invalid(format!(
			"w must be in 1..={}",
			violet_pdf::MAX_RENDER_SIDE
		)));
	}
	let tag = format!("\"{}-{page}-{width}\"", sidecar.sha256);
	let key = PageKey {
		id,
		page,
		width,
		sha256: sidecar.sha256,
	};
	if let Some(png) = app.pages.get(&key) {
		return Ok((png, tag));
	}
	let bytes = fs::read(absolute)?;
	let png = match violet_pdf::render_png(&bytes, page, width) {
		Ok(png) => std::sync::Arc::new(png),
		Err(error @ violet_pdf::Error::PageOutOfRange(..)) => {
			return Err(Error::NotFound(error.to_string()));
		}
		Err(error) => return Err(error.into()),
	};
	app.pages.put(key, png.clone());
	Ok((png, tag))
}

pub fn update(app: &App, id: Uuid, patch: Patch) -> Result<Changed<DocumentView>> {
	update_as(app, &local(app)?, id, patch)
}

pub fn update_as(app: &App, by: &User, id: Uuid, patch: Patch) -> Result<Changed<DocumentView>> {
	let mut index = app.index();
	let (from, before) = load(&index, id)?;
	let mut sidecar = before.clone();
	if let Some(title) = &patch.title {
		sidecar.title = required("title", title)?;
	}
	if let Some(area) = &patch.area {
		sidecar.area = required("area", area)?;
	}
	if let Some(doc_type) = &patch.doc_type {
		sidecar.doc_type = required("doc_type", doc_type)?;
	}
	if let Some(issuer) = &patch.issuer {
		sidecar.issuer = issuer
			.as_deref()
			.map(clean)
			.filter(|issuer| !issuer.is_empty());
	}
	if let Some(date) = &patch.date {
		let (date, precision) = match date.as_deref().map(str::trim) {
			None | Some("") => (None, DatePrecision::Day),
			Some(date) => read_document_date(date)
				.map(|(date, precision)| (Some(date), precision))
				.ok_or_else(|| Error::Invalid(format!("{date} is not a date")))?,
		};
		sidecar.date = date;
		sidecar.date_precision = precision;
	}
	if let Some(tags) = &patch.tags {
		sidecar.tags = clean_tags(tags);
	}
	if let Some(facts) = patch.facts {
		sidecar.facts = clean_facts(facts)?;
	}
	if sidecar == before {
		return Ok(Changed {
			entry: None,
			result: view(&app.library, &index, from, sidecar)?,
		});
	}
	sidecar.confidence = 1.0;
	sidecar.updated_at = app.now();
	let summary = |from: &Path, to: &Path| {
		if from == to {
			format!("Edited {}", to.display())
		} else {
			format!("Moved {} to {}", from.display(), to.display())
		}
	};
	store_metadata(
		app,
		&mut index,
		&by.actor(),
		(from, before),
		sidecar,
		summary,
	)
}

/// Writes changed metadata, renames and moves the file to match and journals the change.
fn store_metadata(
	app: &App,
	index: &mut Index,
	actor: &Actor,
	(from, before): (PathBuf, Sidecar),
	sidecar: Sidecar,
	summary: impl FnOnce(&Path, &Path) -> String,
) -> Result<Changed<DocumentView>> {
	let wanted = naming::document_path(&sidecar, &extension_of(&from));
	let to = free_path(&app.library, &wanted, Some(&from));
	let mut change = Change::begin(app, index)?;
	change.relocate(&from, &to, &sidecar, &before)?;
	let summary = summary(&from, &to);
	let action = Action::Update {
		document: sidecar.id,
		from,
		to: to.clone(),
		before: Box::new(before),
	};
	let entry = change.commit(actor, action, summary)?;
	changed(app, index, &entry, to, sidecar)
}

/// Replaces the metadata of a document with what a new analysis of its text decided.
/// Refused with a conflict when the document is no longer the one that was analysed.
pub fn apply_analysis(
	app: &App,
	analysed: &Sidecar,
	sidecar: Sidecar,
) -> Result<Changed<DocumentView>> {
	apply_analysis_as(app, &local(app)?, analysed, sidecar)
}

pub fn apply_analysis_as(
	app: &App,
	by: &User,
	analysed: &Sidecar,
	mut sidecar: Sidecar,
) -> Result<Changed<DocumentView>> {
	let mut index = app.index();
	let (from, before) = load(&index, analysed.id)?;
	if before != *analysed {
		return Err(Error::Conflict(format!(
			"{} changed while it was read again",
			from.display()
		)));
	}
	if sidecar == before {
		return Ok(Changed {
			entry: None,
			result: view(&app.library, &index, from, sidecar)?,
		});
	}
	sidecar.updated_at = app.now();
	let summary = |from: &Path, to: &Path| {
		if from == to {
			format!("Read {} again", to.display())
		} else {
			format!("Read {} again, now {}", from.display(), to.display())
		}
	};
	store_metadata(
		app,
		&mut index,
		&by.agent(),
		(from, before),
		sidecar,
		summary,
	)
}

/// Files a document again from a new reading of its file, or of the file that replaces it:
/// `bytes` with extension `ext` and the metadata of `sidecar`, under the same id. Only the
/// sidecar changes when the bytes and the extension are the same; otherwise the old file
/// goes to `.originals/`. Refused with a conflict when the document is no longer the one
/// that was read.
pub fn refile(
	app: &App,
	analysed: &Sidecar,
	sidecar: Sidecar,
	bytes: &[u8],
	ext: &str,
	replaced_by: Option<&str>,
) -> Result<Changed<DocumentView>> {
	refile_as(
		app,
		&local(app)?,
		analysed,
		sidecar,
		bytes,
		ext,
		replaced_by,
	)
}

pub fn refile_as(
	app: &App,
	by: &User,
	analysed: &Sidecar,
	mut sidecar: Sidecar,
	bytes: &[u8],
	ext: &str,
	replaced_by: Option<&str>,
) -> Result<Changed<DocumentView>> {
	let mut index = app.index();
	load(&index, analysed.id)?;
	let (from, before) = unchanged(app, &index, analysed.id)?;
	if before != *analysed {
		return Err(Error::Conflict(format!(
			"{} changed while it was read again",
			from.display()
		)));
	}
	let actor = if replaced_by.is_some() {
		by.actor()
	} else {
		by.agent()
	};
	let actor = &actor;
	let describe = |from: &Path, to: &Path| {
		let now = if from == to {
			String::new()
		} else {
			format!(", now {}", to.display())
		};
		match replaced_by {
			Some(name) => format!("Replaced {} with \"{name}\"{now}", from.display()),
			None => format!("Read the file of {} again{now}", from.display()),
		}
	};
	sidecar.sha256 = hash::sha256(bytes);
	if sidecar.sha256 == before.sha256 && extension_of(&from) == ext {
		if sidecar == before {
			return Ok(Changed {
				entry: None,
				result: view(&app.library, &index, from, sidecar)?,
			});
		}
		sidecar.updated_at = app.now();
		return store_metadata(app, &mut index, actor, (from, before), sidecar, describe);
	}
	sidecar.updated_at = app.now();
	let mut change = Change::begin(app, &mut index)?;
	let original = change.remove(&from, &before)?;
	let to = free_path(&app.library, &naming::document_path(&sidecar, ext), None);
	change.create(&to, bytes, &sidecar)?;
	let summary = describe(&from, &to);
	let action = Action::Replace {
		original,
		document: sidecar.id,
		from,
		to: to.clone(),
		before: Box::new(before),
	};
	let entry = change.commit(actor, action, summary)?;
	changed(app, &index, &entry, to, sidecar)
}

/// The sources of a document made of the pages `keep` (1-based, in order) of `parent`, which
/// has `total` pages.
fn sources_for(parent: &Sidecar, keep: &[u32], total: u32) -> Vec<Source> {
	let [source] = parent.sources.as_slice() else {
		return parent.sources.clone();
	};
	let origin: Vec<u32> = if source.pages.is_empty() {
		(1..=total).collect()
	} else {
		source.pages.clone()
	};
	if origin.len() != total as usize {
		return parent.sources.clone();
	}
	let pages = keep
		.iter()
		.filter_map(|page| origin.get(page.checked_sub(1)? as usize).copied())
		.collect();
	vec![Source {
		pages,
		..source.clone()
	}]
}

fn pages_for(parent: &Sidecar, keep: &[u32]) -> Vec<PageText> {
	keep.iter()
		.enumerate()
		.filter_map(|(position, number)| {
			let page = parent.pages.iter().find(|page| page.number == *number)?;
			Some(PageText {
				number: position as u32 + 1,
				..page.clone()
			})
		})
		.collect()
}

fn list(pages: &[u32]) -> String {
	pages
		.iter()
		.map(u32::to_string)
		.collect::<Vec<_>>()
		.join(", ")
}

/// Cuts a PDF into one new document per group of pages; the original goes to `.originals/`.
/// Split groups must hold every page exactly once: leaving pages out is `delete_pages`.
fn covers_once(groups: &[Vec<u32>], total: u32) -> Result<()> {
	let mut seen = vec![false; total as usize];
	for group in groups {
		if group.is_empty() {
			return Err(Error::Invalid("a split group is empty".into()));
		}
		for &page in group {
			let Some(slot) = page.checked_sub(1).and_then(|at| seen.get_mut(at as usize)) else {
				return Err(Error::Invalid(format!(
					"page {page} is not in the document (1..={total})"
				)));
			};
			if std::mem::replace(slot, true) {
				return Err(Error::Invalid(format!(
					"page {page} is in more than one group"
				)));
			}
		}
	}
	let missing: Vec<String> = (1..=total)
		.filter(|page| !seen[*page as usize - 1])
		.map(|page| page.to_string())
		.collect();
	if !missing.is_empty() {
		return Err(Error::Invalid(format!(
			"pages missing from the groups: {}; remove pages with delete-pages",
			missing.join(", ")
		)));
	}
	Ok(())
}

pub fn split(app: &App, id: Uuid, groups: &[Vec<u32>]) -> Result<Changed<SplitResult>> {
	split_as(app, &local(app)?, id, groups)
}

pub fn split_as(
	app: &App,
	by: &User,
	id: Uuid,
	groups: &[Vec<u32>],
) -> Result<Changed<SplitResult>> {
	let mut index = app.index();
	let (from, parent) = load(&index, id)?;
	require_pdf(&from)?;
	if groups.is_empty() {
		return Err(Error::Invalid("groups must not be empty".into()));
	}
	let bytes = fs::read(app.library.library_dir().join(&from))?;
	let total = violet_pdf::page_count(&bytes)?;
	covers_once(groups, total)?;
	let parts = violet_pdf::split(&bytes, groups)?;
	let at = app.now();
	let mut change = Change::begin(app, &mut index)?;
	let mut into = Vec::with_capacity(parts.len());
	for (position, (part, pages)) in parts.iter().zip(groups).enumerate() {
		let mut sidecar = parent.clone();
		sidecar.id = Uuid::new_v4();
		if groups.len() > 1 {
			sidecar.title = format!("{} ({}/{})", parent.title, position + 1, groups.len());
		}
		sidecar.pages = pages_for(&parent, pages);
		sidecar.sources = sources_for(&parent, pages, total);
		sidecar.sha256 = hash::sha256(part);
		sidecar.created_at = at;
		sidecar.updated_at = at;
		let path = free_path(&app.library, &naming::document_path(&sidecar, "pdf"), None);
		change.create(&path, part, &sidecar)?;
		into.push((sidecar, path));
	}
	let original = change.remove(&from, &parent)?;
	let into = into
		.into_iter()
		.map(|(sidecar, path)| {
			let wanted = naming::document_path(&sidecar, "pdf");
			Ok((sidecar.id, change.rename(&path, &wanted, &sidecar)?))
		})
		.collect::<Result<Vec<_>>>()?;
	let summary = format!("Split {} into {} documents", from.display(), into.len());
	let documents = into.iter().map(|(id, _)| *id).collect();
	let action = Action::Split {
		original,
		from: (id, from),
		into,
	};
	let entry = change.commit(by.actor(), action, summary)?;
	Ok(Changed {
		entry: Some(entry.id),
		result: SplitResult { documents },
	})
}

fn edit_pages(
	app: &App,
	by: &User,
	id: Uuid,
	detail: String,
	edit: impl FnOnce(&[u8], &mut Sidecar) -> Result<Vec<u8>>,
) -> Result<Changed<DocumentView>> {
	let mut index = app.index();
	let (path, mut sidecar) = load(&index, id)?;
	require_pdf(&path)?;
	let bytes = fs::read(app.library.library_dir().join(&path))?;
	let before = sidecar.clone();
	let edited = edit(&bytes, &mut sidecar)?;
	let original = preserve(&app.library, &path, &bytes, &before)?;
	sidecar.sha256 = hash::sha256(&edited);
	sidecar.updated_at = app.now();
	let mut change = Change::begin(app, &mut index)?;
	change.replace(&path, &edited, &sidecar, &before, original.clone())?;
	let summary = format!("{detail} of {}", path.display());
	let action = Action::EditPages {
		original,
		document: (id, path.clone()),
		detail,
	};
	let entry = change.commit(by.actor(), action, summary)?;
	changed(app, &index, &entry, path, sidecar)
}

pub fn rotate(app: &App, id: Uuid, pages: &[u32], degrees: i32) -> Result<Changed<DocumentView>> {
	rotate_as(app, &local(app)?, id, pages, degrees)
}

pub fn rotate_as(
	app: &App,
	by: &User,
	id: Uuid,
	pages: &[u32],
	degrees: i32,
) -> Result<Changed<DocumentView>> {
	if pages.is_empty() {
		return Err(Error::Invalid("pages must not be empty".into()));
	}
	if degrees % 360 == 0 {
		return Err(Error::Invalid("degrees must turn the page".into()));
	}
	let detail = format!("Rotated pages {} by {degrees}°", list(pages));
	edit_pages(app, by, id, detail, |bytes, _| {
		Ok(violet_pdf::rotate(bytes, pages, degrees)?)
	})
}

pub fn delete_pages(app: &App, id: Uuid, pages: &[u32]) -> Result<Changed<DocumentView>> {
	delete_pages_as(app, &local(app)?, id, pages)
}

pub fn delete_pages_as(
	app: &App,
	by: &User,
	id: Uuid,
	pages: &[u32],
) -> Result<Changed<DocumentView>> {
	if pages.is_empty() {
		return Err(Error::Invalid("pages must not be empty".into()));
	}
	let detail = format!("Deleted pages {}", list(pages));
	edit_pages(app, by, id, detail, |bytes, sidecar| {
		let total = violet_pdf::page_count(bytes)?;
		let edited = violet_pdf::delete_pages(bytes, pages)?;
		let keep: Vec<u32> = (1..=total).filter(|page| !pages.contains(page)).collect();
		sidecar.sources = sources_for(sidecar, &keep, total);
		sidecar.pages = pages_for(sidecar, &keep);
		Ok(edited)
	})
}

/// Takes a document out of the library; its file and sidecar go to `.originals/`. Returns
/// the journal entry.
pub fn delete(app: &App, id: Uuid) -> Result<Uuid> {
	delete_as(app, &local(app)?, id)
}

pub fn delete_as(app: &App, by: &User, id: Uuid) -> Result<Uuid> {
	let mut index = app.index();
	let (path, sidecar) = load(&index, id)?;
	let mut change = Change::begin(app, &mut index)?;
	let original = change.remove(&path, &sidecar)?;
	let summary = format!("Deleted {}", path.display());
	let action = Action::Delete {
		original,
		document: (id, path),
		sidecar: Box::new(sidecar),
	};
	Ok(change.commit(by.actor(), action, summary)?.id)
}

/// The pairs of near-duplicates, newest first.
pub fn duplicates(app: &App) -> Result<Vec<[DuplicateView; 2]>> {
	let pairs = app.index().duplicates()?;
	let view = |copy: DuplicateCopy| {
		let size = fs::metadata(app.library.library_dir().join(&copy.hit.path))
			.ok()
			.map(|meta| meta.len());
		DuplicateView { copy, size }
	};
	Ok(pairs.into_iter().map(|[a, b]| [view(a), view(b)]).collect())
}

/// Records in both sidecars that `id` and `of` are not copies of one another, so they are no
/// longer flagged as near-duplicates.
pub fn not_duplicate(app: &App, id: Uuid, of: Uuid) -> Result<Changed<DocumentView>> {
	not_duplicate_as(app, &local(app)?, id, of)
}

pub fn not_duplicate_as(app: &App, by: &User, id: Uuid, of: Uuid) -> Result<Changed<DocumentView>> {
	if id == of {
		return Err(Error::Invalid(
			"a document is not a duplicate of itself".into(),
		));
	}
	let mut index = app.index();
	let (path, sidecar) = load(&index, id)?;
	let (other_path, other) = load(&index, of)?;
	if sidecar.not_duplicates.contains(&of) && other.not_duplicates.contains(&id) {
		return Ok(Changed {
			entry: None,
			result: view(&app.library, &index, path, sidecar)?,
		});
	}
	let at = app.now();
	let marked = |mut sidecar: Sidecar, other: Uuid| {
		if !sidecar.not_duplicates.contains(&other) {
			sidecar.not_duplicates.push(other);
			sidecar.updated_at = at;
		}
		sidecar
	};
	let first = marked(sidecar.clone(), of);
	let second = marked(other.clone(), id);
	let mut change = Change::begin(app, &mut index)?;
	change.relocate(&path, &path, &first, &sidecar)?;
	change.relocate(&other_path, &other_path, &second, &other)?;
	let summary = format!(
		"{} and {} are not duplicates",
		path.display(),
		other_path.display()
	);
	let action = Action::NotDuplicate {
		documents: vec![(id, path.clone()), (of, other_path)],
		before: vec![sidecar, other],
	};
	let entry = change.commit(by.actor(), action, summary)?;
	changed(app, &index, &entry, path, first)
}

/// Joins PDFs in the order given into a new document that takes the metadata of the first.
pub fn merge(app: &App, ids: &[Uuid]) -> Result<Changed<DocumentView>> {
	merge_as(app, &local(app)?, ids)
}

pub fn merge_as(app: &App, by: &User, ids: &[Uuid]) -> Result<Changed<DocumentView>> {
	let distinct: HashSet<&Uuid> = ids.iter().collect();
	if ids.len() < 2 || distinct.len() != ids.len() {
		return Err(Error::Invalid(
			"merge needs at least two different documents".into(),
		));
	}
	let mut index = app.index();
	let mut parents = Vec::with_capacity(ids.len());
	for id in ids {
		let (path, sidecar) = load(&index, *id)?;
		require_pdf(&path)?;
		let bytes = fs::read(app.library.library_dir().join(&path))?;
		parents.push((path, sidecar, bytes));
	}
	let slices: Vec<&[u8]> = parents
		.iter()
		.map(|(_, _, bytes)| bytes.as_slice())
		.collect();
	let merged = violet_pdf::merge(&slices)?;

	let at = app.now();
	let mut sidecar = parents[0].1.clone();
	sidecar.id = Uuid::new_v4();
	sidecar.pages.clear();
	sidecar.sources.clear();
	sidecar.sha256 = hash::sha256(&merged);
	sidecar.created_at = at;
	sidecar.updated_at = at;
	let mut offset = 0;
	for (_, parent, bytes) in &parents {
		sidecar
			.pages
			.extend(parent.pages.iter().map(|page| PageText {
				number: page.number + offset,
				..page.clone()
			}));
		offset += violet_pdf::page_count(bytes)?;
		for source in &parent.sources {
			if sidecar.sources.contains(source) {
				continue;
			}
			match sidecar.sources.last_mut() {
				Some(last)
					if last.sha256 == source.sha256
						&& last.original_name == source.original_name
						&& last.mail == source.mail
						&& last.connector == source.connector
						&& !last.pages.is_empty()
						&& !source.pages.is_empty() =>
				{
					let fresh: Vec<u32> = source
						.pages
						.iter()
						.filter(|page| !last.pages.contains(page))
						.copied()
						.collect();
					last.pages.extend(fresh);
				}
				_ => sidecar.sources.push(source.clone()),
			}
		}
		for tag in &parent.tags {
			if !sidecar.tags.contains(tag) {
				sidecar.tags.push(tag.clone());
			}
		}
	}

	let wanted = naming::document_path(&sidecar, "pdf");
	let path = free_path(&app.library, &wanted, None);
	let mut change = Change::begin(app, &mut index)?;
	change.create(&path, &merged, &sidecar)?;
	let mut originals = Vec::with_capacity(parents.len());
	for (parent_path, parent, _) in &parents {
		let original = change.remove(parent_path, parent)?;
		originals.push((original, parent.id, parent_path.clone()));
	}
	let path = change.rename(&path, &wanted, &sidecar)?;
	let summary = format!(
		"Merged {} documents into {}",
		originals.len(),
		path.display()
	);
	let action = Action::Merge {
		originals,
		into: (sidecar.id, path.clone()),
	};
	let entry = change.commit(by.actor(), action, summary)?;
	changed(app, &index, &entry, path, sidecar)
}
