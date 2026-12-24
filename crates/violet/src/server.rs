use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};

use tokio::task::JoinHandle;

use violet_core::{Clock, Store, SystemClock};

use crate::app::{Shared, lock_root};
use crate::auth::{Auth, IMPLICIT_USER, LoginMode, User, Via};
use crate::migrate::{self, user_dir};
use crate::scan::Scans;
use crate::{App, Error, Models, Result, watcher};

/// Where an earlier violet kept the sign-in sessions.
const OLD_SESSIONS_FILE: &str = ".sessions.sqlite";

pub struct Server {
	root: PathBuf,
	shared: Shared,
	pub auth: Arc<Auth>,
	pub scans: Arc<Scans>,
	locked: bool,
	_lock: Option<std::fs::File>,
	tenants: Mutex<HashMap<String, Arc<App>>>,
	running: Mutex<Option<Running>>,
	feedback_url: OnceLock<String>,
}

struct Running {
	settings: watcher::Settings,
	tasks: HashMap<String, Vec<JoinHandle<()>>>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
	mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

impl Server {
	pub fn open(root: impl Into<PathBuf>, models: Models) -> Result<Arc<Self>> {
		Self::open_with_clock(root, models, Arc::new(SystemClock))
	}

	pub fn open_with_clock(
		root: impl Into<PathBuf>,
		models: Models,
		clock: Arc<dyn Clock>,
	) -> Result<Arc<Self>> {
		let migrate_to = std::env::var(migrate::MIGRATE_ENV).ok();
		Self::opening(root.into(), models, migrate_to, clock)
	}

	pub fn open_migrating(
		root: impl Into<PathBuf>,
		models: Models,
		migrate_to: Option<String>,
	) -> Result<Arc<Self>> {
		Self::opening(root.into(), models, migrate_to, Arc::new(SystemClock))
	}

	fn opening(
		root: PathBuf,
		models: Models,
		migrate_to: Option<String>,
		clock: Arc<dyn Clock>,
	) -> Result<Arc<Self>> {
		let root = std::path::absolute(root)?;
		std::fs::create_dir_all(&root)?;
		let lock = lock_root(&root)?;
		let migrated = migrate::migrate(&root, migrate_to.as_deref())?;
		let server = Self::start(root, models, Some(lock), clock)?;
		if let Some(user) = migrated {
			let reindexed = server.tenant(&user)?.reindex()?;
			tracing::info!(
				user,
				documents = reindexed.documents,
				"indexed the moved library"
			);
		}
		Ok(server)
	}

	pub fn open_read_only(root: impl Into<PathBuf>, models: Models) -> Result<Arc<Self>> {
		let root = std::path::absolute(root.into())?;
		if !migrate::legacy_items(&root)?.is_empty() {
			return Err(Error::Conflict(format!(
				"{} holds the library of an earlier violet: start violet serve, or any command \
				 that changes the library, once to move it into the folder of its user",
				root.display()
			)));
		}
		Self::start(root, models, None, Arc::new(SystemClock))
	}

	fn start(
		root: PathBuf,
		models: Models,
		lock: Option<std::fs::File>,
		clock: Arc<dyn Clock>,
	) -> Result<Arc<Self>> {
		let shared = Shared::new(&root, models, clock)?;
		if lock.is_some() {
			let taken = shared.store.import_sessions(&root, OLD_SESSIONS_FILE)?;
			crate::app::took("sign-in sessions", &taken);
		}
		Ok(Arc::new(Self {
			auth: shared.auth.clone(),
			scans: shared.scans.clone(),
			locked: lock.is_some(),
			_lock: lock,
			root,
			shared,
			tenants: Mutex::default(),
			running: Mutex::default(),
			feedback_url: OnceLock::new(),
		}))
	}

	pub(crate) fn store(&self) -> &Store {
		&self.shared.store
	}

	pub fn root(&self) -> &Path {
		&self.root
	}

	/// Where the UI sends feedback; none turns the panel off.
	pub fn feedback_url(&self) -> Option<&str> {
		self.feedback_url.get().map(String::as_str)
	}

	pub fn set_feedback_url(&self, url: String) {
		let _ = self.feedback_url.set(url);
	}

	pub fn tenant(&self, name: &str) -> Result<Arc<App>> {
		let dir = user_dir(&self.root, name)?;
		let key = name.to_ascii_lowercase();
		let (app, opened) = {
			let mut tenants = lock(&self.tenants);
			match tenants.get(&key) {
				Some(app) => (app.clone(), false),
				None => {
					let app = App::tenant(&key, dir, self.shared.clone(), self.locked)?;
					tenants.insert(key.clone(), app.clone());
					(app, true)
				}
			}
		};
		if opened {
			self.run(&app)?;
		}
		Ok(app)
	}

