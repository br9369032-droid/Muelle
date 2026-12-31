use super::*;
use crate::wallpapers::tests::Directory;
mod desktop;

#[test]
#[ignore = "Read-only Windows slideshow diagnostics; no wallpaper or setting changes"]
fn native_current_slideshow_diagnostics() -> Result<(), String> {
    with_desktop(|desktop| {
        let root = gallery_dir();
        eprintln!("status={:?}", unsafe { desktop.GetStatus() });
        let mut options = DESKTOP_SLIDESHOW_OPTIONS::default();
        let mut tick = 0;
        eprintln!("options_result={:?}", unsafe {
            desktop.GetSlideshowOptions(&mut options, &mut tick)
        });
        eprintln!("options={options:?}, tick={tick}");
        match unsafe { desktop.GetSlideshow() } {
            Ok(items) => {
                eprintln!("items_count={:?}", unsafe { items.GetCount() });
                match items_paths(&items) {
                    Ok(paths) => eprintln!(
                        "source_count={}, gallery_owned={}",
                        paths.len(),
                        owns(&root, &paths)
                    ),
                    Err(error) => eprintln!("source_error={error}"),
                }
            }
            Err(error) => eprintln!("slideshow_error={error:?}"),
        }
        eprintln!("snapshot={:?}", snapshot(desktop, &root));
        Ok(())
    })
}

#[test]
fn intervals_are_bounded_and_unknown_values_cannot_reach_windows() {
    for minutes in INTERVALS {
        assert_eq!(interval(minutes), Ok(minutes * 60_000));
    }
    for minutes in [0, 11, 15, 30, 60, 1440, u32::MAX] {
        assert!(interval(minutes).is_err());
    }
}

#[test]
fn only_the_gallery_source_is_owned_not_other_windows_slideshows() {
    let root = Path::new(r"C:\Muelle\data\wallpapers");
    assert!(owns(root, &[root.to_path_buf()]));
    assert!(owns(
        root,
        &[root.join("mine.jpg"), root.join("other.png")]
    ));
    assert!(!owns(root, &[]));
    for path in [
        root.join("notes.txt"),
        root.join("sub/photo.jpg"),
        root.join("../photo.jpg"),
        PathBuf::from(r"C:\Photos\photo.jpg"),
    ] {
        assert!(!owns(root, &[root.join("mine.jpg"), path]));
    }
}

#[test]
fn rotation_uses_imported_images_and_refuses_an_empty_gallery() -> Result<(), String> {
    let root = Directory::new();
    let result = prepare(
        &root.0,
        |_| panic!("must not activate an empty gallery"),
        |_| {},
    );
    assert!(result.is_err());
    std::fs::create_dir_all(&root.0).map_err(|e| e.to_string())?;
    for name in ["b.jpg", "a.png", "notes.txt"] {
        std::fs::write(root.0.join(name), b"x").map_err(|e| e.to_string())?;
    }
    let mut completed = Vec::new();
    prepare(
        &root.0,
        |paths| {
            assert_eq!(
                paths,
                [root.0.join("a.png"), root.0.join("b.jpg")].as_slice()
            );
            assert!(owns(&root.0, paths));
            Ok(())
        },
        |progress| completed.push((progress.completed, progress.total)),
    )?;
    assert_eq!(completed, [(2, 2)]);
    Ok(())
}

#[test]
fn native_shell_array_round_trips_imported_files_without_changing_windows()
-> Result<(), String> {
    let _apartment = Apartment::new()?;
    let root = Directory::new();
    std::fs::create_dir_all(&root.0).map_err(|e| e.to_string())?;
    for name in ["one.jpg", "two.png"] {
        std::fs::write(root.0.join(name), b"x").map_err(|e| e.to_string())?;
    }
    prepare(
        &root.0,
        |paths| {
            let items = shell_items(paths)?;
            let read = items_paths(&items)?;
            assert_eq!(read.len(), paths.len());
            for (actual, expected) in read.iter().zip(paths) {
                assert!(
                    actual
                        .to_string_lossy()
                        .eq_ignore_ascii_case(&expected.to_string_lossy())
                );
            }
            assert!(owns(&root.0, &read));
            Ok(())
        },
        |_| {},
    )?;
    Ok(())
}

#[test]
fn verification_allows_transient_shell_state_but_is_bounded_and_checks_timing() -> Result<(), String>
{
    let mut reads = 0;
    let mut waits = Vec::new();
    let state = confirmed(
        true,
        3,
        || {
            reads += 1;
            match reads {
                1 => Err("temporarily unavailable".into()),
                2 => Ok(Slideshow {
                    enabled: false,
                    interval_minutes: 3,
                }),
                _ => Ok(Slideshow {
                    enabled: true,
                    interval_minutes: 3,
                }),
            }
        },
        |duration| waits.push(duration),
    )?;
    assert!(state.enabled);
    assert_eq!(reads, 3);
    assert_eq!(waits.len(), 2);
    reads = 0;
    waits.clear();
    let result = confirmed(
        true,
        3,
        || {
            reads += 1;
            Ok(Slideshow {
                enabled: true,
                interval_minutes: 10,
            })
        },
        |duration| waits.push(duration),
    );
    assert!(result.is_err());
    assert_eq!(reads, 6);
    assert_eq!(waits.iter().sum::<std::time::Duration>().as_millis(), 1550);
    waits.clear();
    confirmed(
        false,
        0,
        || {
            Ok(Slideshow {
                enabled: false,
                interval_minutes: 10,
            })
        },
        |duration| waits.push(duration),
    )?;
    assert!(waits.is_empty(), "confirmed state should never wait");
    Ok(())
}
