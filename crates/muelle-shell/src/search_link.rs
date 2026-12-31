//! How the dock and Settings talk to the search window, which runs in its own
//! process (`muelle.exe --search-worker`).

use std::{env, path::PathBuf};

use muelle_config::Hotkey;
use windows::{
    Win32::{
        Foundation::{HWND, LPARAM, WPARAM},
        UI::WindowsAndMessaging::{
            AllowSetForegroundWindow, FindWindowW, GetWindowThreadProcessId, PostMessageW,
            SMTO_ABORTIFHUNG, SendMessageTimeoutW, WM_APP, WM_CLOSE,
        },
    },
    core::{PCWSTR, w},
};

pub const SEARCH_WINDOW_CLASS: PCWSTR = w!("MuelleSearchWindow");

/// The class of Everything's (voidtools) taskbar-notification window, which
/// is also its IPC endpoint; see `muelle_search`'s Everything client.
pub const EVERYTHING_WINDOW_CLASS: PCWSTR = w!("EVERYTHING_TASKBAR_NOTIFICATION");
/// The same window in Everything 1.5 alpha builds.
pub const EVERYTHING_WINDOW_CLASS_15A: PCWSTR = w!("EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)");

/// Whether Everything is running and answering IPC. It is often portable
/// and opened only when wanted, so `false` is an ordinary state.
#[must_use]
pub fn everything_running() -> bool {
    // SAFETY: Read-only window lookup.
    unsafe {
        FindWindowW(EVERYTHING_WINDOW_CLASS, PCWSTR::null()).is_ok()
            || FindWindowW(EVERYTHING_WINDOW_CLASS_15A, PCWSTR::null()).is_ok()
    }
}

/// Where the bundled portable Everything lives: `everything\Everything.exe`
/// beside the Muelle executable. Its settings and database are in
/// `data\everything\`. It runs as the current user with folder indexing
/// only: no service is installed and nothing is elevated.
#[must_use]
pub fn bundled_everything() -> Option<PathBuf> {
    let exe = env::current_exe()
        .ok()?
        .with_file_name("everything")
        .join("Everything.exe");
    exe.is_file().then_some(exe)
}

/// The bundled Everything's version, from its file version resource
/// (`1.4.1.1032` and the like), for the settings page. `None` when there
/// is no bundled copy or it carries no version.
#[must_use]
pub fn everything_version() -> Option<String> {
    use windows::Win32::Storage::FileSystem::{
        GetFileVersionInfoSizeW, GetFileVersionInfoW, VS_FIXEDFILEINFO, VerQueryValueW,
    };
    use windows::core::PCWSTR;
    let path = bundled_everything()?;
    let wide: Vec<u16> = path
        .as_os_str()
        .to_string_lossy()
        .encode_utf16()
        .chain(std::iter::once(0))
        .collect();
    // SAFETY: Read-only version queries on our own bundled file; the buffer
    // outlives the pointer VerQueryValueW hands back into it.
    unsafe {
        let mut handle = 0u32;
        let size = GetFileVersionInfoSizeW(PCWSTR(wide.as_ptr()), Some(&raw mut handle));
        if size == 0 {
            return None;
        }
        let mut buffer = vec![0u8; size as usize];
        GetFileVersionInfoW(
            PCWSTR(wide.as_ptr()),
            Some(handle),
            size,
            buffer.as_mut_ptr().cast(),
        )
        .ok()?;
        let mut value: *mut std::ffi::c_void = std::ptr::null_mut();
        let mut length = 0u32;
        let root: Vec<u16> = "\\".encode_utf16().chain(std::iter::once(0)).collect();
        if !VerQueryValueW(
            buffer.as_ptr().cast(),
            PCWSTR(root.as_ptr()),
            &raw mut value,
            &raw mut length,
        )
        .as_bool()
            || value.is_null()
            || (length as usize) < size_of::<VS_FIXEDFILEINFO>()
        {
            return None;
        }
        let info = &*(value.cast::<VS_FIXEDFILEINFO>());
        Some(format!(
            "{}.{}.{}.{}",
            info.dwFileVersionMS >> 16,
            info.dwFileVersionMS & 0xffff,
            info.dwFileVersionLS >> 16,
            info.dwFileVersionLS & 0xffff
        ))
    }
}

