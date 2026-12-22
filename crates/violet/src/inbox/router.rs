use std::path::Path as FsPath;
use std::sync::Arc;

use axum::extract::multipart::Field;
use axum::extract::{DefaultBodyLimit, Extension};
use axum::routing::post;
use axum::{Json, Router};
use serde_json::json;
use tokio::io::AsyncWriteExt;
use uuid::Uuid;
use violet_core::{hash, naming};

use crate::app::blocking;
use crate::auth::User;
use crate::http::{Tenant, UPLOAD_LIMIT, Upload};
use crate::watcher::finished_name;
use crate::{App, Error, Result, Server};

pub fn router() -> Router<Arc<Server>> {
	Router::new().route(
		"/upload",
		post(upload).layer(DefaultBodyLimit::max(UPLOAD_LIMIT)),
	)
}

/// A name for an uploaded file that is one plain path component.
pub(crate) fn upload_name(given: Option<&str>) -> String {
	let last = given
		.unwrap_or_default()
		.rsplit(['/', '\\'])
		.next()
		.unwrap_or_default();
	let name = finished_name(&naming::sanitize(last));
	if name.is_empty() {
		"upload".into()
	} else {
		name
	}
}

async fn save_upload(app: &Arc<App>, user: &User, mut field: Field<'_>) -> Result<()> {
	let inbox = app.library.inbox();
	let name = upload_name(field.file_name());
	let temp = inbox.join(format!(".upload-{}.part", Uuid::new_v4().simple()));
	let written: Result<()> = async {
		let mut file = tokio::fs::File::create(&temp).await?;
		while let Some(chunk) = field
			.chunk()
			.await
			.map_err(|error| Error::Invalid(format!("upload: {}", error.body_text())))?
		{
			file.write_all(&chunk).await?;
		}
		file.sync_all().await?;
		let placed = temp.clone();
		let uploader = user.name.clone();
		blocking(app, move |app| {
			if let Some(uploader) = uploader {
				let sha256 = hash::sha256_file(&placed)?;
				app.index().set_uploader(&sha256, &uploader)?;
			}
			Ok(app.library.into_inbox(&placed, FsPath::new(&name))?)
		})
		.await?;
		Ok(())
	}
	.await;
	if written.is_err() {
		let _ = tokio::fs::remove_file(&temp).await;
	}
	written
}

async fn upload(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Upload(mut multipart): Upload,
) -> Result<Json<serde_json::Value>> {
	let mut queued = 0;
	while let Some(field) = multipart
		.next_field()
		.await
		.map_err(|error| Error::Invalid(format!("upload: {}", error.body_text())))?
	{
		if field.name() != Some("file") {
			continue;
		}
		save_upload(&app, &user, field).await?;
		queued += 1;
	}
	if queued == 0 {
		return Err(Error::Invalid("no file field in the upload".into()));
	}
	app.wake_watcher.notify_one();
	Ok(Json(json!({ "queued": queued })))
}
