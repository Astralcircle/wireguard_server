use crate::{askpass::Pipe, wide};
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
    pub secret: Option<String>,
    pub reply: Sender<Option<String>>,
}

pub enum Event {
    Status(String),
    Confirm(Confirmation),
    Done(Result<Option<PathBuf>>),
}

fn ask(tx: &Sender<Event>, title: &'static str, text: String, action: &'static str) -> bool {
    dialog(tx, title, text, action, false).is_some()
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

// Read sudo's prompt separately. Passwords never appear in arguments or log output.
fn errors(
    stderr: impl Read,
    mut input: impl Write,
    tx: &Sender<Event>,
    profile: Option<&Path>,
) -> Result<(String, Option<String>)> {
    let mut line = Vec::new();
    let mut last = String::new();
    let mut previous = None;
    let mut sudo_attempted = false;
    for c in std::io::BufReader::new(stderr)
        .bytes()
        .map_while(|r| r.ok())
    {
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
            } else if let Some(key) = text.trim().strip_prefix("PVPN_PROFILE:") {
                let file = profile.ok_or("Unexpected profile request")?;
                if !key.is_empty() {
                    legacy_name(key)?;
                    previous = Some(key.to_owned());
                }
                check_destination(file, previous.as_deref())?;
                if previous.is_some() {
                    let warning = "Reinstalling replaces the server and client keys\nThe old profile will stop working";
                    if !ask(tx, "Regenerate VPN?", warning.into(), "Regenerate") {
                        return Err(String::new());
                    }
                }
                writeln!(input, "proceed").map_err(|e| e.to_string())?;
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
    Ok((last, previous))
}

fn ssh_session(
    child: &mut std::process::Child,
    pipe: &mut Pipe,
    tx: &Sender<Event>,
    abort: &mpsc::Receiver<String>,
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
                dialog(
                    tx,
                    "Verify SSH host key",
                    format!(
                        "{question}\n\nVerify the fingerprint with your provider before continuing"
                    ),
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
        } else {
            thread::sleep(std::time::Duration::from_millis(30));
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
        "SSH setup failed, check your login and sudo access".into()
    } else {
        message
    }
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

pub fn install(cfg: Settings, tx: &Sender<Event>) -> Result<Option<PathBuf>> {
    if cfg.remove {
        let text = format!(
            "Remove the VPN and its keys from {}?\nThis restores the original IPv4 forwarding setting",
            cfg.host
        );
        if !ask(tx, "Uninstall VPN?", text, "Uninstall") {
            return Err(String::new());
        }
    }
    let exe = env::current_exe().map_err(|e| e.to_string())?;
    let file = exe.with_file_name("VPN.conf");
    let ssh = system().join(r"System32\OpenSSH\ssh.exe");
    if !ssh.is_file() {
        if !ask(
            tx,
            "Install OpenSSH Client?",
            "Windows needs the OpenSSH Client optional feature to connect to your server".into(),
            "Install",
        ) {
            return Err(String::new());
        }
        let _ = tx.send(Event::Status("Installing OpenSSH Client".into()));
        crate::install_ssh();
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
    let remote=format!("echo 'PVPN_STATUS:Connected, preparing server' >&2; umask 077; f=$(mktemp) || exit 1; trap 'rm -f $f' EXIT; echo {data} | base64 -d >$f && {sudo}bash $f {} {} {action}",cfg.host,cfg.udp);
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
        .arg(remote)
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
    let input = child.stdin.take().unwrap();
    let progress = tx.clone();
    let destination = (!cfg.remove).then(|| file.clone());
    let (abort, cancelled) = mpsc::channel();
    let err = thread::spawn(move || {
        let result = errors(stderr, input, &progress, destination.as_deref());
        if let Err(reason) = &result {
            let _ = abort.send(reason.clone());
        }
        result
    });
    let mut stdout = child.stdout.take().unwrap();
    let out = thread::spawn(move || {
        let mut output = Vec::new();
        stdout.read_to_end(&mut output).map_err(|e| e.to_string())?;
        Ok::<_, String>(output)
    });
    let session = ssh_session(&mut child, &mut pipe, tx, &cancelled);
    drop(pipe);
    if session.is_err() {
        let _ = child.kill();
        let _ = child.wait();
    }
    let (success, password_sent) = session?;
    let (msg, previous) = err.join().map_err(|_| "SSH error stream interrupted")??;
    let output = out.join().map_err(|_| "SSH output interrupted")??;
    if !success {
        return Err(ssh_error(msg, password_sent));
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
                    .map_err(|e| format!("VPN removed, cannot delete profile: {e}"))?;
            }
        }
        return Ok(None);
    }
    let _ = tx.send(Event::Status("Saving your private profile".into()));
    save_profile(&file, &text, previous.as_deref())?;
    Ok(Some(file))
}

fn server_key(text: &str) -> Result<&str> {
    text.lines()
        .find_map(|l| l.strip_prefix("PublicKey = "))
        .ok_or_else(|| "Missing server key".into())
}

fn check_destination(file: &Path, previous: Option<&str>) -> Result<()> {
    match fs::read_to_string(file) {
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => Ok(()),
        Ok(contents) if previous.is_some_and(|key| server_key(&contents).ok() == Some(key)) => {
            fs::OpenOptions::new()
                .write(true)
                .open(file)
                .map(|_| ())
                .map_err(|e| format!("Cannot update VPN.conf: {e}"))
        }
        _ => Err("Move the existing VPN.conf and retry".into()),
    }
}

fn save_profile(file: &Path, text: &str, previous: Option<&str>) -> Result<()> {
    let temp = file.with_extension(format!("conf.{}.tmp", std::process::id()));
    let mut output =
        fs::File::create_new(&temp).map_err(|e| format!("Cannot save VPN.conf: {e}"))?;
    let result = (|| {
        output
            .write_all(text.as_bytes())
            .map_err(|e| e.to_string())?;
        drop(output);
        check_destination(file, previous)?;
        fs::rename(&temp, file).map_err(|e| format!("Cannot save VPN.conf: {e}"))
    })();
    if result.is_err() {
        let _ = fs::remove_file(temp);
    }
    result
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
                errors(stream.as_bytes(), Vec::new(), &tx, None)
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
        assert_eq!(
            errors(&stderr[..], Vec::new(), &tx, None).unwrap().0,
            "failed"
        );
        for expected in ["Connected", "Stopping WireGuard"] {
            assert!(matches!(rx.try_recv(), Ok(Event::Status(s)) if s == expected));
        }
    }

    #[test]
    fn rotation_requires_confirmation() {
        let key = encode(&[1; 32]);
        let dir = env::temp_dir().join(format!("rotate-test-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("VPN.conf");
        fs::write(&file, format!("PublicKey = {key}\n")).unwrap();
        for accept in [false, true] {
            let (tx, rx) = mpsc::channel();
            let stream = format!("PVPN_PROFILE:{key}\n");
            let mut input = Vec::new();
            let result = thread::scope(|scope| {
                let worker =
                    scope.spawn(|| errors(stream.as_bytes(), &mut input, &tx, Some(&file)));
                let Event::Confirm(prompt) =
                    rx.recv_timeout(std::time::Duration::from_secs(3)).unwrap()
                else {
                    panic!()
                };
                prompt.reply.send(accept.then(|| "yes".into())).unwrap();
                worker.join().unwrap()
            });
            if accept {
                assert_eq!(input, b"proceed\n");
                assert_eq!(result.unwrap().1.as_ref(), Some(&key));
            } else {
                assert!(input.is_empty());
                assert_eq!(result.unwrap_err(), "");
            }
        }
        fs::remove_file(file).unwrap();
        fs::remove_dir(dir).unwrap();
    }

    #[test]
    fn profile_does_not_replace_another_server() {
        let dir = env::temp_dir().join(format!("profile-test-{}", std::process::id()));
        fs::create_dir(&dir).unwrap();
        let file = dir.join("VPN.conf");
        save_profile(&file, "PublicKey = first", None).unwrap();
        assert!(save_profile(&file, "second", None).is_err());
        assert!(save_profile(&file, "second", Some("other")).is_err());
        assert_eq!(fs::read_to_string(&file).unwrap(), "PublicKey = first");
        save_profile(&file, "PublicKey = second", Some("first")).unwrap();
        assert_eq!(fs::read_to_string(&file).unwrap(), "PublicKey = second");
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
