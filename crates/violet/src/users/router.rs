use std::sync::Arc;

use axum::extract::{Extension, Path, State};
use axum::routing::{delete as remove, get, patch, post, put};
use axum::{Json, Router};
use serde::Deserialize;
use serde_json::json;

use crate::app::blocking;
use crate::auth::{Role, Scope, User};
use crate::http::{Credentials, JsonBody, ServerState, Tenant, admin, synced};
use crate::login::check_password;
use crate::{App, Error, Result, Server, users};

pub fn router() -> Router<Arc<Server>> {
	Router::new()
		.route("/users", get(list_users).post(add_user))
		.route("/users/{name}", patch(update_user).delete(remove_user))
		.route("/users/{name}/password", put(reset_password))
		.route(
			"/users/{name}/invite",
			post(invite_user).delete(withdraw_invite),
		)
		.route("/users/{name}/tokens", post(add_token))
		.route("/users/{name}/tokens/{token}", remove(revoke_token))
}

/// Refuses a change of the users file after which the sender would no longer be an admin.
pub(crate) fn keeps_admin(
	app: &App,
	credentials: &Credentials,
	users: &crate::auth::Users,
) -> Result<()> {
	match app.auth.resolve_in(users, &credentials.headers, false) {
		Ok(after) if after.is_admin() => Ok(()),
		_ => Err(Error::Conflict(
			"this change would leave you without admin access: change your own password under \
			 your account, or make the change with the token of another admin"
				.into(),
		)),
	}
}

#[derive(serde::Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "Users"))]
pub(crate) struct UsersAnswer {
	/// Whether the library has a users file; without one everyone is the implicit admin.
	configured: bool,
	users: Vec<users::UserView>,
	/// Names, in lower case, without an account whose library is still there.
	left_libraries: Vec<String>,
}

