use std::sync::Arc;
use std::time::{Duration, Instant};

use super::fake::{FakeConstraint, FakeFrame, FakeSaned, Script, device, text_option, word_option};
use super::sane::{self, Connection, Constraint, Format, Host, Timeouts, Value};
use super::*;
use crate::auth::User;
use crate::{App, Models};

const QUICK: Timeouts = Timeouts {
	connect: Duration::from_secs(2),
	reply: Duration::from_secs(5),
};

fn options() -> Vec<super::fake::FakeOption> {
	vec![
		text_option("mode", &["Color", "Gray", "Lineart"], "Color"),
		word_option(
			"resolution",
			sane::TYPE_INT,
			4,
			FakeConstraint::Words(vec![75, 150, 300, 600, 1200, 2400]),
			75,
		),
		text_option(
			"source",
			&["Flatbed", "Automatic Document Feeder"],
			"Flatbed",
		),
		word_option(
			"depth",
			sane::TYPE_INT,
			2,
			FakeConstraint::Words(vec![1, 8, 16]),
			8,
		),
	]
}

fn gray_frame(width: i32, lines: i32, records: Vec<Vec<u8>>) -> FakeFrame {
	FakeFrame {
		parameters: [0, 1, width, width, lines, 8],
		records,
		end: Some(5),
	}
}

fn script() -> Script {
	Script {
		devices: vec![device("pixma:04A91912_ABC"), device("test:0")],
		options: options(),
		frames: vec![gray_frame(
			4,
			2,
			vec![vec![0, 64, 128, 255], vec![1, 2, 3, 4]],
		)],
		..Script::default()
	}
}

fn app() -> (tempfile::TempDir, Arc<App>) {
	let dir = tempfile::tempdir().unwrap();
	let app = App::open(dir.path(), Models::default()).unwrap();
	(dir, app)
}

#[test]
fn hosts_take_a_default_port_and_refuse_what_is_not_a_host() {
	let parsed = |given: &str| given.parse::<Host>().map(|host| host.to_string());
	assert_eq!(parsed("green-2.lan").unwrap(), "green-2.lan:6566");
	assert_eq!(
		parsed(" Mac-Mini.local:7000 ").unwrap(),
		"mac-mini.local:7000"
	);
	assert_eq!(parsed("192.168.1.20").unwrap(), "192.168.1.20:6566");
	assert_eq!(parsed("[fd00::1]:6566").unwrap(), "[fd00::1]:6566");
	assert_eq!(parsed("fd00::1").unwrap(), "[fd00::1]:6566");
	for bad in [
		"",
		"host:0",
		"host:70000",
		"host:port",
		"http://host",
		"host/path",
		"user@host",
		"-host",
		"[nope]:1",
		"a b",
	] {
		assert!(parsed(bad).is_err(), "{bad:?} was accepted");
	}
}

#[tokio::test]
async fn lists_the_devices_of_a_daemon() {
	let fake = FakeSaned::start(script()).await;
	let mut connection = Connection::connect(&fake.host(), QUICK).await.unwrap();
	let devices = connection.devices().await.unwrap();
	connection.exit().await;
	let names: Vec<&str> = devices.iter().map(|device| device.name.as_str()).collect();
	assert_eq!(names, ["pixma:04A91912_ABC", "test:0"]);
	assert_eq!(devices[0].model, "CanoScan LiDE 400");
}

