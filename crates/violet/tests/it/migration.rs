use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::http::StatusCode;
use serde_json::json;
use violet::auth::{Role, Scope, User};
use violet::connectors::Connectors;
use violet::documents::{self, Patch};
use violet::migrate::{self, LIBRARY_ITEMS};
use violet::pipeline;
use violet::users::{self, NO_CHECK};
use violet::{App, Error, Models, Server};
use violet_core::{ConnectorDefinition, Pending, Step};

use crate::common::{Harness, splitting_fake, three_pages};
use crate::users::{Api, As};

struct Legacy {
	dir: tempfile::TempDir,
	models: Models,
	alex: String,
	sam: String,
	edited: uuid::Uuid,
	stray: PathBuf,
}

impl Legacy {
	fn root(&self) -> PathBuf {
		self.dir.path().join("root")
	}
}

fn imap(name: &str, owner: Option<&str>) -> ConnectorDefinition {
	ConnectorDefinition {
		name: name.into(),
		kind: "imap".into(),
		owner: owner.map(str::to_string),
		username: "u".into(),
		password: "p".into(),
		schedule: "every 10m".into(),
		utc_offset: "+00:00".into(),
		area: None,
		tags: Vec::new(),
		options: json!({"host": "127.0.0.1", "port": 1, "security": "plain"}).to_string(),
	}
}

async fn legacy() -> Legacy {
	let dir = tempfile::tempdir().unwrap();
	let root = dir.path().join("root");
	let models = splitting_fake().await.models();
	let app = App::open(&root, models.clone()).unwrap();
	std::fs::write(app.library.inbox().join("three.pdf"), three_pages()).unwrap();
	pipeline::ingest(&app, Path::new("three.pdf"))
		.await
		.unwrap();
	let implicit = User::implicit();
	users::add(&app, &implicit, NO_CHECK, "Alex", Role::Admin, None).unwrap();
	users::add(&app, &implicit, NO_CHECK, "sam", Role::Member, None).unwrap();
	let alex = users::add_token(&app, &implicit, NO_CHECK, "alex", "t", Scope::Admin, None)
		.unwrap()
		.0;
	let sam = users::add_token(&app, &implicit, NO_CHECK, "sam", "t", Scope::Write, None)
		.unwrap()
		.0;
	let (_, bill) = app
		.library
		.sidecars()
		.unwrap()
		.into_iter()
		.find(|(_, sidecar)| sidecar.title == "Electricity Bill")
		.unwrap();
	let patch = Patch {
		title: Some("Power".into()),
		..Patch::default()
	};
	let edited = documents::update(&app, bill.id, patch)
		.unwrap()
		.result
		.sidecar
		.id;
	let old = rusqlite::Connection::open(app.library.connectors_path()).unwrap();
	old.execute_batch(
		"CREATE TABLE connectors (name TEXT PRIMARY KEY, state TEXT, last_run INTEGER,
			last_success INTEGER, last_error TEXT, last_report TEXT,
			needs_login INTEGER NOT NULL DEFAULT 0, removed INTEGER NOT NULL DEFAULT 0,
			kind TEXT, owner TEXT, username TEXT, password TEXT, schedule TEXT,
			utc_offset TEXT, area TEXT, tags TEXT, options TEXT)",
	)
	.unwrap();
	for connector in [
		imap("alex-mail", Some("Alex")),
		imap("sam-mail", Some("sam")),
	] {
		old.execute(
			"INSERT INTO connectors (name, kind, owner, username, password, schedule, utc_offset,
				tags, options) VALUES (?1, ?2, ?3, ?4, ?5, ?6, ?7, '[]', ?8)",
			rusqlite::params![
				connector.name,
				connector.kind,
				connector.owner,
				connector.username,
				connector.password,
				connector.schedule,
				connector.utc_offset,
				connector.options
			],
		)
		.unwrap();
	}
	drop(old);
	std::fs::write(app.library.inbox().join("waiting.pdf"), three_pages()).unwrap();
	let mut stray = bill.clone();
	stray.id = uuid::Uuid::new_v4();
	stray.title = "Half written".into();
	let stray_path = PathBuf::from("Other/Undated/half.pdf");
	app.library
		.write_document(&stray_path, &three_pages(), &stray)
		.unwrap();
	app.journal()
		.set_pending(&Pending {
			entry: uuid::Uuid::new_v4(),
			steps: vec![Step::Create {
				document: (stray.id, stray_path.clone()),
			}],
		})
		.unwrap();
	std::fs::write(
		root.join(".areas.json"),
		r#"{"private": [{"area": "Health", "members": ["sam"]}]}"#,
	)
	.unwrap();
	drop(app);
	Legacy {
		dir,
		models,
		alex,
		sam,
		edited,
		stray: stray_path,
	}
}

