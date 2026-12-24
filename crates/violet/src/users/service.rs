//! Changes to the users file. Each one is a journaled change of a settings file, recorded in
//! the journal of the library it is made from, so it can be undone.

use std::io::ErrorKind;
use std::path::Path;

use serde::Serialize;
use time::{Duration, OffsetDateTime};
use violet_core::{Entry, hash};

use super::types::UserView;
use crate::auth::{
	Account, Actor, Invite, Role, Scope, StoredPasskey, Token, USER_ACTOR, USERS_FILE, User, Users,
	new_token, valid_label, valid_name, valid_user,
};
use crate::login;
use crate::migrate::USERS_DIR;
use crate::{App, Error, Result, change};

/// A check on the users file a change would write, refusing it with an error.
pub type Check<'a> = &'a dyn Fn(&Users) -> Result<()>;

pub const NO_CHECK: Check<'static> = &|_| Ok(());

const INVITE_LIFE: Duration = Duration::days(7);
pub const INVITE_GONE: &str = "this invite link does not work any more: ask an admin for a new one";

pub const LAST_WAY_IN: &str =
	"this is your last way to sign in: set a password or add another passkey first";

/// The users, without token hashes; none without a users file.
pub fn list(auth: &crate::auth::Auth) -> Result<Option<Vec<UserView>>> {
	Ok(auth
		.users()?
		.map(|users| users.users.iter().map(UserView::from).collect()))
}

/// Whether the library in `dir` holds anything of its user: an inbox file, a document, a
/// change or a connector.
fn in_use(app: &App, name: &str, dir: &Path) -> Result<bool> {
	for folder in ["inbox", "library", ".originals"] {
		match std::fs::read_dir(dir.join(folder)) {
			Ok(mut entries) => {
				if entries.next().is_some() {
					return Ok(true);
				}
			}
			Err(error) if error.kind() == ErrorKind::NotFound => {}
			Err(error) => return Err(error.into()),
		}
	}
	if dir.join(".journal.jsonl").exists() {
		return Ok(true);
	}
	Ok(!app
		.state_of(name, dir)?
		.connectors()
		.definitions()?
		.is_empty())
}

/// The names, in lower case, without an account whose library is still there. That of `app`
/// itself is left out: the implicit admin may add the account it belongs to.
pub fn left_libraries(app: &App) -> Result<Vec<String>> {
	let root = app.auth.root().join(USERS_DIR);
	let users = app.auth.users()?;
	let free = |name: &str| {
		let known = users
			.as_deref()
			.is_some_and(|users| users.get(name).is_some());
		!known && app.user.as_deref() != Some(name)
	};
	// Also those whose folder somebody deleted: their connectors and passwords are still there.
	let mut left: Vec<String> = app.stored_libraries()?;
	left.retain(|name| !name.is_empty() && free(name));
	let entries = match std::fs::read_dir(&root) {
		Ok(entries) => entries,
		Err(error) if error.kind() == ErrorKind::NotFound => return Ok(left),
		Err(error) => return Err(error.into()),
	};
	for entry in entries {
		let entry = entry?;
		let name = entry.file_name().to_string_lossy().into_owned();
		if !left.contains(&name) && free(&name) && in_use(app, &name, &entry.path())? {
			left.push(name);
		}
	}
	left.sort();
	Ok(left)
}

/// Refuses to give `name` to an account while the library of an earlier user of that
/// name is there, unless `keep_library` says it is for the same person.
pub fn may_take(app: &App, name: &str, keep_library: bool) -> Result<()> {
	if keep_library
		|| !left_libraries(app)?
			.iter()
			.any(|left| left.eq_ignore_ascii_case(name))
	{
		return Ok(());
	}
	Err(Error::Conflict(format!(
		"a library of an earlier {name} is still there, with its documents and connectors: \
		 choose another name, or confirm that {name} gets that library"
	)))
}