#[tokio::test]
async fn reads_option_descriptors_and_sets_values() {
	let fake = FakeSaned::start(script()).await;
	let mut connection = Connection::connect(&fake.host(), QUICK).await.unwrap();
	let handle = connection.open("test:0").await.unwrap();
	let options = connection.options(handle).await.unwrap();
	assert_eq!(options.len(), 5);
	let (index, mode) = find(&options, "mode").unwrap();
	assert_eq!(
		mode.constraint,
		Constraint::Strings(vec!["Color".into(), "Gray".into(), "Lineart".into()])
	);
	let (info, value) = connection
		.set(handle, index, mode, &Value::Text("Gray".into()))
		.await
		.unwrap();
	assert_eq!(info & sane::INFO_RELOAD_OPTIONS, sane::INFO_RELOAD_OPTIONS);
	assert_eq!(value, Value::Text("Gray".into()));
	let (index, resolution) = find(&options, "resolution").unwrap();
	connection
		.set(handle, index, resolution, &Value::Words(vec![300]))
		.await
		.unwrap();
	assert_eq!(
		connection.get(handle, index, resolution).await.unwrap(),
		Value::Words(vec![300])
	);
	connection.close(handle).await.unwrap();
	connection.exit().await;
	assert_eq!(&fake.value_set("mode").unwrap()[..5], b"Gray\0");
}

#[test]
fn capabilities_map_modes_and_cap_resolutions() {
	let options = vec![
		sane::OptionDescriptor {
			name: "mode".into(),
			title: String::new(),
			kind: sane::TYPE_STRING,
			unit: 0,
			size: 32,
			cap: sane::CAP_SOFT_SELECT,
			constraint: Constraint::Strings(vec!["Gray".into(), "Color".into()]),
		},
		sane::OptionDescriptor {
			name: "depth".into(),
			title: String::new(),
			kind: sane::TYPE_INT,
			unit: 0,
			size: 4,
			cap: sane::CAP_SOFT_SELECT,
			constraint: Constraint::Words(vec![1, 8, 16]),
		},
		sane::OptionDescriptor {
			name: "resolution".into(),
			title: String::new(),
			kind: sane::TYPE_FIXED,
			unit: 4,
			size: 4,
			cap: sane::CAP_SOFT_SELECT,
			constraint: Constraint::Range {
				min: 1 << 16,
				max: 1200 << 16,
				quant: 1 << 16,
			},
		},
	];
	let capabilities = capabilities_of(&options);
	assert_eq!(capabilities.modes, [Mode::Color, Mode::Gray, Mode::Lineart]);
	assert_eq!(capabilities.resolutions, [75, 100, 150, 200, 300, 400, 600]);
	assert_eq!(capabilities.resolution, Some(300));
	assert!(capabilities.sources.is_empty());
	assert_eq!(
		mode_value(
			&[
				"Black & White".into(),
				"Gray[Error Diffusion]".into(),
				"True Gray".into(),
				"24bit Color".into()
			],
			Mode::Gray
		),
		Some("True Gray".into())
	);
}

#[tokio::test]
async fn scans_a_page_with_the_settings_asked_for() {
	let (_dir, app) = app();
	let fake = FakeSaned::start(script()).await;
	let settings = Settings {
		resolution: Some(290),
		mode: Some(Mode::Gray),
		source: Some("flatbed".into()),
	};
	let (raster, dpi) = acquire(&app, &fake.host(), "test:0", &settings, QUICK)
		.await
		.unwrap();
	assert_eq!(dpi, 300.0);
	assert_eq!((raster.width, raster.height), (4, 2));
	assert_eq!(
		raster.pixels,
		Pixels::Gray(vec![0, 64, 128, 255, 1, 2, 3, 4])
	);
	assert_eq!(fake.value_set("resolution").unwrap(), 300i32.to_be_bytes());
	assert_eq!(fake.value_set("depth").unwrap(), 8i32.to_be_bytes());
	assert_eq!(&fake.value_set("source").unwrap()[..8], b"Flatbed\0");
}

#[tokio::test]
async fn refuses_a_device_the_host_does_not_list() {
	let (_dir, app) = app();
	let fake = FakeSaned::start(script()).await;
	let error = acquire(
		&app,
		&fake.host(),
		"net:elsewhere:6566:test:0",
		&Settings::default(),
		QUICK,
	)
	.await
	.unwrap_err();
	assert!(matches!(error, Error::NotFound(_)), "{error}");
	assert!(fake.value_set("mode").is_none());
}

