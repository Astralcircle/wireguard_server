use crate::askpass::Pipe;
use base64::{engine::general_purpose::STANDARD, Engine};
use std::{
	env, fs,
	io::{BufRead, BufReader, Read, Write},
	os::windows::{io::AsHandle, process::CommandExt},
	path::{Path, PathBuf},
	process::{Child, Command, Stdio},
	sync::mpsc::{self, Receiver, Sender},
	thread,
	time::Duration,
};

type Result<T> = std::result::Result<T, String>;
const SCRIPT: &str = include_str!("../install.sh");
const HIDDEN: u32 = 0x08000000;
const SUDO: &str = "PVPN_SUDO_PASSWORD:";

pub fn system() -> PathBuf {
	PathBuf::from(env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub enum Mode {
	Install,
	Devices,
	Uninstall,
}

pub struct Settings {
	host: String,
	user: String,
	ssh: u16,
	udp: u16,
	mode: Mode,
}

impl Settings {
	pub fn parse(fields: [String; 4], mode: Mode) -> Result<Self> {
		let [host, user, ssh, udp] = fields.map(|s| s.trim().to_owned());
		if host.len() > 253
			|| host.split('.').any(|p| {
				p.is_empty()
					|| p.len() > 63
					|| p.starts_with('-')
					|| p.ends_with('-')
					|| !p.bytes().all(|c| c.is_ascii_alphanumeric() || c == b'-')
			})
			|| (host.bytes().all(|c| c.is_ascii_digit() || c == b'.')
				&& host.parse::<std::net::Ipv4Addr>().is_err())
		{
			return Err("Enter the public IPv4 address or DNS name of your server".into());
		}
		if user.is_empty()
			|| user.starts_with(['-', '.'])
			|| !user
				.bytes()
				.all(|c| c.is_ascii_alphanumeric() || b"_.-".contains(&c))
		{
			return Err("Enter a valid SSH username".into());
		}
		let port = |s: String| {
			s.parse::<u16>()
				.ok()
				.filter(|n| *n > 0)
				.ok_or("Ports must be between 1 and 65535")
		};
		Ok(Self {
			host,
			user,
			ssh: port(ssh)?,
			udp: if mode == Mode::Install {
				port(udp)?
			} else {
				51820
			},
			mode,
		})
	}

	fn remote(&self) -> String {
		let action = match self.mode {
			Mode::Install => "install",
			Mode::Devices => "list",
			Mode::Uninstall => "uninstall",
		};
		let sudo = if self.user == "root" {
			String::new()
		} else {
			format!("sudo -S -p '{SUDO}' ")
		};
		let data = STANDARD.encode(SCRIPT.replace("\r\n", "\n"));
		format!(
			"echo 'PVPN_STATUS:Connected, preparing server' >&2; umask 077; \
			 f=$(mktemp) || exit 1; trap 'rm -f $f' EXIT; \
			 echo {data} | base64 -d >$f && {sudo}bash $f {} {} {action}",
			self.host, self.udp
		)
	}
}

pub fn valid_name(name: &str) -> bool {
	let upper = name.to_ascii_uppercase();
	name.len() <= 15
		&& name
			.as_bytes()
			.first()
			.is_some_and(u8::is_ascii_alphanumeric)
		&& name
			.bytes()
			.all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
		&& !matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
		&& !(upper.len() == 4
			&& (upper.starts_with("COM") || upper.starts_with("LPT"))
			&& upper.as_bytes()[3].is_ascii_digit())
}

#[derive(Clone)]
pub struct Device {
	pub name: String,
	pub number: u8,
	key: String,
}

pub enum Request {
	Add(String),
	Rename(Device, String),
	MoveBefore(Device, Option<Device>),
	Remove(Device),
	Export(Device),
}

impl Request {
	fn line(&self) -> Result<String> {
		Ok(match self {
			Self::Add(name) if valid_name(name) => format!("add {name}"),
			Self::Rename(d, name) if valid_name(name) => {
				format!("rename {} {} {name}", d.name, d.key)
			}
			Self::Add(_) | Self::Rename(_, _) => return Err("Invalid device name".into()),
			Self::MoveBefore(d, before) => {
				let target = before.as_ref().map_or("end", |peer| peer.key.as_str());
				format!("move {} {} {target}", d.name, d.key)
			}
			Self::Remove(d) => format!("remove {} {}", d.name, d.key),
			Self::Export(d) => format!("export {} {}", d.name, d.key),
		})
	}
}

pub struct Confirmation {
	pub title: &'static str,
	pub text: String,
	pub action: &'static str,
	pub secret: Option<String>,
	pub reply: Sender<Option<String>>,
}

pub enum Event {
	Status(String),
	Confirm(Confirmation),
	Devices(Vec<Device>),
	Profile(String),
	Rejected(String),
	Done(Result<()>),
}

fn dialog(
	tx: &Sender<Event>,
	title: &'static str,
	text: String,
	action: &'static str,
	password: bool,
) -> Option<String> {
	let (reply, answer) = mpsc::channel();
	tx.send(Event::Confirm(Confirmation {
		title,
		text,
		action,
		secret: password.then(String::new),
		reply,
	}))
	.ok()?;
	answer.recv().ok().flatten()
}

// Sudo reads from stdin only during login. Device requests start after the first list.
fn errors(stderr: impl Read, mut input: impl Write, tx: &Sender<Event>) -> Result<String> {
	let mut line = Vec::new();
	let mut last = String::new();
	let mut sudo_attempted = false;
	for c in BufReader::new(stderr).bytes().map_while(|r| r.ok()) {
		line.push(c);
		if line.ends_with(SUDO.as_bytes()) {
			if sudo_attempted {
				return Err("Incorrect sudo password".into());
			}
			sudo_attempted = true;
			let reply = dialog(
				tx,
				"Sudo authentication",
				"Enter your sudo password".into(),
				"Continue",
				true,
			)
			.ok_or_else(String::new)?;
			writeln!(input, "{reply}").map_err(|e| e.to_string())?;
			let _ = tx.send(Event::Status("Verifying sudo password".into()));
			line.clear();
		} else if c == b'\n' {
			let text = String::from_utf8_lossy(&line);
			if sudo_attempted
				&& (text.contains("incorrect password") || text.contains("Sorry, try again"))
			{
				return Err("Incorrect sudo password".into());
			} else if let Some(message) = text.trim().strip_prefix("PVPN_STATUS:") {
				let _ = tx.send(Event::Status(message.chars().take(100).collect()));
			} else if !text.trim().is_empty() && !text.starts_with("Warning: Permanently added") {
				last = text
					.trim()
					.trim_start_matches("Error:")
					.trim_start()
					.chars()
					.take(240)
					.collect();
			}
			line.clear();
		}
	}
	Ok(last)
}

fn ssh_session(
	child: &mut Child,
	pipe: &mut Pipe,
	tx: &Sender<Event>,
	requests: &Receiver<Request>,
	abort: &Receiver<String>,
) -> Result<(bool, bool)> {
	let mut password_sent = false;
	let mut previous = None;
	loop {
		if let Ok(reason) = abort.try_recv() {
			return Err(reason);
		}
		if let Some(status) = child.try_wait().map_err(|e| e.to_string())? {
			return Ok((status.success(), password_sent));
		}
		if let Some((question, confirm)) = pipe.request().map_err(|e| e.to_string())? {
			let answer = if confirm {
				let warning = "Verify the fingerprint with your provider before continuing";
				dialog(
					tx,
					"Verify SSH host key",
					format!("{question}\n\n{warning}"),
					"Trust host",
					false,
				)
			} else {
				if previous.as_ref() == Some(&question) {
					return Err(
						"SSH authentication failed, check your password or passphrase".into(),
					);
				}
				previous = Some(question.clone());
				password_sent = true;
				dialog(tx, "SSH authentication", question, "Continue", true)
			}
			.ok_or_else(String::new)?;
			pipe.reply(&answer).map_err(|e| e.to_string())?;
			let _ = tx.send(Event::Status("Authenticating over SSH".into()));
		}
		let command = match requests.recv_timeout(Duration::from_millis(50)) {
			Ok(request) => request.line()?,
			Err(mpsc::RecvTimeoutError::Timeout) => continue,
			Err(mpsc::RecvTimeoutError::Disconnected) => "quit".into(),
		};
		writeln!(child.stdin.as_mut().unwrap(), "{command}").map_err(|_| "SSH disconnected")?;
		if command == "quit" {
			return child
				.wait()
				.map(|s| (s.success(), password_sent))
				.map_err(|e| e.to_string());
		}
	}
}

fn ssh_error(message: String, password_sent: bool) -> String {
	if password_sent
		&& (message.contains("Permission denied (")
			|| message.contains("Permission denied, please try again"))
	{
		"Incorrect SSH username or password".into()
	} else if message.is_empty() {
		"SSH connection failed, check your login and sudo access".into()
	} else {
		message
	}
}

fn decode(data: &str) -> Result<String> {
	let bytes = STANDARD
		.decode(data)
		.map_err(|_| "Invalid server response")?;
	String::from_utf8(bytes).map_err(|_| "Invalid response encoding".into())
}

pub fn devices(text: &str) -> Result<Vec<Device>> {
	let mut result = Vec::new();
	for line in text.lines() {
		let mut fields = line.split(' ');
		let name = fields.next().unwrap_or_default();
		let number = fields
			.next()
			.and_then(|s| s.parse::<u8>().ok())
			.ok_or("Invalid device address")?;
		let key = fields.next().unwrap_or_default();
		if !valid_name(name)
			|| !(2..=254).contains(&number)
			|| fields.next().is_some()
			|| !STANDARD.decode(key).is_ok_and(|bytes| bytes.len() == 32)
			|| result.iter().any(|d: &Device| {
				d.number == number || d.name.eq_ignore_ascii_case(name) || d.key == key
			}) {
			return Err("Invalid device list".into());
		}
		result.push(Device {
			name: name.into(),
			number,
			key: key.into(),
		});
	}
	Ok(result)
}

fn responses(stdout: impl Read, tx: &Sender<Event>) -> Result<bool> {
	let mut removed = false;
	for line in BufReader::new(stdout).split(b'\n') {
		let line = line.map_err(|e| e.to_string())?;
		let Some(frame) = line.strip_prefix(b"PVPN_") else {
			continue;
		};
		let text = std::str::from_utf8(frame).map_err(|_| "Invalid server response")?;
		let (tag, data) = text
			.trim_end_matches('\r')
			.split_once(':')
			.ok_or("Incomplete response")?;
		let event = match tag {
			"LIST" => Event::Devices(devices(&decode(data)?)?),
			"PROFILE" => {
				let profile = decode(data)?;
				if !profile.starts_with("[Interface]\nPrivateKey = ")
					|| !profile.contains("\n[Peer]\nPublicKey = ")
				{
					return Err("Invalid WireGuard profile".into());
				}
				Event::Profile(profile)
			}
			"ERROR" => Event::Rejected(data.into()),
			"REMOVED" if data == "ok" => {
				removed = true;
				continue;
			}
			_ => return Err("Unexpected server response".into()),
		};
		if tx.send(event).is_err() {
			break;
		}
	}
	Ok(removed)
}

pub fn connect(cfg: Settings, tx: &Sender<Event>, requests: Receiver<Request>) -> Result<()> {
	if cfg.mode == Mode::Uninstall {
		let text = format!("This removes the VPN and all device keys from {} and restores the original IPv4 forwarding setting", cfg.host);
		dialog(tx, "Uninstall VPN?", text, "Uninstall", false).ok_or_else(String::new)?;
	}
	let exe = env::current_exe().map_err(|e| e.to_string())?;
	let ssh = system().join(r"System32\OpenSSH\ssh.exe");
	if !ssh.is_file() {
		dialog(
			tx,
			"Install OpenSSH Client?",
			"Windows needs the OpenSSH Client optional feature to connect to your server".into(),
			"Install",
			false,
		)
		.ok_or_else(String::new)?;
		let _ = tx.send(Event::Status("Installing OpenSSH Client".into()));
		crate::install_ssh();
		if !ssh.is_file() {
			return Err("Install OpenSSH Client in Windows Optional Features, then retry".into());
		}
	}
	let _ = tx.send(Event::Status(format!(
		"Connecting to {} over SSH",
		cfg.host
	)));
	let mut pipe = Pipe::new().map_err(|e| e.to_string())?;
	let mut child = Command::new(ssh)
		.creation_flags(HIDDEN)
		.args([
			"-T",
			"-o",
			"ConnectTimeout=20",
			"-o",
			"ServerAliveInterval=20",
			"-o",
			"NumberOfPasswordPrompts=1",
			"-p",
			&cfg.ssh.to_string(),
		])
		.arg(format!("{}@{}", cfg.user, cfg.host))
		.arg(cfg.remote())
		.env("SSH_ASKPASS", &exe)
		.env("SSH_ASKPASS_REQUIRE", "force")
		.env("PVPN_PIPE", &pipe.endpoint)
		.env("DISPLAY", "localhost:0")
		.stdin(Stdio::piped())
		.stderr(Stdio::piped())
		.stdout(Stdio::piped())
		.spawn()
		.map_err(|e| e.to_string())?;
	let stderr = child.stderr.take().unwrap();
	let stdout = child.stdout.take().unwrap();
	let input = child
		.stdin
		.as_ref()
		.unwrap()
		.as_handle()
		.try_clone_to_owned()
		.map(fs::File::from)
		.map_err(|e| e.to_string())?;
	let (abort, cancelled) = mpsc::channel();
	let progress = tx.clone();
	let stop = abort.clone();
	let err = thread::spawn(move || {
		let result = errors(stderr, input, &progress);
		if let Err(reason) = &result {
			let _ = stop.send(reason.clone());
		}
		result
	});
	let updates = tx.clone();
	let out = thread::spawn(move || {
		let result = responses(stdout, &updates);
		if let Err(reason) = &result {
			let _ = abort.send(reason.clone());
		}
		result
	});
	let session = ssh_session(&mut child, &mut pipe, tx, &requests, &cancelled);
	if session.is_err() {
		let _ = child.kill();
		let _ = child.wait();
	}
	let (success, password_sent) = session?;
	let msg = err.join().map_err(|_| "SSH error stream interrupted")??;
	let removed = out.join().map_err(|_| "SSH output interrupted")??;
	if !success {
		return Err(ssh_error(msg, password_sent));
	}
	if cfg.mode != Mode::Uninstall || !removed {
		return Err("Reconnect over SSH to check your devices".into());
	}
	Ok(())
}

pub fn save_profile(file: &Path, profile: &str) -> Result<()> {
	let mut output =
		crate::windows::create_profile(file).map_err(|e| format!("Cannot save profile: {e}"))?;
	if let Err(e) = output
		.write_all(profile.as_bytes())
		.and_then(|_| output.sync_all())
	{
		drop(output);
		let _ = fs::remove_file(file);
		return Err(format!("Cannot save profile: {e}"));
	}
	Ok(())
}

#[cfg(test)]
mod tests {
	use super::*;
	#[test]
	fn rejected_password_is_distinct_from_file_permissions() {
		let denied = "user@host: Permission denied (publickey,password)";
		assert_eq!(
			ssh_error(denied.into(), true),
			"Incorrect SSH username or password"
		);
		assert_eq!(ssh_error(denied.into(), false), denied);
		let file = "/etc/wireguard: Permission denied";
		assert_eq!(ssh_error(file.into(), true), file);
	}
	#[test]
	fn sudo_cancel_and_rejection_do_not_prompt_again() {
		for answer in [None, Some("invalid".to_owned())] {
			let (tx, rx) = mpsc::channel();
			let worker = thread::spawn(move || {
				let stream = format!("{SUDO}Sorry, try again.\n{SUDO}");
				errors(stream.as_bytes(), Vec::new(), &tx)
			});
			let Event::Confirm(prompt) = rx.recv().unwrap() else {
				panic!()
			};
			let expected = if answer.is_some() {
				"Incorrect sudo password"
			} else {
				""
			};
			prompt.reply.send(answer).unwrap();
			assert!(rx.iter().all(|e| !matches!(e, Event::Confirm(_))));
			assert_eq!(worker.join().unwrap().unwrap_err(), expected);
		}
	}
	#[test]
	fn progress_is_separate_from_errors() {
		let (tx, rx) = mpsc::channel();
		let stderr = b"PVPN_STATUS:Connected\r\nError: failed\nPVPN_STATUS:Stopping WireGuard\n";
		assert_eq!(errors(&stderr[..], Vec::new(), &tx).unwrap(), "failed");
		for expected in ["Connected", "Stopping WireGuard"] {
			assert!(matches!(rx.try_recv(), Ok(Event::Status(s)) if s == expected));
		}
	}
	#[test]
	fn export_never_overwrites() {
		let file = env::temp_dir().join(format!("profile-test-{}.conf", std::process::id()));
		save_profile(&file, "first").unwrap();
		assert!(save_profile(&file, "second").is_err());
		assert_eq!(fs::read_to_string(&file).unwrap(), "first");
		fs::remove_file(file).unwrap();
	}
	#[test]
	fn protocol() {
		let key = STANDARD.encode([1; 32]);
		let row = format!("Phone 3 {key}\n");
		let profile = "[Interface]\nPrivateKey = example\n[Peer]\nPublicKey = example\n";
		let frames = format!(
			"banner\nPVPN_LIST:{}\nPVPN_ERROR:duplicate\nPVPN_PROFILE:{}\nPVPN_LIST:\n",
			STANDARD.encode(&row),
			STANDARD.encode(profile)
		);
		let (tx, rx) = mpsc::channel();
		assert!(!responses(frames.as_bytes(), &tx).unwrap());
		let Event::Devices(mut peers) = rx.recv().unwrap() else {
			panic!()
		};
		let phone = peers[0].clone();
		assert_eq!(
			Request::Rename(phone.clone(), "Work".into())
				.line()
				.unwrap(),
			format!("rename Phone {key} Work")
		);
		assert!(Request::Rename(phone.clone(), "foo\nlist".into())
			.line()
			.is_err());
		assert_eq!(
			Request::MoveBefore(phone, None).line().unwrap(),
			format!("move Phone {key} end")
		);
		assert_eq!(
			Request::Remove(peers.pop().unwrap()).line().unwrap(),
			format!("remove Phone {key}")
		);
		assert!(matches!(rx.recv().unwrap(), Event::Rejected(_)));
		assert!(matches!(rx.recv().unwrap(), Event::Profile(s) if s == profile));
		assert!(matches!(rx.recv().unwrap(), Event::Devices(d) if d.is_empty()));
		assert!(devices(&row.repeat(2)).is_err());
		assert!(devices(&format!("Phone 1 {key}")).is_err());
		assert!(devices("Phone 2 bad").is_err());
		assert!(responses(&b"PVPN_LIST:??\n"[..], &tx).is_err());
	}
	#[test]
	fn parameters() {
		for (host, ok) in [
			("vpn.test", true),
			("192.0.2.1", true),
			("-o", false),
			("1.2.3.999", false),
			("x;id", false),
		] {
			assert_eq!(
				Settings::parse(
					[host, "root", "22", "51820"].map(String::from),
					Mode::Install
				)
				.is_ok(),
				ok
			);
		}
		for name in [
			"",
			"hi\nlist",
			"../x",
			"-foo",
			"a;id",
			"AUX",
			"com1",
			"1234567890123456",
		] {
			assert!(Request::Add(name.into()).line().is_err());
		}
		assert!(valid_name("My_PC-2"));
		let cfg = Settings::parse(
			["vpn.test", "ubuntu", "22", ""].map(String::from),
			Mode::Devices,
		)
		.unwrap();
		assert!(
			cfg.remote().len() < 30_000,
			"Leave room for Windows command line arguments"
		);
	}
}
