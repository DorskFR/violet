use std::net::TcpListener;
use std::os::fd::OwnedFd;
use std::path::{Path, PathBuf};
use std::process::{Child, Command, Stdio};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

use axum::http::StatusCode;
use lopdf::{Document, Object};
use serde_json::{Value, json};

use crate::users::{Api, As, household};

#[tokio::test]
async fn only_admins_set_the_scanner_hosts() {
	let home = household(None).await;
	let api = &home.api;
	let hosts = json!({"hosts": ["green-2.lan", "[fd00::2]:7000"]});
	for who in [As::Token(&home.sam), As::Token(&home.sam_reader)] {
		assert_eq!(
			api.get("/api/scanners/hosts", who).await.status,
			StatusCode::FORBIDDEN
		);
		let answer = api
			.call("PUT", "/api/scanners/hosts", hosts.clone(), who)
			.await;
		assert_eq!(answer.status, StatusCode::FORBIDDEN);
	}
	let answer = api
		.call("PUT", "/api/scanners/hosts", hosts, As::Token(&home.alex))
		.await;
	assert_eq!(answer.status, StatusCode::OK, "{:?}", answer.json());
	assert_eq!(
		answer.json(),
		json!({"hosts": ["green-2.lan:6566", "[fd00::2]:7000"]})
	);
	let bad = api
		.call(
			"PUT",
			"/api/scanners/hosts",
			json!({"hosts": ["http://x/"]}),
			As::Token(&home.alex),
		)
		.await;
	assert_eq!(bad.status, StatusCode::BAD_REQUEST);
	assert_eq!(
		api.ok("/api/scanners/hosts", As::Token(&home.alex)).await,
		json!({"hosts": ["green-2.lan:6566", "[fd00::2]:7000"]})
	);
	let file = home.api.harness.root().join(".scanners.json");
	assert!(file.is_file());
}

#[tokio::test]
async fn members_cannot_make_the_server_connect_to_other_hosts() {
	let home = household(None).await;
	let api = &home.api;
	let listener = TcpListener::bind("127.0.0.1:0").unwrap();
	listener.set_nonblocking(true).unwrap();
	let target = format!("127.0.0.1:{}", listener.local_addr().unwrap().port());

	assert_eq!(
		api.get("/api/scanners", As::Token(&home.sam_reader))
			.await
			.status,
		StatusCode::FORBIDDEN
	);
	let refused = api
		.call("POST", "/api/scans", json!({}), As::Token(&home.sam_reader))
		.await;
	assert_eq!(refused.status, StatusCode::FORBIDDEN);

	let created = api
		.call("POST", "/api/scans", json!({}), As::Token(&home.sam))
		.await;
	assert_eq!(created.status, StatusCode::CREATED, "{:?}", created.json());
	let id = created.json()["id"].as_str().unwrap().to_string();
	let scan = json!({"host": target, "device": "test:0"});
	let answer = api
		.call(
			"POST",
			&format!("/api/scans/{id}/pages"),
			scan,
			As::Token(&home.sam),
		)
		.await;
	assert_eq!(answer.status, StatusCode::NOT_FOUND, "{:?}", answer.json());
	let options = api
		.get(
			&format!("/api/scanners/options?host={target}&device=test:0"),
			As::Token(&home.sam),
		)
		.await;
	assert_eq!(options.status, StatusCode::NOT_FOUND);
	assert!(
		listener.accept().is_err(),
		"the server connected to {target}"
	);

	assert_eq!(
		api.get(&format!("/api/scans/{id}"), As::Token(&home.alex))
			.await
			.status,
		StatusCode::NOT_FOUND
	);
	let discarded = api
		.send(
			axum::http::Request::delete(format!("/api/scans/{id}"))
				.body(axum::body::Body::empty())
				.unwrap(),
			As::Token(&home.sam),
		)
		.await;
	assert_eq!(discarded.status, StatusCode::OK);
	assert_eq!(
		api.get(&format!("/api/scans/{id}"), As::Token(&home.sam))
			.await
			.status,
		StatusCode::NOT_FOUND
	);
}

