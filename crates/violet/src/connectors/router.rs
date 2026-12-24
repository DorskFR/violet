use std::sync::Arc;

use axum::extract::{Extension, Path};
use axum::http::StatusCode;
use axum::routing::{get, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use crate::app::blocking;
use crate::auth::User;
use crate::http::{JsonBody, Tenant, number, writer};
use crate::{App, Error, Result, Server};

pub fn router() -> Router<Arc<Server>> {
	Router::new()
		.route("/connectors", get(connectors).post(connector_add))
		.route("/connectors/kinds", get(connector_kinds))
		.route(
			"/connectors/{name}",
			put(connector_replace).delete(connector_remove),
		)
		.route("/connectors/{name}/run", post(connector_run))
		.route("/connectors/{name}/login", post(connector_login))
		.route("/connectors/{name}/login/code", post(connector_code))
		.route("/connectors/items/{id}/refetch", post(connector_refetch))
}

fn connectors_of(app: &App, user: &User) -> Result<Arc<crate::connectors::Connectors>> {
	writer(user)?;
	app.connectors()
		.cloned()
		.ok_or_else(|| Error::NotFound("connectors are not running".into()))
}

async fn connectors(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
) -> Result<Json<crate::connectors::ConnectorsView>> {
	let connectors = connectors_of(&app, &user)?;
	Ok(Json(
		blocking(&app, move |app| crate::connectors::view(app, &connectors)).await?,
	))
}

async fn connector_kinds(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
) -> Result<Json<serde_json::Value>> {
	let kinds = connectors_of(&app, &user)?.kinds();
	Ok(Json(json!({ "kinds": kinds })))
}

async fn connector_add(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	JsonBody(body): JsonBody<crate::connectors::ConnectorInput>,
) -> Result<(StatusCode, Json<crate::connectors::ConnectorView>)> {
	let connectors = connectors_of(&app, &user)?;
	let added = crate::connectors::create(&app, &connectors, body, &user).await?;
	Ok((StatusCode::CREATED, Json(added)))
}

async fn connector_replace(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Path(name): Path<String>,
	JsonBody(body): JsonBody<crate::connectors::ConnectorInput>,
) -> Result<Json<crate::connectors::ConnectorView>> {
	let connectors = connectors_of(&app, &user)?;
	Ok(Json(
		blocking(&app, move |app| {
			connectors.replace(&name, body)?;
			crate::connectors::one(app, &connectors, &name)
		})
		.await?,
	))
}

async fn connector_remove(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Path(name): Path<String>,
) -> Result<Json<serde_json::Value>> {
	let connectors = connectors_of(&app, &user)?;
	let removed = name.clone();
	blocking(&app, move |_| connectors.remove(&removed)).await?;
	Ok(Json(json!({ "name": name, "removed": true })))
}

async fn connector_run(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Path(name): Path<String>,
) -> Result<(StatusCode, Json<serde_json::Value>)> {
	let connectors = connectors_of(&app, &user)?;
	connectors.authorize(&name)?;
	if !connectors.wake(&name) {
		return Err(Error::NotFound(format!("connector {name}")));
	}
	Ok((
		StatusCode::ACCEPTED,
		Json(json!({ "name": name, "started": true })),
	))
}

async fn connector_login(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Path(name): Path<String>,
) -> Result<Json<crate::connectors::LoginView>> {
	let connectors = connectors_of(&app, &user)?;
	connectors.authorize(&name)?;
	Ok(Json(crate::connectors::login(&connectors, &name).await?))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct CodeBody {
	code: String,
}

async fn connector_code(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Path(name): Path<String>,
	JsonBody(body): JsonBody<CodeBody>,
) -> Result<Json<crate::connectors::LoginView>> {
	let connectors = connectors_of(&app, &user)?;
	connectors.authorize(&name)?;
	Ok(Json(
		crate::connectors::submit_code(&connectors, &name, &body.code).await?,
	))
}

async fn connector_refetch(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Path(raw): Path<String>,
) -> Result<Json<violet_core::ConnectorItem>> {
	let connectors = connectors_of(&app, &user)?;
	let id: i64 = number("id", &raw)?;
	Ok(Json(
		blocking(&app, move |app| {
			crate::connectors::refetch(app, &connectors, id)
		})
		.await?,
	))
}