fn read(app: &App, file: &str) -> Result<Option<Vec<u8>>> {
	match std::fs::read(app.auth.root().join(file)) {
		Ok(bytes) => Ok(Some(bytes)),
		Err(error) if error.kind() == ErrorKind::NotFound => Ok(None),
		Err(error) => Err(error.into()),
	}
}

fn json(value: &impl Serialize) -> Result<Vec<u8>> {
	let mut bytes = serde_json::to_vec_pretty(value)?;
	bytes.push(b'\n');
	Ok(bytes)
}

/// Reads the users file again under the settings and index locks, edits it and writes it as
/// one change.
fn edit_users(
	app: &App,
	by: &Actor,
	check: Check,
	summary: String,
	edit: impl FnOnce(&mut Users) -> Result<()>,
) -> Result<Entry> {
	let _settings = app.auth.settings_lock();
	let mut index = app.index();
	let mut users = match read(app, USERS_FILE)? {
		Some(bytes) => Users::parse(&bytes)?,
		None => Users::default(),
	};
	edit(&mut users)?;
	users.validate()?;
	check(&users)?;
	change::write_settings(
		app,
		&mut index,
		by,
		USERS_FILE,
		Some(&json(&users)?),
		summary,
	)
}

fn account<'a>(users: &'a mut Users, name: &str) -> Result<&'a mut Account> {
	users
		.get_mut(name)
		.ok_or_else(|| Error::NotFound(format!("user {name}")))
}

/// Adds a user; `password` is a PHC string already hashed.
pub fn add(
	app: &App,
	by: &User,
	check: Check,
	name: &str,
	role: Role,
	password: Option<String>,
) -> Result<Entry> {
	valid_user(name)?;
	let summary = format!("Added user {name} ({})", role_name(role));
	edit_users(app, &by.actor(), check, summary, |users| {
		if users.get(name).is_some() {
			return Err(Error::Conflict(format!("user {name} exists")));
		}
		users.users.push(Account {
			name: name.to_string(),
			role,
			password,
			passkeys: Vec::new(),
			tokens: Vec::new(),
			invite: None,
		});
		Ok(())
	})
}

/// The first admin, with a passkey, while no account has a credential; an account without one
/// of that name is claimed.
pub fn set_up(app: &App, by: &User, name: &str, passkey: StoredPasskey) -> Result<Entry> {
	valid_user(name)?;
	let summary = format!("Set up the admin {name}");
	edit_users(app, &by.actor(), NO_CHECK, summary, |users| {
		if users.any_credential() {
			return Err(Error::Conflict("the library is set up already".into()));
		}
		match users.get_mut(name) {
			Some(account) => {
				account.role = Role::Admin;
				account.passkeys.push(passkey);
				account.invite = None;
			}
			None => users.users.push(Account {
				name: name.to_string(),
				role: Role::Admin,
				password: None,
				passkeys: vec![passkey],
				tokens: Vec::new(),
				invite: None,
			}),
		}
		Ok(())
	})
}

pub fn update(app: &App, by: &User, check: Check, name: &str, role: Role) -> Result<Entry> {
	edit_users(
		app,
		&by.actor(),
		check,
		format!("Changed user {name}"),
		|users| {
			let account = account(users, name)?;
			if account.role == role {
				return Err(Error::Invalid(format!("nothing to change for {name}")));
			}
			account.role = role;
			Ok(())
		},
	)
}

pub fn remove(app: &App, by: &User, check: Check, name: &str) -> Result<Entry> {
	edit_users(
		app,
		&by.actor(),
		check,
		format!("Removed user {name}"),
		|users| {
			account(users, name)?;
			users
				.users
				.retain(|account| !account.name.eq_ignore_ascii_case(name));
			Ok(())
		},
	)
}

/// Sets the password of `user` to `phc`, a hash; `current` is what the password was when the
/// sender checked it, so that two changes at once cannot both pass.
pub fn set_password(
	app: &App,
	by: &User,
	check: Check,
	user: &str,
	phc: String,
	current: Option<&str>,
) -> Result<Entry> {
	let summary = format!("Changed the password of {user}");
	edit_users(app, &by.actor(), check, summary, |users| {
		let account = account(users, user)?;
		if let Some(current) = current
			&& account.password.as_deref() != Some(current)
		{
			return Err(Error::Conflict("the password changed meanwhile".into()));
		}
		account.password = Some(phc);
		account.invite = None;
		Ok(())
	})
}

