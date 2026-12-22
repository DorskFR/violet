use std::sync::Arc;

use axum::extract::rejection::QueryRejection;
use axum::extract::{Extension, Path, Query, State};
use axum::routing::{get, post};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use crate::activity::{self};
use crate::app::blocking;
use crate::auth::User;
use crate::http::{ServerState, Tenant, id, number, synced};
use crate::{Error, Result, Server};

pub fn router() -> Router<Arc<Server>> {
	Router::new()
		.route("/activity", get(activity))
		.route("/activity/{id}/undo", post(undo))
}

const DEFAULT_ACTIVITY: usize = 50;

const MAX_ACTIVITY: usize = 500;

#[derive(Deserialize)]
struct ActivityQuery {
	limit: Option<String>,
}

async fn activity(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	query: Result<Query<ActivityQuery>, QueryRejection>,
) -> Result<Json<Vec<activity::ActivityItem>>> {
	let Query(query) = query.map_err(|error| Error::Invalid(error.body_text()))?;
	let limit = match query.limit.as_deref() {
		Some(limit) => number::<usize>("limit", limit)?.min(MAX_ACTIVITY),
		None => DEFAULT_ACTIVITY,
	};
	Ok(Json(
		blocking(&app, move |app| activity::activity_as(app, &user, limit)).await?,
	))
}

async fn undo(
	State(server): ServerState,
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Path(raw): Path<String>,
) -> Result<Json<serde_json::Value>> {
	let id = id(&raw)?;
	let entry = blocking(&app, move |app| activity::undo_as(app, &user, id)).await?;
	synced(&server).await?;
	Ok(Json(json!({ "entry": entry })))
}