fn api(legacy: Legacy, migrate_to: Option<&str>) -> (Api, Legacy) {
	let server = Server::open_migrating(
		legacy.root(),
		legacy.models.clone(),
		migrate_to.map(Into::into),
	)
	.unwrap();
	let app = server.tenant("alex").unwrap();
	let router = violet::http::router(server.clone());
	let dir = tempfile::tempdir().unwrap();
	let clock = Arc::new(violet_core::FakeClock::new(time::OffsetDateTime::now_utc()));
	let harness = Harness {
		dir,
		server,
		app,
		clock,
	};
	(Api { harness, router }, legacy)
}

#[tokio::test]
async fn the_library_of_an_earlier_violet_becomes_the_library_of_its_admin() {
	let legacy = legacy().await;
	let root = legacy.root();
	let (api, legacy) = api(legacy, None);
	assert!(migrate::legacy_items(&root).unwrap().is_empty());
	let moved = root.join("users/alex");
	for item in [
		"inbox/waiting.pdf",
		"library/Health",
		".originals",
		".journal.jsonl",
		".index.sqlite",
		".connectors.sqlite",
	] {
		assert!(moved.join(item).exists(), "{item}");
	}
	assert!(!moved.join(".pending.json").exists());
	assert!(!moved.join("library").join(&legacy.stray).exists());
	for kept in [".users.json", ".areas.json", ".lock"] {
		assert!(root.join(kept).is_file(), "{kept}");
	}

	let (alex, sam) = (As::Token(&legacy.alex), As::Token(&legacy.sam));
	let mut titles = api.titles(alex).await;
	titles.sort();
	assert_eq!(titles, ["Power", "Receipt"]);
	assert_eq!(api.ok("/api/search?q=pharmacy", alex).await["total"], 1);
	assert!(api.titles(sam).await.is_empty());
	let edited = format!("/api/documents/{}", legacy.edited);
	assert_eq!(api.get(&edited, alex).await.status, StatusCode::OK);
	assert_eq!(api.get(&edited, sam).await.status, StatusCode::NOT_FOUND);
	assert_eq!(
		api.get(&format!("{edited}/file"), sam).await.status,
		StatusCode::NOT_FOUND
	);
	assert!(
		api.ok("/api/activity", sam)
			.await
			.as_array()
			.unwrap()
			.is_empty()
	);
	assert_eq!(
		api.ok("/api/facets", sam).await["areas"],
		json!([]),
		"the private areas file is gone from use"
	);

	for user in ["alex", "sam"] {
		let library = api.library(user);
		let connectors = Connectors::open(
			violet::connectors::kinds::builtin(),
			library.state.connectors(),
			library.clock(),
		)
		.unwrap();
		assert!(library.set_connectors(connectors).is_ok());
	}
	let listed = api.ok("/api/connectors", alex).await;
	let names: Vec<&str> = listed["connectors"]
		.as_array()
		.unwrap()
		.iter()
		.map(|connector| connector["name"].as_str().unwrap())
		.collect();
	assert_eq!(names, ["alex-mail", "sam-mail"]);
	assert_eq!(
		api.ok("/api/connectors", sam).await["connectors"],
		json!([])
	);
	assert_eq!(
		api.call("POST", "/api/connectors/sam-mail/run", json!({}), sam)
			.await
			.status,
		StatusCode::NOT_FOUND
	);

	let activity = api.ok("/api/activity", alex).await;
	let update = activity
		.as_array()
		.unwrap()
		.iter()
		.find(|item| item["entry"]["action"]["kind"] == "update")
		.unwrap();
	assert_eq!(update["undoable"], true);
	let undo = format!(
		"/api/activity/{}/undo",
		update["entry"]["id"].as_str().unwrap()
	);
	assert_eq!(
		api.call("POST", &undo, json!({}), sam).await.status,
		StatusCode::NOT_FOUND
	);
	let undone = api.call("POST", &undo, json!({}), alex).await;
	assert_eq!(undone.status, StatusCode::OK, "{:?}", undone.json());
	assert!(
		api.titles(alex)
			.await
			.contains(&"Electricity Bill".to_string())
	);

	let token = activity
		.as_array()
		.unwrap()
		.iter()
		.find(|item| item["entry"]["summary"] == "Added token t for sam")
		.unwrap();
	let undo = format!(
		"/api/activity/{}/undo",
		token["entry"]["id"].as_str().unwrap()
	);
	let undone = api.call("POST", &undo, json!({}), alex).await;
	assert_eq!(undone.status, StatusCode::OK, "{:?}", undone.json());
	assert_eq!(
		api.get("/api/me", sam).await.status,
		StatusCode::UNAUTHORIZED,
		"the undo wrote the users file of the server"
	);

	drop(api);
	let again = Server::open_migrating(&root, legacy.models.clone(), None).unwrap();
	assert_eq!(
		again
			.tenant("alex")
			.unwrap()
			.library
			.sidecars()
			.unwrap()
			.len(),
		2
	);
}

