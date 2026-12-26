use std::sync::Arc;

use axum::extract::rejection::QueryRejection;
use axum::extract::{Extension, Path, Query};
use axum::http::header::{CACHE_CONTROL, CONTENT_TYPE};
use axum::http::{HeaderValue, StatusCode};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use crate::app::blocking;
use crate::auth::User;
use crate::http::{JsonBody, Tenant, Zone, admin, id, number, writer};
use crate::{Error, Result, Server, scan};

pub fn router() -> Router<Arc<Server>> {
	Router::new()
		.route("/scanners", get(scanners))
		.route("/scanners/hosts", get(scanner_hosts).put(set_scanner_hosts))
		.route("/scanners/options", get(scanner_options))
		.route("/scans", post(scan_create))
		.route("/scans/{id}", get(scan_view).delete(scan_discard))
		.route("/scans/{id}/pages", post(scan_page))
		.route("/scans/{id}/pages/{page}", get(scan_thumbnail))
		.route("/scans/{id}/finish", post(scan_finish))
}

async fn scanners(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
) -> Result<Json<scan::Discovery>> {
	writer(&user)?;
	Ok(Json(scan::discover(&app).await?))
}

#[derive(serde::Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct ScannerHosts {
	hosts: Vec<String>,
}

async fn scanner_hosts(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
) -> Result<Json<ScannerHosts>> {
	admin(&user)?;
	let hosts = blocking(&app, scan::hosts).await?;
	Ok(Json(ScannerHosts {
		hosts: hosts.iter().map(ToString::to_string).collect(),
	}))
}

async fn set_scanner_hosts(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	JsonBody(body): JsonBody<ScannerHosts>,
) -> Result<Json<ScannerHosts>> {
	admin(&user)?;
	let hosts = blocking(&app, move |app| scan::set_hosts(app, &body.hosts)).await?;
	Ok(Json(ScannerHosts {
		hosts: hosts.iter().map(ToString::to_string).collect(),
	}))
}

#[derive(Deserialize)]
struct ScannerQuery {
	host: String,
	device: String,
}

async fn scanner_options(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	query: Result<Query<ScannerQuery>, QueryRejection>,
) -> Result<Json<scan::Capabilities>> {
	writer(&user)?;
	let Query(query) = query.map_err(|error| Error::Invalid(error.body_text()))?;
	Ok(Json(
		scan::capabilities(&app, &query.host, &query.device).await?,
	))
}

async fn scan_create(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
) -> Result<(StatusCode, Json<scan::SessionView>)> {
	Ok((StatusCode::CREATED, Json(app.scans.create(&user)?)))
}

async fn scan_view(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Path(raw): Path<String>,
) -> Result<Json<scan::SessionView>> {
	writer(&user)?;
	Ok(Json(app.scans.view(id(&raw)?, &user)?))
}

async fn scan_page(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Path(raw): Path<String>,
	JsonBody(body): JsonBody<scan::ScanRequest>,
) -> Result<Json<scan::SessionView>> {
	Ok(Json(scan::scan_page(&app, &user, id(&raw)?, body).await?))
}

async fn scan_thumbnail(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Path((raw, page)): Path<(String, String)>,
) -> Result<Response> {
	writer(&user)?;
	let page: usize = number("page", &page)?;
	let jpeg = app.scans.thumbnail(id(&raw)?, &user, page)?;
	Ok((
		[
			(CONTENT_TYPE, HeaderValue::from_static("image/jpeg")),
			(CACHE_CONTROL, HeaderValue::from_static("private, no-store")),
		],
		jpeg,
	)
		.into_response())
}

async fn scan_finish(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Path(raw): Path<String>,
	Query(zone): Query<Zone>,
) -> Result<Json<scan::Finished>> {
	let zone = zone.offset()?;
	Ok(Json(scan::finish(&app, &user, id(&raw)?, zone).await?))
}

async fn scan_discard(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Path(raw): Path<String>,
) -> Result<Json<serde_json::Value>> {
	let id = id(&raw)?;
	app.scans.discard(id, &user)?;
	Ok(Json(json!({ "id": id, "discarded": true })))
}
