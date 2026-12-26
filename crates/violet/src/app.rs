use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, OnceLock, PoisonError};
use std::time::{Duration, Instant};

use serde::Serialize;
use time::OffsetDateTime;
use tokio::sync::{Notify, Semaphore};
use violet_core::{
	Clock, Database, Imported, Index, Journal, Library, LibraryState, Store, SystemClock,
};
use violet_model::{Client, ModelConfig};

use crate::cache::PageCache;
use crate::{Error, Result};

const PAGE_CACHE_BYTES: usize = 64 * 1024 * 1024;
const CONCURRENT_RENDERS: usize = 2;
const CONCURRENT_JOBS: usize = 1;
const MODEL_STATUS_TTL: Duration = Duration::from_secs(15);
pub const DEFAULT_JOB_DEADLINE: Duration = Duration::from_secs(4 * 60 * 60);

/// The endpoints to use; `text` analyses, and falls back to `vision` when not set.
#[derive(Debug, Clone, Default)]
pub struct Models {
	pub vision: Option<ModelConfig>,
	pub text: Option<ModelConfig>,
	/// How long reading and analysing one inbox file may take before its job fails;
	/// [`DEFAULT_JOB_DEADLINE`] when not set.
	pub job_deadline: Option<Duration>,
}

/// What [`App::reindex`] did.
#[derive(Debug)]
pub struct Reindexed {
	pub documents: usize,
	/// Paths under `library/` and what is wrong with them.
	pub problems: Vec<(PathBuf, String)>,
}

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ModelStatus {
	pub vision: bool,
	pub text: bool,
}

pub const DATABASE_ENV: &str = "DATABASE_URL";

#[derive(Clone)]
pub struct Shared {
	pub vision: Option<Arc<Client>>,
	pub text: Option<Arc<Client>>,
	pub job_deadline: Duration,
	pub pages: Arc<PageCache>,
	pub renders: Arc<Semaphore>,
	/// Held by a job while it runs, so that the libraries of all users share the model.
	pub jobs: Arc<Semaphore>,
	pub auth: Arc<crate::auth::Auth>,
	pub scans: Arc<crate::scan::Scans>,
	pub clock: Arc<dyn Clock>,
	model_status: Arc<Mutex<Option<(Instant, ModelStatus)>>>,
	pub(crate) store: Store,
}

impl Shared {
	pub fn new(root: &Path, models: Models, clock: Arc<dyn Clock>) -> Result<Self> {
		let store = Store::open(root, database(root).as_ref())?;
		let client = |config: Option<ModelConfig>| {
			config
				.map(|config| Client::new(config).map(Arc::new))
				.transpose()
		};
		Ok(Self {
			vision: client(models.vision)?,
			text: client(models.text)?,
			job_deadline: models.job_deadline.unwrap_or(DEFAULT_JOB_DEADLINE),
			pages: Arc::new(PageCache::new(PAGE_CACHE_BYTES)),
			renders: Arc::new(Semaphore::new(CONCURRENT_RENDERS)),
			jobs: Arc::new(Semaphore::new(CONCURRENT_JOBS)),
			auth: Arc::new(crate::auth::Auth::new(root, clock.clone(), store.clone())),
			scans: Arc::new(crate::scan::Scans::new(
				crate::scan::SESSION_IDLE,
				clock.clone(),
			)),
			clock,
			model_status: Arc::default(),
			store,
		})
	}