#[tokio::test]
async fn a_move_cut_short_goes_on_and_nothing_is_moved_over_what_is_there() {
	let legacy = legacy().await;
	let root = legacy.root();
	let target = root.join("users/alex");
	std::fs::create_dir_all(&target).unwrap();
	std::fs::rename(root.join("library"), target.join("library")).unwrap();
	std::fs::rename(root.join(".journal.jsonl"), target.join(".journal.jsonl")).unwrap();
	std::fs::create_dir(target.join("inbox")).unwrap();
	let (api, legacy) = api(legacy, None);
	assert!(migrate::legacy_items(&root).unwrap().is_empty());
	assert!(target.join("inbox/waiting.pdf").is_file());
	assert_eq!(api.titles(As::Token(&legacy.alex)).await.len(), 2);
	drop(api);

	let legacy = self::legacy().await;
	let root = legacy.root();
	let target = root.join("users/alex/.originals");
	std::fs::create_dir_all(&target).unwrap();
	std::fs::write(target.join("keep"), b"there already").unwrap();
	let refused = Server::open_migrating(&root, legacy.models.clone(), None);
	let Err(Error::Conflict(message)) = refused else {
		panic!("moved over what was there");
	};
	assert!(message.contains("moves nothing over"), "{message}");
	assert_eq!(
		std::fs::read(target.join("keep")).unwrap(),
		b"there already"
	);
	for item in ["library", "inbox", ".journal.jsonl", ".originals"] {
		assert!(root.join(item).exists(), "{item} stays where it was");
	}
	assert!(!root.join("users/alex/library").exists());
}

#[tokio::test]
async fn the_library_goes_to_the_only_admin_or_to_whom_violet_migrate_to_names() {
	let legacy = legacy().await;
	let root = legacy.root();
	let app = App::open_read_only(&root, Models::default()).unwrap();
	users::add(&app, &User::implicit(), NO_CHECK, "kim", Role::Admin, None).unwrap();
	drop(app);
	let read_only = Server::open_read_only(&root, Models::default());
	assert!(matches!(read_only, Err(Error::Conflict(_))));
	let Err(Error::Conflict(message)) = Server::open_migrating(&root, Models::default(), None)
	else {
		panic!("an ambiguous root was moved");
	};
	assert!(message.contains("several admins (Alex, kim)"), "{message}");
	assert!(message.contains(migrate::MIGRATE_ENV), "{message}");
	for bad in ["../evil", ".hidden", "a/b"] {
		assert!(Server::open_migrating(&root, Models::default(), Some(bad.into())).is_err());
	}
	assert!(!root.join("users").exists());
	assert!(!legacy.dir.path().join("evil").exists());
	let server = Server::open_migrating(&root, Models::default(), Some("kim".into())).unwrap();
	assert!(root.join("users/kim/library/Health").is_dir());
	assert_eq!(
		server
			.tenant("kim")
			.unwrap()
			.library
			.sidecars()
			.unwrap()
			.len(),
		2
	);
	assert!(
		server
			.tenant("alex")
			.unwrap()
			.library
			.sidecars()
			.unwrap()
			.is_empty()
	);

	let dir = tempfile::tempdir().unwrap();
	let root = dir.path().join("root");
	drop(App::open(&root, Models::default()).unwrap());
	let Err(Error::Conflict(message)) = Server::open_migrating(&root, Models::default(), None)
	else {
		panic!("a root without users was moved");
	};
	assert!(message.contains("names no admin"), "{message}");
	Server::open_migrating(&root, Models::default(), Some("admin".into())).unwrap();
	for item in LIBRARY_ITEMS
		.iter()
		.filter(|item| !item.ends_with("-wal") && !item.ends_with("-shm"))
	{
		assert!(!root.join(item).exists(), "{item}");
	}
	assert!(root.join("users/admin/library").is_dir());
}

#[tokio::test]
async fn a_user_name_never_leaves_the_folder_of_the_users() {
	let dir = tempfile::tempdir().unwrap();
	let root = dir.path().join("root");
	let server = Server::open(&root, Models::default()).unwrap();
	let app = server.tenant("alex").unwrap();
	for bad in [
		"..",
		".",
		"../evil",
		"a/../../evil",
		"/etc",
		".hidden",
		"a/b",
		"a\\b",
		"a\0b",
		"a\nb",
		"",
		"é",
	] {
		assert!(
			matches!(server.tenant(bad), Err(Error::Invalid(_))),
			"{bad:?}"
		);
		assert!(
			users::add(&app, &User::implicit(), NO_CHECK, bad, Role::Member, None).is_err(),
			"{bad:?}"
		);
	}
	assert!(!dir.path().join("evil").exists());
	assert!(!root.join("evil").exists());
	let mut names = crate::common::names(&root.join("users"));
	names.sort();
	assert_eq!(names, ["alex"]);
	let same = server.tenant("ALEX").unwrap();
	assert!(Arc::ptr_eq(&same, &app));
}
