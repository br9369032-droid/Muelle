//! Starting Muelle when the user signs in: one `Run` registry value
//! pointing at the current `muelle.exe`, the only trace the portable build
//! leaves outside its folder. Turning autostart off deletes it. The
//! scheduled task and marker the installed build used are retired on sight.

use std::{env, path::Path};

use windows::{
    Win32::{
        Foundation::{
            ERROR_FILE_NOT_FOUND, ERROR_PATH_NOT_FOUND, ERROR_TIMEOUT, HANDLE, HLOCAL, LocalFree,
            RPC_E_CHANGED_MODE, WAIT_ABANDONED, WAIT_OBJECT_0, WAIT_TIMEOUT, WIN32_ERROR,
        },
        Security::{
            Authorization::ConvertSidToStringSidW, GetTokenInformation, LookupAccountNameW,
            PSID, SID_NAME_USE, TOKEN_QUERY, TOKEN_USER, TokenUser,
        },
        System::{
            Com::{
                CLSCTX_INPROC_SERVER, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx,
                CoUninitialize,
            },
            Registry::{
                HKEY, HKEY_CURRENT_USER, KEY_SET_VALUE, REG_OPTION_NON_VOLATILE, REG_SZ, RRF_RT_REG_BINARY, RRF_RT_REG_DWORD, RRF_RT_REG_SZ, RegCloseKey,
                RegCreateKeyExW, RegDeleteValueW, RegGetValueW, RegSetValueExW,
            },
            TaskScheduler::{ITaskFolder, ITaskService, TaskScheduler},
            Threading::{
                CreateMutexW, GetCurrentProcess, OpenProcessToken, ReleaseMutex,
                WaitForSingleObject,
            },
            Variant::VARIANT,
        },
    },
    core::{BSTR, HSTRING, Owned, PCWSTR, PWSTR, w},
};

const RUN_VALUE: PCWSTR = w!("Muelle");
const RUN_KEY: PCWSTR = w!(r"Software\Microsoft\Windows\CurrentVersion\Run");
const MUELLE_KEY: PCWSTR = w!(r"Software\Muelle");
const MARKER_VALUE: PCWSTR = w!("Autostart");

/// Starts `exe` at every sign-in, or stops doing so (`None`). Either way
/// the installed build's scheduled task and marker are removed, so nothing
/// but the `Run` value can launch the dock.
pub fn set(exe: Option<&str>) -> windows::core::Result<()> {
    let sid = user_sid()?;
    let _lock = ConfigurationLock::acquire(&sid)?;
    set_locked(exe, &sid)
}

fn set_locked(exe: Option<&str>, sid: &str) -> windows::core::Result<()> {
    match exe {
        Some(exe) => set_run_value(exe)?,
        None => delete_run_value()?,
    }
    delete_legacy(sid)
}

/// `true` if Muelle is set to start when the user signs in. Reads only the
/// registry, so it is instant and works while Windows shuts down.
#[must_use]
pub fn is_enabled() -> bool {
    run_value().is_some() && run_approved()
}

/// Keeps the `Run` pointer aimed at this copy: after the portable folder
/// moves, the old path no longer exists and is rewritten to the current
/// executable. A legacy task/marker from the installed build becomes the
/// `Run` value instead. A pointer at another existing copy is left alone.
pub fn migrate() {
    if let Err(error) = migrate_inner() {
        crate::log::line(&format!(
            "migración del inicio automático pendiente: {error}"
        ));
    }
}

fn migrate_inner() -> windows::core::Result<()> {
    let sid = user_sid()?;
    let _lock = ConfigurationLock::acquire(&sid)?;
    let exe = env::current_exe()?;
    let exe = exe.to_string_lossy();
    match run_value() {
        Some(command) => {
            let target = command.trim().trim_matches('"');
            if !target.eq_ignore_ascii_case(&exe)
                && Path::new(target)
                    .file_name()
                    .is_some_and(|name| name.eq_ignore_ascii_case("muelle.exe"))
                && !Path::new(target).exists()
            {
                set_run_value(&exe)?;
            }
            delete_legacy(&sid)
        }
        None if marker() => set_locked(Some(&exe), &sid),
        None => Ok(()),
    }
}