#[tokio::test]
async fn joins_three_pass_frames_into_one_colour_page() {
	let (_dir, app) = app();
	let plane = |format: i32, value: u8, last: bool| FakeFrame {
		parameters: [format, i32::from(last), 2, 2, 2, 8],
		records: vec![vec![value; 2], vec![value; 2]],
		end: Some(5),
	};
	let fake = FakeSaned::start(Script {
		frames: vec![plane(2, 10, false), plane(3, 20, false), plane(4, 30, true)],
		..script()
	})
	.await;
	let (raster, _) = acquire(&app, &fake.host(), "test:0", &Settings::default(), QUICK)
		.await
		.unwrap();
	assert_eq!(raster.pixels, Pixels::Rgb([10, 20, 30].repeat(4)));
}

#[test]
fn converts_frames_of_every_supported_kind() {
	let frame = |format: Format,
	             depth: u8,
	             width: usize,
	             bytes_per_line: usize,
	             data: Vec<u8>,
	             little_endian: bool| Frame {
		parameters: sane::Parameters {
			format,
			last_frame: true,
			bytes_per_line,
			pixels_per_line: width,
			lines: None,
			depth,
		},
		little_endian,
		data,
	};
	let lineart = raster(&[frame(
		Format::Gray,
		1,
		10,
		3,
		vec![0b1010_0000, 0b1111_1111, 0xAA, 0, 0b0100_0000, 0],
		false,
	)])
	.unwrap();
	assert_eq!(
		lineart.pixels,
		Pixels::Bilevel(vec![0b1010_0000, 0b1100_0000, 0, 0b0100_0000])
	);
	let gray16 = raster(&[frame(
		Format::Gray,
		16,
		2,
		4,
		vec![0x12, 0xAB, 0x34, 0xCD],
		true,
	)])
	.unwrap();
	assert_eq!(gray16.pixels, Pixels::Gray(vec![0xAB, 0xCD]));
	let rgb16 = raster(&[frame(Format::Rgb, 16, 1, 6, vec![1, 0, 2, 0, 3, 0], false)]).unwrap();
	assert_eq!(rgb16.pixels, Pixels::Rgb(vec![1, 2, 3]));
	let padded = raster(&[frame(
		Format::Rgb,
		8,
		1,
		4,
		vec![9, 8, 7, 0, 6, 5, 4, 0],
		false,
	)])
	.unwrap();
	assert_eq!(
		(padded.height, padded.pixels),
		(2, Pixels::Rgb(vec![9, 8, 7, 6, 5, 4]))
	);
	assert!(raster(&[frame(Format::Rgb, 1, 8, 3, vec![0; 3], false)]).is_err());
	assert!(raster(&[frame(Format::Gray, 8, 4, 4, vec![0; 3], false)]).is_err());
	assert!(raster(&[frame(Format::Red, 8, 1, 1, vec![0], false)]).is_err());
}

#[tokio::test]
async fn fails_when_the_image_stops_before_its_end() {
	let (_dir, app) = app();
	let fake = FakeSaned::start(Script {
		frames: vec![FakeFrame {
			end: None,
			..gray_frame(4, 2, vec![vec![0; 4]])
		}],
		..script()
	})
	.await;
	let error = acquire(&app, &fake.host(), "test:0", &Settings::default(), QUICK)
		.await
		.unwrap_err();
	assert!(error.to_string().contains("stopped early"), "{error}");
}

