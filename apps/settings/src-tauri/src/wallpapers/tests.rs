use std::{fs, sync::atomic::{AtomicUsize, Ordering}};

use super::*;

pub(super) struct Directory(pub(super) PathBuf);
impl Directory {
    pub(super) fn new() -> Self {
        static NEXT: AtomicUsize = AtomicUsize::new(0);
        Self(long_temp_dir().join(format!(
            "muelle-wallpaper-test-{}-{}",
            std::process::id(),
            NEXT.fetch_add(1, Ordering::Relaxed)
        )))
    }
}
/// GitHub's TEMP is `C:\Users\RUNNER~1\...`. Windows' shell and wallpaper APIs
/// return the expanded spelling, so the fixture uses it too, as a real
/// `LOCALAPPDATA` root already does. The assertions stay exact.
fn long_temp_dir() -> PathBuf {
    use std::os::windows::ffi::OsStringExt;
    let temp = std::env::temp_dir();
    let mut expanded = vec![0u16; 32_768];
    let count = unsafe {
        windows::Win32::Storage::FileSystem::GetLongPathNameW(
            &windows::core::HSTRING::from(temp.as_os_str()),
            Some(&mut expanded),
        )
    } as usize;
    if count == 0 || count >= expanded.len() {
        return temp;
    }
    PathBuf::from(std::ffi::OsString::from_wide(&expanded[..count]))
}
impl Drop for Directory {
    fn drop(&mut self) {
        // Only files created by this fixture, never user wallpapers.
        if let Ok(files) = fs::read_dir(&self.0) {
            for file in files.flatten() {
                let _ = fs::remove_file(file.path());
            }
        }
        let _ = fs::remove_dir(&self.0);
    }
}

fn write(root: &Path, name: &str, bytes: &[u8]) -> Result<PathBuf, String> {
    fs::create_dir_all(root).map_err(|error| error.to_string())?;
    let path = root.join(name);
    fs::write(&path, bytes).map_err(|error| error.to_string())?;
    Ok(path)
}

#[test]
fn import_copies_without_overwriting_and_skips_gallery_files() -> Result<(), String> {
    let source = Directory::new();
    let gallery = Directory::new();
    let picked = write(&source.0, "photo.jpg", b"first")?;
    import_into(&gallery.0, &picked)?;
    write(&source.0, "photo.jpg", b"second")?;
    import_into(&gallery.0, &picked)?;
    import_into(&gallery.0, &picked)?;
    assert_eq!(
        fs::read(gallery.0.join("photo.jpg")).map_err(|e| e.to_string())?,
        b"first"
    );
    assert_eq!(
        fs::read(gallery.0.join("photo-2.jpg")).map_err(|e| e.to_string())?,
        b"second"
    );
    assert!(gallery.0.join("photo-3.jpg").is_file());
    // Importing a file already in the gallery does not duplicate it.
    import_into(&gallery.0, &gallery.0.join("photo.jpg"))?;
    assert_eq!(image_names(&gallery.0).len(), 3);
    // Non-images are refused.
    let text = write(&source.0, "notes.txt", b"x")?;
    assert!(import_into(&gallery.0, &text).is_err());
    Ok(())
}

#[test]
fn list_filters_images_marks_current_and_bounds_previews() -> Result<(), String> {
    let gallery = Directory::new();
    write(&gallery.0, "b.PNG", b"png-bytes")?;
    write(&gallery.0, "a.webp", b"webp-bytes")?;
    write(&gallery.0, "notes.txt", b"x")?;
    fs::create_dir_all(gallery.0.join("slideshow")).map_err(|e| e.to_string())?;
    let items = list_in(&gallery.0, Some(&gallery.0.join("B.png")));
    assert_eq!(
        items.iter().map(|item| item.name.as_str()).collect::<Vec<_>>(),
        ["a.webp", "b.PNG"]
    );
    assert!(!items[0].current);
    assert!(items[1].current, "current match ignores case");
    assert!(
        items[0]
            .preview
            .as_deref()
            .is_some_and(|preview| preview.starts_with("data:image/webp;base64,"))
    );
    assert!(
        items[1]
            .preview
            .as_deref()
            .is_some_and(|preview| preview.starts_with("data:image/png;base64,"))
    );
    let _ = fs::remove_dir(gallery.0.join("slideshow"));
    // A missing gallery folder is an empty gallery, not an error.
    assert!(list_in(&gallery.0.join("missing"), None).is_empty());
    Ok(())
}

#[test]
fn names_cannot_escape_the_gallery() {
    let root = Path::new(r"C:\Muelle\data\wallpapers");
    assert_eq!(
        resolve_name(root, "photo.jpg").unwrap(),
        root.join("photo.jpg")
    );
    for name in [
        "",
        "..",
        "../photo.jpg",
        r"..\photo.jpg",
        r"C:\Photos\photo.jpg",
        "sub/photo.jpg",
        "photo.txt",
        "photo",
    ] {
        assert!(resolve_name(root, name).is_err(), "{name}");
    }
}

#[test]
fn apply_guard_rejects_overlap_and_is_released_after_failure() -> Result<(), String> {
    let guard = ApplyGuard::acquire()?;
    assert!(ApplyGuard::acquire().is_err());
    drop(guard);
    drop(ApplyGuard::acquire()?);
    Ok(())
}
