use std::path::PathBuf;

use serde::{Deserialize, Deserializer, Serialize};
use uuid::Uuid;
use violet_core::{DuplicateCopy, Fact, Sidecar};

use crate::Result;

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "Document"))]
pub struct DocumentView {
	/// Relative to `library/`.
	pub path: PathBuf,
	pub size: u64,
	pub sidecar: Sidecar,
	/// The near-duplicates of the document.
	pub duplicates: Vec<Uuid>,
}

/// The answer to a change, with the journal entry that can undo it (none when nothing had to
/// change).
#[derive(Debug, Clone, Serialize)]
pub struct Changed<T> {
	pub entry: Option<Uuid>,
	#[serde(flatten)]
	pub result: T,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct SplitResult {
	pub documents: Vec<Uuid>,
}

/// A metadata change; fields left out stay as they are, `null` clears `issuer` and `date`.
#[derive(Debug, Clone, Default, Deserialize)]
pub struct Patch {
	pub title: Option<String>,
	pub area: Option<String>,
	pub doc_type: Option<String>,
	#[serde(default, deserialize_with = "nullable")]
	pub issuer: Option<Option<String>>,
	#[serde(default, deserialize_with = "nullable")]
	pub date: Option<Option<String>>,
	pub tags: Option<Vec<String>>,
	pub facts: Option<Vec<Fact>>,
}

fn nullable<'de, D: Deserializer<'de>>(
	deserializer: D,
) -> Result<Option<Option<String>>, D::Error> {
	Option::<String>::deserialize(deserializer).map(Some)
}

/// One side of a pair of possible duplicates.
#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "DuplicateCopy"))]
pub struct DuplicateView {
	#[serde(flatten)]
	pub copy: DuplicateCopy,
	/// Bytes of the file; none when it cannot be read.
	pub size: Option<u64>,
}
