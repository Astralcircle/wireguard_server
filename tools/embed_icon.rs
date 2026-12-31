//! Embed all resolutions from an ICO in the packaged Windows executable.
use std::{env, io};

#[link(name = "kernel32")]
extern "system" {
    fn BeginUpdateResourceW(path: *const u16, clear: i32) -> usize;
    fn UpdateResourceW(
        update: usize,
        kind: usize,
        id: usize,
        lang: u16,
        bytes: *const u8,
        len: u32,
    ) -> i32;
    fn EndUpdateResourceW(update: usize, discard: i32) -> i32;
}

fn main() -> io::Result<()> {
    let path: Vec<_> = env::args()
        .nth(1)
        .expect("path to EXE")
        .encode_utf16()
        .chain([0])
        .collect();
    let icon = include_bytes!("../src/tower.ico");
    let count = u16::from_le_bytes([icon[4], icon[5]]);
    let mut group = icon[..6].to_vec();
    let handle = unsafe { BeginUpdateResourceW(path.as_ptr(), 0) };
    if handle == 0 {
        return Err(io::Error::last_os_error());
    }
    let add = |kind, id, data: &[u8]| {
        if unsafe { UpdateResourceW(handle, kind, id, 0, data.as_ptr(), data.len() as u32) } == 0 {
            let err = io::Error::last_os_error();
            unsafe {
                EndUpdateResourceW(handle, 1);
            }
            return Err(err);
        }
        Ok(())
    };
    for (id, entry) in (1..=count).zip(icon[6..].chunks_exact(16)) {
        let length = u32::from_le_bytes(entry[8..12].try_into().unwrap()) as usize;
        let start = u32::from_le_bytes(entry[12..16].try_into().unwrap()) as usize;
        add(3, id.into(), &icon[start..start + length])?;
        group.extend_from_slice(&entry[..12]);
        group.extend_from_slice(&id.to_le_bytes());
    }
    add(14, 1, &group)?;
    if unsafe { EndUpdateResourceW(handle, 0) } == 0 {
        return Err(io::Error::last_os_error());
    }
    Ok(())
}