/// Makes the one invite link of `name`, in place of an earlier one. Returns its secret, which is
/// not kept anywhere, and when it stops working.
pub fn invite(
	app: &App,
	by: &User,
	check: Check,
	name: &str,
) -> Result<(String, OffsetDateTime, Entry)> {
	let secret = login::random_hex();
	let expires = app.now().replace_nanosecond(0).unwrap_or(app.now()) + INVITE_LIFE;
	let invite = Invite {
		sha256: hash::sha256(secret.as_bytes()),
		expires,
	};
	let summary = format!("Invited {name}");
	let entry = edit_users(app, &by.actor(), check, summary, |users| {
		let account = account(users, name)?;
		if account.has_credential() {
			return Err(Error::Conflict(format!("{name} can sign in already")));
		}
		account.invite = Some(invite);
		Ok(())
	})?;
	Ok((secret, expires, entry))
}

pub fn withdraw_invite(app: &App, by: &User, check: Check, name: &str) -> Result<Entry> {
	let summary = format!("Withdrew the invite of {name}");
	edit_users(app, &by.actor(), check, summary, |users| {
		account(users, name)?
			.invite
			.take()
			.map(drop)
			.ok_or_else(|| Error::NotFound(format!("an invite of {name}")))
	})
}

/// Uses up the invite link with `secret`: its user gets their first passkey.
pub fn accept_invite(app: &App, secret: &str, name: &str, passkey: StoredPasskey) -> Result<Entry> {
	valid_label("passkey", &passkey.name)?;
	let summary = format!("{name} accepted the invite");
	let actor = Actor {
		actor: format!("{USER_ACTOR}:{name}"),
		on_behalf_of: None,
	};
	let now = app.now();
	edit_users(app, &actor, NO_CHECK, summary, |users| {
		if users
			.invited(secret, now)
			.map(|account| account.name.as_str())
			!= Some(name)
		{
			return Err(Error::Forbidden(INVITE_GONE.into()));
		}
		let account = account(users, name)?;
		account.invite = None;
		account.passkeys.push(passkey);
		Ok(())
	})
}

pub fn add_passkey(app: &App, by: &User, user: &str, passkey: StoredPasskey) -> Result<Entry> {
	valid_label("passkey", &passkey.name)?;
	let summary = format!("Added passkey {} of {user}", passkey.name);
	edit_users(app, &by.actor(), NO_CHECK, summary, |users| {
		let account = account(users, user)?;
		if account.passkey(&passkey.name).is_some() {
			return Err(Error::Conflict(format!(
				"{user} has a passkey named {}",
				passkey.name
			)));
		}
		account.passkeys.push(passkey);
		Ok(())
	})
}

pub fn rename_passkey(app: &App, by: &User, user: &str, name: &str, to: &str) -> Result<Entry> {
	valid_label("passkey", to)?;
	let summary = format!("Renamed passkey {name} of {user} to {to}");
	edit_users(app, &by.actor(), NO_CHECK, summary, |users| {
		let account = account(users, user)?;
		if account.passkey(name).is_none() {
			return Err(Error::NotFound(format!("passkey {name}")));
		}
		if name == to {
			return Err(Error::Invalid(format!("the passkey is named {to} already")));
		}
		if !name.eq_ignore_ascii_case(to) && account.passkey(to).is_some() {
			return Err(Error::Conflict(format!("{user} has a passkey named {to}")));
		}
		for passkey in &mut account.passkeys {
			if passkey.name.eq_ignore_ascii_case(name) {
				passkey.name = to.to_string();
			}
		}
		Ok(())
	})
}