/// Query the actual startup registration for Settings.
pub fn enabled_for(exe: &str) -> windows::core::Result<bool> {
    Ok(run_value().is_some_and(|command| {
        command.trim().trim_matches('"').eq_ignore_ascii_case(exe)
    }) && run_approved())
}

/// Removes the installed build's scheduled tasks and marker value.
fn delete_legacy(sid: &str) -> windows::core::Result<()> {
    let tasks = with_tasks(|folder| {
        delete_task(folder, &task_name(sid))?;
        delete_matching_legacy_task(folder, sid)
    });
    let marker = delete_marker();
    tasks?;
    marker
}

fn delete_marker() -> windows::core::Result<()> {
    with_key(MUELLE_KEY, |key| {
        // SAFETY: Deletes a value of the open key; missing is not an error.
        match unsafe { RegDeleteValueW(key, MARKER_VALUE) } {
            WIN32_ERROR(2) => WIN32_ERROR(0),
            other => other,
        }
    })
}

fn user_sid() -> windows::core::Result<String> {
    // SAFETY: The process pseudo-handle is valid. Owned closes the real token.
    unsafe {
        let mut token = HANDLE::default();
        OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token)?;
        let token = Owned::new(token);
        let mut needed = 0u32;
        let _ = GetTokenInformation(*token, TokenUser, None, 0, &mut needed);
        let mut buffer = vec![0usize; (needed as usize).div_ceil(size_of::<usize>())];
        GetTokenInformation(
            *token,
            TokenUser,
            Some(buffer.as_mut_ptr().cast()),
            needed,
            &mut needed,
        )?;
        let user = &*buffer.as_ptr().cast::<TOKEN_USER>();
        sid_string(user.User.Sid)
    }
}

fn sid_string(sid: PSID) -> windows::core::Result<String> {
    // SAFETY: Callers supply a SID in a buffer that remains alive. Windows
    // allocates the string, which LocalFree releases after conversion.
    unsafe {
        let mut text = PWSTR::null();
        ConvertSidToStringSidW(sid, &mut text)?;
        let result = text.to_string();
        let _ = LocalFree(Some(HLOCAL(text.0.cast())));
        result.map_err(Into::into)
    }
}

fn account_sid(account: &str) -> windows::core::Result<String> {
    if account.starts_with("S-1-") {
        return Ok(account.to_owned());
    }
    let account = HSTRING::from(account);
    let (mut sid_bytes, mut domain_chars) = (0, 0);
    let mut kind = SID_NAME_USE::default();
    // SAFETY: First query sizes, then provide pointer-aligned SID storage
    // and a UTF-16 domain buffer. Both stay alive until conversion finishes.
    unsafe {
        let _ = LookupAccountNameW(
            None,
            &account,
            None,
            &mut sid_bytes,
            None,
            &mut domain_chars,
            &mut kind,
        );
        let mut sid = vec![0usize; (sid_bytes as usize).div_ceil(size_of::<usize>())];
        let mut domain = vec![0u16; domain_chars as usize];
        LookupAccountNameW(
            None,
            &account,
            Some(PSID(sid.as_mut_ptr().cast())),
            &mut sid_bytes,
            Some(PWSTR(domain.as_mut_ptr())),
            &mut domain_chars,
            &mut kind,
        )?;
        sid_string(PSID(sid.as_mut_ptr().cast()))
    }
}

struct ConfigurationLock(Owned<HANDLE>);

