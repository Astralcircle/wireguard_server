//! OpenSSH launches this executable as a headless helper. The installer owns
//! the only window and services one local pipe for the lifetime of each SSH run.
use std::{
    env,
    fs::{File, OpenOptions},
    io::{self, Read, Write},
    os::windows::io::{AsRawHandle, FromRawHandle, RawHandle},
    ptr,
};

#[link(name = "bcrypt")]
extern "system" {
    fn BCryptGenRandom(alg: usize, data: *mut u8, len: u32, flags: u32) -> i32;
}

#[link(name = "kernel32")]
extern "system" {
    fn CreateNamedPipeW(
        name: *const u16,
        access: u32,
        mode: u32,
        count: u32,
        output: u32,
        input: u32,
        timeout: u32,
        security: usize,
    ) -> RawHandle;
    fn ConnectNamedPipe(pipe: RawHandle, overlapped: usize) -> i32;
    fn SetNamedPipeHandleState(
        pipe: RawHandle,
        mode: *const u32,
        count: usize,
        timeout: usize,
    ) -> i32;
    fn DisconnectNamedPipe(pipe: RawHandle) -> i32;
    fn FlushFileBuffers(pipe: RawHandle) -> i32;
}

fn send(file: &mut File, data: &[u8]) -> io::Result<()> {
    let len = u16::try_from(data.len()).map_err(|_| io::ErrorKind::InvalidInput)?;
    file.write_all(&len.to_le_bytes())?;
    file.write_all(data)
}

fn receive(file: &mut File) -> io::Result<Vec<u8>> {
    let mut len = [0; 2];
    file.read_exact(&mut len)?;
    let mut data = vec![0; u16::from_le_bytes(len) as usize];
    file.read_exact(&mut data)?;
    Ok(data)
}

pub fn relay(endpoint: &str) -> io::Result<()> {
    let (path, token) = endpoint
        .split_once('|')
        .ok_or(io::ErrorKind::InvalidInput)?;
    if !path.starts_with(r"\\.\pipe\wgserver-") {
        return Err(io::ErrorKind::InvalidInput.into());
    }
    let mut file = OpenOptions::new().read(true).write(true).open(path)?;
    let question = env::args().nth(1).unwrap_or_else(|| "SSH password".into());
    let confirm =
        question.contains("yes/no") || env::var("SSH_ASKPASS_PROMPT").as_deref() == Ok("confirm");
    send(&mut file, token.as_bytes())?;
    file.write_all(&[confirm as u8])?;
    send(&mut file, question.as_bytes())?;
    let reply = receive(&mut file)?;
    io::stdout().write_all(&reply)?;
    io::stdout().write_all(b"\n")
}

pub struct Pipe {
    file: File,
    pub endpoint: String,
}

impl Pipe {
    pub fn new() -> io::Result<Self> {
        let mut random = [0u8; 32];
        if unsafe { BCryptGenRandom(0, random.as_mut_ptr(), 32, 2) } != 0 {
            return Err(io::Error::other("Could not initialize SSH authentication"));
        }
        let hex: String = random.iter().map(|b| format!("{b:02x}")).collect();
        let path = format!(r"\\.\pipe\wgserver-{}", &hex[..32]);
        // Duplex, first instance only, nonblocking accept, reject remote clients.
        let handle = unsafe {
            CreateNamedPipeW(
                crate::wide(&path).as_ptr(),
                0x80003,
                9,
                1,
                65536,
                65536,
                0,
                0,
            )
        };
        if handle == ptr::with_exposed_provenance_mut(usize::MAX) {
            return Err(io::Error::last_os_error());
        }
        Ok(Self {
            file: unsafe { File::from_raw_handle(handle) },
            endpoint: format!("{path}|{}", &hex[32..]),
        })
    }

    pub fn request(&mut self) -> io::Result<Option<(String, bool)>> {
        let h = self.file.as_raw_handle();
        if unsafe { ConnectNamedPipe(h, 0) } != 0 {
            return Ok(None);
        } else {
            let err = io::Error::last_os_error();
            match err.raw_os_error() {
                Some(536) => return Ok(None), // ERROR_PIPE_LISTENING
                Some(535) => (),              // ERROR_PIPE_CONNECTED
                _ => return Err(err),
            }
        }
        if unsafe { SetNamedPipeHandleState(h, &0, 0, 0) } == 0 {
            return Err(io::Error::last_os_error());
        }
        let token = receive(&mut self.file)?;
        if token != self.endpoint.split_once('|').unwrap().1.as_bytes() {
            return Err(io::ErrorKind::PermissionDenied.into());
        }
        let mut confirm = [0];
        self.file.read_exact(&mut confirm)?;
        let text = String::from_utf8_lossy(&receive(&mut self.file)?).into_owned();
        Ok(Some((text, confirm[0] != 0)))
    }

    pub fn reply(&mut self, value: &str) -> io::Result<()> {
        send(&mut self.file, value.as_bytes())?;
        let h = self.file.as_raw_handle();
        unsafe {
            if FlushFileBuffers(h) == 0
                || DisconnectNamedPipe(h) == 0
                || SetNamedPipeHandleState(h, &1, 0, 0) == 0
            {
                return Err(io::Error::last_os_error());
            }
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn consecutive_prompts() {
        let mut pipe = Pipe::new().unwrap();
        for confirm in [true, false] {
            assert!(pipe.request().unwrap().is_none());
            let endpoint = pipe.endpoint.clone();
            let client = std::thread::spawn(move || {
                let (path, token) = endpoint.split_once('|').unwrap();
                let mut file = OpenOptions::new()
                    .read(true)
                    .write(true)
                    .open(path)
                    .unwrap();
                send(&mut file, token.as_bytes()).unwrap();
                file.write_all(&[confirm as u8]).unwrap();
                send(&mut file, b"question").unwrap();
                receive(&mut file).unwrap()
            });
            let start = std::time::Instant::now();
            let request = loop {
                if let Some(request) = pipe.request().unwrap() {
                    break request;
                }
                assert!(start.elapsed().as_secs() < 3);
                std::thread::yield_now();
            };
            assert_eq!(request, ("question".into(), confirm));
            pipe.reply("answer").unwrap();
            assert_eq!(client.join().unwrap(), b"answer");
        }
    }
}