/// Runs `saned` inetd-style, one process per connection as socket activation does: its
/// standalone mode can abort on the first connection while it registers with Avahi.
struct Saned {
	config: tempfile::TempDir,
	port: u16,
	children: Arc<Mutex<Vec<Child>>>,
	stop: Arc<AtomicBool>,
}

impl Saned {
	fn binary() -> Option<PathBuf> {
		std::env::var_os("VIOLET_TEST_SANED")
			.map(PathBuf::from)
			.into_iter()
			.chain(
				[
					"/usr/sbin/saned",
					"/usr/local/sbin/saned",
					"/opt/homebrew/sbin/saned",
				]
				.map(PathBuf::from),
			)
			.find(|path| path.is_file())
	}

	fn start() -> Option<Self> {
		let binary = Self::binary()?;
		let config = tempfile::tempdir().unwrap();
		std::fs::write(config.path().join("dll.conf"), "test\n").unwrap();
		std::fs::write(config.path().join("saned.conf"), "127.0.0.1\n").unwrap();
		let listener = TcpListener::bind("127.0.0.1:0").unwrap();
		let port = listener.local_addr().unwrap().port();
		let children = Arc::new(Mutex::new(Vec::new()));
		let stop = Arc::new(AtomicBool::new(false));
		let (spawned, stopping, dir) =
			(children.clone(), stop.clone(), config.path().to_path_buf());
		std::thread::spawn(move || {
			for stream in listener.incoming() {
				if stopping.load(Ordering::SeqCst) {
					return;
				}
				let Ok(stream) = stream else { continue };
				let log = std::fs::OpenOptions::new()
					.create(true)
					.append(true)
					.open(dir.join("saned.log"))
					.unwrap();
				let output = OwnedFd::from(stream.try_clone().unwrap());
				let child = Command::new(&binary)
					.args(["-e", "-d", "5"])
					.env("SANE_CONFIG_DIR", &dir)
					.stdin(Stdio::from(OwnedFd::from(stream)))
					.stdout(Stdio::from(output))
					.stderr(log)
					.spawn();
				if let Ok(child) = child {
					spawned.lock().unwrap().push(child);
				}
			}
		});
		Some(Self {
			config,
			port,
			children,
			stop,
		})
	}

	fn log(&self) -> String {
		std::fs::read_to_string(self.config.path().join("saned.log")).unwrap_or_default()
	}
}

impl Drop for Saned {
	fn drop(&mut self) {
		self.stop.store(true, Ordering::SeqCst);
		let _ = std::net::TcpStream::connect(("127.0.0.1", self.port));
		for child in self.children.lock().unwrap().iter_mut() {
			let _ = child.kill();
			let _ = child.wait();
		}
	}
}

fn image_of(document: &Document, page: u32) -> lopdf::Dictionary {
	let id = document.get_pages()[&page];
	let resources = document
		.get_dictionary(id)
		.unwrap()
		.get(b"Resources")
		.unwrap();
	let xobjects = resources
		.as_dict()
		.unwrap()
		.get(b"XObject")
		.unwrap()
		.as_dict()
		.unwrap();
	let image = xobjects.get(b"Im0").unwrap().as_reference().unwrap();
	document
		.get_object(image)
		.unwrap()
		.as_stream()
		.unwrap()
		.dict
		.clone()
}

fn media_box(document: &Document, page: u32) -> Vec<f32> {
	let id = document.get_pages()[&page];
	document
		.get_dictionary(id)
		.unwrap()
		.get(b"MediaBox")
		.unwrap()
		.as_array()
		.unwrap()
		.iter()
		.map(|value| value.as_float().unwrap())
		.collect()
}

fn name(dict: &lopdf::Dictionary, key: &[u8]) -> String {
	match dict.get(key).unwrap() {
		Object::Name(name) => String::from_utf8_lossy(name).into_owned(),
		other => panic!("{other:?}"),
	}
}