impl ConfigurationLock {
    fn acquire(sid: &str) -> windows::core::Result<Self> {
        let name = HSTRING::from(format!("Global\\Muelle.Autostart.{sid}"));
        // SAFETY: The handle is owned here. Only the successful wait gives
        // ownership of the mutex, which Drop releases on this same thread.
        unsafe {
            let handle = Owned::new(CreateMutexW(None, false, &name)?);
            match WaitForSingleObject(*handle, 10_000) {
                WAIT_OBJECT_0 | WAIT_ABANDONED => Ok(Self(handle)),
                WAIT_TIMEOUT => Err(windows::core::Error::from_hresult(
                    ERROR_TIMEOUT.to_hresult(),
                )),
                _ => Err(windows::core::Error::from_thread()),
            }
        }
    }
}

impl Drop for ConfigurationLock {
    fn drop(&mut self) {
        // SAFETY: This thread acquired the mutex and is releasing it once.
        unsafe {
            let _ = ReleaseMutex(*self.0);
        }
    }
}


fn run_approved() -> bool {
    let mut value = [0u8; 12];
    let mut size = value.len() as u32;
    // SAFETY: The buffer and its size are valid. Preserve unknown formats
    // instead of replacing a potentially disabled Windows startup entry.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            w!(r"Software\Microsoft\Windows\CurrentVersion\Explorer\StartupApproved\Run"),
            RUN_VALUE,
            RRF_RT_REG_BINARY,
            None,
            Some(value.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    matches!(status, ERROR_FILE_NOT_FOUND | ERROR_PATH_NOT_FOUND)
        || status.is_ok()
            && size >= 4
            && matches!(
                u32::from_le_bytes([value[0], value[1], value[2], value[3]]),
                2 | 6
            )
}

fn task_name(sid: &str) -> BSTR {
    BSTR::from(format!("Muelle ({sid})"))
}

fn legacy_task_name() -> BSTR {
    BSTR::from(format!(
        "Muelle ({})",
        env::var("USERNAME").unwrap_or_default()
    ))
}

/// Runs `action` on the root folder of the Task Scheduler.
fn with_tasks<T>(
    action: impl FnOnce(&ITaskFolder) -> windows::core::Result<T>,
) -> windows::core::Result<T> {
    // SAFETY: COM is initialized for this call (or already was, on a UI
    // thread) and released after; the service and folder are released first.
    unsafe {
        let initialized = CoInitializeEx(None, COINIT_MULTITHREADED);
        if initialized.is_err() && initialized != RPC_E_CHANGED_MODE {
            return Err(windows::core::Error::from_hresult(initialized));
        }
        let result = (|| {
            let service: ITaskService =
                CoCreateInstance(&TaskScheduler, None, CLSCTX_INPROC_SERVER)?;
            let none = VARIANT::default();
            service.Connect(&none, &none, &none, &none)?;
            action(&service.GetFolder(&BSTR::from("\\"))?)
        })();
        if initialized.is_ok() {
            CoUninitialize();
        }
        result
    }
}

fn delete_task(folder: &ITaskFolder, name: &BSTR) -> windows::core::Result<()> {
    // SAFETY: The task belongs to the current user and the folder is live.
    match unsafe { folder.DeleteTask(name, 0) } {
        Err(error) if task_missing(&error) => Ok(()),
        result => result,
    }
}

fn task_missing(error: &windows::core::Error) -> bool {
    matches!(error.code(), code if code == ERROR_FILE_NOT_FOUND.to_hresult()
        || code == ERROR_PATH_NOT_FOUND.to_hresult())
}

fn delete_matching_legacy_task(folder: &ITaskFolder, sid: &str) -> windows::core::Result<()> {
    let name = legacy_task_name();
    // SAFETY: Read-only access to the legacy task before deciding ownership.
    let task = match unsafe { folder.GetTask(&name) } {
        Ok(task) => task,
        Err(error) if task_missing(&error) => return Ok(()),
        Err(error) => return Err(error),
    };
    // Retire this user's task even if the executable moved, while protecting
    // a different account whose legacy username happened to collide.
    let mut account = BSTR::new();
    unsafe {
        task.Definition()?.Principal()?.UserId(&mut account)?;
    }
    if account_sid(&account.to_string())? == sid {
        delete_task(folder, &name)?;
    }
    Ok(())
}

/// The task: at this user's sign-in, run `exe` as them, without admin rights,
/// at normal priority (tasks default to below normal), on battery too, with

fn marker() -> bool {
    let mut value = 0u32;
    let mut size = size_of::<u32>() as u32;
    // SAFETY: `value` and `size` describe a valid 4-byte buffer.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            MUELLE_KEY,
            MARKER_VALUE,
            RRF_RT_REG_DWORD,
            None,
            Some((&raw mut value).cast()),
            Some(&mut size),
        )
    };
    status.is_ok() && value != 0
}