	pub async fn model_status(&self) -> ModelStatus {
		let cached = *lock(&self.model_status);
		if let Some((at, status)) = cached
			&& at.elapsed() < MODEL_STATUS_TTL
		{
			return status;
		}
		let ready = async |client: Option<&Client>| match client {
			Some(client) => client.ready().await,
			None => false,
		};
		let (vision, text) =
			tokio::join!(ready(self.vision.as_deref()), ready(self.text.as_deref()));
		let status = ModelStatus {
			vision,
			text: if self.text.is_some() { text } else { vision },
		};
		*lock(&self.model_status) = Some((Instant::now(), status));
		status
	}
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
	mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

/// One user's library on a server, or a library opened on its own, shared by its worker, the
/// HTTP handlers and the CLI. The index is behind a mutex that every change to the library
/// holds from start to end, so changes are serialised; never hold it across an await.
pub struct App {
	pub user: Option<String>,
	pub library: Library,
	/// What a reindex cannot rebuild.
	pub state: LibraryState,
	index: Mutex<Index>,
	/// Held while a numbered filing enters the inbox.
	pub(crate) filing: Mutex<()>,
	pub vision: Option<Arc<Client>>,
	pub text: Option<Arc<Client>>,
	pub job_deadline: Duration,
	pub pages: Arc<PageCache>,
	pub renders: Arc<Semaphore>,
	pub jobs: Arc<Semaphore>,
	pub wake_worker: Notify,
	pub wake_watcher: Notify,
	shared: Shared,
	locked: bool,
	_lock: Option<std::fs::File>,
	connectors: OnceLock<Arc<crate::connectors::Connectors>>,
	pub auth: Arc<crate::auth::Auth>,
	pub scans: Arc<crate::scan::Scans>,
}

impl App {
	/// A library on its own, with the settings at its root: takes its lock for as long as the
	/// app lives, refused while another process holds it, and rolls back a change a dead
	/// process left unfinished. An index that did not exist is rebuilt from the sidecars.
	pub fn open(root: impl Into<PathBuf>, models: Models) -> Result<Arc<Self>> {
		let library = Library::open(root)?;
		let lock = lock_root(library.root())?;
		let shared = Shared::new(library.root(), models, Arc::new(SystemClock))?;
		Self::start(None, library, shared, true, Some(lock))
	}

	pub fn open_read_only(root: impl Into<PathBuf>, models: Models) -> Result<Arc<Self>> {
		let library = Library::open(root)?;
		let shared = Shared::new(library.root(), models, Arc::new(SystemClock))?;
		Self::start(None, library, shared, false, None)
	}

	pub fn now(&self) -> OffsetDateTime {
		self.shared.clock.now()
	}

	pub fn clock(&self) -> Arc<dyn Clock> {
		self.shared.clock.clone()
	}

	pub fn tenant(user: &str, root: PathBuf, shared: Shared, locked: bool) -> Result<Arc<Self>> {
		Self::start(
			Some(user.to_string()),
			Library::open(root)?,
			shared,
			locked,
			None,
		)
	}

	fn start(
		user: Option<String>,
		library: Library,
		shared: Shared,
		locked: bool,
		lock: Option<std::fs::File>,
	) -> Result<Arc<Self>> {
		let fresh = !library.index_path().exists();
		let index = Index::open(&library.index_path())?;
		let state = shared.store.library(user.as_deref().unwrap_or_default());
		if locked {
			let taken = state.import(
				library.root(),
				&library.index_path(),
				&library.connectors_path(),
			)?;
			took(user.as_deref().unwrap_or("this library"), &taken);
		}
		let app = Arc::new(Self {
			user,
			library,
			state,
			index: Mutex::new(index),
			filing: Mutex::default(),
			vision: shared.vision.clone(),
			text: shared.text.clone(),
			job_deadline: shared.job_deadline,
			pages: shared.pages.clone(),
			renders: shared.renders.clone(),
			jobs: shared.jobs.clone(),
			wake_worker: Notify::new(),
			wake_watcher: Notify::new(),
			auth: shared.auth.clone(),
			scans: shared.scans.clone(),
			shared,
			locked,
			_lock: lock,
			connectors: OnceLock::new(),
		});
		if fresh {
			app.reindex()?;
		}
		if locked && let Err(error) = crate::change::recover(&app) {
			tracing::error!(%error, "a change that did not finish could not be rolled back");
		}
		Ok(app)
	}

	/// The state of the library of `name` in `dir`, which may not have been opened yet.
	pub fn state_of(&self, name: &str, dir: &Path) -> Result<LibraryState> {
		let state = self.shared.store.library(&name.to_ascii_lowercase());
		if self.locked {
			state.import(
				dir,
				&dir.join(violet_core::library::INDEX_FILE),
				&dir.join(violet_core::library::CONNECTORS_FILE),
			)?;
		}
		Ok(state)
	}

	/// The libraries with state in the store, whether their folders are there or not.
	pub fn stored_libraries(&self) -> Result<Vec<String>> {
		Ok(self.shared.store.libraries()?)
	}

