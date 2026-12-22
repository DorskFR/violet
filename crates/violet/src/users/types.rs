use serde::Serialize;
use time::OffsetDateTime;

use crate::auth::{Account, Role, Scope, StoredPasskey};

#[derive(Debug, Clone, Serialize)]
pub struct TokenView {
	pub name: String,
	pub scope: Scope,
	#[serde(with = "time::serde::rfc3339::option")]
	pub expires: Option<OffsetDateTime>,
}

#[derive(Debug, Clone, Serialize)]
pub struct UserView {
	pub name: String,
	pub role: Role,
	/// Whether the user has a password.
	pub password: bool,
	pub passkeys: Vec<String>,
	pub tokens: Vec<TokenView>,
}

#[derive(Debug, Clone, Serialize)]
pub struct PasskeyView {
	pub name: String,
	#[serde(with = "time::serde::rfc3339")]
	pub created: OffsetDateTime,
}

impl From<&StoredPasskey> for PasskeyView {
	fn from(passkey: &StoredPasskey) -> Self {
		Self {
			name: passkey.name.clone(),
			created: passkey.created,
		}
	}
}

impl From<&Account> for UserView {
	fn from(account: &Account) -> Self {
		Self {
			name: account.name.clone(),
			role: account.role,
			password: account.password.is_some(),
			passkeys: account
				.passkeys
				.iter()
				.map(|passkey| passkey.name.clone())
				.collect(),
			tokens: account
				.tokens
				.iter()
				.map(|token| TokenView {
					name: token.name.clone(),
					scope: token.scope,
					expires: token.expires,
				})
				.collect(),
		}
	}
}
