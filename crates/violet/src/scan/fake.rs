use std::net::SocketAddr;
use std::sync::{Arc, Mutex};

use tokio::io::{AsyncReadExt, AsyncWriteExt};
use tokio::net::{TcpListener, TcpStream};

use super::sane::{Device, Host};

type Recorded = Arc<Mutex<Vec<(String, Vec<u8>)>>>;

#[derive(Clone)]
pub struct FakeOption {
	pub name: &'static str,
	pub kind: i32,
	pub unit: i32,
	pub size: i32,
	pub cap: i32,
	pub value: Vec<u8>,
	pub constraint: FakeConstraint,
}

#[derive(Clone)]
pub enum FakeConstraint {
	None,
	Range(i32, i32, i32),
	Words(Vec<i32>),
	Strings(Vec<&'static str>),
}

#[derive(Clone)]
pub struct FakeFrame {
	/// format, last_frame, bytes_per_line, pixels_per_line, lines, depth
	pub parameters: [i32; 6],
	pub records: Vec<Vec<u8>>,
	/// None closes the data connection without the end marker.
	pub end: Option<u8>,
}

#[derive(Clone, Default)]
pub struct Script {
	pub devices: Vec<Device>,
	pub options: Vec<FakeOption>,
	pub frames: Vec<FakeFrame>,
	pub open_resource: Option<&'static str>,
	pub device_list_length: Option<i32>,
	pub silent: bool,
}

pub struct FakeSaned {
	pub address: SocketAddr,
	pub set: Recorded,
}

impl FakeSaned {
	pub async fn start(script: Script) -> Self {
		let listener = TcpListener::bind("127.0.0.1:0").await.unwrap();
		let address = listener.local_addr().unwrap();
		let set = Arc::new(Mutex::new(Vec::new()));
		let recorded = set.clone();
		tokio::spawn(async move {
			while let Ok((stream, _)) = listener.accept().await {
				let script = script.clone();
				let recorded = recorded.clone();
				tokio::spawn(async move {
					if script.silent {
						let _hold = stream;
						std::future::pending::<()>().await;
					} else {
						let _ = serve(stream, script, recorded).await;
					}
				});
			}
		});
		Self { address, set }
	}

	pub fn host(&self) -> Host {
		format!("127.0.0.1:{}", self.address.port())
			.parse()
			.unwrap()
	}

	pub fn value_set(&self, name: &str) -> Option<Vec<u8>> {
		self.set
			.lock()
			.unwrap()
			.iter()
			.rev()
			.find(|(set, _)| set == name)
			.map(|(_, value)| value.clone())
	}
}

pub fn text_option(name: &'static str, choices: &[&'static str], value: &str) -> FakeOption {
	let mut stored = value.as_bytes().to_vec();
	stored.resize(32, 0);
	FakeOption {
		name,
		kind: 3,
		unit: 0,
		size: 32,
		cap: 1 | 4,
		value: stored,
		constraint: FakeConstraint::Strings(choices.to_vec()),
	}
}

pub fn word_option(
	name: &'static str,
	kind: i32,
	unit: i32,
	constraint: FakeConstraint,
	value: i32,
) -> FakeOption {
	FakeOption {
		name,
		kind,
		unit,
		size: 4,
		cap: 1 | 4,
		value: value.to_be_bytes().to_vec(),
		constraint,
	}
}

pub fn count_option(count: usize) -> FakeOption {
	FakeOption {
		name: "",
		kind: 1,
		unit: 0,
		size: 4,
		cap: 4,
		value: (count as i32).to_be_bytes().to_vec(),
		constraint: FakeConstraint::None,
	}
}

pub fn device(name: &str) -> Device {
	Device {
		name: name.into(),
		vendor: "Canon".into(),
		model: "CanoScan LiDE 400".into(),
		kind: "flatbed scanner".into(),
	}
}

struct Out(Vec<u8>);

impl Out {
	fn word(&mut self, word: i32) -> &mut Self {
		self.0.extend_from_slice(&word.to_be_bytes());
		self
	}

	fn string(&mut self, text: Option<&str>) -> &mut Self {
		match text {
			None => self.word(0),
			Some(text) => {
				self.word(text.len() as i32 + 1);
				self.0.extend_from_slice(text.as_bytes());
				self.0.push(0);
				self
			}
		}
	}
}