	pub fn tenant_of(&self, user: &User) -> Result<Arc<App>> {
		match (&user.name, user.via) {
			(Some(name), _) => self.tenant(name),
			(None, Via::Implicit) => self.tenant(IMPLICIT_USER),
			(None, _) => Err(Error::Forbidden(
				"no user is named: set VIOLET_USER to the user whose library this is".into(),
			)),
		}
	}

	pub fn tenants(&self) -> Vec<Arc<App>> {
		let mut tenants: Vec<Arc<App>> = lock(&self.tenants).values().cloned().collect();
		tenants.sort_by(|a, b| a.user.cmp(&b.user));
		tenants
	}

	fn implicit_reachable(&self) -> Result<bool> {
		let Some(users) = self.auth.users()? else {
			return Ok(true);
		};
		Ok(match self.auth.mode() {
			LoginMode::Off => false,
			LoginMode::Optional => true,
			LoginMode::Required => !users.any_credential(),
		})
	}

	fn wanted(&self) -> Result<Vec<String>> {
		let mut names: Vec<String> = self
			.auth
			.users()?
			.map(|users| {
				users
					.users
					.iter()
					.map(|account| account.name.to_ascii_lowercase())
					.collect()
			})
			.unwrap_or_default();
		if self.implicit_reachable()? && !names.iter().any(|name| name == IMPLICIT_USER) {
			names.push(IMPLICIT_USER.into());
		}
		Ok(names)
	}

	/// Never deletes the folder of a removed user.
	pub fn sync(&self) -> Result<()> {
		let wanted = self.wanted()?;
		for name in &wanted {
			self.run(&self.tenant(name)?)?;
		}
		let removed: Vec<Arc<App>> = self
			.tenants()
			.into_iter()
			.filter(|app| !app.user.as_ref().is_some_and(|user| wanted.contains(user)))
			.collect();
		for app in removed {
			self.park(&app);
		}
		Ok(())
	}

	pub fn serve(&self, settings: watcher::Settings) -> Result<()> {
		*lock(&self.running) = Some(Running {
			settings,
			tasks: HashMap::new(),
		});
		for app in self.tenants() {
			self.run(&app)?;
		}
		self.sync()
	}

	fn run(&self, app: &Arc<App>) -> Result<()> {
		let mut running = lock(&self.running);
		let Some(running) = running.as_mut() else {
			return Ok(());
		};
		let Some(name) = app.user.clone() else {
			return Ok(());
		};
		if running.tasks.contains_key(&name) {
			return Ok(());
		}
		let recovered = watcher::recover(app)?;
		if recovered > 0 {
			tracing::info!(user = name, recovered, "jobs put back in the queue");
		}
		let mut tasks = match app.connectors() {
			Some(connectors) => crate::connectors::spawn(app, connectors),
			None => {
				crate::connectors::start(app).map_err(|error| Error::Internal(error.to_string()))?
			}
		};
		tasks.push(tokio::spawn(watcher::watch(app.clone(), running.settings)));
		tasks.push(tokio::spawn(watcher::work(app.clone())));
		tracing::info!(user = name, library = %app.library.root().display(), "library open");
		running.tasks.insert(name, tasks);
		Ok(())
	}

	fn park(&self, app: &App) {
		let Some(name) = &app.user else {
			return;
		};
		let tasks = lock(&self.running)
			.as_mut()
			.and_then(|running| running.tasks.remove(name));
		if let Some(tasks) = tasks {
			for task in tasks {
				task.abort();
			}
			if let Some(connectors) = app.connectors() {
				connectors.pause();
			}
			if let Err(error) = watcher::put_back(app) {
				tracing::error!(%error, "the running job could not be put back in the queue");
			}
			tracing::info!(
				user = name,
				"library closed: its user is gone, its folder stays"
			);
		}
	}

	pub fn stop(&self) {
		for app in self.tenants() {
			self.park(&app);
		}
		*lock(&self.running) = None;
	}

	pub async fn model_status(&self) -> crate::app::ModelStatus {
		self.shared.model_status().await
	}

	pub fn has_vision(&self) -> bool {
		self.shared.vision.is_some()
	}

	pub fn has_text(&self) -> bool {
		self.shared.text.is_some()
	}
}

pub async fn blocking<T, F>(server: &Arc<Server>, work: F) -> Result<T>
where
	T: Send + 'static,
	F: FnOnce(&Server) -> Result<T> + Send + 'static,
{
	let server = server.clone();
	tokio::task::spawn_blocking(move || work(&server))
		.await
		.map_err(Error::from)?
}