	/// The connectors, once the server started them.
	pub fn connectors(&self) -> Option<&Arc<crate::connectors::Connectors>> {
		self.connectors.get()
	}

	pub fn set_connectors(
		&self,
		connectors: Arc<crate::connectors::Connectors>,
	) -> Result<(), Arc<crate::connectors::Connectors>> {
		self.connectors.set(connectors)
	}

	pub fn index(&self) -> MutexGuard<'_, Index> {
		lock(&self.index)
	}

	pub fn holds_lock(&self) -> bool {
		self.locked
	}

	pub fn journal(&self) -> Journal {
		Journal::open(&self.library.journal_path())
	}

	/// The client that analyses documents.
	pub fn analyst(&self) -> Option<&Client> {
		self.text.as_deref().or(self.vision.as_deref())
	}

	/// Rebuilds the index from the sidecars. Changes no file; what does not add up in the
	/// library is logged and returned.
	pub fn reindex(&self) -> Result<Reindexed> {
		let mut index = self.index();
		let problems = self.library.scan()?.invalid;
		for (path, reason) in &problems {
			tracing::warn!(path = %path.display(), reason, "library drift");
		}
		Ok(Reindexed {
			documents: index.rebuild(&self.library)?,
			problems,
		})
	}

	/// Whether the endpoints answer, asked at most every few seconds.
	pub async fn model_status(&self) -> ModelStatus {
		self.shared.model_status().await
	}
}

const RETRIES: std::ops::Range<u32> = 0..25;

/// Runs `work` again while the database does not answer, for about ten minutes: what it
/// records must not be lost to a restart of the database.
pub(crate) async fn insist<T, F>(app: &Arc<App>, work: F) -> Result<T>
where
	T: Send + 'static,
	F: Fn(&App) -> violet_core::Result<T> + Clone + Send + 'static,
{
	for retry in RETRIES {
		let work = work.clone();
		match blocking(app, move |app| Ok(work(app))).await? {
			Err(violet_core::Error::Unreachable(error)) => {
				tracing::warn!(error, "the database does not answer; trying again");
				tokio::time::sleep(Duration::from_secs(1 << retry.min(5))).await;
			}
			done => return Ok(done?),
		}
	}
	blocking(app, move |app| Ok(work(app)?)).await
}

/// Postgres when `DATABASE_URL` names it, else none for the file at the root.
fn database(root: &Path) -> Option<Database> {
	match std::env::var(DATABASE_ENV) {
		Ok(url) if !url.trim().is_empty() => Some(Database {
			url: url.trim().to_string(),
			schema: None,
		}),
		_ => violet_core::store::testing::database(root),
	}
}

/// Logs what was taken over from the files of an earlier violet.
pub(crate) fn took(whose: &str, imported: &Imported) {
	match imported {
		Imported::Nothing => {}
		Imported::NotEmpty => tracing::warn!(
			whose,
			"the state files of an earlier violet are left alone: there is newer state"
		),
		Imported::Elsewhere => tracing::warn!(
			whose,
			"the state files of an earlier violet were taken over into another database: this \
			 one starts without them; see docs/store.md"
		),
		Imported::Outdated => tracing::warn!(
			whose,
			"an earlier violet has run since its state was taken over; what it changed is not here"
		),
		Imported::Done(rows) => {
			tracing::info!(whose, ?rows, "took over the state of an earlier violet");
		}
	}
}

pub fn lock_root(root: &Path) -> Result<std::fs::File> {
	violet_core::library::lock(root).map_err(|error| match error {
		violet_core::Error::Locked(root) => Error::Conflict(format!(
			"the library at {root} is in use by another violet process; stop it or make \
			 the change through its web UI"
		)),
		other => other.into(),
	})
}

/// Runs a synchronous piece of library work off the async threads.
pub async fn blocking<T, F>(app: &Arc<App>, work: F) -> Result<T>
where
	T: Send + 'static,
	F: FnOnce(&App) -> Result<T> + Send + 'static,
{
	let app = app.clone();
	tokio::task::spawn_blocking(move || work(&app))
		.await
		.map_err(Error::from)?
}