async fn string(stream: &mut TcpStream) -> std::io::Result<Vec<u8>> {
	let length = stream.read_i32().await?;
	let mut bytes = vec![0; length.max(0) as usize];
	stream.read_exact(&mut bytes).await?;
	Ok(bytes)
}

async fn serve(mut stream: TcpStream, script: Script, recorded: Recorded) -> std::io::Result<()> {
	let mut options = script.options.clone();
	options.insert(0, count_option(script.options.len() + 1));
	let mut frames = script.frames.iter();
	let mut current: Option<FakeFrame> = None;
	loop {
		let procedure = stream.read_i32().await?;
		let mut out = Out(Vec::new());
		match procedure {
			0 => {
				stream.read_i32().await?;
				string(&mut stream).await?;
				out.word(0).word((1 << 24) | 3);
			}
			1 => {
				if let Some(length) = script.device_list_length {
					out.word(0).word(length);
				} else {
					out.word(0).word(script.devices.len() as i32 + 1);
					for device in &script.devices {
						out.word(0)
							.string(Some(&device.name))
							.string(Some(&device.vendor))
							.string(Some(&device.model))
							.string(Some(&device.kind));
					}
					out.word(1);
				}
			}
			2 => {
				string(&mut stream).await?;
				out.word(0).word(0).string(script.open_resource);
			}
			3 | 8 => {
				stream.read_i32().await?;
				out.word(0);
			}
			4 => {
				stream.read_i32().await?;
				out.word(options.len() as i32);
				for option in &options {
					out.word(0)
						.string(Some(option.name))
						.string(Some(option.name))
						.string(None)
						.word(option.kind)
						.word(option.unit)
						.word(option.size)
						.word(option.cap);
					match &option.constraint {
						FakeConstraint::None => {
							out.word(0);
						}
						FakeConstraint::Range(min, max, quant) => {
							out.word(1).word(0).word(*min).word(*max).word(*quant);
						}
						FakeConstraint::Words(words) => {
							out.word(2)
								.word(words.len() as i32 + 1)
								.word(words.len() as i32);
							for word in words {
								out.word(*word);
							}
						}
						FakeConstraint::Strings(strings) => {
							out.word(3).word(strings.len() as i32 + 1);
							for string in strings {
								out.string(Some(string));
							}
							out.word(0);
						}
					}
				}
			}
			5 => {
				stream.read_i32().await?;
				let index = stream.read_i32().await? as usize;
				let action = stream.read_i32().await?;
				let kind = stream.read_i32().await?;
				let size = stream.read_i32().await?;
				let length = stream.read_i32().await? as usize;
				let element = if kind == 3 { 1 } else { 4 };
				let mut value = vec![0; length * element];
				stream.read_exact(&mut value).await?;
				let option = &mut options[index];
				if action == 1 {
					option.value = value;
					recorded
						.lock()
						.unwrap()
						.push((option.name.to_string(), option.value.clone()));
				}
				let reload = if option.name == "mode" { 2 } else { 0 };
				out.word(0)
					.word(reload)
					.word(kind)
					.word(size)
					.word(length as i32);
				out.0.extend_from_slice(&option.value);
				out.word(0);
			}
			6 => {
				stream.read_i32().await?;
				let parameters = current
					.as_ref()
					.or(script.frames.first())
					.map(|frame| frame.parameters)
					.unwrap_or([0, 1, 1, 1, 1, 8]);
				out.word(0);
				for word in parameters {
					out.word(word);
				}
			}
			7 => {
				stream.read_i32().await?;
				let Some(frame) = frames.next().cloned() else {
					out.word(5).word(0).word(0x4321).word(0);
					stream.write_all(&out.0).await?;
					continue;
				};
				let data = TcpListener::bind("127.0.0.1:0").await?;
				let port = data.local_addr()?.port();
				current = Some(frame.clone());
				tokio::spawn(async move {
					let Ok((mut data, _)) = data.accept().await else {
						return;
					};
					for record in &frame.records {
						let _ = data.write_all(&(record.len() as u32).to_be_bytes()).await;
						let _ = data.write_all(record).await;
					}
					if let Some(status) = frame.end {
						let _ = data.write_all(&[0xFF, 0xFF, 0xFF, 0xFF, status]).await;
					}
				});
				out.word(0).word(i32::from(port)).word(0x4321).word(0);
			}
			10 => return Ok(()),
			_ => return Ok(()),
		}
		stream.write_all(&out.0).await?;
	}
}
