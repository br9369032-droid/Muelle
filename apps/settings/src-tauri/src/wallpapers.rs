//! Local wallpaper gallery: images the user imported, kept in the portable
//! data folder. Nothing is downloaded; only an explicit choice changes Windows.

pub(crate) mod slideshow;

use std::{
    path::{Path, PathBuf},
    sync::atomic::{AtomicBool, Ordering},
};

use serde::Serialize;
use windows::{
    Win32::{
        Foundation::RPC_E_CHANGED_MODE,
        System::Com::{
            CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
            CoUninitialize,
        },
        UI::{
            Shell::{DesktopWallpaper, IDesktopWallpaper},
            WindowsAndMessaging::{
                SPI_SETDESKWALLPAPER, SPIF_SENDCHANGE, SPIF_UPDATEINIFILE, SystemParametersInfoW,
            },
        },
    },
    core::{HSTRING, PCWSTR, PWSTR},
};

static APPLYING: AtomicBool = AtomicBool::new(false);

struct ApplyGuard;
impl ApplyGuard {
    fn acquire() -> Result<Self, String> {
        APPLYING
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .map(|_| Self)
            .map_err(|_| "A wallpaper change is already in progress".into())
    }
}
impl Drop for ApplyGuard {
    fn drop(&mut self) {
        APPLYING.store(false, Ordering::Release);
    }
}

struct Apartment(bool);
impl Apartment {
    fn new() -> Result<Self, String> {
        let status = unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) };
        if status.is_err() && status != RPC_E_CHANGED_MODE {
            return Err(status.to_string());
        }
        Ok(Self(status.is_ok()))
    }
}
impl Drop for Apartment {
    fn drop(&mut self) {
        if self.0 {
            unsafe { CoUninitialize() };
        }
    }
}

struct Text(PWSTR);
impl Drop for Text {
    fn drop(&mut self) {
        unsafe { CoTaskMemFree(Some(self.0.0.cast())) };
    }
}

fn with_desktop<T>(
    action: impl FnOnce(&IDesktopWallpaper) -> Result<T, String>,
) -> Result<T, String> {
    let _apartment = Apartment::new()?;
    // The interface is released before its apartment, on this same worker.
    let desktop: IDesktopWallpaper =
        unsafe { CoCreateInstance(&DesktopWallpaper, None, CLSCTX_ALL) }
            .map_err(|error| error.to_string())?;
    action(&desktop)
}

/// Imported wallpapers live here, inside the portable data folder. On Windows
/// this is the same directory the old downloaded gallery used
/// (`data/Wallpapers`), so images already there show up as imported.
fn gallery_dir() -> PathBuf {
    muelle_config::data_dir().join("wallpapers")
}

const IMAGE_EXTENSIONS: [&str; 5] = ["jpg", "jpeg", "png", "bmp", "webp"];
/// Previews are the file itself as a data URI; skip anything huge.
const PREVIEW_LIMIT: u64 = 20 * 1024 * 1024;

fn is_image_name(name: &str) -> bool {
    Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .is_some_and(|extension| {
            IMAGE_EXTENSIONS
                .iter()
                .any(|known| extension.eq_ignore_ascii_case(known))
        })
}

fn mime(name: &str) -> &'static str {
    match Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .map(str::to_ascii_lowercase)
        .as_deref()
    {
        Some("png") => "image/png",
        Some("bmp") => "image/bmp",
        Some("webp") => "image/webp",
        _ => "image/jpeg",
    }
}

#[derive(Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct WallpaperItem {
    pub name: String,
    pub preview: Option<String>,
    pub current: bool,
}

/// Sorted image file names in the gallery; a missing folder is an empty gallery.
fn image_names(root: &Path) -> Vec<String> {
    let Ok(entries) = std::fs::read_dir(root) else {
        return Vec::new();
    };
    let mut names: Vec<String> = entries
        .flatten()
        .filter(|entry| entry.file_type().is_ok_and(|kind| kind.is_file()))
        .filter_map(|entry| entry.file_name().into_string().ok())
        .filter(|name| is_image_name(name))
        .collect();
    names.sort_by_key(|name| name.to_lowercase());
    names
}

fn image_paths(root: &Path) -> Vec<PathBuf> {
    image_names(root)
        .iter()
        .map(|name| root.join(name))
        .collect()
}

fn list_in(root: &Path, current: Option<&Path>) -> Vec<WallpaperItem> {
    use base64::Engine;
    image_names(root)
        .into_iter()
        .map(|name| {
            let path = root.join(&name);
            let preview = std::fs::metadata(&path)
                .ok()
                .filter(|metadata| metadata.len() <= PREVIEW_LIMIT)
                .and_then(|_| std::fs::read(&path).ok())
                .map(|bytes| {
                    format!(
                        "data:{};base64,{}",
                        mime(&name),
                        base64::engine::general_purpose::STANDARD.encode(bytes)
                    )
                });
            let current = current.is_some_and(|current| {
                path.to_string_lossy()
                    .eq_ignore_ascii_case(&current.to_string_lossy())
            });
            WallpaperItem {
                name,
                preview,
                current,
            }
        })
        .collect()
}