#[tokio::test]
async fn refuses_lengths_beyond_the_limits() {
	let fake = FakeSaned::start(Script {
		device_list_length: Some(i32::MAX),
		..script()
	})
	.await;
	let mut connection = Connection::connect(&fake.host(), QUICK).await.unwrap();
	let error = connection.devices().await.unwrap_err();
	assert!(
		error.to_string().contains("length of the device list"),
		"{error}"
	);

	let (_dir, app) = app();
	let fake = FakeSaned::start(Script {
		frames: vec![gray_frame(4, 2, vec![vec![0; 4], vec![0; 4], vec![0; 4]])],
		..script()
	})
	.await;
	let error = acquire(&app, &fake.host(), "test:0", &Settings::default(), QUICK)
		.await
		.unwrap_err();
	assert!(
		error.to_string().contains("more than the 8 bytes"),
		"{error}"
	);

	let fake = FakeSaned::start(Script {
		frames: vec![gray_frame(40_000, 40_000, vec![vec![0; 4]])],
		..script()
	})
	.await;
	let error = acquire(&app, &fake.host(), "test:0", &Settings::default(), QUICK)
		.await
		.unwrap_err();
	assert!(
		error.to_string().contains("lower the resolution"),
		"{error}"
	);
}

#[tokio::test]
async fn refuses_a_daemon_that_asks_for_a_password() {
	let fake = FakeSaned::start(Script {
		open_resource: Some("pixma$MD5$1234"),
		..script()
	})
	.await;
	let mut connection = Connection::connect(&fake.host(), QUICK).await.unwrap();
	let error = connection.open("pixma:04A91912_ABC").await.unwrap_err();
	assert_eq!(error, sane::Error::AuthRequired("pixma$MD5$1234".into()));
	assert!(error.to_string().contains("username and password"));
}

#[tokio::test]
async fn discovery_lists_the_hosts_that_answer_without_waiting_for_the_others() {
	let (_dir, app) = app();
	let working = FakeSaned::start(script()).await;
	let asleep = FakeSaned::start(Script {
		silent: true,
		..script()
	})
	.await;
	let also_asleep = FakeSaned::start(Script {
		silent: true,
		..script()
	})
	.await;
	let closed = {
		let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
		let port = listener.local_addr().unwrap().port();
		drop(listener);
		format!("127.0.0.1:{port}").parse::<Host>().unwrap()
	};
	let hosts = vec![
		asleep.host(),
		closed.clone(),
		working.host(),
		also_asleep.host(),
	];
	let started = Instant::now();
	let deadline = Duration::from_millis(800);
	let found = discover_on(&app, hosts, QUICK, deadline).await.unwrap();
	let took = started.elapsed();
	assert!(took < deadline * 2, "discovery took {took:?}");
	let devices: Vec<&str> = found
		.scanners
		.iter()
		.map(|scanner| scanner.device.as_str())
		.collect();
	assert_eq!(devices, ["pixma:04A91912_ABC", "test:0"]);
	assert_eq!(found.scanners[0].host, working.host().to_string());
	let failed: Vec<String> = found
		.failed
		.iter()
		.map(|failure| failure.host.clone())
		.collect();
	assert_eq!(
		failed,
		[
			asleep.host().to_string(),
			closed.to_string(),
			also_asleep.host().to_string()
		]
	);
	assert!(
		found.failed[0].error.contains("no answer in time"),
		"{}",
		found.failed[0].error
	);
	assert_eq!(app.scans.known(&working.host(), "test:0"), Some(true));
}

#[test]
fn hosts_are_saved_and_replaced_whole() {
	let (_dir, app) = app();
	assert!(hosts(&app).unwrap().is_empty());
	let saved = set_hosts(
		&app,
		&[
			"green-2.lan".into(),
			"".into(),
			"green-2.lan:6566".into(),
			"[::1]:7000".into(),
		],
	)
	.unwrap();
	assert_eq!(saved.len(), 2);
	let listed: Vec<String> = hosts(&app)
		.unwrap()
		.iter()
		.map(ToString::to_string)
		.collect();
	assert_eq!(listed, ["green-2.lan:6566", "[::1]:7000"]);
	assert!(matches!(
		set_hosts(&app, &["not a host".into()]),
		Err(Error::Invalid(_))
	));
	assert_eq!(hosts(&app).unwrap().len(), 2);
	let many: Vec<String> = (0..=MAX_HOSTS).map(|n| format!("host-{n}")).collect();
	assert!(set_hosts(&app, &many).is_err());
	assert!(configured(&app, "green-2.lan").is_ok());
	assert!(matches!(
		configured(&app, "evil.example:6566"),
		Err(Error::NotFound(_))
	));
}