fn run_value() -> Option<String> {
    let mut buffer = [0u16; 1024];
    let mut size = size_of_val(&buffer) as u32;
    // SAFETY: `buffer` and `size` describe a valid buffer of that many bytes.
    let status = unsafe {
        RegGetValueW(
            HKEY_CURRENT_USER,
            RUN_KEY,
            RUN_VALUE,
            RRF_RT_REG_SZ,
            None,
            Some(buffer.as_mut_ptr().cast()),
            Some(&mut size),
        )
    };
    status.is_ok().then(|| {
        let len = (size as usize / 2).saturating_sub(1);
        String::from_utf16_lossy(&buffer[..len.min(buffer.len())])
    })
}

fn set_run_value(exe: &str) -> windows::core::Result<()> {
    with_run_key(|key| {
        let command: Vec<u16> = format!("\"{exe}\"").encode_utf16().chain(Some(0)).collect();
        // SAFETY: `command` lives through the call.
        unsafe {
            let bytes = std::slice::from_raw_parts(command.as_ptr().cast(), command.len() * 2);
            RegSetValueExW(key, RUN_VALUE, None, REG_SZ, Some(bytes))
        }
    })
}

fn delete_run_value() -> windows::core::Result<()> {
    // SAFETY: Deletes a value of the open key.
    with_run_key(|key| match unsafe { RegDeleteValueW(key, RUN_VALUE) } {
        // Removing a value that does not exist is not an error.
        WIN32_ERROR(2) => WIN32_ERROR(0),
        other => other,
    })
}

fn with_run_key(action: impl FnOnce(HKEY) -> WIN32_ERROR) -> windows::core::Result<()> {
    with_key(RUN_KEY, action)
}

fn with_key(
    path: PCWSTR,
    action: impl FnOnce(HKEY) -> WIN32_ERROR,
) -> windows::core::Result<()> {
    let mut key = HKEY::default();
    // SAFETY: The key is closed before returning.
    unsafe {
        RegCreateKeyExW(
            HKEY_CURRENT_USER,
            path,
            None,
            None,
            REG_OPTION_NON_VOLATILE,
            KEY_SET_VALUE,
            None,
            &mut key,
            None,
        )
        .ok()?;
        let result = action(key);
        let _ = RegCloseKey(key);
        result.ok()
    }
}

#[cfg(test)]
mod tests {
    use super::*;

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn configuration_mutex_serializes_independent_callers()
    -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
        use std::{sync::mpsc, thread, time::Duration};
        let name = format!("test.{}", std::process::id());
        let lock = ConfigurationLock::acquire(&name)?;
        let (attempt, ready) = mpsc::channel();
        let (send, acquired) = mpsc::channel();
        let other = thread::spawn(
            move || -> Result<(), Box<dyn std::error::Error + Send + Sync>> {
                attempt.send(())?;
                let _lock = ConfigurationLock::acquire(&name)?;
                send.send(())?;
                Ok(())
            },
        );
        ready.recv()?;
        assert!(acquired.recv_timeout(Duration::from_millis(50)).is_err());
        drop(lock);
        acquired.recv_timeout(Duration::from_secs(3))?;
        other
            .join()
            .map_err(|_| std::io::Error::other("mutex test thread panicked"))??;
        Ok(())
    }
}
}
