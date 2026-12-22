use std::sync::Arc;

use axum::extract::Extension;
use axum::routing::get;
use axum::{Json, Router};

use crate::app::blocking;
use crate::http::Tenant;
use crate::status::{self};
use crate::{Result, Server};

pub fn router() -> Router<Arc<Server>> {
	Router::new().route("/status", get(status))
}

async fn status(Extension(app): Tenant) -> Result<Json<status::Status>> {
	let model = app.model_status().await;
	Ok(Json(
		blocking(&app, move |app| status::status(app, model)).await?,
	))
}
