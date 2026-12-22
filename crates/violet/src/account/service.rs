use std::net::IpAddr;
use std::time::{Duration, SystemTime};

use kagi::Proof;
use time::OffsetDateTime;
use violet_core::Session;

use super::types::Me;
use crate::auth::{LoginMode, User, Via};
use crate::login;
use crate::users::INVITE_GONE;
use crate::{App, Error, Result, Server};

pub fn me(app: &App, user: User) -> Result<Me> {
	let areas = app
		.index()
		.facets()?
		.areas
		.into_iter()
		.map(|facet| facet.value)
		.collect();
	let users = app.auth.users()?;
	let account = users
		.as_deref()
		.zip(user.name.as_deref())
		.and_then(|(users, name)| users.get(name));
	Ok(Me {
		csrf: user.session.as_ref().map(|session| session.csrf.clone()),
		users: users.is_some(),
		password: account.is_some_and(|account| account.password.is_some()),
		passkeys: account
			.map(|account| {
				account
					.passkeys
					.iter()
					.map(|passkey| passkey.name.clone())
					.collect()
			})
			.unwrap_or_default(),
		name: user.name,
		role: user.role,
		scope: user.scope,
		via: user.via,
		areas,
	})
}

pub(crate) fn enabled(server: &Server) -> Result<()> {
	match server.auth.mode() {
		LoginMode::Off => Err(Error::NotFound("no such endpoint".into())),
		_ => Ok(()),
	}
}

pub(crate) fn name_of(user: &User) -> Result<&str> {
	user.name
		.as_deref()
		.ok_or_else(|| Error::Forbidden("sign in first".into()))
}

pub(crate) fn wait(server: &Server, name: Option<&str>, address: Option<IpAddr>) -> Result<()> {
	match server.auth.login.limited(name, address) {
		Some(wait) => Err(Error::TooMany(wait.as_secs_f64().ceil() as u64)),
		None => Ok(()),
	}
}

/// Only the implicit admin, while no account can sign in, creates the first admin.
pub(crate) fn may_set_up(server: &Server, user: Option<User>) -> Result<User> {
	let Some(user) = user.filter(|user| user.via == Via::Implicit) else {
		return Err(Error::Forbidden(
			"only the implicit admin can set the library up".into(),
		));
	};
	if !server.auth.needs_setup()? {
		return Err(Error::Conflict("the library is set up already".into()));
	}
	Ok(user)
}

/// The setup token a request carries, once it is checked; a wrong one counts as a failed
/// sign-in of its address.
pub(crate) fn setup_token(server: &Server, token: &str, address: Option<IpAddr>) -> Result<String> {
	wait(server, None, address)?;
	let token = token.trim();
	if token.is_empty() || !server.auth.is_setup_token(token)? {
		server.auth.login.failed(None, address);
		return Err(Error::Forbidden("the setup token is wrong".into()));
	}
	Ok(token.to_string())
}

/// The account an invite link is for; a wrong or used one counts as a failed sign-in of its
/// address.
pub(crate) fn invited(
	server: &Server,
	secret: &str,
	address: Option<IpAddr>,
) -> Result<crate::auth::Account> {
	wait(server, None, address)?;
	let now = server.auth.now();
	server
		.auth
		.users()?
		.and_then(|users| users.invited(secret, now).cloned())
		.ok_or_else(|| {
			server.auth.login.failed(None, address);
			Error::Forbidden(INVITE_GONE.into())
		})
}

pub(crate) fn whole_seconds(at: OffsetDateTime) -> OffsetDateTime {
	at.replace_nanosecond(0).unwrap_or(at)
}

/// When the session of `user` last signed in, which adding a passkey needs to be recent.
pub(crate) fn recent_sign_in(user: &User) -> Proof {
	let at = user.session.as_ref().map_or(0, |session| session.signed_in);
	Proof::RecentSignIn {
		at: SystemTime::UNIX_EPOCH + Duration::from_secs(u64::try_from(at).unwrap_or(0)),
		human: true,
	}
}

pub(crate) fn session_hash(user: &User) -> Result<&str> {
	user.session
		.as_ref()
		.map(|session| session.hash.as_str())
		.ok_or_else(|| Error::Forbidden("sign in first".into()))
}

pub(crate) fn own_account(server: &Server, user: &User) -> Result<crate::auth::Account> {
	let name = name_of(user)?;
	server
		.auth
		.users()?
		.and_then(|users| users.get(name).cloned())
		.ok_or_else(|| Error::Forbidden("sign in first".into()))
}

pub(crate) fn at(seconds: i64) -> OffsetDateTime {
	OffsetDateTime::from_unix_timestamp(seconds).unwrap_or(OffsetDateTime::UNIX_EPOCH)
}

/// The sessions of `user` that can still be used.
pub(crate) fn live_sessions(server: &Server, user: &User) -> Result<Vec<Session>> {
	let name = name_of(user)?;
	let users = server.auth.users()?;
	let Some(account) = users.as_deref().and_then(|users| users.get(name)) else {
		return Ok(Vec::new());
	};
	let now = server.auth.now().unix_timestamp();
	Ok(server
		.auth
		.sessions()?
		.list(name)?
		.into_iter()
		.filter(|session| login::session_alive(session, now) && account.holds(&session.credential))
		.collect())
}