/// Removes the passkey with credential id `id`; with `keep_last`, not the only one of `user`.
/// Answers how many passkeys `user` has left.
pub fn remove_passkey(
	app: &App,
	by: &User,
	user: &str,
	id: &[u8],
	keep_last: bool,
) -> Result<(Entry, usize)> {
	let label = app
		.auth
		.users()?
		.and_then(|users| {
			users
				.get(user)?
				.passkeys
				.iter()
				.find(|passkey| passkey.credential.cred_id().as_slice() == id)
				.map(|passkey| passkey.name.clone())
		})
		.unwrap_or_else(|| "?".into());
	let summary = format!("Removed passkey {label} of {user}");
	let mut remaining = 0;
	let entry = edit_users(app, &by.actor(), NO_CHECK, summary, |users| {
		let account = account(users, user)?;
		let before = account.passkeys.len();
		account
			.passkeys
			.retain(|passkey| passkey.credential.cred_id().as_slice() != id);
		if account.passkeys.len() == before {
			return Err(Error::NotFound("no such passkey".into()));
		}
		if keep_last && account.passkeys.is_empty() {
			return Err(Error::Conflict(LAST_WAY_IN.into()));
		}
		remaining = account.passkeys.len();
		Ok(())
	})?;
	Ok((entry, remaining))
}

/// Writes back what a sign-in with the passkey `id` changed in it: its counter and backup
/// flags. Recorded as an automatic step for its owner.
pub fn update_passkey(app: &App, id: &[u8], passkey: &kagi::Passkey) -> Result<Entry> {
	let owner = app
		.auth
		.users()?
		.and_then(|users| {
			users.users.iter().find_map(|account| {
				let stored = account
					.passkeys
					.iter()
					.find(|stored| stored.credential.cred_id().as_slice() == id)?;
				Some((account.name.clone(), stored.name.clone()))
			})
		})
		.ok_or_else(|| Error::NotFound("no such passkey".into()))?;
	let (user, label) = owner;
	let summary = format!("Updated the sign-in counter of passkey {label} of {user}");
	edit_users(
		app,
		&Actor::agent(Some(&user)),
		NO_CHECK,
		summary,
		|users| {
			let stored = account(users, &user)?
				.passkeys
				.iter_mut()
				.find(|stored| stored.credential.cred_id().as_slice() == id)
				.ok_or_else(|| Error::NotFound("no such passkey".into()))?;
			stored.credential = passkey.clone();
			Ok(())
		},
	)
}

/// Adds a token and returns its secret, which is not kept anywhere.
pub fn add_token(
	app: &App,
	by: &User,
	check: Check,
	user: &str,
	name: &str,
	scope: Scope,
	expires: Option<OffsetDateTime>,
) -> Result<(String, Entry)> {
	valid_name("token", name)?;
	if expires.is_some_and(|expires| expires <= app.now()) {
		return Err(Error::Invalid("the expiry is in the past".into()));
	}
	let (secret, sha256) = new_token();
	let summary = format!("Added token {name} for {user}");
	let entry = edit_users(app, &by.actor(), check, summary, |users| {
		let account = account(users, user)?;
		if account.tokens.iter().any(|token| token.name == name) {
			return Err(Error::Conflict(format!("{user} has a token named {name}")));
		}
		account.tokens.push(Token {
			name: name.to_string(),
			sha256,
			scope,
			expires,
		});
		Ok(())
	})?;
	Ok((secret, entry))
}

pub fn revoke_token(app: &App, by: &User, check: Check, user: &str, name: &str) -> Result<Entry> {
	let summary = format!("Revoked token {name} of {user}");
	edit_users(app, &by.actor(), check, summary, |users| {
		let account = account(users, user)?;
		if !account.tokens.iter().any(|token| token.name == name) {
			return Err(Error::NotFound(format!("token {name} of {user}")));
		}
		account.tokens.retain(|token| token.name != name);
		Ok(())
	})
}

fn role_name(role: Role) -> &'static str {
	match role {
		Role::Member => "member",
		Role::Admin => "admin",
	}
}
