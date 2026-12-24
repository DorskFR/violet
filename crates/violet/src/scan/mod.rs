//! Scanning from SANE network daemons into the inbox, see `docs/scanning.md`.

#[cfg(test)]
mod fake;
pub mod router;
pub mod sane;

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};
use std::time::Duration;

use sane::{Connection, Constraint, Format, Frame, Host, OptionDescriptor, Timeouts, Value};
use serde::{Deserialize, Serialize};
use time::OffsetDateTime;
use tokio::sync::Semaphore;
use uuid::Uuid;
use violet_core::{Clock, hash, naming};
use violet_pdf::{Pixels, Raster, ScannedPage};

use crate::app::blocking;
use crate::auth::User;
use crate::{App, Error, Result};

pub const HOSTS_FILE: &str = ".scanners.json";
pub const MAX_HOSTS: usize = 32;
pub const MAX_RESOLUTION: u32 = 600;
pub const MAX_PAGES: usize = 100;
pub const MAX_SESSION_BYTES: usize = 256 * 1024 * 1024;
pub const MAX_IMAGE_BYTES: usize = 160 * 1024 * 1024;
const MAX_TOTAL_BYTES: usize = 512 * 1024 * 1024;
const MAX_SESSIONS: usize = 16;
const MAX_SESSIONS_PER_USER: usize = 4;
const MAX_FRAMES: usize = 3;
pub const SESSION_IDLE: Duration = Duration::from_secs(60 * 60);
const CONCURRENT_SCANS: usize = 2;
const DEVICES_FRESH: Duration = Duration::from_secs(30 * 60);
const THUMBNAIL_SIDE: u32 = 480;
const COMMON_RESOLUTIONS: [u32; 7] = [75, 100, 150, 200, 300, 400, 600];
const DEFAULT_RESOLUTION: u32 = 300;

const DISCOVERY: Timeouts = Timeouts {
	connect: Duration::from_secs(2),
	reply: Duration::from_secs(10),
};
const DISCOVERY_DEADLINE: Duration = Duration::from_secs(12);
const SCANNING: Timeouts = Timeouts {
	connect: Duration::from_secs(5),
	reply: Duration::from_secs(90),
};
const SCAN_DEADLINE: Duration = Duration::from_secs(10 * 60);

impl From<sane::Error> for Error {
	fn from(error: sane::Error) -> Self {
		match &error {
			sane::Error::Status(status, _)
				if [
					sane::Status::DEVICE_BUSY,
					sane::Status::JAMMED,
					sane::Status::NO_DOCS,
					sane::Status::COVER_OPEN,
				]
				.contains(status) =>
			{
				Self::Conflict(error.to_string())
			}
			_ => Self::Unavailable(error.to_string()),
		}
	}
}

#[derive(Debug, Default, Serialize, Deserialize)]
#[serde(deny_unknown_fields)]
struct HostsFile {
	hosts: Vec<String>,
}

fn hosts_path(app: &App) -> PathBuf {
	app.auth.root().join(HOSTS_FILE)
}

pub fn hosts(app: &App) -> Result<Vec<Host>> {
	let bytes = match std::fs::read(hosts_path(app)) {
		Ok(bytes) => bytes,
		Err(error) if error.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
		Err(error) => return Err(error.into()),
	};
	let file: HostsFile = serde_json::from_slice(&bytes)
		.map_err(|error| Error::Internal(format!("{HOSTS_FILE}: {error}")))?;
	file.hosts
		.iter()
		.map(|host| {
			host.parse()
				.map_err(|error| Error::Internal(format!("{HOSTS_FILE}: {error}")))
		})
		.collect()
}

pub fn set_hosts(app: &App, given: &[String]) -> Result<Vec<Host>> {
	let mut hosts: Vec<Host> = Vec::new();
	for host in given.iter().filter(|host| !host.trim().is_empty()) {
		let host: Host = host.parse().map_err(Error::Invalid)?;
		if !hosts.contains(&host) {
			hosts.push(host);
		}
	}
	if hosts.len() > MAX_HOSTS {
		return Err(Error::Invalid(format!("at most {MAX_HOSTS} scanner hosts")));
	}
	let file = HostsFile {
		hosts: hosts.iter().map(ToString::to_string).collect(),
	};
	let mut bytes = serde_json::to_vec_pretty(&file)?;
	bytes.push(b'\n');
	violet_core::library::write_atomic(&hosts_path(app), &bytes)?;
	app.scans.forget_devices();
	Ok(hosts)
}

