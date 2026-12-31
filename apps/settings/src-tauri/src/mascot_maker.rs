//! The user's own mascot, kept locally: import a design from a `.txt` /
//! `.json` file or pasted text, preview it, and export a saved one back to a
//! text file under `data/mascots/`. Nothing here talks to the network or to
//! an AI; a design is only checked (`muelle_config::MascotDesign`) before it
//! is shown.

use std::{
    fs,
    io::{Read, Write},
    path::{Path, PathBuf},
};

use muelle_config::{MASCOT_COLUMNS, MascotDesign, MascotFace};
use muelle_shell::icons::IconImage;
use serde::Serialize;

const INVALID: &str = "这个文件不是有效的吉祥物格式";
/// A design takes about 2 KB; anything far larger is not one.
const MAX_FILE: u64 = 256 * 1024;

/// The poses Settings animates, side by side, in the order of its `POSE`.
#[derive(Serialize)]
pub struct Art {
    src: String,
    width: usize,
    height: usize,
}

#[derive(Serialize)]
pub struct Made {
    design: MascotDesign,
    art: Art,
}

/// The design in some text, or what is wrong with it. A split head is
/// refused here as before: mirrored, it would draw two peaks.
fn drawn(text: &str) -> Result<MascotDesign, String> {
    let design = MascotDesign::from_text(text)?;
    match design.split_head() {
        None => Ok(design),
        Some(row) => Err(format!(
            "body row {row} ends in \".\", and mirrored it splits the head in two peaks"
        )),
    }
}

fn art(design: &MascotDesign) -> Option<Art> {
    const CELL: usize = 4;
    // idle, blink, happy, walk, wave, love, love-step (`mascot-motion.ts`).
    let poses = [
        (MascotFace::Neutral, false),
        (MascotFace::Sleep, false),
        (MascotFace::Happy, false),
        (MascotFace::Neutral, true),
        (MascotFace::Happy, true),
        (MascotFace::Love, false),
        (MascotFace::Love, true),
    ];
    let (width, height) = (MASCOT_COLUMNS * CELL * poses.len(), design.rows() * CELL);
    let mut bgra = vec![0; width * height * 4];
    for (index, (face, step)) in poses.into_iter().enumerate() {
        for (row, cells) in design.grid(face, step).iter().enumerate() {
            for (column, &cell) in cells.iter().enumerate() {
                let Some([r, g, b]) = design.color(cell) else {
                    continue;
                };
                for y in row * CELL..(row + 1) * CELL {
                    let left = (index * MASCOT_COLUMNS + column) * CELL;
                    let at = (y * width + left) * 4;
                    for pixel in bgra[at..at + CELL * 4].as_chunks_mut::<4>().0 {
                        *pixel = [b, g, r, 255];
                    }
                }
            }
        }
    }
    Some(Art {
        src: crate::data_uri(IconImage {
            width: width as u32,
            height: height as u32,
            bgra,
        })?,
        width: MASCOT_COLUMNS,
        height: design.rows(),
    })
}

fn made(design: MascotDesign) -> Result<Made, String> {
    let art = art(&design).ok_or_else(|| INVALID.to_owned())?;
    Ok(Made { design, art })
}

/// A design pasted by hand (or a saved one, to draw its preview).
#[tauri::command]
pub async fn read_mascot(text: String) -> Result<Made, String> {
    tauri::async_runtime::spawn_blocking(move || {
        drawn(&text).map_err(|_| INVALID.to_owned()).and_then(made)
    })
    .await
    .map_err(|_| INVALID.to_owned())?
}

/// Asks for a `.txt` / `.json` mascot file and reads it; `None` if the user
/// cancels. The same parsing as pasted text, so an exported file, a JSON
/// design and the text grid format are all accepted.
#[tauri::command]
pub async fn import_mascot(window: tauri::WebviewWindow) -> Result<Option<Made>, String> {
    let owner = window
        .hwnd()
        .map(|hwnd| hwnd.0 as isize)
        .unwrap_or_default();
    tauri::async_runtime::spawn_blocking(move || {
        let Some(picked) = muelle_shell::folder::pick_text(owner, "吉祥物文件", "所有文件")
        else {
            return Ok(None);
        };
        let text = read_file(Path::new(&picked))?;
        drawn(&text)
            .map_err(|_| INVALID.to_owned())
            .and_then(made)
            .map(Some)
    })
    .await
    .map_err(|_| INVALID.to_owned())?
}

fn read_file(path: &Path) -> Result<String, String> {
    let file = fs::File::open(path).map_err(|_| INVALID.to_owned())?;
    if file.metadata().map_or(true, |meta| meta.len() > MAX_FILE) {
        return Err(INVALID.to_owned());
    }
    let mut bytes = Vec::new();
    file.take(MAX_FILE + 1)
        .read_to_end(&mut bytes)
        .map_err(|_| INVALID.to_owned())?;
    // Notepad's UTF-8 files start with a byte order mark.
    let text = String::from_utf8(bytes).map_err(|_| INVALID.to_owned())?;
    Ok(text.strip_prefix('\u{feff}').unwrap_or(&text).to_owned())
}