async fn list_users(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
) -> Result<Json<UsersAnswer>> {
	admin(&user)?;
	let (listed, left_libraries) = blocking(&app, |app| {
		Ok((users::list(&app.auth)?, users::left_libraries(app)?))
	})
	.await?;
	Ok(Json(UsersAnswer {
		left_libraries,
		configured: listed.is_some(),
		users: listed.unwrap_or_default(),
	}))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct NewUser {
	name: String,
	role: Role,
	#[serde(default)]
	#[cfg_attr(test, ts(optional))]
	password: Option<String>,
	/// Gives the account the library a removed user of that name left.
	#[serde(default)]
	#[cfg_attr(test, ts(as = "Option<bool>", optional))]
	keep_library: bool,
}

async fn add_user(
	State(server): ServerState,
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Extension(credentials): Extension<Credentials>,
	JsonBody(body): JsonBody<NewUser>,
) -> Result<Json<serde_json::Value>> {
	admin(&user)?;
	let password = match body.password {
		Some(password) => {
			check_password(&body.name, &password)?;
			Some(app.auth.login.hash(password).await?)
		}
		None => None,
	};
	let entry = blocking(&app, move |app| {
		let check = |users: &crate::auth::Users| keeps_admin(app, &credentials, users);
		users::may_take(app, &body.name, body.keep_library)?;
		users::add(app, &user, &check, &body.name, body.role, password)
	})
	.await?;
	synced(&server).await?;
	Ok(Json(json!({ "entry": entry.id })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct UserPatch {
	role: Role,
}

async fn update_user(
	State(server): ServerState,
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Extension(credentials): Extension<Credentials>,
	Path(name): Path<String>,
	JsonBody(body): JsonBody<UserPatch>,
) -> Result<Json<serde_json::Value>> {
	admin(&user)?;
	let entry = blocking(&app, move |app| {
		let check = |users: &crate::auth::Users| keeps_admin(app, &credentials, users);
		users::update(app, &user, &check, &name, body.role)
	})
	.await?;
	synced(&server).await?;
	Ok(Json(json!({ "entry": entry.id })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct NewPassword {
	password: String,
}

async fn reset_password(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Extension(credentials): Extension<Credentials>,
	Path(name): Path<String>,
	JsonBody(body): JsonBody<NewPassword>,
) -> Result<Json<serde_json::Value>> {
	admin(&user)?;
	let known = app
		.auth
		.users()?
		.is_some_and(|users| users.get(&name).is_some());
	if !known {
		return Err(Error::NotFound(format!("user {name}")));
	}
	check_password(&name, &body.password)?;
	let phc = app.auth.login.hash(body.password).await?;
	let entry = blocking(&app, move |app| {
		let check = |users: &crate::auth::Users| keeps_admin(app, &credentials, users);
		users::set_password(app, &user, &check, &name, phc, None)
	})
	.await?;
	Ok(Json(json!({ "entry": entry.id })))
}

async fn remove_user(
	State(server): ServerState,
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Extension(credentials): Extension<Credentials>,
	Path(name): Path<String>,
) -> Result<Json<serde_json::Value>> {
	admin(&user)?;
	let entry = blocking(&app, move |app| {
		let check = |users: &crate::auth::Users| keeps_admin(app, &credentials, users);
		users::remove(app, &user, &check, &name)
	})
	.await?;
	synced(&server).await?;
	Ok(Json(json!({ "entry": entry.id })))
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct NewToken {
	name: String,
	scope: Scope,
	#[serde(default, with = "time::serde::rfc3339::option")]
	#[cfg_attr(test, ts(optional, type = "string"))]
	expires: Option<time::OffsetDateTime>,
}

async fn add_token(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Extension(credentials): Extension<Credentials>,
	Path(name): Path<String>,
	JsonBody(body): JsonBody<NewToken>,
) -> Result<Json<serde_json::Value>> {
	admin(&user)?;
	let (secret, entry) = blocking(&app, move |app| {
		let check = |users: &crate::auth::Users| keeps_admin(app, &credentials, users);
		users::add_token(
			app,
			&user,
			&check,
			&name,
			&body.name,
			body.scope,
			body.expires,
		)
	})
	.await?;
	Ok(Json(json!({ "token": secret, "entry": entry.id })))
}

async fn revoke_token(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Extension(credentials): Extension<Credentials>,
	Path((name, token)): Path<(String, String)>,
) -> Result<Json<serde_json::Value>> {
	admin(&user)?;
	let entry = blocking(&app, move |app| {
		let check = |users: &crate::auth::Users| keeps_admin(app, &credentials, users);
		users::revoke_token(app, &user, &check, &name, &token)
	})
	.await?;
	Ok(Json(json!({ "entry": entry.id })))
}

/// The link is `/invite#<token>` at the address of violet.
async fn invite_user(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Extension(credentials): Extension<Credentials>,
	Path(name): Path<String>,
) -> Result<Json<serde_json::Value>> {
	admin(&user)?;
	app.auth.passkeys()?;
	let (secret, expires, entry) = blocking(&app, move |app| {
		let check = |users: &crate::auth::Users| keeps_admin(app, &credentials, users);
		users::invite(app, &user, &check, &name)
	})
	.await?;
	let expires = expires
		.format(&time::format_description::well_known::Rfc3339)
		.map_err(|error| Error::Internal(error.to_string()))?;
	Ok(Json(
		json!({ "token": secret, "expires": expires, "entry": entry.id }),
	))
}

async fn withdraw_invite(
	Extension(app): Tenant,
	Extension(user): Extension<User>,
	Extension(credentials): Extension<Credentials>,
	Path(name): Path<String>,
) -> Result<Json<serde_json::Value>> {
	admin(&user)?;
	let entry = blocking(&app, move |app| {
		let check = |users: &crate::auth::Users| keeps_admin(app, &credentials, users);
		users::withdraw_invite(app, &user, &check, &name)
	})
	.await?;
	Ok(Json(json!({ "entry": entry.id })))
}
