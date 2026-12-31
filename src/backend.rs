use crate::{confirm, wide};
use std::{
    env, fs,
    io::{Read, Write},
    os::windows::process::CommandExt,
    path::{Path, PathBuf},
    process::{Command, Stdio},
    ptr,
    sync::mpsc::{self, Sender},
    thread,
};

type Result<T> = std::result::Result<T, String>;
const SCRIPT: &str = include_str!("../install.sh");
const HIDDEN: u32 = 0x08000000;
const SUDO: &str = "PVPN_SUDO_PASSWORD:";

#[link(name = "crypt32")]
extern "system" {
    fn CryptStringToBinaryA(
        s: *const u8,
        n: u32,
        flags: u32,
        out: *mut u8,
        len: *mut u32,
        skip: *mut u32,
        used: *mut u32,
    ) -> i32;
    fn CryptBinaryToStringA(
        data: *const u8,
        n: u32,
        flags: u32,
        out: *mut u8,
        len: *mut u32,
    ) -> i32;
    fn CryptHashCertificate2(
        alg: *const u16,
        flags: u32,
        reserved: usize,
        data: *const u8,
        n: u32,
        out: *mut u8,
        len: *mut u32,
    ) -> i32;
}

fn decode(s: &[u8]) -> Result<Vec<u8>> {
    let mut n = s.len() as u32;
    let mut buf = vec![0; s.len()];
    if s.is_empty()
        || unsafe {
            CryptStringToBinaryA(
                s.as_ptr(),
                n,
                1,
                buf.as_mut_ptr(),
                &mut n,
                ptr::null_mut(),
                ptr::null_mut(),
            )
        } == 0
    {
        return Err("Invalid response from the server".into());
    }
    buf.truncate(n as usize);
    Ok(buf)
}

fn encode(data: &[u8]) -> String {
    let mut buf = vec![0; data.len() * 2 + 8];
    let mut n = buf.len() as u32;
    assert_ne!(
        unsafe {
            CryptBinaryToStringA(
                data.as_ptr(),
                data.len() as u32,
                0x40000001,
                buf.as_mut_ptr(),
                &mut n,
            )
        },
        0
    );
    buf.truncate(n as usize);
    String::from_utf8(buf).unwrap()
}

fn legacy_name(key: &str) -> Result<String> {
    let raw = decode(key.as_bytes())?;
    let mut digest = [0; 32];
    let mut n = 32;
    if raw.len() != 32
        || unsafe {
            CryptHashCertificate2(
                wide("SHA256").as_ptr(),
                0,
                0,
                raw.as_ptr(),
                32,
                digest.as_mut_ptr(),
                &mut n,
            )
        } == 0
    {
        return Err("Invalid WireGuard public key".into());
    }
    Ok(format!(
        "VPN-{}",
        digest[..5]
            .iter()
            .map(|b| format!("{b:02X}"))
            .collect::<String>()
    ))
}

pub fn system() -> PathBuf {
    PathBuf::from(env::var_os("SystemRoot").unwrap_or_else(|| "C:\\Windows".into()))
}

pub struct Settings {
    pub host: String,
    pub user: String,
    pub ssh: u16,
    pub udp: u16,
    pub remove: bool,
}

impl Settings {
    pub fn parse(fields: [String; 4], remove: bool) -> Result<Self> {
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
            udp: if remove { 51820 } else { port(udp)? },
            remove,
        })
    }
}

pub struct Confirmation {
    pub title: &'static str,
    pub text: String,
    pub action: &'static str,
    pub reply: Sender<bool>,
}

pub enum Event {
    Status(String),
    Confirm(Confirmation),
    Done(Result<Option<PathBuf>>),
}

fn ask(tx: &Sender<Event>, title: &'static str, text: String, action: &'static str) -> bool {
    let (reply, answer) = mpsc::channel();
    tx.send(Event::Confirm(Confirmation {
        title,
        text,
        action,
        reply,
    }))
    .is_ok()
        && answer.recv().unwrap_or(false)
}

