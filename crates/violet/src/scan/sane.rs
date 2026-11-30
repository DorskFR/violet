//! A client of the SANE network protocol of `saned`.

use std::fmt;
use std::net::IpAddr;
use std::str::FromStr;
use std::time::Duration;

use tokio::io::{AsyncReadExt, AsyncWriteExt, BufReader};
use tokio::net::TcpStream;
use tokio::time::timeout;

pub const DEFAULT_PORT: u16 = 6566;

const VERSION_CODE: i32 = (1 << 24) | 3;
const USERNAME: &str = "violet";

const INIT: i32 = 0;
const GET_DEVICES: i32 = 1;
const OPEN: i32 = 2;
const CLOSE: i32 = 3;
const GET_OPTION_DESCRIPTORS: i32 = 4;
const CONTROL_OPTION: i32 = 5;
const GET_PARAMETERS: i32 = 6;
const START: i32 = 7;
const CANCEL: i32 = 8;
const EXIT: i32 = 10;

const MAX_STRING: usize = 8 * 1024;
const MAX_DEVICES: usize = 256;
const MAX_OPTIONS: usize = 1024;
const MAX_LIST: usize = 4096;
const MAX_VALUE: usize = 64 * 1024;
const MAX_REPLY: usize = 4 * 1024 * 1024;
const RECORD_END: u32 = 0xFFFF_FFFF;
const LITTLE_ENDIAN: i32 = 0x1234;
const MAX_PIXELS_PER_LINE: i32 = 1 << 20;

pub const TYPE_BOOL: i32 = 0;
pub const TYPE_INT: i32 = 1;
pub const TYPE_FIXED: i32 = 2;
pub const TYPE_STRING: i32 = 3;
pub const TYPE_BUTTON: i32 = 4;
pub const TYPE_GROUP: i32 = 5;

pub const CAP_SOFT_SELECT: i32 = 1;
pub const CAP_INACTIVE: i32 = 32;

pub const INFO_RELOAD_OPTIONS: i32 = 2;

const ACTION_GET: i32 = 0;
const ACTION_SET: i32 = 1;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Status(pub i32);

impl Status {
	pub const GOOD: Self = Self(0);
	pub const DEVICE_BUSY: Self = Self(3);
	pub const EOF: Self = Self(5);
	pub const JAMMED: Self = Self(6);
	pub const NO_DOCS: Self = Self(7);
	pub const COVER_OPEN: Self = Self(8);
	pub const ACCESS_DENIED: Self = Self(11);
}

impl fmt::Display for Status {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		f.write_str(match self.0 {
			0 => "success",
			1 => "operation not supported",
			2 => "operation was cancelled",
			3 => "device busy",
			4 => "invalid argument",
			5 => "end of file reached",
			6 => "document feeder jammed",
			7 => "document feeder out of documents",
			8 => "scanner cover is open",
			9 => "error during device I/O",
			10 => "out of memory",
			11 => "access to resource has been denied",
			_ => "unknown status",
		})
	}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Error {
	Unreachable(String),
	Protocol(String),
	AuthRequired(String),
	Status(Status, &'static str),
}

impl fmt::Display for Error {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		match self {
			Self::Unreachable(message) | Self::Protocol(message) => f.write_str(message),
			Self::AuthRequired(resource) => write!(
				f,
				"saned asks for a username and password for {resource}, which violet does not \
				 support: remove the backend from saned.users"
			),
			Self::Status(status, what) => write!(f, "{what}: {status}"),
		}
	}
}

impl std::error::Error for Error {}

pub type Result<T, E = Error> = std::result::Result<T, E>;

#[derive(Debug, Clone, PartialEq, Eq, Hash)]
pub struct Host {
	pub name: String,
	pub port: u16,
}

impl Host {
	fn address(&self) -> (String, u16) {
		let name = self.name.trim_start_matches('[').trim_end_matches(']');
		(name.to_string(), self.port)
	}
}

impl fmt::Display for Host {
	fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
		write!(f, "{}:{}", self.name, self.port)
	}
}

impl FromStr for Host {
	type Err = String;

