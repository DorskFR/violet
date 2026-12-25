use std::path::Path as FsPath;
use std::sync::Arc;

use axum::body::Bytes;
use axum::extract::rejection::QueryRejection;
use axum::extract::{DefaultBodyLimit, Extension, Path, Query};
use axum::http::header::{
	CACHE_CONTROL, CONTENT_DISPOSITION, CONTENT_TYPE, ETAG, IF_NONE_MATCH, X_CONTENT_TYPE_OPTIONS,
};
use axum::http::{HeaderMap, HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;
use violet_core::Query as IndexQuery;
use violet_model::normalize_date;

use crate::app::blocking;
use crate::auth::User;
use crate::documents::{self, Patch};
use crate::http::{JsonBody, Tenant, UPLOAD_LIMIT, Upload, header_value, id, number};
use crate::inbox::router::upload_name;
use crate::{Error, Result, Server, pipeline};

pub fn router() -> Router<Arc<Server>> {
	Router::new()
		.route("/search", get(search))
		.route("/facets", get(facets))
		.route(
			"/documents/{id}",
			get(document).patch(update).delete(delete),
		)
		.route("/documents/{id}/file", get(file))
		.route("/documents/{id}/pages/{page}", get(page))
		.route("/documents/{id}/split", post(split))
		.route("/documents/{id}/rotate", post(rotate))
		.route("/documents/{id}/delete-pages", post(delete_pages))
		.route("/documents/{id}/reanalyze", post(reanalyze))
		.route("/documents/{id}/reread", post(reread))
		.route("/documents/{id}/not-duplicate", post(not_duplicate))
		.route("/duplicates", get(duplicates))
		.route(
			"/documents/{id}/replace",
			post(replace).layer(DefaultBodyLimit::max(UPLOAD_LIMIT)),
		)
		.route("/merge", post(merge))
}

const DEFAULT_PAGE_SIDE: u32 = 1200;

const MAX_PAGE_SIDE: u32 = 4096;

const MAX_SEARCH_LIMIT: u32 = 500;

const INLINE_TYPES: [&str; 6] = [
	"application/pdf",
	"image/png",
	"image/jpeg",
	"image/gif",
	"image/webp",
	"text/plain",
];

fn search_query(pairs: Vec<(String, String)>) -> Result<IndexQuery> {
	let mut query = IndexQuery::default();
	let mut thousandths = false;
	for (name, value) in pairs {
		if value.trim().is_empty() {
			continue;
		}
		let date = |value: &str| {
			normalize_date(value).ok_or_else(|| Error::Invalid(format!("{name} is not a date")))
		};
		match name.as_str() {
			"q" => query.text = Some(value),
			"area" => query.area = Some(value),
			"type" => query.doc_type = Some(value),
			"issuer" => query.issuer = Some(value),
			"tag" => query.tags.push(value),
			"from" => query.date_from = Some(date(&value)?),
			"to" => query.date_to = Some(date(&value)?),
			"min" => query.amount_min = Some(number(&name, &value)?),
			"max" => query.amount_max = Some(number(&name, &value)?),
			"unit" => {
				thousandths = match value.trim() {
					"minor" => false,
					"thousandth" => true,
					_ => return Err(Error::Invalid("unit is not minor or thousandth".into())),
				}
			}
			"currency" => query.currency = Some(value.trim().to_uppercase()),
			"limit" => query.limit = number::<u32>(&name, &value)?.min(MAX_SEARCH_LIMIT),
			"offset" => query.offset = number(&name, &value)?,
			_ => {}
		}
	}
	// An amount read from `q` later is in minor units, whatever `unit` says.
	if thousandths && (query.amount_min.is_some() || query.amount_max.is_some()) {
		query.minor_digits = Some(violet_model::currency_digits().collect());
	}
	Ok(query)
}

#[derive(serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "SearchResult"))]
pub(crate) struct SearchAnswer {
	#[serde(flatten)]
	result: violet_core::SearchResult,
	understood: violet_model::Understood,
}

async fn search(
	Extension(app): Tenant,
	pairs: Result<Query<Vec<(String, String)>>, QueryRejection>,
) -> Result<Json<SearchAnswer>> {
	let Query(pairs) = pairs.map_err(|error| Error::Invalid(error.body_text()))?;
	let mut query = search_query(pairs)?;
	let understood = violet_model::understand(&mut query);
	let result = blocking(&app, move |app| Ok(app.index().search(&query)?)).await?;
	Ok(Json(SearchAnswer { result, understood }))
}

async fn facets(Extension(app): Tenant) -> Result<Json<violet_core::Facets>> {
	Ok(Json(
		blocking(&app, move |app| Ok(app.index().facets()?)).await?,
	))
}

async fn document(
	Extension(app): Tenant,
	Path(raw): Path<String>,
) -> Result<Json<documents::DocumentView>> {
	let id = id(&raw)?;
	Ok(Json(
		blocking(&app, move |app| documents::document(app, id)).await?,
	))
}

/// `filename="..."` with only plain ASCII, plus the real name as `filename*`.
fn disposition(kind: &str, path: &FsPath) -> String {
	let name = path
		.file_name()
		.map(|name| name.to_string_lossy().into_owned())
		.unwrap_or_default();
	let ascii: String = name
		.chars()
		.map(|c| match c {
			'"' | '\\' | '/' => '_',
			c if c.is_ascii_graphic() || c == ' ' => c,
			_ => '_',
		})
		.collect();
	let mut encoded = String::new();
	for byte in name.bytes() {
		if byte.is_ascii_alphanumeric() || matches!(byte, b'-' | b'.' | b'_' | b'~') {
			encoded.push(byte as char);
		} else {
			encoded.push_str(&format!("%{byte:02X}"));
		}
	}
	format!("{kind}; filename=\"{ascii}\"; filename*=UTF-8''{encoded}")
}

async fn file(Extension(app): Tenant, Path(raw): Path<String>) -> Result<Response> {
	let id = id(&raw)?;
	let (absolute, relative, _) =
		blocking(&app, move |app| documents::document_file(app, id)).await?;
	let bytes = tokio::fs::read(&absolute).await?;
	let guessed = mime_guess::from_path(&relative).first_or_octet_stream();
	let guessed = match guessed.essence_str() {
		"text/markdown" => "text/plain",
		other => other,
	}
	.to_string();
	let (kind, content_type) = if INLINE_TYPES.contains(&guessed.as_str()) {
		let charset = if guessed == "text/plain" {
			"; charset=utf-8"
		} else {
			""
		};
		("inline", format!("{guessed}{charset}"))
	} else {
		("attachment", "application/octet-stream".to_string())
	};
	Ok((
		[
			(CONTENT_TYPE, header_value(&content_type)),
			(
				CONTENT_DISPOSITION,
				header_value(&disposition(kind, &relative)),
			),
			(X_CONTENT_TYPE_OPTIONS, HeaderValue::from_static("nosniff")),
			(CACHE_CONTROL, HeaderValue::from_static("no-cache")),
		],
		bytes,
	)
		.into_response())
}

#[derive(Deserialize)]
struct PageQuery {
	w: Option<String>,
	/// Start of the file's sha256; a request that names the version it wants can be cached
	/// for good.
	v: Option<String>,
}

async fn page(
	Extension(app): Tenant,
	Path((raw, page)): Path<(String, String)>,
	query: Result<Query<PageQuery>, QueryRejection>,
	headers: HeaderMap,
) -> Result<Response> {
	let id = id(&raw)?;
	let page: u32 = page
		.parse()
		.map_err(|_| Error::Invalid("the page is not a number".into()))?;
	let Query(query) = query.map_err(|error| Error::Invalid(error.body_text()))?;
	let width = match query.w.as_deref() {
		Some(w) => number("w", w)?,
		None => DEFAULT_PAGE_SIDE,
	};
	if !(1..=MAX_PAGE_SIDE).contains(&width) {
		return Err(Error::Invalid(format!("w must be in 1..={MAX_PAGE_SIDE}")));
	}
	let _permit = app
		.renders
		.acquire()
		.await
		.map_err(|error| Error::Internal(error.to_string()))?;
	let (png, tag) = blocking(&app, move |app| documents::page_png(app, id, page, width)).await?;
	let pinned = query
		.v
		.as_deref()
		.is_some_and(|version| version.len() >= 8 && tag[1..].starts_with(version));
	let caching = [
		(ETAG, header_value(&tag)),
		(
			CACHE_CONTROL,
			HeaderValue::from_static(if pinned {
				"private, max-age=31536000, immutable"
			} else {
				"private, no-cache"
			}),
		),
	];
	if headers
		.get(IF_NONE_MATCH)
		.is_some_and(|known| known.as_bytes() == tag.as_bytes())
	{
		return Ok((StatusCode::NOT_MODIFIED, caching).into_response());
	}
	Ok((
		caching,
		[(CONTENT_TYPE, HeaderValue::from_static("image/png"))],
		png.to_vec(),
	)
		.into_response())
}

async fn update(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Path(raw): Path<String>,
	JsonBody(patch): JsonBody<Patch>,
) -> Result<Json<documents::Changed<documents::DocumentView>>> {
	let id = id(&raw)?;
	Ok(Json(
		blocking(&app, move |app| documents::update_as(app, &user, id, patch)).await?,
	))
}

async fn reanalyze(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Path(raw): Path<String>,
) -> Result<Json<documents::Changed<documents::DocumentView>>> {
	Ok(Json(pipeline::reanalyze_as(&app, &user, id(&raw)?).await?))
}

async fn reread(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Path(raw): Path<String>,
) -> Result<Json<documents::Changed<documents::DocumentView>>> {
	Ok(Json(pipeline::reread_as(&app, &user, id(&raw)?).await?))
}

async fn replace(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Path(raw): Path<String>,
	Upload(mut multipart): Upload,
) -> Result<Json<documents::Changed<documents::DocumentView>>> {
	let id = id(&raw)?;
	let mut file: Option<(String, Bytes)> = None;
	while let Some(field) = multipart
		.next_field()
		.await
		.map_err(|error| Error::Invalid(format!("upload: {}", error.body_text())))?
	{
		if field.name() != Some("file") {
			continue;
		}
		if file.is_some() {
			return Err(Error::Invalid("replace takes exactly one file".into()));
		}
		let name = upload_name(field.file_name());
		let bytes = field
			.bytes()
			.await
			.map_err(|error| Error::Invalid(format!("upload: {}", error.body_text())))?;
		file = Some((name, bytes));
	}
	let (name, bytes) = file.ok_or_else(|| Error::Invalid("no file field in the upload".into()))?;
	Ok(Json(
		pipeline::replace_as(&app, &user, id, &name, bytes.to_vec()).await?,
	))
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct SplitBody {
	groups: Vec<Vec<u32>>,
}

async fn split(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Path(raw): Path<String>,
	JsonBody(request): JsonBody<SplitBody>,
) -> Result<Json<documents::Changed<documents::SplitResult>>> {
	let id = id(&raw)?;
	Ok(Json(
		blocking(&app, move |app| {
			documents::split_as(app, &user, id, &request.groups)
		})
		.await?,
	))
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct RotateBody {
	pages: Vec<u32>,
	degrees: i32,
}

async fn rotate(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Path(raw): Path<String>,
	JsonBody(request): JsonBody<RotateBody>,
) -> Result<Json<documents::Changed<documents::DocumentView>>> {
	let id = id(&raw)?;
	Ok(Json(
		blocking(&app, move |app| {
			documents::rotate_as(app, &user, id, &request.pages, request.degrees)
		})
		.await?,
	))
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct PagesBody {
	pages: Vec<u32>,
}

async fn delete_pages(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Path(raw): Path<String>,
	JsonBody(request): JsonBody<PagesBody>,
) -> Result<Json<documents::Changed<documents::DocumentView>>> {
	let id = id(&raw)?;
	Ok(Json(
		blocking(&app, move |app| {
			documents::delete_pages_as(app, &user, id, &request.pages)
		})
		.await?,
	))
}

async fn delete(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Path(raw): Path<String>,
) -> Result<Json<serde_json::Value>> {
	let id = id(&raw)?;
	let entry = blocking(&app, move |app| documents::delete_as(app, &user, id)).await?;
	Ok(Json(json!({ "entry": entry })))
}

#[derive(serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "Duplicates"))]
pub(crate) struct DuplicatesAnswer {
	pairs: Vec<[documents::DuplicateView; 2]>,
}

async fn duplicates(Extension(app): Tenant) -> Result<Json<DuplicatesAnswer>> {
	let pairs = blocking(&app, documents::duplicates).await?;
	Ok(Json(DuplicatesAnswer { pairs }))
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct NotDuplicateBody {
	of: String,
}

async fn not_duplicate(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Path(raw): Path<String>,
	JsonBody(request): JsonBody<NotDuplicateBody>,
) -> Result<Json<documents::Changed<documents::DocumentView>>> {
	let of = id(&request.of)?;
	let id = id(&raw)?;
	Ok(Json(
		blocking(&app, move |app| {
			documents::not_duplicate_as(app, &user, id, of)
		})
		.await?,
	))
}

#[derive(Deserialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct MergeBody {
	ids: Vec<String>,
}

async fn merge(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	JsonBody(request): JsonBody<MergeBody>,
) -> Result<Json<documents::Changed<documents::DocumentView>>> {
	let ids = request
		.ids
		.iter()
		.map(|raw| id(raw))
		.collect::<Result<Vec<_>>>()?;
	Ok(Json(
		blocking(&app, move |app| documents::merge_as(app, &user, &ids)).await?,
	))
}