/// Open the search window.
pub const SHOW: u32 = WM_APP + 1;
/// Read the settings file again.
pub const RELOAD: u32 = WM_APP + 20;
/// With a non-zero parameter, release the shortcut so it can be recorded;
/// with zero, claim it again.
pub const SUSPEND_HOTKEY: u32 = WM_APP + 21;
/// Replies with the shortcut in effect, as `encode_hotkey`.
pub const STATUS: u32 = WM_APP + 24;
/// Open the full-screen launcher, or close it if it is open.
pub const SHOW_LAUNCHPAD: u32 = WM_APP + 25;
/// Toggle the search window from its keyboard shortcut (`Win+S`).
pub const HOTKEY: u32 = WM_APP + 26;

/// The running search process's window, if any.
fn window() -> Option<HWND> {
    // SAFETY: Read-only window lookup.
    unsafe { FindWindowW(SEARCH_WINDOW_CLASS, PCWSTR::null()).ok() }
}

#[must_use]
pub fn is_running() -> bool {
    window().is_some()
}

fn post(message: u32) -> bool {
    window().is_some_and(|window| {
        // SAFETY: No pointers or borrowed data cross the process boundary.
        unsafe { PostMessageW(Some(window), message, WPARAM(0), LPARAM(0)).is_ok() }
    })
}

/// Opens the search window. `false` if search is not running.
#[must_use]
pub fn show() -> bool {
    open(SHOW)
}

/// Opens or closes the launcher. `false` if search is not running.
#[must_use]
pub fn show_launchpad() -> bool {
    open(SHOW_LAUNCHPAD)
}

fn open(message: u32) -> bool {
    let Some(window) = window() else {
        return false;
    };
    let mut process = 0;
    // SAFETY: Reads the window's process id, then lets that process take the
    // foreground, which the caller may because the user just clicked it.
    unsafe {
        GetWindowThreadProcessId(window, Some(&mut process));
        let _ = AllowSetForegroundWindow(process);
    }
    post(message)
}

/// Asks the search process to apply the saved settings, without waiting.
pub fn reload() {
    let _ = post(RELOAD);
}

/// Asks the search process to exit, without waiting.
pub fn quit() {
    let _ = post(WM_CLOSE);
}

/// Sends a message and waits briefly for the reply. `None` if search is not
/// running or does not answer. Not for the dock's own thread.
#[must_use]
pub fn send(message: u32, parameter: usize) -> Option<isize> {
    let window = window()?;
    let mut reply = 0usize;
    // SAFETY: Only numbers cross the process boundary; the reply outlives the call.
    let delivered = unsafe {
        SendMessageTimeoutW(
            window,
            message,
            WPARAM(parameter),
            LPARAM(0),
            SMTO_ABORTIFHUNG,
            2000,
            Some(&mut reply),
        )
    };
    (delivered.0 != 0).then_some(reply as isize)
}

/// Where the dictionary behind definitions may be, best first: next to the
/// program, where `Get-Dictionary.ps1` puts it, and where the standalone
/// Spotlight launcher kept it.
#[must_use]
pub fn dictionary_folders() -> Vec<PathBuf> {
    let beside = env::current_exe()
        .ok()
        .and_then(|exe| exe.parent().map(|folder| folder.join("dictionary")));
    let portable = muelle_config::data_dir().join("dictionary");
    beside.into_iter().chain([portable]).collect()
}

/// Whether one of those folders holds the whole dictionary.
#[must_use]
pub fn dictionary_installed() -> bool {
    dictionary_folders().iter().any(|folder| {
        ["noun", "verb", "adj", "adv"].iter().all(|part| {
            folder.join(format!("index.{part}")).is_file()
                && folder.join(format!("data.{part}")).is_file()
        })
    })
}

const REGISTERED: isize = 1 << 28;
const NOT_REGISTERED: isize = 1 << 29;

/// Packs the shortcut in effect into a message reply.
#[must_use]
pub fn encode_hotkey(hotkey: Option<Hotkey>) -> isize {
    match hotkey {
        Some(h) => REGISTERED | ((h.modifiers as isize) << 16) | h.key as isize,
        None => NOT_REGISTERED,
    }
}

#[must_use]
pub fn decode_hotkey(reply: isize) -> Option<Hotkey> {
    (reply & REGISTERED != 0).then_some(Hotkey {
        modifiers: ((reply >> 16) & 0xF) as u32,
        key: (reply & 0xFFFF) as u32,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn hotkeys_survive_a_reply() {
        let hotkey = Hotkey::parse("Win+Ctrl+Alt+Shift+F12");
        assert!(hotkey.is_some());
        assert_eq!(decode_hotkey(encode_hotkey(hotkey)), hotkey);
        assert_eq!(decode_hotkey(encode_hotkey(None)), None);
        assert_ne!(encode_hotkey(None), 0);
    }
}