	fn from_str(given: &str) -> std::result::Result<Self, String> {
		let given = given.trim();
		let bad = || format!("{given:?} is not host[:port]");
		let (name, port) = if let Some(rest) = given.strip_prefix('[') {
			let (address, after) = rest.split_once(']').ok_or_else(bad)?;
			address.parse::<std::net::Ipv6Addr>().map_err(|_| bad())?;
			let port = match after {
				"" => None,
				after => Some(after.strip_prefix(':').ok_or_else(bad)?),
			};
			(format!("[{address}]"), port)
		} else if given.parse::<std::net::Ipv6Addr>().is_ok() {
			(format!("[{given}]"), None)
		} else {
			let (name, port) = match given.split_once(':') {
				Some((name, port)) => (name, Some(port)),
				None => (given, None),
			};
			let valid = !name.is_empty()
				&& name.len() <= 253
				&& name.split('.').all(|label| {
					!label.is_empty()
						&& label.len() <= 63
						&& !label.starts_with('-')
						&& !label.ends_with('-')
						&& label
							.bytes()
							.all(|byte| byte.is_ascii_alphanumeric() || byte == b'-')
				});
			if !valid {
				return Err(bad());
			}
			(name.to_ascii_lowercase(), port)
		};
		let port = match port {
			None => DEFAULT_PORT,
			Some(port) => port
				.parse::<u16>()
				.ok()
				.filter(|port| *port != 0)
				.ok_or_else(bad)?,
		};
		Ok(Self { name, port })
	}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Device {
	pub name: String,
	pub vendor: String,
	pub model: String,
	pub kind: String,
}

#[derive(Debug, Clone, PartialEq)]
pub enum Constraint {
	None,
	Range { min: i32, max: i32, quant: i32 },
	Words(Vec<i32>),
	Strings(Vec<String>),
}

#[derive(Debug, Clone, PartialEq)]
pub struct OptionDescriptor {
	pub name: String,
	pub title: String,
	pub kind: i32,
	pub unit: i32,
	pub size: i32,
	pub cap: i32,
	pub constraint: Constraint,
}

impl OptionDescriptor {
	pub fn settable(&self) -> bool {
		self.cap & CAP_SOFT_SELECT != 0 && self.cap & CAP_INACTIVE == 0
	}
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Value {
	Words(Vec<i32>),
	Text(String),
	None,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Format {
	Gray,
	Rgb,
	Red,
	Green,
	Blue,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Parameters {
	pub format: Format,
	pub last_frame: bool,
	pub bytes_per_line: usize,
	pub pixels_per_line: usize,
	/// `None` when the device does not know before the end.
	pub lines: Option<usize>,
	pub depth: u8,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Frame {
	pub parameters: Parameters,
	/// Byte order of 16-bit samples.
	pub little_endian: bool,
	pub data: Vec<u8>,
}

#[derive(Debug, Clone, Copy)]
pub struct Timeouts {
	pub connect: Duration,
	pub reply: Duration,
}

struct Request(Vec<u8>);

impl Request {
	fn new(procedure: i32) -> Self {
		let mut request = Self(Vec::with_capacity(64));
		request.word(procedure);
		request
	}

	fn word(&mut self, word: i32) -> &mut Self {
		self.0.extend_from_slice(&word.to_be_bytes());
		self
	}

	fn string(&mut self, text: &str) -> &mut Self {
		self.word(text.len() as i32 + 1);
		self.0.extend_from_slice(text.as_bytes());
		self.0.push(0);
		self
	}
}

struct Reply<'a> {
	stream: &'a mut BufReader<TcpStream>,
	budget: usize,
}

fn closed(error: std::io::Error) -> Error {
	if error.kind() == std::io::ErrorKind::UnexpectedEof {
		Error::Protocol("saned closed the connection".into())
	} else {
		Error::Protocol(format!("saned: {error}"))
	}
}

impl Reply<'_> {
	async fn word(&mut self) -> Result<i32> {
		self.stream.read_i32().await.map_err(closed)
	}

	async fn status(&mut self) -> Result<Status> {
		Ok(Status(self.word().await?))
	}

	async fn length(&mut self, max: usize, element: usize, what: &str) -> Result<usize> {
		let length = self.word().await?;
		let length = usize::try_from(length)
			.ok()
			.filter(|length| *length <= max)
			.ok_or_else(|| {
				Error::Protocol(format!("saned sent {length} for the length of {what}"))
			})?;
		let bytes = length.saturating_mul(element.max(1));
		self.budget = self
			.budget
			.checked_sub(bytes)
			.ok_or_else(|| Error::Protocol("saned sent a reply that is too large".into()))?;
		Ok(length)
	}

	async fn bytes(&mut self, length: usize) -> Result<Vec<u8>> {
		let mut bytes = vec![0; length];
		self.stream.read_exact(&mut bytes).await.map_err(closed)?;
		Ok(bytes)
	}

	async fn string(&mut self) -> Result<Option<String>> {
		let length = self.length(MAX_STRING, 1, "a string").await?;
		if length == 0 {
			return Ok(None);
		}
		let bytes = self.bytes(length).await?;
		let end = bytes.iter().position(|byte| *byte == 0).unwrap_or(length);
		Ok(Some(String::from_utf8_lossy(&bytes[..end]).into_owned()))
	}

	async fn text(&mut self) -> Result<String> {
		Ok(self.string().await?.unwrap_or_default())
	}

	/// A pointer is sent as a word that is non-zero when it is null.
	async fn present(&mut self) -> Result<bool> {
		Ok(self.word().await? == 0)
	}

	async fn device(&mut self) -> Result<Device> {
		Ok(Device {
			name: self.text().await?,
			vendor: self.text().await?,
			model: self.text().await?,
			kind: self.text().await?,
		})
	}

	async fn descriptor(&mut self) -> Result<OptionDescriptor> {
		let name = self.text().await?;
		let title = self.text().await?;
		self.string().await?;
		let kind = self.word().await?;
		let unit = self.word().await?;
		let size = self.word().await?;
		let cap = self.word().await?;
		let constraint = match self.word().await? {
			0 => Constraint::None,
			1 => {
				if self.present().await? {
					Constraint::Range {
						min: self.word().await?,
						max: self.word().await?,
						quant: self.word().await?,
					}
				} else {
					Constraint::None
				}
			}
			2 => {
				let length = self.length(MAX_LIST + 1, 4, "a word list").await?;
				let mut words = Vec::with_capacity(length);
				for _ in 0..length {
					words.push(self.word().await?);
				}
				Constraint::Words(words.into_iter().skip(1).collect())
			}
			3 => {
				let length = self.length(MAX_LIST + 1, 4, "a string list").await?;
				let mut strings = Vec::with_capacity(length);
				for _ in 0..length {
					if let Some(string) = self.string().await? {
						strings.push(string);
					}
				}
				Constraint::Strings(strings)
			}
			other => {
				return Err(Error::Protocol(format!(
					"saned sent the unknown constraint {other} for {name}"
				)));
			}
		};
		Ok(OptionDescriptor {
			name,
			title,
			kind,
			unit,
			size,
			cap,
			constraint,
		})
	}

	async fn value(&mut self, kind: i32, size: i32) -> Result<Value> {
		let size = usize::try_from(size)
			.ok()
			.filter(|size| *size <= MAX_VALUE)
			.ok_or_else(|| Error::Protocol(format!("saned sent {size} for the size of a value")))?;
		match kind {
			TYPE_BOOL | TYPE_INT | TYPE_FIXED => {
				let length = self.length(size / 4, 4, "a value").await?;
				let mut words = Vec::with_capacity(length);
				for _ in 0..length {
					words.push(self.word().await?);
				}
				Ok(Value::Words(words))
			}
			TYPE_STRING => {
				let length = self.length(size, 1, "a value").await?;
				let bytes = self.bytes(length).await?;
				let end = bytes.iter().position(|byte| *byte == 0).unwrap_or(length);
				Ok(Value::Text(
					String::from_utf8_lossy(&bytes[..end]).into_owned(),
				))
			}
			TYPE_BUTTON | TYPE_GROUP => {
				self.length(0, 0, "a value").await?;
				Ok(Value::None)
			}
			other => Err(Error::Protocol(format!(
				"saned sent the unknown value type {other}"
			))),
		}
	}
}

fn refuse_auth(resource: Option<String>) -> Result<()> {
	match resource.filter(|resource| !resource.is_empty()) {
		Some(resource) => Err(Error::AuthRequired(resource)),
		None => Ok(()),
	}
}

fn good(status: Status, what: &'static str) -> Result<()> {
	if status == Status::GOOD {
		Ok(())
	} else {
		Err(Error::Status(status, what))
	}
}

pub struct Connection {
	stream: BufReader<TcpStream>,
	host: Host,
	peer: IpAddr,
	timeouts: Timeouts,
}

impl Connection {
	pub async fn connect(host: &Host, timeouts: Timeouts) -> Result<Self> {
		let unreachable = |why: String| Error::Unreachable(format!("{host}: {why}"));
		let stream = timeout(timeouts.connect, TcpStream::connect(host.address()))
			.await
			.map_err(|_| unreachable("no answer".into()))?
			.map_err(|error| unreachable(error.to_string()))?;
		let _ = stream.set_nodelay(true);
		let peer = stream
			.peer_addr()
			.map_err(|error| unreachable(error.to_string()))?
			.ip();
		let mut connection = Self {
			stream: BufReader::new(stream),
			host: host.clone(),
			peer,
			timeouts,
		};
		let mut init = Request::new(INIT);
		init.word(VERSION_CODE).string(USERNAME);
		let status = connection
			.call(&init, async |reply| {
				let status = reply.status().await?;
				reply.word().await?;
				Ok(status)
			})
			.await
			.map_err(|error| match error {
				Error::Protocol(_) => Error::Protocol(format!(
					"{host}: saned closed the connection; is this machine allowed in its saned.conf?"
				)),
				other => other,
			})?;
		good(status, "saned refused the connection")?;
		Ok(connection)
	}

	pub fn host(&self) -> &Host {
		&self.host
	}

	async fn call<T>(
		&mut self,
		request: &Request,
		read: impl AsyncFnOnce(&mut Reply<'_>) -> Result<T>,
	) -> Result<T> {
		let host = self.host.clone();
		let exchange = async {
			self.stream
				.get_mut()
				.write_all(&request.0)
				.await
				.map_err(closed)?;
			let mut reply = Reply {
				stream: &mut self.stream,
				budget: MAX_REPLY,
			};
			read(&mut reply).await
		};
		timeout(self.timeouts.reply, exchange)
			.await
			.map_err(|_| Error::Protocol(format!("{host}: saned did not answer in time")))?
	}

	pub async fn devices(&mut self) -> Result<Vec<Device>> {
		let (status, devices) = self
			.call(&Request::new(GET_DEVICES), async |reply| {
				let status = reply.status().await?;
				let length = reply.length(MAX_DEVICES + 1, 4, "the device list").await?;
				let mut devices = Vec::new();
				for _ in 0..length {
					if reply.present().await? {
						devices.push(reply.device().await?);
					}
				}
				Ok((status, devices))
			})
			.await?;
		good(status, "listing the devices")?;
		Ok(devices)
	}

	pub async fn open(&mut self, device: &str) -> Result<i32> {
		let mut request = Request::new(OPEN);
		request.string(device);
		let (status, handle, resource) = self
			.call(&request, async |reply| {
				Ok((
					reply.status().await?,
					reply.word().await?,
					reply.string().await?,
				))
			})
			.await?;
		refuse_auth(resource)?;
		good(status, "opening the device")?;
		Ok(handle)
	}

	pub async fn options(&mut self, handle: i32) -> Result<Vec<OptionDescriptor>> {
		let mut request = Request::new(GET_OPTION_DESCRIPTORS);
		request.word(handle);
		self.call(&request, async |reply| {
			let length = reply.length(MAX_OPTIONS, 4, "the options").await?;
			let mut options = Vec::with_capacity(length);
			for _ in 0..length {
				options.push(if reply.present().await? {
					Some(reply.descriptor().await?)
				} else {
					None
				});
			}
			Ok(options
				.into_iter()
				.map(|option| {
					option.unwrap_or(OptionDescriptor {
						name: String::new(),
						title: String::new(),
						kind: TYPE_GROUP,
						unit: 0,
						size: 0,
						cap: CAP_INACTIVE,
						constraint: Constraint::None,
					})
				})
				.collect())
		})
		.await
	}

	pub async fn set(
		&mut self,
		handle: i32,
		index: usize,
		option: &OptionDescriptor,
		value: &Value,
	) -> Result<(i32, Value)> {
		self.control(handle, index, option, ACTION_SET, value).await
	}

	pub async fn get(
		&mut self,
		handle: i32,
		index: usize,
		option: &OptionDescriptor,
	) -> Result<Value> {
		let empty = match option.kind {
			TYPE_STRING => Value::Text(String::new()),
			TYPE_BUTTON | TYPE_GROUP => Value::None,
			_ => Value::Words(vec![0; usize::try_from(option.size / 4).unwrap_or(0)]),
		};
		Ok(self
			.control(handle, index, option, ACTION_GET, &empty)
			.await?
			.1)
	}

	async fn control(
		&mut self,
		handle: i32,
		index: usize,
		option: &OptionDescriptor,
		action: i32,
		value: &Value,
	) -> Result<(i32, Value)> {
		let size = usize::try_from(option.size)
			.ok()
			.filter(|size| *size <= MAX_VALUE)
			.ok_or_else(|| {
				Error::Protocol(format!("{} has the size {}", option.name, option.size))
			})?;
		let mut request = Request::new(CONTROL_OPTION);
		request
			.word(handle)
			.word(index as i32)
			.word(action)
			.word(option.kind)
			.word(size as i32);
		match (option.kind, value) {
			(TYPE_BOOL | TYPE_INT | TYPE_FIXED, Value::Words(words)) => {
				let count = size / 4;
				request.word(count as i32);
				for n in 0..count {
					request.word(words.get(n).copied().unwrap_or(0));
				}
			}
			(TYPE_STRING, Value::Text(text)) => {
				if text.len() >= size {
					return Err(Error::Protocol(format!(
						"{text:?} is too long for {}",
						option.name
					)));
				}
				request.word(size as i32);
				let mut bytes = text.as_bytes().to_vec();
				bytes.resize(size, 0);
				request.0.extend_from_slice(&bytes);
			}
			(TYPE_BUTTON | TYPE_GROUP, _) => {
				request.word(0);
			}
			_ => {
				return Err(Error::Protocol(format!(
					"a value of the wrong type for {}",
					option.name
				)));
			}
		}
		let (status, info, value, resource) = self
			.call(&request, async |reply| {
				let status = reply.status().await?;
				let info = reply.word().await?;
				let kind = reply.word().await?;
				let size = reply.word().await?;
				let value = reply.value(kind, size).await?;
				Ok((status, info, value, reply.string().await?))
			})
			.await?;
		refuse_auth(resource)?;
		good(status, "setting an option")?;
		Ok((info, value))
	}

	pub async fn parameters(&mut self, handle: i32) -> Result<Parameters> {
		let mut request = Request::new(GET_PARAMETERS);
		request.word(handle);
		let (status, words) = self
			.call(&request, async |reply| {
				let status = reply.status().await?;
				let mut words = [0; 6];
				for word in &mut words {
					*word = reply.word().await?;
				}
				Ok((status, words))
			})
			.await?;
		good(status, "reading the scan parameters")?;
		let [
			format,
			last_frame,
			bytes_per_line,
			pixels_per_line,
			lines,
			depth,
		] = words;
		let format = match format {
			0 => Format::Gray,
			1 => Format::Rgb,
			2 => Format::Red,
			3 => Format::Green,
			4 => Format::Blue,
			other => {
				return Err(Error::Protocol(format!(
					"the scanner sends frames of the unsupported format {other}"
				)));
			}
		};
		let depth = match depth {
			1 | 8 | 16 => depth as u8,
			other => {
				return Err(Error::Protocol(format!(
					"the scanner sends {other}-bit samples, which violet cannot read"
				)));
			}
		};
		let samples = if format == Format::Rgb { 3 } else { 1 };
		let in_range = |value: i32| (1..=MAX_PIXELS_PER_LINE).contains(&value);
		if !in_range(pixels_per_line) || bytes_per_line <= 0 {
			return Err(Error::Protocol(format!(
				"the scanner announced {pixels_per_line} pixels and {bytes_per_line} bytes per line"
			)));
		}
		let needed = (pixels_per_line as usize * samples * usize::from(depth)).div_ceil(8);
		if (bytes_per_line as usize) < needed {
			return Err(Error::Protocol(format!(
				"the scanner announced {bytes_per_line} bytes for lines that need {needed}"
			)));
		}
		Ok(Parameters {
			format,
			last_frame: last_frame != 0,
			bytes_per_line: bytes_per_line as usize,
			pixels_per_line: pixels_per_line as usize,
			lines: usize::try_from(lines).ok().filter(|lines| *lines > 0),
			depth,
		})
	}

	/// Starts a frame; returns the data port and whether 16-bit samples are little-endian.
	pub async fn start(&mut self, handle: i32) -> Result<(u16, bool)> {
		let mut request = Request::new(START);
		request.word(handle);
		let (status, port, order, resource) = self
			.call(&request, async |reply| {
				Ok((
					reply.status().await?,
					reply.word().await?,
					reply.word().await?,
					reply.string().await?,
				))
			})
			.await?;
		refuse_auth(resource)?;
		good(status, "starting the scan")?;
		let port = u16::try_from(port)
			.ok()
			.filter(|port| *port != 0)
			.ok_or_else(|| Error::Protocol(format!("saned sent the data port {port}")))?;
		Ok((port, order == LITTLE_ENDIAN))
	}

	/// saned waits for this connection before it answers any other request.
	pub async fn connect_data(&self, port: u16) -> Result<TcpStream> {
		let host = &self.host;
		timeout(self.timeouts.connect, TcpStream::connect((self.peer, port)))
			.await
			.map_err(|_| {
				Error::Unreachable(format!(
					"{host}: the data port {port} does not answer; is data_portrange open in the \
					 firewall?"
				))
			})?
			.map_err(|error| Error::Unreachable(format!("{host}: data port {port}: {error}")))
	}

	pub async fn read_frame(
		&self,
		mut data: TcpStream,
		expected: Option<usize>,
		limit: usize,
	) -> Result<Vec<u8>> {
		let host = &self.host;
		let limit = expected.map_or(limit, |expected| expected.min(limit));
		let mut image = Vec::new();
		let late = || Error::Protocol(format!("{host}: the image stopped arriving"));
		loop {
			let length = timeout(self.timeouts.reply, data.read_u32())
				.await
				.map_err(|_| late())?
				.map_err(|_| Error::Protocol(format!("{host}: the image data stopped early")))?;
			if length == RECORD_END {
				let status = timeout(self.timeouts.reply, data.read_u8())
					.await
					.map_err(|_| late())?
					.map_err(|_| {
						Error::Protocol(format!("{host}: the image data stopped early"))
					})?;
				let status = Status(i32::from(status));
				if status != Status::EOF && status != Status::GOOD {
					return Err(Error::Status(status, "scanning"));
				}
				return Ok(image);
			}
			let length = length as usize;
			if image.len().saturating_add(length) > limit {
				return Err(Error::Protocol(format!(
					"{host}: the scanner sends more than the {limit} bytes the image may take; \
					 lower the resolution"
				)));
			}
			let start = image.len();
			image.resize(start + length, 0);
			timeout(self.timeouts.reply, data.read_exact(&mut image[start..]))
				.await
				.map_err(|_| late())?
				.map_err(|_| Error::Protocol(format!("{host}: the image data stopped early")))?;
		}
	}

	pub async fn cancel(&mut self, handle: i32) -> Result<()> {
		let mut request = Request::new(CANCEL);
		request.word(handle);
		self.call(&request, async |reply| reply.word().await.map(drop))
			.await
	}

	pub async fn close(&mut self, handle: i32) -> Result<()> {
		let mut request = Request::new(CLOSE);
		request.word(handle);
		self.call(&request, async |reply| reply.word().await.map(drop))
			.await
	}

	/// Ends the session; saned closes the connection without a reply.
	pub async fn exit(mut self) {
		let request = Request::new(EXIT);
		let stream = self.stream.get_mut();
		let _ = timeout(self.timeouts.connect, async {
			stream.write_all(&request.0).await?;
			stream.shutdown().await
		})
		.await;
	}
}
