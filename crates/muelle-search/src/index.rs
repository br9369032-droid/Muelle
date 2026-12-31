//! Builds the searchable list of apps and settings pages. Files and folders
//! come from Everything alone; there is no local file index.

use std::collections::HashSet;
use std::path::{Path, PathBuf};

use windows::Win32::UI::Shell::{
    BHID_EnumItems, FOLDERID_AppsFolder, FOLDERID_Desktop, FOLDERID_Documents, FOLDERID_Downloads,
    FOLDERID_Music, FOLDERID_Pictures, FOLDERID_Videos, IEnumShellItems, IShellItem,
    KF_FLAG_DEFAULT, SHGetKnownFolderItem, SIGDN_NORMALDISPLAY, SIGDN_PARENTRELATIVEPARSING,
};

use crate::search::{Entry, Kind};
use crate::shell;
use crate::strings::{PAGES, Strings};

/// Opens the search page of Muelle's settings rather than a file or address.
pub const OWN_SETTINGS: &str = "muelle:search-settings";

/// The Windows settings and their pages, plus the search window's own settings.
pub fn settings(strings: &Strings) -> Vec<Entry> {
    let own = Entry::new(Kind::Setting, strings.own_settings, OWN_SETTINGS)
        .with_note(strings.own_settings_note);
    let home = Entry::new(Kind::Setting, strings.system_settings, "ms-settings:");
    PAGES
        .iter()
        .zip(strings.pages)
        .map(|(&uri, name)| Entry::new(Kind::Setting, name, uri))
        .chain([home, own])
        .collect()
}

/// A Windows system tool the Start menu may not list under the name or
/// command people type for it. The name carries both languages and the
/// aliases the command, so `cmd`, `command prompt` and `命令提示符` all
/// find the same entry. `path` is under the Windows folder.
struct SystemTool {
    name: &'static str,
    aliases: &'static [&'static str],
    path: &'static str,
}

const SYSTEM_TOOLS: &[SystemTool] = &[
    SystemTool {
        name: "命令提示符 Command Prompt",
        aliases: &["cmd", "cmd.exe", "command prompt", "命令提示符"],
        path: r"System32\cmd.exe",
    },
    SystemTool {
        name: "Windows PowerShell",
        aliases: &["powershell", "powershell.exe", "windows powershell"],
        path: r"System32\WindowsPowerShell\v1.0\powershell.exe",
    },
    SystemTool {
        name: "注册表编辑器 Registry Editor",
        aliases: &["regedit", "regedit.exe", "registry editor", "注册表", "注册表编辑器"],
        path: r"regedit.exe",
    },
    SystemTool {
        name: "服务 Services",
        aliases: &["services", "services.msc", "服务"],
        path: r"System32\services.msc",
    },
    SystemTool {
        name: "任务计划程序 Task Scheduler",
        aliases: &["taskschd", "taskschd.msc", "task scheduler", "任务计划", "任务计划程序"],
        path: r"System32\taskschd.msc",
    },
    SystemTool {
        name: "组策略编辑器 Group Policy Editor",
        aliases: &[
            "gpedit",
            "gpedit.msc",
            "group policy",
            "group policy editor",
            "组策略",
            "组策略编辑器",
            "本地组策略编辑器",
        ],
        path: r"System32\gpedit.msc",
    },
    SystemTool {
        name: "设备管理器 Device Manager",
        aliases: &["devmgmt", "devmgmt.msc", "device manager", "设备管理器"],
        path: r"System32\devmgmt.msc",
    },
    SystemTool {
        name: "磁盘管理 Disk Management",
        aliases: &["diskmgmt", "diskmgmt.msc", "disk management", "磁盘管理"],
        path: r"System32\diskmgmt.msc",
    },
    SystemTool {
        name: "计算机管理 Computer Management",
        aliases: &["compmgmt", "compmgmt.msc", "computer management", "计算机管理"],
        path: r"System32\compmgmt.msc",
    },
    SystemTool {
        name: "事件查看器 Event Viewer",
        aliases: &["eventvwr", "eventvwr.exe", "eventvwr.msc", "event viewer", "事件查看器"],
        path: r"System32\eventvwr.exe",
    },
    SystemTool {
        name: "系统配置 System Configuration",
        aliases: &["msconfig", "msconfig.exe", "system configuration", "系统配置"],
        path: r"System32\msconfig.exe",
    },
    SystemTool {
        name: "控制面板 Control Panel",
        aliases: &["control", "control.exe", "control panel", "控制面板"],
        path: r"System32\control.exe",
    },
    SystemTool {
        name: "记事本 Notepad",
        aliases: &["notepad", "notepad.exe", "记事本"],
        path: r"System32\notepad.exe",
    },
    SystemTool {
        name: "计算器 Calculator",
        aliases: &["calc", "calc.exe", "calculator", "计算器"],
        path: r"System32\calc.exe",
    },
    SystemTool {
        name: "画图 Paint",
        aliases: &["mspaint", "mspaint.exe", "paint", "画图"],
        path: r"System32\mspaint.exe",
    },
    SystemTool {
        name: "文件资源管理器 File Explorer",
        aliases: &["explorer", "explorer.exe", "file explorer", "资源管理器", "文件资源管理器"],
        path: r"explorer.exe",
    },
    SystemTool {
        name: "任务管理器 Task Manager",
        aliases: &["taskmgr", "taskmgr.exe", "task manager", "任务管理器"],
        path: r"System32\taskmgr.exe",
    },
];

