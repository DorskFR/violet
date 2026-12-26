use serde::{Deserialize, Serialize};
use serde_json::Value;
use time::OffsetDateTime;

use crate::auth::{LoginMode, Role, Scope, Via};

/// The app's half of its sign-in through the browser: the SHA-256 of a secret, in base64url.
#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct AppStart {
	pub challenge: String,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct AppCode {
	pub code: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct AppFinish {
	pub code: String,
	pub secret: String,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Me {
	/// The CSRF token of the session the request was signed in with; none without a session.
	pub(crate) csrf: Option<String>,
	pub(crate) name: Option<String>,
	pub(crate) role: Role,
	pub(crate) scope: Scope,
	pub(crate) via: Via,
	/// The areas of the documents of this user's library.
	pub(crate) areas: Vec<String>,
	/// Whether the library has a users file; without one every request runs as the implicit
	/// admin, whose `name` is none.
	pub(crate) users: bool,
	pub(crate) password: bool,
	pub(crate) passkeys: Vec<String>,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct AuthState {
	pub(crate) mode: LoginMode,
	/// Whether no account has a credential yet, so the first admin can be created.
	pub(crate) setup: bool,
	pub(crate) user: Option<Me>,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct Credentials {
	pub(crate) name: String,
	pub(crate) password: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct Named {
	pub(crate) name: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct MaybeNamed {
	#[serde(default)]
	#[cfg_attr(test, ts(optional))]
	pub(crate) name: Option<String>,
}

impl MaybeNamed {
	pub(crate) fn name(&self) -> Option<&str> {
		self.name
			.as_deref()
			.map(str::trim)
			.filter(|name| !name.is_empty())
	}
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct Finish {
	pub(crate) ceremony: String,
	#[cfg_attr(test, ts(type = "unknown"))]
	pub(crate) credential: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct SetUp {
	pub(crate) name: String,
	pub(crate) token: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct SetUpFinish {
	pub(crate) ceremony: String,
	#[cfg_attr(test, ts(type = "unknown"))]
	pub(crate) credential: Value,
	pub(crate) token: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct AddFinish {
	pub(crate) ceremony: String,
	#[cfg_attr(test, ts(type = "unknown"))]
	pub(crate) credential: Value,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct PasswordChange {
	#[serde(default)]
	#[cfg_attr(test, ts(optional))]
	pub(crate) current: Option<String>,
	pub(crate) password: String,
}

#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "Session"))]
pub(crate) struct SessionView {
	pub(crate) id: String,
	pub(crate) label: String,
	#[serde(with = "time::serde::rfc3339")]
	#[cfg_attr(test, ts(type = "string"))]
	pub(crate) created: OffsetDateTime,
	#[serde(with = "time::serde::rfc3339")]
	#[cfg_attr(test, ts(type = "string"))]
	pub(crate) last_seen: OffsetDateTime,
	/// When it ends if it stays idle.
	#[serde(with = "time::serde::rfc3339")]
	#[cfg_attr(test, ts(type = "string"))]
	pub(crate) expires: OffsetDateTime,
	#[cfg_attr(test, ts(type = "\"password\" | \"passkey\""))]
	pub(crate) credential: &'static str,
	pub(crate) current: bool,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct InviteToken {
	pub(crate) token: String,
}

/// Who an invite link is for.
#[derive(Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub(crate) struct Invited {
	pub(crate) name: String,
	pub(crate) role: Role,
}