fn person(name: &str) -> User {
	User {
		name: Some(name.into()),
		..User::implicit()
	}
}

#[tokio::test]
async fn a_session_collects_pages_and_finishes_into_one_pdf_in_the_inbox() {
	let (dir, app) = app();
	let fake = FakeSaned::start(Script {
		frames: vec![
			gray_frame(300, 600, vec![vec![200; 300 * 300], vec![50; 300 * 300]]),
			gray_frame(300, 600, vec![vec![10; 300 * 600]]),
		],
		..script()
	})
	.await;
	set_hosts(&app, &[fake.host().to_string()]).unwrap();
	let alex = person("alex");
	let sam = person("sam");
	let session = app.scans.create(&alex).unwrap();
	let request = |mode: Mode| ScanRequest {
		host: fake.host().to_string(),
		device: "test:0".into(),
		settings: Settings {
			resolution: Some(300),
			mode: Some(mode),
			source: None,
		},
	};
	let first = scan_page_with(&app, &alex, session.id, request(Mode::Gray), QUICK)
		.await
		.unwrap();
	assert_eq!(first.pages.len(), 1);
	assert_eq!(
		(
			first.pages[0].width,
			first.pages[0].height,
			first.pages[0].dpi
		),
		(300, 600, 300)
	);
	assert!(!first.scanning);
	assert!(matches!(
		app.scans.view(session.id, &sam),
		Err(Error::NotFound(_))
	));
	assert!(matches!(
		scan_page_with(&app, &sam, session.id, request(Mode::Gray), QUICK).await,
		Err(Error::NotFound(_))
	));
	let thumbnail = app.scans.thumbnail(session.id, &alex, 1).unwrap();
	assert!(thumbnail.starts_with(&[0xFF, 0xD8, 0xFF]));
	assert!(app.scans.thumbnail(session.id, &alex, 2).is_err());

	let second = scan_page_with(&app, &alex, session.id, request(Mode::Gray), QUICK)
		.await
		.unwrap();
	assert_eq!(second.pages.len(), 2);

	assert!(matches!(
		finish(&app, &sam, session.id, time::UtcOffset::UTC).await,
		Err(Error::NotFound(_))
	));
	let finished = finish(&app, &alex, session.id, time::UtcOffset::UTC)
		.await
		.unwrap();
	assert_eq!(finished.pages, 2);
	assert!(matches!(
		app.scans.view(session.id, &alex),
		Err(Error::NotFound(_))
	));
	let path = dir.path().join("inbox").join(&finished.file);
	let pdf = std::fs::read(&path).unwrap();
	let document = lopdf::Document::load_mem(&pdf).unwrap();
	assert_eq!(document.get_pages().len(), 2);
	let first_page = document.get_pages()[&1];
	let media = document
		.get_dictionary(first_page)
		.unwrap()
		.get(b"MediaBox")
		.unwrap()
		.as_array()
		.unwrap()
		.iter()
		.map(|value| value.as_float().unwrap())
		.collect::<Vec<_>>();
	assert_eq!(media, [0.0, 0.0, 72.0, 144.0]);
	let hidden: Vec<_> = std::fs::read_dir(dir.path().join("inbox"))
		.unwrap()
		.filter_map(|entry| entry.ok())
		.filter(|entry| entry.file_name().to_string_lossy().starts_with('.'))
		.collect();
	assert!(hidden.is_empty());
	assert_eq!(
		app.state
			.uploader(&violet_core::hash::sha256(&pdf))
			.unwrap()
			.as_deref(),
		Some("alex")
	);
}