fn windows_dir() -> PathBuf {
    std::env::var_os("SystemRoot")
        .or_else(|| std::env::var_os("WINDIR"))
        .map_or_else(|| PathBuf::from(r"C:\Windows"), PathBuf::from)
}

/// The system tools that are actually installed: one whose file is missing
/// (the Group Policy Editor on Windows Home, say) is not listed at all.
/// The target is the file itself, which the shell opens like Explorer
/// would, `.msc` consoles included.
pub fn system_tools() -> Vec<Entry> {
    system_tools_from(&windows_dir())
}

fn system_tools_from(windows: &Path) -> Vec<Entry> {
    SYSTEM_TOOLS
        .iter()
        .filter_map(|tool| {
            let path = windows.join(tool.path);
            path.is_file().then(|| {
                Entry::new(Kind::App, tool.name, path.to_string_lossy())
                    .with_aliases(tool.aliases)
            })
        })
        .collect()
}

/// The Start menu's apps with the system tools merged in. A tool the Start
/// menu already lists (same name, or a target ending in the same file) is
/// not listed twice: its aliases are added to that entry instead, so it is
/// still found by its command and its other language's name.
pub fn with_system_tools(apps: Vec<Entry>) -> Vec<Entry> {
    merge_system_tools(apps, system_tools())
}

fn merge_system_tools(mut apps: Vec<Entry>, tools: Vec<Entry>) -> Vec<Entry> {
    for tool in tools {
        let file = Path::new(&tool.target)
            .file_name()
            .map(|name| name.to_string_lossy().to_lowercase())
            .unwrap_or_default();
        let duplicate = apps.iter().position(|app| {
            app.name.eq_ignore_ascii_case(&tool.name)
                || tool
                    .aliases()
                    .split('\n')
                    .any(|alias| alias.eq_ignore_ascii_case(&app.name))
                || (!file.is_empty() && app.target.to_lowercase().contains(&format!("\\{file}")))
        });
        match duplicate {
            Some(index) => {
                let aliases: Vec<&str> = tool.aliases().split('\n').collect();
                apps[index] = apps[index].clone().with_aliases(&aliases);
            }
            None => apps.push(tool),
        }
    }
    apps
}

/// Everything in the Start menu's "All apps" list, including Store apps.
/// The calling thread must have initialised COM.
pub fn apps() -> windows::core::Result<Vec<Entry>> {
    let mut entries = Vec::new();
    unsafe {
        let folder: IShellItem = SHGetKnownFolderItem(&FOLDERID_AppsFolder, KF_FLAG_DEFAULT, None)?;
        let items: IEnumShellItems = folder.BindToHandler(None, &BHID_EnumItems)?;
        loop {
            let mut batch: [Option<IShellItem>; 1] = [None];
            let mut fetched = 0;
            if items.Next(&mut batch, Some(&mut fetched)).is_err() || fetched == 0 {
                break;
            }
            let Some(item) = batch[0].take() else { break };
            let name = item
                .GetDisplayName(SIGDN_NORMALDISPLAY)
                .map(|p| shell::take_string(p));
            let id = item
                .GetDisplayName(SIGDN_PARENTRELATIVEPARSING)
                .map(|p| shell::take_string(p));
            if let (Ok(name), Ok(id)) = (name, id)
                && is_application(&id)
                && !name.is_empty()
            {
                entries.push(Entry::new(
                    Kind::App,
                    name,
                    format!("shell:AppsFolder\\{id}"),
                ));
            }
        }
    }
    Ok(entries)
}

/// The Start menu also lists web links and manuals, which are not apps.
fn is_application(id: &str) -> bool {
    let id = id.to_ascii_lowercase();
    let document = [".url", ".chm", ".txt", ".htm", ".html", ".pdf", ".rtf"]
        .iter()
        .any(|suffix| id.ends_with(suffix));
    !document && !id.starts_with("http://") && !id.starts_with("https://")
}

