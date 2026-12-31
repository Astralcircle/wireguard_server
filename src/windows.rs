//! Native Windows consent dialogs and optional OpenSSH installation.
use crate::{backend, TITLE};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};

// Appearance only: Windows owns the non-client area, hit testing and system menu.
#[link(name = "dwmapi", kind = "raw-dylib")]
extern "system" {
    fn DwmSetWindowAttribute(hwnd: isize, attribute: u32, value: *const u32, size: u32) -> i32;
}
pub fn window_id(window: &impl HasWindowHandle) -> Option<isize> {
    let handle = window.window_handle().ok()?;
    match handle.as_raw() {
        RawWindowHandle::Win32(win) => Some(win.hwnd.get()),
        _ => None,
    }
}
pub fn style_frame(window: &impl HasWindowHandle) {
    let Ok(handle) = window.window_handle() else {
        return;
    };
    let RawWindowHandle::Win32(win) = handle.as_raw() else {
        return;
    };
    unsafe {
        let set = |attribute, value| DwmSetWindowAttribute(win.hwnd.get(), attribute, &value, 4);
        if set(20, 1) < 0 {
            set(19, 1);
        } // dark title bar, including older Windows 10
        set(33, 1); // DWMWCP_DONOTROUND
        set(34, 0x444444); // system border color, Windows 11+
        set(35, 0x0a0a0a); // caption color, Windows 11+
    }
}

pub fn wide(s: &str) -> Vec<u16> {
    s.encode_utf16().chain([0]).collect()
}
#[repr(C)]
#[derive(Default)]
struct Execute {
    size: u32,
    mask: u32,
    hwnd: usize,
    verb: *const u16,
    file: *const u16,
    args: *const u16,
    dir: *const u16,
    show: i32,
    inst: usize,
    list: usize,
    class: *const u16,
    key: usize,
    hot: u32,
    icon: usize,
    process: usize,
}
#[link(name = "shell32")]
extern "system" {
    fn ShellExecuteExW(exec: *mut Execute) -> i32;
}
#[link(name = "user32")]
extern "system" {
    fn MessageBoxW(hwnd: usize, text: *const u16, title: *const u16, style: u32) -> i32;
    fn GetWindowThreadProcessId(hwnd: isize, pid: *mut u32) -> u32;
    fn ShowWindowAsync(hwnd: isize, cmd: i32) -> i32;
}

// SSH starts a separate askpass process. Only hide the originating instance.
pub struct HiddenWindow(isize, u32);
impl HiddenWindow {
    pub fn parent() -> Option<Self> {
        let value = std::env::var("PVPN_PARENT").ok()?;
        let (hwnd, pid) = value.split_once(':')?;
        let parent = Self(hwnd.parse().ok()?, pid.parse().ok()?);
        parent.show(0); // SW_HIDE
        Some(parent)
    }
    fn show(&self, cmd: i32) {
        let mut pid = 0;
        unsafe {
            if GetWindowThreadProcessId(self.0, &mut pid) != 0 && pid == self.1 {
                ShowWindowAsync(self.0, cmd);
            }
        }
    }
}
impl Drop for HiddenWindow {
    fn drop(&mut self) {
        self.show(5); // SW_SHOW preserves maximized state
    }
}
#[link(name = "kernel32")]
extern "system" {
    fn WaitForSingleObject(handle: usize, time: u32) -> u32;
    fn CloseHandle(handle: usize) -> i32;
}
pub fn confirm(s: &str) -> bool {
    unsafe { MessageBoxW(0, wide(s).as_ptr(), wide(TITLE).as_ptr(), 0x50124) == 6 }
}
pub fn notice(s: &str) {
    unsafe {
        MessageBoxW(0, wide(s).as_ptr(), wide(TITLE).as_ptr(), 0x50040);
    }
}
pub fn install_ssh() {
    let exe = wide(
        &backend::system()
            .join(r"System32\WindowsPowerShell\v1.0\powershell.exe")
            .to_string_lossy(),
    );
    let args =
        wide("-NoProfile -Command Add-WindowsCapability -Online -Name OpenSSH.Client~~~~0.0.1.0");
    let verb = wide("runas");
    let mut e = Execute {
        size: std::mem::size_of::<Execute>() as u32,
        mask: 0x40,
        verb: verb.as_ptr(),
        file: exe.as_ptr(),
        args: args.as_ptr(),
        ..Default::default()
    };
    unsafe {
        if ShellExecuteExW(&mut e) != 0 && e.process != 0 {
            WaitForSingleObject(e.process, u32::MAX);
            CloseHandle(e.process);
        }
    }
}
