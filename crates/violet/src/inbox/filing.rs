//! Filings by the number a page gave them. The page keeps its pages until it hears `filed`, so
//! every answer here says only what is certain.

use std::sync::PoisonError;

use axum::body::Bytes;
use serde::Serialize;
use time::OffsetDateTime;
use uuid::Uuid;
use violet_core::{Filing, hash, naming};
use violet_pdf::{detect, images_to_pdf, page_count};

use super::delivery::{Delivery, Undelivered};
use crate::{App, Error, Result};

pub struct Given {
	pub name: String,
	pub bytes: Bytes,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "snake_case")]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "FilingState"))]
pub enum Ending {
	Filed,
	/// Never arrived whole, so far.
	Unknown,
	/// Stopped half way: the files may be in the inbox. Sent again, it ends as `filed`.
	Unsure,
	Cancelled,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "FilingAnswer"))]
pub struct Became {
	pub state: Ending,
	pub documents: u32,
	pub pages: u32,
}

impl From<Option<Filing>> for Became {
	fn from(known: Option<Filing>) -> Self {
		let nothing = |state| Self {
			state,
			documents: 0,
			pages: 0,
		};
		match known {
			None => nothing(Ending::Unknown),
			Some(Filing::Placing { .. }) => nothing(Ending::Unsure),
			Some(Filing::Cancelled) => nothing(Ending::Cancelled),
			Some(Filing::Filed {
				documents, pages, ..
			}) => Self {
				state: Ending::Filed,
				documents,
				pages,
			},
		}
	}
}

/// The files as they enter the inbox: all pictures as the pages of one PDF, the rest as given.
fn files(given: &[Given], now: OffsetDateTime) -> Result<(Vec<(String, Bytes)>, u32)> {
	let (pictures, others): (Vec<&Given>, Vec<&Given>) = given
		.iter()
		.partition(|file| detect(&file.bytes).is_image());
	let mut files = Vec::new();
	let mut pages = 0;
	if !pictures.is_empty() {
		let images: Vec<&[u8]> = pictures.iter().map(|file| &file.bytes[..]).collect();
		let pdf = images_to_pdf(&images)?;
		pages += page_count(&pdf)?;
		let format =
			time::macros::format_description!("[year]-[month]-[day] [hour][minute][second]");
		let taken = now.format(&format).unwrap_or_default();
		files.push((
			naming::sanitize(&format!("Photo {taken}.pdf")),
			Bytes::from(pdf),
		));
	}
	for file in others {
		pages += page_count(&file.bytes).unwrap_or(1);
		files.push((file.name.clone(), file.bytes.clone()));
	}
	Ok((files, pages))
}

fn digest(given: &[Given]) -> String {
	let content: String = given
		.iter()
		.map(|file| format!("{} {}\n", hash::sha256(&file.bytes), file.name))
		.collect();
	hash::sha256(content.as_bytes())
}

/// Files `given` once, however often it is asked with this number.
pub fn file(app: &App, uploader: Option<&str>, number: Uuid, given: &[Given]) -> Result<Became> {
	if given.is_empty() {
		return Err(Error::Invalid("no file field in the upload".into()));
	}
	if let Some(empty) = given.iter().find(|file| file.bytes.is_empty()) {
		return Err(Error::Invalid(format!("{} is empty", empty.name)));
	}
	let number = number.to_string();
	let digest = digest(given);
	let (files, pages) = files(given, app.now())?;
	let documents = files.len() as u32;

	let _one = app.filing.lock().unwrap_or_else(PoisonError::into_inner);
	let known = app
		.state
		.filing_begin(&number, &digest, app.now().unix_timestamp())?;
	match &known {
		Some(Filing::Cancelled) => {
			return Err(Error::Conflict(
				"this filing was thrown away: nothing was filed".into(),
			));
		}
		Some(Filing::Filed { digest: other, .. } | Filing::Placing { digest: other })
			if *other != digest =>
		{
			return Err(Error::Conflict(
				"this number belongs to another filing: nothing was filed".into(),
			));
		}
		Some(Filing::Filed { .. }) => return Ok(known.into()),
		// The same bytes twice in the inbox end as one document.
		Some(Filing::Placing { .. }) | None => {}
	}
	if let Err(undelivered) = place(app, uploader, &files) {
		return Err(not_placed(app, &number, known.is_none(), undelivered));
	}
	app.state.filing_done(&number, documents, pages)?;
	became_of(app, &number)
}

/// Frees the number only when it is certain that nothing of it is in the inbox.
fn not_placed(app: &App, number: &str, first: bool, undelivered: Undelivered) -> Error {
	if first
		&& !undelivered.left
		&& let Err(error) = app.state.filing_undone(number)
	{
		tracing::warn!(%error, "a filing that failed stays unsure");
	}
	undelivered.error
}

fn place(app: &App, uploader: Option<&str>, files: &[(String, Bytes)]) -> Result<(), Undelivered> {
	let mut delivery = Delivery::new(app);
	for (name, bytes) in files {
		let sha256 = delivery.write(name, bytes)?;
		if let Some(uploader) = uploader {
			app.state
				.set_uploader(&sha256, uploader)
				.map_err(Error::from)?;
		}
	}
	delivery.place()
}

fn became_of(app: &App, number: &str) -> Result<Became> {
	Ok(app.state.filing(number)?.into())
}

pub fn became(app: &App, number: Uuid) -> Result<Became> {
	became_of(app, &number.to_string())
}

/// Refuses the number from now on, also when its files are still on their way here. One that
/// was filed, or may have been, stays as it is.
pub fn cancel(app: &App, number: Uuid) -> Result<Became> {
	let known = app
		.state
		.filing_cancel(&number.to_string(), app.now().unix_timestamp())?;
	Ok(Some(known).into())
}

#[cfg(test)]
mod tests {
	use super::*;

	#[test]
	fn a_number_is_free_again_only_when_nothing_of_it_is_left() {
		let dir = tempfile::tempdir().unwrap();
		let app = App::open(dir.path().join("root"), crate::Models::default()).unwrap();
		for (first, left, state) in [
			(true, false, Ending::Unknown),
			(true, true, Ending::Unsure),
			(false, false, Ending::Unsure),
		] {
			let number = Uuid::new_v4();
			app.state.filing_begin(&number.to_string(), "d", 1).unwrap();
			let error = Error::Internal("the disk is full".into());
			not_placed(
				&app,
				&number.to_string(),
				first,
				Undelivered { error, left },
			);
			assert_eq!(became(&app, number).unwrap().state, state);
		}
	}
}