/// The standard user folders file-content search looks inside (following
/// any OneDrive redirection). File names are Everything's whole disk;
/// contents stay with the folders Windows Search indexes well.
pub fn content_roots() -> Vec<PathBuf> {
    [
        &FOLDERID_Desktop,
        &FOLDERID_Documents,
        &FOLDERID_Downloads,
        &FOLDERID_Pictures,
        &FOLDERID_Music,
        &FOLDERID_Videos,
    ]
    .into_iter()
    .filter_map(shell::known_folder)
    .collect()
}

/// Folders full of generated files that nobody searches for.
pub fn is_noise(name: &str) -> bool {
    [
        ".git",
        "node_modules",
        "__pycache__",
        "venv",
        "site-packages",
        "AppData",
        "$RECYCLE.BIN",
    ]
    .iter()
    .any(|noise| name.eq_ignore_ascii_case(noise))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_windows_settings_are_found_by_their_own_name() {
        use muelle_config::Language;
        for (language, name) in [
            (Language::Zh, "系统设置"),
            (Language::En, "system settings"),
            (Language::Es, "configuración del sistema"),
        ] {
            let found = settings(crate::strings::for_language(language))
                .into_iter()
                .find(|entry| entry.name.to_lowercase() == name);
            assert_eq!(found.map(|entry| entry.target), Some("ms-settings:".into()));
        }
    }

    #[test]
    fn every_system_tool_has_both_languages_and_a_command() {
        assert_eq!(SYSTEM_TOOLS.len(), 17);
        let mut paths = HashSet::new();
        for tool in SYSTEM_TOOLS {
            assert!(paths.insert(tool.path), "{}", tool.path);
            assert!(
                tool.aliases.iter().any(|a| a.is_ascii()),
                "{}",
                tool.name
            );
            // PowerShell goes by its English name in Chinese Windows too.
            assert!(
                tool.name == "Windows PowerShell"
                    || tool.aliases.iter().any(|a| !a.is_ascii()),
                "{}",
                tool.name
            );
        }
    }

    #[test]
    fn a_system_tool_is_listed_only_when_its_file_is_there() {
        let root = std::env::temp_dir().join(format!("spotlight-tools-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&root);
        std::fs::create_dir_all(root.join("System32")).unwrap();
        std::fs::write(root.join(r"System32\cmd.exe"), "x").unwrap();
        std::fs::write(root.join(r"System32\services.msc"), "x").unwrap();
        let names: Vec<String> = system_tools_from(&root)
            .into_iter()
            .map(|entry| entry.name)
            .collect();
        // No gpedit.msc here, as on Windows Home: not listed.
        assert_eq!(names, ["命令提示符 Command Prompt", "服务 Services"]);
        std::fs::remove_dir_all(&root).unwrap();
    }

    #[test]
    fn system_tools_merge_with_the_start_menus_own_entries() {
        let apps = vec![
            Entry::new(
                Kind::App,
                "记事本",
                r"shell:AppsFolder\Microsoft.WindowsNotepad_8wekyb3d8bbwe!App",
            ),
            Entry::new(Kind::App, "Something", r"shell:AppsFolder\{guid}\cmd.exe"),
        ];
        let tools = vec![
            Entry::new(Kind::App, "记事本 Notepad", r"C:\Windows\System32\notepad.exe")
                .with_aliases(&["notepad", "notepad.exe", "记事本"]),
            Entry::new(
                Kind::App,
                "命令提示符 Command Prompt",
                r"C:\Windows\System32\cmd.exe",
            )
            .with_aliases(&["cmd", "cmd.exe", "command prompt", "命令提示符"]),
            Entry::new(Kind::App, "注册表编辑器 Registry Editor", r"C:\Windows\regedit.exe")
                .with_aliases(&["regedit", "注册表"]),
        ];
        let merged = merge_system_tools(apps, tools);
        assert_eq!(merged.len(), 3);
        // The Start menu's entry stays, with the tool's names added.
        assert!(merged[0].target.contains("WindowsNotepad"));
        assert!(merged[0].aliases().split('\n').any(|a| a == "notepad"));
        assert!(merged[1].aliases().split('\n').any(|a| a == "命令提示符"));
        assert_eq!(merged[2].name, "注册表编辑器 Registry Editor");
    }

    #[test]
    fn filters_start_menu_documents() {
        assert!(is_application(
            "Microsoft.WindowsCalculator_8wekyb3d8bbwe!App"
        ));
        assert!(!is_application("{GUID}\\Tool\\Manual.chm"));
        assert!(!is_application("https://example.com/"));
    }

}