// Read sudo's prompt separately. Passwords never appear in arguments or log output.
fn errors(
    stderr: impl Read,
    mut input: impl Write,
    exe: PathBuf,
    parent: &str,
    tx: &Sender<Event>,
) -> String {
    let mut line = Vec::new();
    let mut last = String::new();
    for c in std::io::BufReader::new(stderr)
        .bytes()
        .map_while(|r| r.ok())
    {
        line.push(c);
        if line.ends_with(SUDO.as_bytes()) {
            let Ok(reply) = Command::new(&exe)
                .env("PVPN_PROMPT", "1")
                .env("PVPN_PARENT", parent)
                .arg("Enter your sudo password")
                .output()
            else {
                break;
            };
            if !reply.status.success() || input.write_all(&reply.stdout).is_err() {
                break;
            }
            line.clear();
        } else if c == b'\n' {
            let text = String::from_utf8_lossy(&line);
            if let Some(message) = text.trim().strip_prefix("PVPN_STATUS:") {
                let _ = tx.send(Event::Status(message.chars().take(100).collect()));
            } else if !text.trim().is_empty() && !text.starts_with("Warning: Permanently added") {
                last = text.trim().chars().take(240).collect();
            }
            line.clear();
        }
    }
    last
}

fn response(out: &[u8]) -> Result<String> {
    let start = out
        .iter()
        .position(|&b| b == 30)
        .ok_or("No profile received")?
        + 1;
    let data = &out[start..];
    let end = data
        .iter()
        .position(|&b| b == 31)
        .ok_or("Incomplete server response")?;
    String::from_utf8(decode(&data[..end])?).map_err(|_| "Invalid profile encoding".into())
}

pub fn install(cfg: Settings, tx: &Sender<Event>, hwnd: isize) -> Result<Option<PathBuf>> {
    if cfg.remove {
        let text = format!(
            "Remove the VPN and its keys from {}?\nThis restores the original IPv4 forwarding setting",
            cfg.host
        );
        if !ask(tx, "Uninstall VPN?", text, "Uninstall") {
            return Err(String::new());
        }
    }
    let parent = format!("{hwnd}:{}", std::process::id());
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let file = exe.with_file_name("VPN.conf");
    let ssh = system().join(r"System32\OpenSSH\ssh.exe");
    if !ssh.is_file() {
        if confirm("Install the Windows OpenSSH Client optional feature?") {
            crate::install_ssh();
        }
        if !ssh.is_file() {
            return Err("Install OpenSSH Client in Windows Optional Features, then retry".into());
        }
    }
    let action = if cfg.remove { "uninstall" } else { "export" };
    let sudo = if cfg.user == "root" {
        String::new()
    } else {
        format!("sudo -S -p '{SUDO}' ")
    };
    let data = encode(SCRIPT.replace("\r\n", "\n").as_bytes());
    let _ = tx.send(Event::Status(format!(
        "Connecting to {} over SSH",
        cfg.host
    )));
    let remote=format!("echo 'PVPN_STATUS:Connected - preparing server' >&2; umask 077; f=$(mktemp) || exit 1; trap 'rm -f $f' EXIT; echo {data} | base64 -d >$f && {sudo}bash $f {} {} {action}",cfg.host,cfg.udp);
    let mut child = Command::new(ssh)
        .creation_flags(HIDDEN)
        .args([
            "-T",
            "-o",
            "ConnectTimeout=20",
            "-o",
            "ServerAliveInterval=20",
            "-p",
            &cfg.ssh.to_string(),
        ])
        .arg(format!("{}@{}", cfg.user, cfg.host))
        .arg(remote)
        .env("SSH_ASKPASS", &exe)
        .env("SSH_ASKPASS_REQUIRE", "force")
        .env("PVPN_PROMPT", "1")
        .env("PVPN_PARENT", &parent)
        .env("DISPLAY", "localhost:0")
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .stdout(Stdio::piped())
        .spawn()
        .map_err(|e| e.to_string())?;
    let stderr = child.stderr.take().unwrap();
    let input = child.stdin.take().unwrap();
    let progress = tx.clone();
    let err = thread::spawn(move || errors(stderr, input, exe, &parent, &progress));
    let mut output = Vec::new();
    child
        .stdout
        .take()
        .unwrap()
        .read_to_end(&mut output)
        .map_err(|e| e.to_string())?;
    let status = child.wait().map_err(|e| e.to_string())?;
    let msg = err.join().unwrap_or_default();
    if !status.success() {
        return Err(if msg.is_empty() {
            "SSH setup failed - check your login and sudo access".into()
        } else {
            msg
        });
    }
    let text = response(&output)?;
    let public = if cfg.remove {
        text.trim()
    } else {
        server_key(&text)?
    };
    let id = legacy_name(public)?;
    if cfg.remove {
        let legacy = env::var_os("LOCALAPPDATA").map(|dir| {
            PathBuf::from(dir)
                .join("PersonalVPN")
                .join(format!("{id}.conf"))
        });
        let matches = |path: &PathBuf| {
            fs::read_to_string(path).is_ok_and(|s| server_key(&s).ok() == Some(public))
        };
        let files: Vec<_> = std::iter::once(file)
            .chain(legacy)
            .filter(matches)
            .collect();
        if !files.is_empty()
            && ask(
                tx,
                "VPN removed",
                "Delete the matching VPN configuration files from this PC?".into(),
                "Delete files",
            )
        {
            for path in files.into_iter().filter(matches) {
                fs::remove_file(path)
                    .map_err(|e| format!("VPN removed - cannot delete profile: {e}"))?;
            }
        }
        return Ok(None);
    }
    let _ = tx.send(Event::Status("Saving your private profile".into()));
    save_profile(&file, &text)?;
    Ok(Some(file))
}