fn current_wallpaper() -> Option<PathBuf> {
    with_desktop(|desktop| {
        let text = Text(
            unsafe { desktop.GetWallpaper(PCWSTR::null()) }
                .map_err(|error| error.to_string())?,
        );
        if text.0.is_null() {
            return Ok(None);
        }
        let path = unsafe { text.0.to_string() }.map_err(|error| error.to_string())?;
        Ok((!path.is_empty()).then(|| PathBuf::from(path)))
    })
    .ok()
    .flatten()
}

fn list_gallery() -> Vec<WallpaperItem> {
    list_in(&gallery_dir(), current_wallpaper().as_deref())
}

/// Read-only snapshot of the imported wallpapers.
#[tauri::command]
pub async fn list_wallpapers() -> Result<Vec<WallpaperItem>, String> {
    tauri::async_runtime::spawn_blocking(list_gallery)
        .await
        .map_err(|error| error.to_string())
}

/// A plain file name inside the gallery, never a path the caller made up.
fn resolve_name(root: &Path, name: &str) -> Result<PathBuf, String> {
    let plain = !name.is_empty()
        && !name.contains(['/', '\\'])
        && Path::new(name)
            .file_name()
            .is_some_and(|file| file == name)
        && is_image_name(name);
    if !plain {
        return Err("壁纸文件名不对".into());
    }
    Ok(root.join(name))
}

/// Copy `source` into the gallery without overwriting: `name-2.jpg`, `-3`, …
fn import_into(root: &Path, source: &Path) -> Result<(), String> {
    let name = source
        .file_name()
        .and_then(|name| name.to_str())
        .ok_or("选的文件名不对")?;
    if !is_image_name(name) {
        return Err("请选择 jpg、png、bmp 或 webp 图片".into());
    }
    std::fs::create_dir_all(root).map_err(|error| error.to_string())?;
    // Already in the gallery: importing it again would only duplicate it.
    if source
        .parent()
        .is_some_and(|parent| {
            parent
                .to_string_lossy()
                .eq_ignore_ascii_case(&root.to_string_lossy())
        })
        && root.join(name).is_file()
    {
        return Ok(());
    }
    let stem = Path::new(name)
        .file_stem()
        .and_then(|stem| stem.to_str())
        .unwrap_or("wallpaper");
    let extension = Path::new(name)
        .extension()
        .and_then(|extension| extension.to_str())
        .unwrap_or("jpg");
    let mut candidate = root.join(name);
    let mut suffix = 2;
    while candidate.exists() {
        candidate = root.join(format!("{stem}-{suffix}.{extension}"));
        suffix += 1;
    }
    std::fs::copy(source, &candidate).map_err(|error| error.to_string())?;
    Ok(())
}

/// Pick a local picture and copy it into the gallery. Cancelling returns the
/// unchanged list, so the UI never shows an error for it.
#[tauri::command]
pub async fn import_wallpaper(
    window: tauri::WebviewWindow,
) -> Result<Vec<WallpaperItem>, String> {
    let owner = window
        .hwnd()
        .map(|hwnd| hwnd.0 as isize)
        .unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        if let Some(picked) = muelle_shell::folder::pick_image(owner, "图片") {
            import_into(&gallery_dir(), Path::new(&picked))?;
        }
        Ok(list_gallery())
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Only accepts a file name inside the gallery, never a caller-supplied path.
#[tauri::command]
pub async fn apply_wallpaper(name: String) -> Result<(), String> {
    let guard = ApplyGuard::acquire()?;
    tauri::async_runtime::spawn_blocking(move || {
        let _guard = guard;
        let path = resolve_name(&gallery_dir(), &name)?;
        if !path.is_file() {
            return Err("这张壁纸已经不在了".into());
        }
        set_static(&path)?;
        muelle_shell::dock_link::notify_wallpaper_changed();
        Ok(())
    })
    .await
    .map_err(|error| error.to_string())?
}

/// Deleting the current wallpaper only removes the gallery copy; Windows
/// keeps showing it until another one is chosen.
#[tauri::command]
pub async fn delete_wallpaper(name: String) -> Result<Vec<WallpaperItem>, String> {
    tauri::async_runtime::spawn_blocking(move || {
        let path = resolve_name(&gallery_dir(), &name)?;
        if path.is_file() {
            std::fs::remove_file(&path).map_err(|error| error.to_string())?;
        }
        Ok(list_gallery())
    })
    .await
    .map_err(|error| error.to_string())?
}

fn set_static(path: &Path) -> Result<(), String> {
    let path = HSTRING::from(path.as_os_str());
    // The gallery applies one image to the entire desktop. Use the
    // persisted system setting and its normal shell notification:
    // SetWallpaper(NULL) can return while DWM still samples the old
    // wallpaper. This runs on a blocking worker, never the UI thread.
    // SAFETY: SPI_SETDESKWALLPAPER reads the live, NUL-terminated path;
    // the Win32 signature uses PVOID but does not modify that string.
    unsafe {
        SystemParametersInfoW(
            SPI_SETDESKWALLPAPER,
            0,
            Some(path.as_ptr().cast_mut().cast()),
            SPIF_UPDATEINIFILE | SPIF_SENDCHANGE,
        )
    }
    .map_err(|error| error.to_string())
}

#[cfg(test)]
mod tests;