/// Members name hosts, so the server must connect to configured ones only.
fn configured(app: &App, given: &str) -> Result<Host> {
	let wanted: Host = given.parse().map_err(Error::Invalid)?;
	hosts(app)?
		.into_iter()
		.find(|host| *host == wanted)
		.ok_or_else(|| Error::NotFound(format!("scanner host {wanted}")))
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Scanner {
	pub host: String,
	pub device: String,
	pub vendor: String,
	pub model: String,
	#[serde(rename = "type")]
	pub kind: String,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ScannerFailure"))]
pub struct HostFailure {
	pub host: String,
	pub error: String,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Discovery {
	pub scanners: Vec<Scanner>,
	pub failed: Vec<HostFailure>,
}

async fn devices_of(host: &Host, timeouts: Timeouts) -> sane::Result<Vec<sane::Device>> {
	let mut connection = Connection::connect(host, timeouts).await?;
	let devices = connection.devices().await;
	connection.exit().await;
	devices
}

pub async fn discover(app: &App) -> Result<Discovery> {
	discover_on(app, hosts(app)?, DISCOVERY, DISCOVERY_DEADLINE).await
}

pub async fn discover_on(
	app: &App,
	hosts: Vec<Host>,
	timeouts: Timeouts,
	deadline: Duration,
) -> Result<Discovery> {
	let mut probes = tokio::task::JoinSet::new();
	for (order, host) in hosts.into_iter().enumerate() {
		probes.spawn(async move {
			let found = tokio::time::timeout(deadline, devices_of(&host, timeouts))
				.await
				.unwrap_or_else(|_| {
					Err(sane::Error::Unreachable(format!(
						"{host}: no answer in time"
					)))
				});
			(order, host, found)
		});
	}
	let mut answers = probes.join_all().await;
	answers.sort_by_key(|(order, _, _)| *order);
	let mut discovery = Discovery {
		scanners: Vec::new(),
		failed: Vec::new(),
	};
	for (_, host, found) in answers {
		match found {
			Ok(devices) => {
				app.scans.remember(&host, &devices);
				discovery
					.scanners
					.extend(devices.into_iter().map(|device| Scanner {
						host: host.to_string(),
						device: device.name,
						vendor: device.vendor,
						model: device.model,
						kind: device.kind,
					}));
			}
			Err(error) => discovery.failed.push(HostFailure {
				host: host.to_string(),
				error: error.to_string(),
			}),
		}
	}
	Ok(discovery)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ScanMode"))]
pub enum Mode {
	Color,
	Gray,
	Lineart,
}

const MODES: [Mode; 3] = [Mode::Color, Mode::Gray, Mode::Lineart];

fn mode_value(offered: &[String], mode: Mode) -> Option<String> {
	let (exact, partial): (&[&str], &[&str]) = match mode {
		Mode::Color => (&["color", "colour", "24bit color"], &["color", "colour"]),
		Mode::Gray => (
			&["gray", "grey", "grayscale", "true gray"],
			&["gray", "grey"],
		),
		Mode::Lineart => (
			&["lineart", "binary", "black & white", "black and white"],
			&["lineart"],
		),
	};
	let lower: Vec<String> = offered.iter().map(|value| value.to_lowercase()).collect();
	let pick = |test: &dyn Fn(&str) -> bool| {
		lower
			.iter()
			.position(|value| test(value))
			.map(|index| offered[index].clone())
	};
	pick(&|value| exact.contains(&value)).or_else(|| {
		pick(&|value| {
			partial.iter().any(|part| value.contains(part)) && !value.contains("diffusion")
		})
	})
}

fn find<'a>(options: &'a [OptionDescriptor], name: &str) -> Option<(usize, &'a OptionDescriptor)> {
	options
		.iter()
		.enumerate()
		.find(|(_, option)| option.name == name && option.settable())
}

fn strings(option: &OptionDescriptor) -> Vec<String> {
	match &option.constraint {
		Constraint::Strings(strings) => strings.clone(),
		_ => Vec::new(),
	}
}

fn word_value(option: &OptionDescriptor, value: u32) -> i32 {
	if option.kind == sane::TYPE_FIXED {
		(value as i32).saturating_mul(1 << 16)
	} else {
		value as i32
	}
}

fn from_word(option: &OptionDescriptor, word: i32) -> f32 {
	if option.kind == sane::TYPE_FIXED {
		word as f32 / 65536.0
	} else {
		word as f32
	}
}

fn allows_depth(options: &[OptionDescriptor], depth: i32) -> bool {
	find(options, "depth").is_some_and(|(_, option)| match &option.constraint {
		Constraint::Words(words) => words.contains(&depth),
		Constraint::Range { min, max, .. } => (*min..=*max).contains(&depth),
		_ => false,
	})
}

fn resolutions(option: &OptionDescriptor) -> Vec<u32> {
	let whole = |word: i32| from_word(option, word).round().max(0.0) as u32;
	let mut offered: Vec<u32> = match &option.constraint {
		Constraint::Words(words) => words.iter().map(|word| whole(*word)).collect(),
		Constraint::Range { min, max, .. } => COMMON_RESOLUTIONS
			.into_iter()
			.filter(|dpi| (whole(*min)..=whole(*max)).contains(dpi))
			.collect(),
		_ => Vec::new(),
	};
	offered.retain(|dpi| (1..=MAX_RESOLUTION).contains(dpi));
	offered.sort_unstable();
	offered.dedup();
	offered
}

fn nearest(offered: &[u32], wanted: u32) -> Option<u32> {
	offered
		.iter()
		.copied()
		.min_by_key(|dpi| (dpi.abs_diff(wanted), *dpi))
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ScanCapabilities"))]
pub struct Capabilities {
	pub resolutions: Vec<u32>,
	/// None when the device lists no resolution.
	pub resolution: Option<u32>,
	pub modes: Vec<Mode>,
	/// Empty when the device has a single one.
	pub sources: Vec<String>,
}

fn capabilities_of(options: &[OptionDescriptor]) -> Capabilities {
	let resolutions = find(options, "resolution")
		.map(|(_, option)| resolutions(option))
		.unwrap_or_default();
	let offered = find(options, "mode").map(|(_, option)| strings(option));
	let modes = match &offered {
		Some(offered) => MODES
			.into_iter()
			.filter(|mode| {
				mode_value(offered, *mode).is_some()
					|| (*mode == Mode::Lineart
						&& mode_value(offered, Mode::Gray).is_some()
						&& allows_depth(options, 1))
			})
			.collect(),
		None => Vec::new(),
	};
	Capabilities {
		resolution: nearest(&resolutions, DEFAULT_RESOLUTION),
		resolutions,
		modes,
		sources: find(options, "source")
			.map(|(_, option)| strings(option))
			.unwrap_or_default(),
	}
}

async fn with_device<T>(
	app: &App,
	host: &Host,
	device: &str,
	timeouts: Timeouts,
	work: impl AsyncFnOnce(&mut Connection, i32) -> Result<T>,
) -> Result<T> {
	let mut connection = Connection::connect(host, timeouts).await?;
	let known = match app.scans.known(host, device) {
		Some(known) => Ok(known),
		None => connection.devices().await.map(|devices| {
			app.scans.remember(host, &devices);
			devices.iter().any(|listed| listed.name == device)
		}),
	};
	let handle = match known {
		Ok(true) => connection.open(device).await.map_err(Error::from),
		Ok(false) => Err(Error::NotFound(format!("scanner {device} on {host}"))),
		Err(error) => Err(error.into()),
	};
	let handle = match handle {
		Ok(handle) => handle,
		Err(error) => {
			connection.exit().await;
			return Err(error);
		}
	};
	let done = work(&mut connection, handle).await;
	let _ = connection.close(handle).await;
	connection.exit().await;
	done
}

pub async fn capabilities(app: &App, host: &str, device: &str) -> Result<Capabilities> {
	let host = configured(app, host)?;
	with_device(app, &host, device, SCANNING, async |connection, handle| {
		Ok(capabilities_of(&connection.options(handle).await?))
	})
	.await
}

#[derive(Debug, Clone, Default, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct Settings {
	#[cfg_attr(test, ts(optional))]
	pub resolution: Option<u32>,
	#[cfg_attr(test, ts(optional))]
	pub mode: Option<Mode>,
	#[cfg_attr(test, ts(optional))]
	pub source: Option<String>,
}

/// Settings left out stay as the device has them.
#[derive(Debug, Clone, Deserialize)]
#[serde(deny_unknown_fields)]
#[cfg_attr(test, derive(ts_rs::TS))]
pub struct ScanRequest {
	pub host: String,
	pub device: String,
	#[serde(flatten)]
	pub settings: Settings,
}

async fn set(
	connection: &mut Connection,
	handle: i32,
	options: &mut Vec<OptionDescriptor>,
	name: &str,
	value: impl FnOnce(&OptionDescriptor) -> Result<Value>,
) -> Result<bool> {
	let Some((index, option)) = find(options, name) else {
		return Ok(false);
	};
	let option = option.clone();
	let value = value(&option)?;
	let (info, _) = connection.set(handle, index, &option, &value).await?;
	if info & sane::INFO_RELOAD_OPTIONS != 0 {
		*options = connection.options(handle).await?;
	}
	Ok(true)
}

async fn configure(connection: &mut Connection, handle: i32, settings: &Settings) -> Result<f32> {
	let mut options = connection.options(handle).await?;
	let mut depth = None;
	if let Some(mode) = settings.mode {
		let offered = find(&options, "mode")
			.map(|(_, option)| strings(option))
			.unwrap_or_default();
		let value = match mode_value(&offered, mode) {
			Some(value) => {
				if mode != Mode::Lineart {
					depth = Some(8);
				}
				value
			}
			None if mode == Mode::Lineart && allows_depth(&options, 1) => {
				depth = Some(1);
				mode_value(&offered, Mode::Gray).unwrap_or_default()
			}
			None => {
				return Err(Error::Invalid(format!(
					"this scanner has no {} mode",
					serde_json::to_value(mode)?.as_str().unwrap_or_default()
				)));
			}
		};
		set(connection, handle, &mut options, "mode", |_| {
			Ok(Value::Text(value))
		})
		.await?;
	}
	if let Some(depth) = depth.filter(|depth| allows_depth(&options, *depth)) {
		set(connection, handle, &mut options, "depth", |_| {
			Ok(Value::Words(vec![depth]))
		})
		.await?;
	}
	if let Some(wanted) = settings.resolution {
		if !(1..=MAX_RESOLUTION).contains(&wanted) {
			return Err(Error::Invalid(format!(
				"resolution must be in 1..={MAX_RESOLUTION}"
			)));
		}
		set(connection, handle, &mut options, "resolution", |option| {
			let dpi = nearest(&resolutions(option), wanted).unwrap_or(wanted);
			Ok(Value::Words(vec![word_value(option, dpi)]))
		})
		.await?;
	}
	if let Some(source) = &settings.source {
		let offered = find(&options, "source")
			.map(|(_, option)| strings(option))
			.unwrap_or_default();
		let value = offered
			.iter()
			.find(|value| value.eq_ignore_ascii_case(source.trim()))
			.cloned()
			.ok_or_else(|| Error::Invalid(format!("this scanner has no source {source:?}")))?;
		set(connection, handle, &mut options, "source", |_| {
			Ok(Value::Text(value))
		})
		.await?;
	}
	let dpi = match find(&options, "resolution").or_else(|| {
		options
			.iter()
			.enumerate()
			.find(|(_, option)| option.name == "resolution")
	}) {
		Some((index, option)) => match connection.get(handle, index, option).await? {
			Value::Words(words) => words.first().map(|word| from_word(option, *word)),
			_ => None,
		},
		None => None,
	};
	Ok(dpi
		.filter(|dpi| *dpi >= 1.0)
		.unwrap_or(DEFAULT_RESOLUTION as f32))
}

async fn frames(connection: &mut Connection, handle: i32) -> Result<Vec<Frame>> {
	let mut frames = Vec::new();
	let mut used = 0usize;
	loop {
		if frames.len() == MAX_FRAMES {
			return Err(Error::Unavailable(
				"the scanner sends more frames than an image has".into(),
			));
		}
		let (port, little_endian) = connection.start(handle).await?;
		let data = connection.connect_data(port).await?;
		let parameters = connection.parameters(handle).await?;
		let expected = parameters
			.lines
			.map(|lines| lines.saturating_mul(parameters.bytes_per_line));
		if expected.is_some_and(|expected| used.saturating_add(expected) > MAX_IMAGE_BYTES) {
			return Err(Error::Invalid(format!(
				"a page this large takes more than the {} MB a scan may take; lower the \
				 resolution",
				MAX_IMAGE_BYTES / (1024 * 1024)
			)));
		}
		let data = connection
			.read_frame(data, expected, MAX_IMAGE_BYTES - used)
			.await?;
		used += data.len();
		frames.push(Frame {
			parameters,
			little_endian,
			data,
		});
		if parameters.last_frame {
			return Ok(frames);
		}
	}
}

pub async fn acquire(
	app: &App,
	host: &Host,
	device: &str,
	settings: &Settings,
	timeouts: Timeouts,
) -> Result<(Raster, f32)> {
	let _permit = app
		.scans
		.running
		.acquire()
		.await
		.map_err(|error| Error::Internal(error.to_string()))?;
	let scanning = with_device(app, host, device, timeouts, async |connection, handle| {
		let dpi = configure(connection, handle, settings).await?;
		let read = frames(connection, handle).await;
		let _ = connection.cancel(handle).await;
		Ok((read?, dpi))
	});
	let (frames, dpi) = tokio::time::timeout(SCAN_DEADLINE, scanning)
		.await
		.map_err(|_| Error::Unavailable(format!("{host}: the scan took too long")))??;
	Ok((raster(&frames).map_err(Error::Unavailable)?, dpi))
}

fn sample(frame: &Frame, row: usize, index: usize) -> u8 {
	let start = row * frame.parameters.bytes_per_line;
	match frame.parameters.depth {
		16 => {
			let at = start + index * 2;
			if frame.little_endian {
				frame.data[at + 1]
			} else {
				frame.data[at]
			}
		}
		_ => frame.data[start + index],
	}
}

fn rows(frame: &Frame) -> usize {
	let available = frame.data.len() / frame.parameters.bytes_per_line;
	frame
		.parameters
		.lines
		.map_or(available, |lines| lines.min(available))
}

pub fn raster(frames: &[Frame]) -> Result<Raster, String> {
	let first = frames.first().ok_or("the scanner sent no image")?;
	let width = first.parameters.pixels_per_line;
	let height = frames.iter().map(rows).min().unwrap_or(0);
	if height == 0 {
		return Err("the scanner sent no image".into());
	}
	let size = |side: usize| u32::try_from(side).map_err(|_| "the image is too large".to_string());
	let pixels = match (frames, first.parameters.format, first.parameters.depth) {
		([frame], Format::Gray, 1) => {
			let stride = width.div_ceil(8);
			let mut bits = Vec::with_capacity(stride * height);
			for row in 0..height {
				let start = row * frame.parameters.bytes_per_line;
				bits.extend_from_slice(&frame.data[start..start + stride]);
				if width % 8 != 0
					&& let Some(last) = bits.last_mut()
				{
					*last &= 0xFF << (8 - width % 8);
				}
			}
			Pixels::Bilevel(bits)
		}
		([frame], Format::Gray, _) => Pixels::Gray(
			(0..height)
				.flat_map(|row| (0..width).map(move |x| sample(frame, row, x)))
				.collect(),
		),
		([frame], Format::Rgb, 8 | 16) => Pixels::Rgb(
			(0..height)
				.flat_map(|row| (0..width * 3).map(move |x| sample(frame, row, x)))
				.collect(),
		),
		([_, _, _], Format::Red | Format::Green | Format::Blue, 8 | 16) => {
			let channel = |format: Format| {
				let mut matching = frames
					.iter()
					.filter(|frame| frame.parameters.format == format);
				match (matching.next(), matching.next()) {
					(Some(frame), None)
						if frame.parameters.pixels_per_line == width
							&& frame.parameters.depth == first.parameters.depth =>
					{
						Ok(frame)
					}
					_ => Err("the red, green and blue frames do not make one image".to_string()),
				}
			};
			let planes = [
				channel(Format::Red)?,
				channel(Format::Green)?,
				channel(Format::Blue)?,
			];
			Pixels::Rgb(
				(0..height)
					.flat_map(|row| {
						(0..width).flat_map(move |x| planes.map(|plane| sample(plane, row, x)))
					})
					.collect(),
			)
		}
		_ => {
			return Err(format!(
				"violet cannot read {} {:?} frame(s) of {} bits",
				frames.len(),
				first.parameters.format,
				first.parameters.depth
			));
		}
	};
	Ok(Raster {
		width: size(width)?,
		height: size(height)?,
		pixels,
	})
}

struct Page {
	image: ScannedPage,
	thumbnail: Vec<u8>,
	dpi: f32,
}

struct Session {
	owner: Option<String>,
	touched: OffsetDateTime,
	pages: Vec<Page>,
	busy: bool,
}

impl Session {
	fn bytes(&self) -> usize {
		self.pages
			.iter()
			.map(|page| page.image.size() + page.thumbnail.len())
			.sum()
	}
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ScanPage"))]
pub struct PageView {
	pub number: usize,
	pub width: u32,
	pub height: u32,
	pub dpi: u32,
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ScanSession"))]
pub struct SessionView {
	pub id: Uuid,
	pub pages: Vec<PageView>,
	pub bytes: usize,
	pub scanning: bool,
	pub max_pages: usize,
	pub max_bytes: usize,
}

/// Held in memory only, dropped once idle for `idle`.
pub struct Scans {
	sessions: Mutex<HashMap<Uuid, Session>>,
	devices: Mutex<HashMap<Host, (OffsetDateTime, Vec<String>)>>,
	running: Semaphore,
	idle: Duration,
	clock: Arc<dyn Clock>,
}

fn lock<T>(mutex: &Mutex<T>) -> MutexGuard<'_, T> {
	mutex.lock().unwrap_or_else(PoisonError::into_inner)
}

fn view(id: Uuid, session: &Session) -> SessionView {
	SessionView {
		id,
		pages: session
			.pages
			.iter()
			.enumerate()
			.map(|(index, page)| PageView {
				number: index + 1,
				width: page.image.width(),
				height: page.image.height(),
				dpi: page.dpi.round() as u32,
			})
			.collect(),
		bytes: session.bytes(),
		scanning: session.busy,
		max_pages: MAX_PAGES,
		max_bytes: MAX_SESSION_BYTES,
	}
}

fn missing() -> Error {
	Error::NotFound("scan session".into())
}

impl Scans {
	pub fn new(idle: Duration, clock: Arc<dyn Clock>) -> Self {
		Self {
			sessions: Mutex::default(),
			devices: Mutex::default(),
			running: Semaphore::new(CONCURRENT_SCANS),
			idle,
			clock,
		}
	}

	fn remember(&self, host: &Host, devices: &[sane::Device]) {
		let names = devices.iter().map(|device| device.name.clone()).collect();
		lock(&self.devices).insert(host.clone(), (self.clock.now(), names));
	}

	fn known(&self, host: &Host, device: &str) -> Option<bool> {
		lock(&self.devices)
			.get(host)
			.filter(|(at, _)| self.clock.now() - *at < DEVICES_FRESH)
			.map(|(_, names)| names.iter().any(|name| name == device))
			.filter(|known| *known)
	}

	fn forget_devices(&self) {
		lock(&self.devices).clear();
	}

	pub fn sweep(&self) -> usize {
		let mut sessions = lock(&self.sessions);
		let before = sessions.len();
		let now = self.clock.now();
		sessions.retain(|_, session| session.busy || now - session.touched < self.idle);
		before - sessions.len()
	}

	pub fn open_sessions(&self) -> usize {
		lock(&self.sessions).len()
	}

	fn with<T>(
		&self,
		id: Uuid,
		user: &User,
		work: impl FnOnce(&mut Session) -> Result<T>,
	) -> Result<T> {
		self.sweep();
		let mut sessions = lock(&self.sessions);
		let session = sessions
			.get_mut(&id)
			.filter(|session| session.owner == user.name)
			.ok_or_else(missing)?;
		session.touched = self.clock.now();
		work(session)
	}

	pub fn create(&self, user: &User) -> Result<SessionView> {
		self.sweep();
		let mut sessions = lock(&self.sessions);
		if sessions.len() >= MAX_SESSIONS {
			return Err(Error::Conflict(
				"too many scans are open; finish or discard one".into(),
			));
		}
		let own = sessions
			.values()
			.filter(|session| session.owner == user.name)
			.count();
		if own >= MAX_SESSIONS_PER_USER {
			return Err(Error::Conflict(format!(
				"you have {own} scans open; finish or discard one"
			)));
		}
		let id = Uuid::new_v4();
		let session = Session {
			owner: user.name.clone(),
			touched: self.clock.now(),
			pages: Vec::new(),
			busy: false,
		};
		let shown = view(id, &session);
		sessions.insert(id, session);
		Ok(shown)
	}

	pub fn view(&self, id: Uuid, user: &User) -> Result<SessionView> {
		self.with(id, user, |session| Ok(view(id, session)))
	}

	pub fn thumbnail(&self, id: Uuid, user: &User, number: usize) -> Result<Vec<u8>> {
		self.with(id, user, |session| {
			number
				.checked_sub(1)
				.and_then(|index| session.pages.get(index))
				.map(|page| page.thumbnail.clone())
				.ok_or_else(|| Error::NotFound(format!("page {number}")))
		})
	}

	pub fn discard(&self, id: Uuid, user: &User) -> Result<()> {
		self.with(id, user, |session| {
			if session.busy {
				Err(Error::Conflict("a page is being scanned".into()))
			} else {
				Ok(())
			}
		})?;
		lock(&self.sessions).remove(&id);
		Ok(())
	}

	fn begin(&self, id: Uuid, user: &User) -> Result<Busy<'_>> {
		self.with(id, user, |session| {
			if session.busy {
				return Err(Error::Conflict("a page is being scanned".into()));
			}
			if session.pages.len() >= MAX_PAGES {
				return Err(Error::Conflict(format!(
					"a scan holds at most {MAX_PAGES} pages; finish this one"
				)));
			}
			session.busy = true;
			Ok(())
		})?;
		Ok(Busy { scans: self, id })
	}

	fn total_bytes(sessions: &HashMap<Uuid, Session>) -> usize {
		sessions.values().map(Session::bytes).sum()
	}

	fn add(&self, id: Uuid, page: Page) -> Result<SessionView> {
		let mut sessions = lock(&self.sessions);
		let total = Self::total_bytes(&sessions);
		let session = sessions.get_mut(&id).ok_or_else(missing)?;
		let size = page.image.size() + page.thumbnail.len();
		if session.bytes() + size > MAX_SESSION_BYTES {
			return Err(Error::Conflict(format!(
				"a scan holds at most {} MB; finish this one",
				MAX_SESSION_BYTES / (1024 * 1024)
			)));
		}
		if total + size > MAX_TOTAL_BYTES {
			return Err(Error::Conflict(
				"the scans that are open take too much memory; finish or discard one".into(),
			));
		}
		session.pages.push(page);
		session.touched = self.clock.now();
		Ok(view(id, session))
	}

	fn take(&self, id: Uuid, user: &User) -> Result<(Vec<Page>, Busy<'_>)> {
		let pages = self.with(id, user, |session| {
			if session.busy {
				return Err(Error::Conflict("a page is being scanned".into()));
			}
			if session.pages.is_empty() {
				return Err(Error::Invalid("the scan has no pages yet".into()));
			}
			session.busy = true;
			Ok(std::mem::take(&mut session.pages))
		})?;
		Ok((pages, Busy { scans: self, id }))
	}

	fn put_back(&self, id: Uuid, pages: Vec<Page>) {
		if let Some(session) = lock(&self.sessions).get_mut(&id) {
			session.pages = pages;
		}
	}

	fn remove(&self, id: Uuid) {
		lock(&self.sessions).remove(&id);
	}
}

/// Clears the busy mark also when the request is dropped mid-scan.
struct Busy<'a> {
	scans: &'a Scans,
	id: Uuid,
}

impl Drop for Busy<'_> {
	fn drop(&mut self) {
		if let Some(session) = lock(&self.scans.sessions).get_mut(&self.id) {
			session.busy = false;
			session.touched = self.scans.clock.now();
		}
	}
}

pub async fn scan_page(
	app: &Arc<App>,
	user: &User,
	id: Uuid,
	request: ScanRequest,
) -> Result<SessionView> {
	scan_page_with(app, user, id, request, SCANNING).await
}

pub async fn scan_page_with(
	app: &Arc<App>,
	user: &User,
	id: Uuid,
	request: ScanRequest,
	timeouts: Timeouts,
) -> Result<SessionView> {
	let host = configured(app, &request.host)?;
	let busy = app.scans.begin(id, user)?;
	let (raster, dpi) = acquire(app, &host, &request.device, &request.settings, timeouts).await?;
	let page = blocking(app, move |_| {
		Ok(Page {
			image: ScannedPage::encode(&raster, dpi)?,
			thumbnail: violet_pdf::thumbnail(&raster, THUMBNAIL_SIDE)?,
			dpi,
		})
	})
	.await?;
	let added = app.scans.add(id, page);
	drop(busy);
	let mut shown = added?;
	shown.scanning = false;
	Ok(shown)
}

#[derive(Debug, Clone, Serialize)]
#[cfg_attr(test, derive(ts_rs::TS), ts(rename = "ScanFinished"))]
pub struct Finished {
	pub file: PathBuf,
	pub pages: usize,
}

fn file_name(now: OffsetDateTime) -> String {
	let format = time::macros::format_description!("[year]-[month]-[day] [hour][minute][second]");
	let now = now.format(&format).unwrap_or_default();
	naming::sanitize(&format!("Scan {now}.pdf"))
}

fn deliver(app: &App, user: &User, pdf: &[u8]) -> Result<PathBuf> {
	let inbox = app.library.inbox();
	let temp = inbox.join(format!(".scan-{}.part", Uuid::new_v4().simple()));
	let written = (|| {
		let mut file = std::fs::File::create(&temp)?;
		std::io::Write::write_all(&mut file, pdf)?;
		file.sync_all()?;
		if let Some(uploader) = &user.name {
			app.index().set_uploader(&hash::sha256(pdf), uploader)?;
		}
		Ok(app
			.library
			.into_inbox(&temp, Path::new(&file_name(app.now())))?)
	})();
	if written.is_err() {
		let _ = std::fs::remove_file(&temp);
	}
	written
}

pub async fn finish(app: &Arc<App>, user: &User, id: Uuid) -> Result<Finished> {
	let owner = user.name.as_deref().unwrap_or(crate::auth::IMPLICIT_USER);
	if app
		.user
		.as_deref()
		.is_some_and(|library| !library.eq_ignore_ascii_case(owner))
	{
		return Err(missing());
	}
	let (pages, busy) = app.scans.take(id, user)?;
	let pages = Arc::new(pages);
	let held = pages.clone();
	let owner = user.clone();
	let delivered = blocking(app, move |app| {
		let images: Vec<ScannedPage> = held.iter().map(|page| page.image.clone()).collect();
		let pdf = violet_pdf::scans_to_pdf(&images)?;
		deliver(app, &owner, &pdf)
	})
	.await;
	let count = pages.len();
	match delivered {
		Ok(file) => {
			app.scans.remove(id);
			drop(busy);
			app.wake_watcher.notify_one();
			Ok(Finished { file, pages: count })
		}
		Err(error) => {
			if let Ok(pages) = Arc::try_unwrap(pages) {
				app.scans.put_back(id, pages);
			}
			drop(busy);
			Err(error)
		}
	}
}

#[cfg(test)]
mod tests;