/// Writes a saved design to `data/mascots/<name>.txt` and returns the path.
/// The content is the design as JSON, which import reads back as-is.
#[tauri::command]
pub async fn export_mascot(design: MascotDesign) -> Result<String, String> {
    tauri::async_runtime::spawn_blocking(move || {
        // Re-check what the front end sent before writing it out.
        let json = serde_json::to_string(&design).map_err(|_| INVALID.to_owned())?;
        let design = drawn(&json).map_err(|_| INVALID.to_owned())?;
        let folder = muelle_config::data_dir().join("mascots");
        export_to(&folder, &design)
            .map(|path| path.to_string_lossy().into_owned())
            .map_err(|error| format!("导出失败：{error}"))
    })
    .await
    .map_err(|_| "导出失败".to_owned())?
}

fn export_to(folder: &Path, design: &MascotDesign) -> std::io::Result<PathBuf> {
    fs::create_dir_all(folder)?;
    let text = serde_json::to_string_pretty(design).unwrap_or_default();
    let stem = file_stem(design.name());
    // Never overwrite: a taken name gets `-2`, `-3`, and so on.
    for number in 1.. {
        let name = if number == 1 {
            format!("{stem}.txt")
        } else {
            format!("{stem}-{number}.txt")
        };
        let path = folder.join(name);
        match fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&path)
        {
            Ok(mut file) => {
                file.write_all(text.as_bytes())?;
                file.write_all(b"\n")?;
                return Ok(path);
            }
            Err(error) if error.kind() == std::io::ErrorKind::AlreadyExists => continue,
            Err(error) => return Err(error),
        }
    }
    unreachable!("the counter only stops at a free name or an error")
}

/// A mascot name as a safe Windows file name.
fn file_stem(name: &str) -> String {
    let mut stem: String = name
        .chars()
        .map(|c| {
            if c.is_control() || matches!(c, '<' | '>' | ':' | '"' | '/' | '\\' | '|' | '?' | '*')
            {
                '-'
            } else {
                c
            }
        })
        .take(60)
        .collect();
    while stem.ends_with([' ', '.']) {
        stem.pop();
    }
    let stem = stem.trim().to_owned();
    if stem.is_empty() {
        return "吉祥物".to_owned();
    }
    // Names Windows keeps for devices.
    let upper = stem.to_ascii_uppercase();
    let device = matches!(upper.as_str(), "CON" | "PRN" | "AUX" | "NUL")
        || ((upper.starts_with("COM") || upper.starts_with("LPT"))
            && upper.len() == 4
            && upper.as_bytes()[3].is_ascii_digit());
    if device { format!("{stem}_") } else { stem }
}

#[cfg(test)]
mod tests {
    use super::*;

    const CAT: &str = include_str!("../../../../crates/muelle-config/src/mascot_design/cat.json");

    #[test]
    fn a_pasted_design_is_drawn_and_anything_else_is_refused() {
        let design = drawn(CAT).expect("the cat design parses");
        let art = art(&design).expect("the cat has art");
        assert_eq!((art.width, art.height), (26, 19));
        assert!(art.src.starts_with("data:image/png;base64,"));
        assert!(drawn("{}").is_err());
        assert!(drawn("not a mascot").is_err());
        let split = CAT.replace("....OOnSOSOO", "..OOOOOOOO..");
        assert!(drawn(&split).is_err_and(|wrong| wrong.contains("row 2")));
    }

    #[test]
    fn an_exported_file_imports_back_and_never_overwrites() {
        let folder =
            std::env::temp_dir().join(format!("muelle-mascot-export-{}", std::process::id()));
        let _ = fs::remove_dir_all(&folder);
        let design = drawn(CAT).expect("the cat design parses");
        let first = export_to(&folder, &design).expect("first export");
        let second = export_to(&folder, &design).expect("second export");
        assert_ne!(first, second);
        assert!(first.is_file() && second.is_file());
        let text = read_file(&first).expect("the export reads back");
        assert_eq!(drawn(&text).expect("the export parses"), design);
        let _ = fs::remove_dir_all(&folder);
    }

    #[test]
    fn names_become_safe_file_names() {
        assert_eq!(file_stem("小猫"), "小猫");
        assert_eq!(file_stem("a/b:c*d?"), "a-b-c-d-");
        assert_eq!(file_stem("  ...  "), "吉祥物");
        assert_eq!(file_stem(""), "吉祥物");
        assert_eq!(file_stem("CON"), "CON_");
        assert_eq!(file_stem("com1"), "com1_");
        assert_eq!(file_stem("name. "), "name");
    }
}
