//! Native Windows frame, consent dialogs and optional OpenSSH installation.
use crate::{backend, TITLE};
use raw_window_handle::{HasWindowHandle, RawWindowHandle};
use windows_sys::Win32::{
	Foundation::HWND,
	Graphics::Gdi::{InvalidateRect, ValidateRect},
	UI::{
		Shell::{DefSubclassProc, RemoveWindowSubclass, SetWindowSubclass},
		WindowsAndMessaging::{
			DefWindowProcW, SWP_FRAMECHANGED, SWP_NOMOVE, SWP_NOSIZE, WINDOWPOS, WM_DPICHANGED,
			WM_EXITSIZEMOVE, WM_MOVING, WM_NCDESTROY, WM_PAINT, WM_SIZE, WM_SIZING,
			WM_WINDOWPOSCHANGED,
		},
	},
};

unsafe extern "system" fn frame_proc(
	hwnd: HWND,
	msg: u32,
	wparam: usize,
	lparam: isize,
	id: usize,
	moving: usize,
) -> isize {
	match msg {
		// WM_ENTERSIZEMOVE also starts resizes. Wait for an actual move.
		WM_MOVING if moving == 0 => {
			SetWindowSubclass(hwnd, Some(frame_proc), id, 1);
		}
		WM_PAINT if moving != 0 => {
			// The compositor retains the client image during a title-bar drag.
			// Consume paint requests without submitting another OpenGL frame.
			ValidateRect(hwnd, std::ptr::null());
			return 0;
		}
		WM_EXITSIZEMOVE | WM_SIZE | WM_SIZING | WM_DPICHANGED if moving != 0 => {
			SetWindowSubclass(hwnd, Some(frame_proc), id, 0);
			InvalidateRect(hwnd, std::ptr::null(), 0);
		}
		WM_WINDOWPOSCHANGED if lparam != 0 => {
			// Windows supplies a WINDOWPOS for the duration of this message.
			let flags = (*(lparam as *const WINDOWPOS)).flags;
			if flags & (SWP_NOMOVE | SWP_NOSIZE | SWP_FRAMECHANGED) == SWP_NOSIZE {
				// Skip winit's redraw on position-only changes.
				return DefWindowProcW(hwnd, msg, wparam, lparam);
			}
		}
		WM_NCDESTROY => {
			RemoveWindowSubclass(hwnd, Some(frame_proc), id);
		}
		_ => {}
	}
	DefSubclassProc(hwnd, msg, wparam, lparam)
}

#[link(name = "dwmapi", kind = "raw-dylib")]
extern "system" {
	fn DwmSetWindowAttribute(hwnd: isize, attribute: u32, value: *const u32, size: u32) -> i32;
}
pub fn style_frame(window: &impl HasWindowHandle) {
	let Ok(handle) = window.window_handle() else {
		return;
	};
	let RawWindowHandle::Win32(win) = handle.as_raw() else {
		return;
	};
	unsafe {
		SetWindowSubclass(win.hwnd.get() as HWND, Some(frame_proc), 1, 0);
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

// Set the ACL at creation, before writing any private key material. On NTFS
// this prevents a shared folder's inherited permissions from exposing a profile.
pub fn create_profile(path: &std::path::Path) -> std::io::Result<std::fs::File> {
	use std::os::windows::{ffi::OsStrExt, io::FromRawHandle};
	use std::ptr::null_mut;
	use windows_sys::Win32::{
		Foundation::{LocalFree, GENERIC_WRITE, INVALID_HANDLE_VALUE},
		Security::{
			Authorization::{
				ConvertStringSecurityDescriptorToSecurityDescriptorW, SDDL_REVISION_1,
			},
			SECURITY_ATTRIBUTES,
		},
		Storage::FileSystem::{CreateFileW, CREATE_NEW, FILE_ATTRIBUTE_NORMAL},
	};
	let path: Vec<u16> = path.as_os_str().encode_wide().chain([0]).collect();
	let mut security = SECURITY_ATTRIBUTES {
		nLength: std::mem::size_of::<SECURITY_ATTRIBUTES>() as u32,
		lpSecurityDescriptor: null_mut(),
		bInheritHandle: 0,
	};
	unsafe {
		if ConvertStringSecurityDescriptorToSecurityDescriptorW(
			wide("D:P(A;;FA;;;OW)(A;;FA;;;SY)").as_ptr(),
			SDDL_REVISION_1,
			&mut security.lpSecurityDescriptor,
			null_mut(),
		) == 0
		{
			return Err(std::io::Error::last_os_error());
		}
		let handle = CreateFileW(
			path.as_ptr(),
			GENERIC_WRITE,
			0,
			&security,
			CREATE_NEW,
			FILE_ATTRIBUTE_NORMAL,
			null_mut(),
		);
		let result = if handle == INVALID_HANDLE_VALUE {
			Err(std::io::Error::last_os_error())
		} else {
			Ok(std::fs::File::from_raw_handle(handle))
		};
		LocalFree(security.lpSecurityDescriptor);
		result
	}
}

pub fn save_dialog(name: &str) -> Result<Option<std::path::PathBuf>, String> {
	use std::{ffi::OsString, os::windows::ffi::OsStringExt, path::PathBuf};
	use windows_sys::Win32::UI::{Controls::Dialogs::*, Input::KeyboardAndMouse::GetActiveWindow};

	let mut file = wide(&format!("{name}.conf"));
	file.resize(32768, 0);
	let filter = wide("WireGuard profile (*.conf)\0*.conf\0");
	let title = wide("Save private profile - choose a new filename");
	let extension = wide("conf");
	let mut dialog = OPENFILENAMEW {
		lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
		hwndOwner: unsafe { GetActiveWindow() },
		lpstrFilter: filter.as_ptr(),
		lpstrTitle: title.as_ptr(),
		lpstrDefExt: extension.as_ptr(),
		lpstrFile: file.as_mut_ptr(),
		nMaxFile: file.len() as u32,
		Flags: OFN_EXPLORER
			| OFN_HIDEREADONLY
			| OFN_PATHMUSTEXIST
			| OFN_NOCHANGEDIR
			| OFN_DONTADDTORECENT,
		..unsafe { std::mem::zeroed() }
	};
	if unsafe { GetSaveFileNameW(&mut dialog) } == 0 {
		return match unsafe { CommDlgExtendedError() } {
			0 => Ok(None),
			code => Err(format!("Cannot open Save As dialog ({code})")),
		};
	}
	let len = file.iter().position(|&c| c == 0).unwrap_or(file.len());
	let path = PathBuf::from(OsString::from_wide(&file[..len]));
	if !path
		.extension()
		.is_some_and(|ext| ext.eq_ignore_ascii_case("conf"))
	{
		return Err("Use a .conf file extension".into());
	}
	Ok(Some(path))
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
}
#[link(name = "kernel32")]
extern "system" {
	fn WaitForSingleObject(handle: usize, time: u32) -> u32;
	fn CloseHandle(handle: usize) -> i32;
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
