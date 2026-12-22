use std::sync::Arc;

use axum::extract::{Extension, Path};
use axum::routing::{get, post};
use axum::{Json, Router};

use crate::app::blocking;
use crate::auth::User;
use crate::http::{Tenant, number, writer};
use crate::{Result, Server};

pub fn router() -> Router<Arc<Server>> {
	Router::new()
		.route("/mail", get(mail))
		.route("/mail/processed/{id}/reprocess", post(mail_reprocess))
}

async fn mail(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
) -> Result<Json<crate::mail::MailView>> {
	writer(&user)?;
	Ok(Json(blocking(&app, crate::mail::view).await?))
}

async fn mail_reprocess(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Path(raw): Path<String>,
) -> Result<Json<violet_core::ProcessedMail>> {
	writer(&user)?;
	let id: i64 = number("id", &raw)?;
	Ok(Json(
		blocking(&app, move |app| crate::mail::reprocess(app, id)).await?,
	))
}