fn server_key(text: &str) -> Result<&str> {
    text.lines()
        .find_map(|l| l.strip_prefix("PublicKey = "))
        .ok_or_else(|| "Missing server key".into())
}

fn save_profile(file: &Path, text: &str) -> Result<()> {
    match fs::File::create_new(file) {
        Ok(mut f) => f.write_all(text.as_bytes()).map_err(|e| e.to_string()),
        Err(_) if fs::read_to_string(file).is_ok_and(|s| s == text) => Ok(()),
        Err(e) if e.kind() == std::io::ErrorKind::AlreadyExists => {
            Err("Move the existing VPN.conf and retry".into())
        }
        Err(e) => Err(format!("Cannot save VPN.conf: {e}")),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn progress_is_separate_from_errors() {
        let (tx, rx) = mpsc::channel();
        let stderr = b"PVPN_STATUS:Connected\r\nError: failed\nPVPN_STATUS:Stopping WireGuard\n";
        assert_eq!(
            errors(&stderr[..], Vec::new(), PathBuf::new(), "", &tx),
            "Error: failed"
        );
        for expected in ["Connected", "Stopping WireGuard"] {
            assert!(matches!(rx.try_recv(), Ok(Event::Status(s)) if s == expected));
        }
    }

    #[test]
    fn profile_does_not_replace_another_server() {
        let dir = env::temp_dir().join(format!("profile-test-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("VPN.conf");
        save_profile(&file, "first").unwrap();
        save_profile(&file, "first").unwrap();
        assert!(save_profile(&file, "second").is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "first");
        fs::remove_file(file).unwrap();
        fs::remove_dir(dir).unwrap();
    }
    #[test]
    fn transport() {
        let data = encode(SCRIPT.as_bytes());
        assert_eq!(
            response(format!("log\x1e{data}\x1f\n").as_bytes()).unwrap(),
            SCRIPT
        );
        assert!(response(b"no frame").is_err());
        assert_eq!(legacy_name(&encode(&[0; 32])).unwrap(), "VPN-66687AADF8");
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
                Settings::parse([host, "root", "22", "51820"].map(String::from), false).is_ok(),
                ok
            );
        }
    }
}