#[tokio::test]
async fn scans_from_a_real_saned_into_one_pdf_in_the_inbox() {
	let Some(saned) = Saned::start() else {
		eprintln!("skipped: no saned on this machine");
		return;
	};
	let api = Api::new(None).await;
	let host = format!("127.0.0.1:{}", saned.port);
	let set = api
		.call(
			"PUT",
			"/api/scanners/hosts",
			json!({"hosts": [host]}),
			As::Nobody,
		)
		.await;
	assert_eq!(set.status, StatusCode::OK, "{:?}", set.json());
	let found = api.ok("/api/scanners", As::Nobody).await;
	let devices: Vec<&str> = found["scanners"]
		.as_array()
		.unwrap()
		.iter()
		.filter(|scanner| scanner["host"] == host)
		.filter_map(|scanner| scanner["device"].as_str())
		.collect();
	assert_eq!(found["failed"], json!([]), "{}", saned.log());
	if !devices.contains(&"test:0") {
		eprintln!("skipped: saned has no test backend ({found})");
		return;
	}
	let options = api
		.ok(
			&format!("/api/scanners/options?host={host}&device=test:0"),
			As::Nobody,
		)
		.await;
	assert_eq!(
		options["modes"],
		json!(["color", "gray", "lineart"]),
		"{options}"
	);
	assert_eq!(options["resolution"], 300);

	let created = api.call("POST", "/api/scans", json!({}), As::Nobody).await;
	assert_eq!(created.status, StatusCode::CREATED);
	let id = created.json()["id"].as_str().unwrap().to_string();
	let mut session = Value::Null;
	for (mode, resolution) in [("color", 75), ("gray", 150), ("lineart", 100)] {
		let scan =
			json!({"host": host, "device": "test:0", "mode": mode, "resolution": resolution});
		let answer = api
			.call("POST", &format!("/api/scans/{id}/pages"), scan, As::Nobody)
			.await;
		assert_eq!(
			answer.status,
			StatusCode::OK,
			"{mode}: {:?}\n{}",
			answer.json(),
			saned.log()
		);
		session = answer.json();
	}
	let dpis: Vec<u64> = session["pages"]
		.as_array()
		.unwrap()
		.iter()
		.map(|page| page["dpi"].as_u64().unwrap())
		.collect();
	assert_eq!(dpis, [75, 150, 100]);
	let thumbnail = api
		.get(&format!("/api/scans/{id}/pages/1"), As::Nobody)
		.await;
	assert_eq!(thumbnail.status, StatusCode::OK);
	assert!(thumbnail.body.starts_with(&[0xFF, 0xD8, 0xFF]));

	let finished = api
		.call(
			"POST",
			&format!("/api/scans/{id}/finish"),
			json!({}),
			As::Nobody,
		)
		.await;
	assert_eq!(finished.status, StatusCode::OK, "{:?}", finished.json());
	let file = finished.json()["file"].as_str().unwrap().to_string();
	let pdf = std::fs::read(api.harness.root().join("inbox").join(Path::new(&file))).unwrap();
	let document = Document::load_mem(&pdf).unwrap();
	assert_eq!(document.get_pages().len(), 3);
	let millimetres = |points: f32| points / 72.0 * 25.4;
	for page in 1..=3 {
		let [_, _, width, height] = media_box(&document, page)[..] else {
			panic!("no MediaBox");
		};
		assert!(
			(millimetres(width) - 80.0).abs() < 1.0,
			"page {page} is {width} wide"
		);
		assert!(
			(millimetres(height) - 100.0).abs() < 1.0,
			"page {page} is {height} high"
		);
	}
	let colour = image_of(&document, 1);
	assert_eq!(
		(name(&colour, b"Filter"), name(&colour, b"ColorSpace")),
		("DCTDecode".into(), "DeviceRGB".into())
	);
	let gray = image_of(&document, 2);
	assert_eq!(
		(name(&gray, b"Filter"), name(&gray, b"ColorSpace")),
		("DCTDecode".into(), "DeviceGray".into())
	);
	let lineart = image_of(&document, 3);
	assert_eq!(name(&lineart, b"Filter"), "FlateDecode");
	assert_eq!(
		lineart.get(b"BitsPerComponent").unwrap().as_i64().unwrap(),
		1
	);
	assert_eq!(api.harness.inbox(), [file]);
}
