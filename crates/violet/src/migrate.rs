//! Each item is renamed on its own, never copied, and never over something that is there
//! already, so a move cut short goes on where it stopped at the next start.

use std::io::ErrorKind;
use std::path::{Path, PathBuf};

use violet_core::ConnectorStore;

use crate::auth::{Role, USERS_FILE, Users, valid_user};
use crate::{Error, Result};

pub const MIGRATE_ENV: &str = "VIOLET_MIGRATE_TO";
pub const USERS_DIR: &str = "users";
pub const LIBRARY_ITEMS: [&str; 11] = [
	"inbox",
	"library",
	".originals",
	".journal.jsonl",
	".pending.json",
	".index.sqlite",
	".index.sqlite-wal",
	".index.sqlite-shm",
	".connectors.sqlite",
	".connectors.sqlite-wal",
	".connectors.sqlite-shm",
];
const RETIRED: [&str; 1] = [".areas.json"];

pub fn user_dir(root: &Path, name: &str) -> Result<PathBuf> {
	valid_user(name)?;
	Ok(root.join(USERS_DIR).join(name.to_ascii_lowercase()))
}

fn exists(path: &Path) -> Result<bool> {
	match std::fs::symlink_metadata(path) {
		Ok(_) => Ok(true),
		Err(error) if error.kind() == ErrorKind::NotFound => Ok(false),
		Err(error) => Err(error.into()),
	}
}

pub fn legacy_items(root: &Path) -> Result<Vec<&'static str>> {
	let mut found = Vec::new();
	for item in LIBRARY_ITEMS {
		if exists(&root.join(item))? {
			found.push(item);
		}
	}
	Ok(found)
}

fn target(root: &Path, wanted: Option<&str>) -> Result<String> {
	if let Some(wanted) = wanted.map(str::trim).filter(|wanted| !wanted.is_empty()) {
		valid_user(wanted)?;
		return Ok(wanted.to_string());
	}
	let users = match std::fs::read(root.join(USERS_FILE)) {
		Ok(bytes) => Some(Users::parse(&bytes)?),
		Err(error) if error.kind() == ErrorKind::NotFound => None,
		Err(error) => return Err(error.into()),
	};
	let admins: Vec<&str> = users
		.iter()
		.flat_map(|users| &users.users)
		.filter(|account| account.role == Role::Admin)
		.map(|account| account.name.as_str())
		.collect();
	match admins.as_slice() {
		[admin] => Ok((*admin).to_string()),
		[] => Err(Error::Conflict(format!(
			"{} holds the library of an earlier violet, which now goes into the folder of one \
			 user, and the users file names no admin to give it to: set {MIGRATE_ENV} to the \
			 user it belongs to ({} for the implicit admin of a library without users)",
			root.display(),
			crate::auth::IMPLICIT_USER
		))),
		several => Err(Error::Conflict(format!(
			"{} holds the library of an earlier violet, which now goes into the folder of one \
			 user, and the users file names several admins ({}): set {MIGRATE_ENV} to the one \
			 it belongs to",
			root.display(),
			several.join(", ")
		))),
	}
}

fn empty_dir(path: &Path) -> Result<bool> {
	Ok(path.is_dir() && std::fs::read_dir(path)?.next().is_none())
}

pub fn migrate(root: &Path, wanted: Option<&str>) -> Result<Option<String>> {
	for retired in RETIRED {
		if exists(&root.join(retired))? {
			tracing::warn!(
				file = retired,
				"no longer used: each user has a library of their own"
			);
		}
	}
	let items = legacy_items(root)?;
	if items.is_empty() {
		return Ok(None);
	}
	let name = target(root, wanted)?;
	let dir = user_dir(root, &name)?;
	for item in &items {
		let to = dir.join(item);
		if exists(&to)? && !empty_dir(&to)? {
			return Err(Error::Conflict(format!(
				"{} is at the root, from an earlier violet, and {} exists too; violet moves \
				 nothing over what is there: move one of them away and start again",
				root.join(item).display(),
				to.display()
			)));
		}
	}
	std::fs::create_dir_all(&dir)?;
	for item in &items {
		let (from, to) = (root.join(item), dir.join(item));
		if empty_dir(&to)? {
			std::fs::remove_dir(&to)?;
		}
		std::fs::rename(&from, &to)?;
		tracing::info!(from = %from.display(), to = %to.display(), "moved");
	}
	let connectors = dir.join(".connectors.sqlite");
	if connectors.is_file() {
		let store = ConnectorStore::open(&connectors)?;
		for definition in store.definitions()? {
			let owner = definition.owner.as_deref();
			if owner.is_some_and(|owner| !owner.eq_ignore_ascii_case(&name)) {
				tracing::warn!(
					connector = definition.name,
					owner,
					user = name,
					"the connector of another user stays in the library it was moved into"
				);
			}
		}
	}
	tracing::info!(user = name, dir = %dir.display(), "the library of an earlier violet is now the library of this user");
	Ok(Some(name))
}