#[tokio::test]
async fn a_scan_is_finished_into_the_inbox_of_the_user_who_scanned_only() {
	let dir = tempfile::tempdir().unwrap();
	let server = crate::Server::open(dir.path(), Models::default()).unwrap();
	let (alexs, sams) = (
		server.tenant("alex").unwrap(),
		server.tenant("sam").unwrap(),
	);
	let fake = FakeSaned::start(Script {
		frames: vec![gray_frame(300, 600, vec![vec![200; 300 * 600]])],
		..script()
	})
	.await;
	set_hosts(&alexs, &[fake.host().to_string()]).unwrap();
	assert_eq!(hosts(&sams).unwrap(), [fake.host()]);
	let (alex, sam) = (person("alex"), person("sam"));
	let session = sams.scans.create(&sam).unwrap();
	let request = ScanRequest {
		host: fake.host().to_string(),
		device: "test:0".into(),
		settings: Settings::default(),
	};
	scan_page_with(&sams, &sam, session.id, request, QUICK)
		.await
		.unwrap();
	for (library, who) in [(&alexs, &alex), (&alexs, &sam), (&sams, &alex)] {
		assert!(matches!(
			finish(library, who, session.id, time::UtcOffset::UTC).await,
			Err(Error::NotFound(_))
		));
	}
	let finished = finish(&sams, &sam, session.id, time::UtcOffset::UTC)
		.await
		.unwrap();
	let pdf = std::fs::read(dir.path().join("users/sam/inbox").join(&finished.file)).unwrap();
	assert!(
		std::fs::read_dir(alexs.library.inbox())
			.unwrap()
			.next()
			.is_none()
	);
	let sha = violet_core::hash::sha256(&pdf);
	assert_eq!(sams.state.uploader(&sha).unwrap().as_deref(), Some("sam"));
	assert_eq!(alexs.state.uploader(&sha).unwrap(), None);
}

#[tokio::test]
async fn sessions_are_bounded_discarded_and_expire() {
	let dir = tempfile::tempdir().unwrap();
	let app = App::open(dir.path(), Models::default()).unwrap();
	let alex = person("alex");
	let sessions: Vec<_> = (0..MAX_SESSIONS_PER_USER)
		.map(|_| app.scans.create(&alex).unwrap())
		.collect();
	assert!(matches!(app.scans.create(&alex), Err(Error::Conflict(_))));
	assert!(matches!(
		finish(&app, &alex, sessions[0].id, time::UtcOffset::UTC).await,
		Err(Error::Invalid(_))
	));
	app.scans.discard(sessions[0].id, &alex).unwrap();
	assert!(matches!(
		app.scans.view(sessions[0].id, &alex),
		Err(Error::NotFound(_))
	));
	app.scans.create(&alex).unwrap();

	let clock = Arc::new(violet_core::FakeClock::new(OffsetDateTime::UNIX_EPOCH));
	let short = Scans::new(Duration::from_secs(60), clock.clone());
	let kept = short.create(&alex).unwrap();
	clock.advance(time::Duration::seconds(59));
	assert_eq!(short.sweep(), 0);
	clock.advance(time::Duration::seconds(1));
	assert_eq!(short.sweep(), 1);
	assert!(matches!(
		short.view(kept.id, &alex),
		Err(Error::NotFound(_))
	));
}

#[tokio::test]
async fn sets_a_fixed_point_resolution_from_a_range() {
	let (_dir, app) = app();
	let mut options = options();
	options[1] = word_option(
		"resolution",
		sane::TYPE_FIXED,
		4,
		FakeConstraint::Range(1 << 16, 1200 << 16, 1 << 16),
		50 << 16,
	);
	let fake = FakeSaned::start(Script {
		options,
		..script()
	})
	.await;
	let settings = Settings {
		resolution: Some(290),
		..Settings::default()
	};
	let (_, dpi) = acquire(&app, &fake.host(), "test:0", &settings, QUICK)
		.await
		.unwrap();
	assert_eq!(dpi, 300.0);
	assert_eq!(
		fake.value_set("resolution").unwrap(),
		(300i32 << 16).to_be_bytes()
	);
}
