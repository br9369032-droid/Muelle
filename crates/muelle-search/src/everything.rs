//! Whole-disk file-name search through a running Everything (voidtools),
//! spoken to directly over its public `WM_COPYDATA` IPC protocol
//! (`everything_ipc.h` from the Everything SDK; no Everything DLL is bundled
//! or loaded). Everything is optional: when it is not running, or a query
//! fails or times out, this quietly answers with no results (there is no
//! local file index to fall back on) and the caller says so in the window.
//! It also owns the bundled portable Everything: started as the current
//! user with folder indexing only, never as a service and never elevated.
//!
//! The protocol, as documented by voidtools
//! (<https://www.voidtools.com/support/everything/sdk/ipc_c_example/> and
//! `everything_ipc.h` in the SDK):
//!
//! - Everything's taskbar-notification window has the class
//!   `EVERYTHING_TASKBAR_NOTIFICATION`; `FindWindow` on it is both the
//!   liveness probe and the query destination.
//! - A query is a `WM_COPYDATA` whose `COPYDATASTRUCT::dwData` is
//!   `EVERYTHING_IPC_COPYDATAQUERYW` (2, the Unicode form) and whose data is
//!   an `EVERYTHING_IPC_QUERYW`, packed with `#pragma pack(1)`:
//!   `reply_hwnd` (HWND), `reply_copydata_message` (ULONG_PTR),
//!   `search_flags`, `offset`, `max_results` (DWORD each), then the
//!   NUL-terminated UTF-16 `search_string`. On 64-bit Windows the header is
//!   therefore 8 + 8 + 4 + 4 + 4 = 28 bytes before the string.
//! - `search_flags` bits: `EVERYTHING_IPC_MATCHCASE` 0x1,
//!   `EVERYTHING_IPC_MATCHWHOLEWORD` 0x2, `EVERYTHING_IPC_MATCHPATH` 0x4,
//!   `EVERYTHING_IPC_REGEX` 0x8. We send `MATCHPATH`: case-insensitive, and
//!   terms match anywhere in the full path, so a pasted path or a folder
//!   above the file finds it too. (Sending 0 matched file names only, which
//!   made a search for a path return nothing.) Each typed word is quoted,
//!   so Everything's operators (`|`, `!`, `:`, wildcards) stay literal.
//! - Everything answers by sending `WM_COPYDATA` to `reply_hwnd` with
//!   `dwData` set to the `reply_copydata_message` we chose, carrying an
//!   `EVERYTHING_IPC_LISTW` (also pack(1)): `totfolders`, `totfiles`,
//!   `totitems`, `numfolders`, `numfiles`, `numitems`, `offset` (DWORD
//!   each), then `numitems` items of `flags`, `filename_offset`,
//!   `path_offset` (DWORD each). The offsets are byte offsets from the
//!   start of the list to NUL-terminated UTF-16 strings. Item flag
//!   `EVERYTHING_IPC_FOLDER` is 0x1 and `EVERYTHING_IPC_DRIVE` is 0x2 (a
//!   drive's path is the empty string). The data is only valid while the
//!   message is being handled, so the reply window copies it out.
//! - Sending a second query for the same reply window cancels the first.
//!
//! The query runs on its own thread, which owns a message-only reply
//! window, waits briefly for a pause in typing, probes with `FindWindow`
//! on every query (Everything here is portable and only sometimes open),
//! and gives up after a short timeout rather than holding up typing.

use std::cell::RefCell;
use std::collections::HashSet;
use std::sync::mpsc::{Receiver, Sender, channel};
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{HWND, LPARAM, LRESULT, WPARAM};
use windows::Win32::System::DataExchange::COPYDATASTRUCT;
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::WindowsAndMessaging::{
    ChangeWindowMessageFilterEx, CreateWindowExW, DefWindowProcW, DispatchMessageW, FindWindowW,
    HWND_MESSAGE, MSG, MSGFLT_ALLOW, PM_REMOVE, PeekMessageW, PostMessageW, RegisterClassW,
    SMTO_ABORTIFHUNG,
    SendMessageTimeoutW, TranslateMessage, WINDOW_EX_STYLE, WINDOW_STYLE, WM_COPYDATA, WNDCLASSW,
};
use windows::core::{PCWSTR, w};

use crate::search::{Entry, Kind};

/// The class of Everything's taskbar-notification (IPC) window.
const IPC_WINDOW_CLASS: PCWSTR = w!("EVERYTHING_TASKBAR_NOTIFICATION");
/// The same window in Everything 1.5 alpha builds, whose class carries the
/// instance name; the 1.4 query protocol below is still answered there.
const IPC_WINDOW_CLASS_15A: PCWSTR = w!("EVERYTHING_TASKBAR_NOTIFICATION_(1.5a)");
/// `EVERYTHING_IPC_COPYDATAQUERYW`: a Unicode query in `WM_COPYDATA`.
const COPYDATA_QUERY_W: usize = 2;
/// The `dwData` Everything puts on its reply, of our choosing.
const COPYDATA_REPLY: usize = 0x4D55_4556; // "MUEV"
/// Item flag: the item is a folder.
const ITEM_FOLDER: u32 = 0x1;
/// Item flag: the folder is a drive; its path is empty.
const ITEM_DRIVE: u32 = 0x2;

/// The most results asked of Everything for one query.
pub const MAX_RESULTS: usize = 200;
/// `EVERYTHING_IPC_MATCHPATH`: match the full path, not just the name.
const MATCH_PATH: u32 = 0x4;
/// Waits for a pause in typing before querying, as the contents search does.
const PAUSE: Duration = Duration::from_millis(120);
/// How long a query may take before it is abandoned. Everything answers
/// from memory, so this is generous; it only bounds a hung or busy one.
const TIMEOUT: Duration = Duration::from_millis(1200);
/// Longer input than this is not a file-name search.
const MAX_QUERY_CHARS: usize = 256;

pub struct Request {
    pub id: u64,
    pub text: String,
}

pub struct Response {
    pub id: u64,
    /// Whether Everything's IPC window was there at all, so the caller can
    /// tell "not running" (and say files cannot be searched) from "ran and
    /// found nothing".
    pub running: bool,
    /// Total items in Everything's index (from the reply header), so the
    /// caller can tell "still scanning" (0) from "searched, found none".
    pub indexed: Option<u32>,
    pub files: Vec<Entry>,
}

/// Whether Everything is running and answering IPC.
#[must_use]
pub fn is_running() -> bool {
    find_everything().is_some()
}

/// The typed text as an Everything search: every word quoted, so operators
/// and wildcards are literal, words still ANDed. Quotes the user typed are
/// dropped rather than nested.
fn literal_query(text: &str) -> String {
    text.split_whitespace()
        .map(|word| format!("\"{}\"", word.replace('"', "")))
        .collect::<Vec<_>>()
        .join(" ")
}

/// The last path segment of a path-like query, for a second try when the
/// whole path matched nothing (the folder may live elsewhere now).
fn last_segment(text: &str) -> Option<String> {
    let text = text.trim().trim_matches('"');
    if !text.contains(['\\', '/', ':']) {
        return None;
    }
    let segment = text
        .rsplit(['\\', '/'])
        .find(|part| !part.trim().is_empty())?
        .trim();
    (segment.chars().count() >= 2 && segment != text && !segment.ends_with(':'))
        .then(|| segment.to_owned())
}

/// Whether `text` is worth asking Everything about. One ASCII letter would
/// match half the disk; one CJK character is a real file-name search.
#[must_use]
pub fn should_query(text: &str) -> bool {
    let text = text.trim();
    let count = text.chars().count();
    (2..=MAX_QUERY_CHARS).contains(&count)
        || (count == 1 && text.chars().next().is_some_and(|c| !c.is_ascii()))
}

/// Starts the Everything thread. It answers the newest request it has, then
/// posts `message` to `window`.
pub fn spawn(window: HWND, message: u32) -> (Sender<Request>, Receiver<Response>) {
    let (requests, incoming) = channel::<Request>();
    let (outgoing, responses) = channel();
    let window = window.0 as isize;
    std::thread::spawn(move || {
        let reply = reply_window();
        while let Ok(mut request) = incoming.recv() {
            while let Ok(newer) = incoming.recv_timeout(PAUSE) {
                request = newer;
            }
            let (running, indexed, files) =
                reply.map_or((false, None, Vec::new()), |reply| query(reply, &request.text));
            if outgoing
                .send(Response {
                    id: request.id,
                    running,
                    indexed,
                    files,
                })
                .is_err()
            {
                break;
            }
            // SAFETY: Only a message is posted; no data crosses with it.
            unsafe {
                let _ = PostMessageW(
                    Some(HWND(window as *mut _)),
                    message,
                    WPARAM(0),
                    LPARAM(0),
                );
            }
        }
    });
    (requests, responses)
}

thread_local! {
    /// The copied-out `EVERYTHING_IPC_LISTW` of the query in flight on this
    /// thread, filled by `reply_procedure` while `WM_COPYDATA` is handled.
    static REPLY: RefCell<Option<Vec<u8>>> = const { RefCell::new(None) };
}

/// The hidden message-only window Everything sends its reply to, created on
/// the calling (worker) thread, which is the thread that pumps for it.
fn reply_window() -> Option<HWND> {
    // SAFETY: Standard class registration and message-only window creation
    // on this thread; the class name is static.
    unsafe {
        let instance = GetModuleHandleW(None).ok()?;
        let class = WNDCLASSW {
            lpfnWndProc: Some(reply_procedure),
            hInstance: instance.into(),
            lpszClassName: w!("MuelleEverythingReply"),
            ..Default::default()
        };
        // A second registration in this process fails harmlessly; creating
        // the window is what decides.
        let _ = RegisterClassW(&class);
        let window = CreateWindowExW(
            WINDOW_EX_STYLE(0),
            w!("MuelleEverythingReply"),
            w!(""),
            WINDOW_STYLE(0),
            0,
            0,
            0,
            0,
            Some(HWND_MESSAGE),
            None,
            Some(instance.into()),
            None,
        )
        .ok()?;
        // Everything may run elevated while Muelle does not; without this,
        // UIPI would silently drop its `WM_COPYDATA` reply. The SDK's own
        // IPC test does the same.
        let _ = ChangeWindowMessageFilterEx(window, WM_COPYDATA, MSGFLT_ALLOW, None);
        Some(window)
    }
}

unsafe extern "system" fn reply_procedure(
    window: HWND,
    message: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    if message == WM_COPYDATA {
        // SAFETY: `lparam` points to the `COPYDATASTRUCT` Windows marshalled
        // for this message; its data is copied before returning, as the
        // protocol requires.
        let data = unsafe { &*(lparam.0 as *const COPYDATASTRUCT) };
        if data.dwData == COPYDATA_REPLY && !data.lpData.is_null() {
            let bytes = unsafe {
                std::slice::from_raw_parts(data.lpData.cast::<u8>(), data.cbData as usize)
            };
            REPLY.with(|reply| *reply.borrow_mut() = Some(bytes.to_vec()));
            return LRESULT(1);
        }
    }
    // SAFETY: Default handling for a message we do not claim.
    unsafe { DefWindowProcW(window, message, wparam, lparam) }
}

/// Everything's IPC window, 1.4 or 1.5 alpha, if it is running.
fn find_everything() -> Option<HWND> {
    // SAFETY: Read-only window lookups.
    unsafe {
        FindWindowW(IPC_WINDOW_CLASS, PCWSTR::null())
            .or_else(|_| FindWindowW(IPC_WINDOW_CLASS_15A, PCWSTR::null()))
            .ok()
    }
}

/// One query, on the worker thread that owns `reply`. Returns whether
/// Everything is running and what it found. Counts and failure stages are
/// logged (never the typed text), so a "connected but finds nothing" report
/// can be told apart from a timeout or a rejected query.
fn query(reply: HWND, text: &str) -> (bool, Option<u32>, Vec<Entry>) {
    if !should_query(text) {
        return (is_running(), None, Vec::new());
    }
    let Some(everything) = find_everything() else {
        muelle_shell::log::line("everything: query skipped, not running");
        return (false, None, Vec::new());
    };
    let started = Instant::now();
    // Stage 1: quoted words, path matching. Stage 2: unquoted (a quoted
    // phrase containing '-' or '.' can miss in some Everything builds).
    // Stage 3: quoted, name-only. Each stage logs counts, never the text.
    let stages: [(String, u32, &str); 3] = [
        (literal_query(text), MATCH_PATH, "quoted+path"),
        (text.split_whitespace().collect::<Vec<_>>().join(" "), MATCH_PATH, "plain+path"),
        (literal_query(text), 0, "quoted+name"),
    ];
    let mut indexed = None;
    for (search, flags, stage) in stages {
        let (total, found) = ask(reply, everything, &search, flags);
        let _ = total;
        muelle_shell::log::line(&format!(
            "everything: stage={stage} query_len={} results={} elapsed_ms={}",
            text.chars().count(),
            found.len(),
            started.elapsed().as_millis()
        ));
        if !found.is_empty() {
            return (true, indexed, found);
        }
    }
    if let Some(segment) = last_segment(text) {
        let (_total, found) = ask(reply, everything, &literal_query(&segment), MATCH_PATH);
        if !found.is_empty() {
            return (true, indexed, found);
        }
    }
    // Empty search: totitems is the whole index size. Zero means the
    // first folder scan has not landed anything yet.
    let (probe, _) = ask(reply, everything, "", 0);
    indexed = probe;
    muelle_shell::log::line(&format!("everything: index probe total={indexed:?}"));
    if indexed == Some(0) {
        muelle_shell::log::line(
            "everything: index is empty — first folder scan has not finished (or no folders indexed)",
        );
    }
    (true, indexed, Vec::new())
}

/// Sends one already-built search string and waits for the reply list.
fn ask(reply: HWND, everything: HWND, search: &str, flags: u32) -> (Option<u32>, Vec<Entry>) {
    REPLY.with(|slot| *slot.borrow_mut() = None);
    let encoded = encode_query(
        reply.0 as usize,
        COPYDATA_REPLY,
        flags,
        0,
        MAX_RESULTS as u32,
        search,
    );
    let mut cds = COPYDATASTRUCT {
        dwData: COPYDATA_QUERY_W,
        cbData: encoded.len() as u32,
        lpData: encoded.as_ptr().cast_mut().cast(),
    };
    let mut accepted = 0usize;
    // SAFETY: `cds` and `encoded` outlive the call; Everything copies what
    // it needs before returning, and the timeout bounds a hung Everything.
    let delivered = unsafe {
        SendMessageTimeoutW(
            everything,
            WM_COPYDATA,
            WPARAM(reply.0 as usize),
            LPARAM(&raw mut cds as isize),
            SMTO_ABORTIFHUNG,
            TIMEOUT.as_millis() as u32,
            Some(&raw mut accepted),
        )
    };
    if delivered.0 == 0 || accepted == 0 {
        muelle_shell::log::line(&format!(
            "everything: query not accepted (delivered={}, accepted={accepted})",
            delivered.0
        ));
        return (None, Vec::new());
    }
    // The reply is a sent message to this thread's window, so pump until it
    // lands or the timeout passes. It may already have arrived reentrantly
    // while `SendMessageTimeoutW` waited.
    let deadline = Instant::now() + TIMEOUT;
    loop {
        if let Some(bytes) = REPLY.with(|slot| slot.borrow_mut().take()) {
            let found = entries(&bytes);
            let total = bytes.get(8..12).map(|b| {
                u32::from_ne_bytes([b[0], b[1], b[2], b[3]])
            });
            muelle_shell::log::line(&format!(
                "everything: {} result(s), totitems={total:?}, {} reply bytes",
                found.len(),
                bytes.len()
            ));
            return (total, found);
        }
        if Instant::now() >= deadline {
            muelle_shell::log::line("everything: query timed out waiting for the reply");
            return (None, Vec::new());
        }
        let mut message = MSG::default();
        // SAFETY: Pumping this thread's own queue; only the reply window
        // (and anything Windows sends this thread) is dispatched.
        unsafe {
            if PeekMessageW(&raw mut message, None, 0, 0, PM_REMOVE).as_bool() {
                let _ = TranslateMessage(&raw const message);
                DispatchMessageW(&raw const message);
            } else {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }
}

/// An `EVERYTHING_IPC_QUERYW` in wire form: pack(1), pointer-sized reply
/// fields, then the NUL-terminated UTF-16 search string.
fn encode_query(
    reply_hwnd: usize,
    reply_message: usize,
    search_flags: u32,
    offset: u32,
    max_results: u32,
    search: &str,
) -> Vec<u8> {
    let mut out = Vec::with_capacity(2 * size_of::<usize>() + 12 + 2 * (search.len() + 1));
    out.extend_from_slice(&reply_hwnd.to_ne_bytes());
    out.extend_from_slice(&reply_message.to_ne_bytes());
    out.extend_from_slice(&search_flags.to_ne_bytes());
    out.extend_from_slice(&offset.to_ne_bytes());
    out.extend_from_slice(&max_results.to_ne_bytes());
    for unit in search.encode_utf16().chain(std::iter::once(0)) {
        out.extend_from_slice(&unit.to_ne_bytes());
    }
    out
}

/// One decoded result.
#[derive(Debug, PartialEq, Eq)]
struct Hit {
    name: String,
    path: String,
    folder: bool,
    drive: bool,
}

/// Decodes an `EVERYTHING_IPC_LISTW`, checking every offset against the
/// buffer: the bytes come from another process and are not trusted.
fn decode_list(bytes: &[u8]) -> Vec<Hit> {
    let dword = |at: usize| -> Option<u32> {
        bytes
            .get(at..at + 4)
            .map(|part| u32::from_ne_bytes([part[0], part[1], part[2], part[3]]))
    };
    // totfolders, totfiles, totitems, numfolders, numfiles, numitems, offset.
    let Some(numitems) = dword(20) else {
        return Vec::new();
    };
    let text = |offset: u32| -> Option<String> {
        let start = offset as usize;
        let mut units = Vec::new();
        let mut at = start;
        loop {
            let unit = u16::from_ne_bytes([*bytes.get(at)?, *bytes.get(at + 1)?]);
            if unit == 0 {
                break;
            }
            units.push(unit);
            at += 2;
            // A file name or path longer than this is not one.
            if units.len() > 32_768 {
                return None;
            }
        }
        Some(String::from_utf16_lossy(&units))
    };
    let mut hits = Vec::new();
    for index in 0..numitems as usize {
        let item = 28 + index * 12;
        let (Some(flags), Some(filename_at), Some(path_at)) =
            (dword(item), dword(item + 4), dword(item + 8))
        else {
            break;
        };
        let (Some(name), Some(path)) = (text(filename_at), text(path_at)) else {
            continue;
        };
        if name.is_empty() {
            continue;
        }
        hits.push(Hit {
            name,
            path,
            folder: flags & ITEM_FOLDER != 0,
            drive: flags & ITEM_DRIVE != 0,
        });
        if hits.len() == MAX_RESULTS {
            break;
        }
    }
    hits
}

/// The full path of a hit: a drive's name already is one, and its path is
/// empty by definition.
fn full_path(hit: &Hit) -> String {
    if hit.drive || hit.path.is_empty() {
        hit.name.clone()
    } else if hit.path.ends_with('\\') {
        format!("{}{}", hit.path, hit.name)
    } else {
        format!("{}\\{}", hit.path, hit.name)
    }
}

/// Decoded hits as result entries, de-duplicated by path (case-insensitive,
/// as Windows paths are) and capped.
fn entries(bytes: &[u8]) -> Vec<Entry> {
    let mut seen = HashSet::new();
    decode_list(bytes)
        .iter()
        .filter_map(|hit| {
            let target = full_path(hit);
            seen.insert(target.to_lowercase()).then(|| {
                let kind = if hit.folder { Kind::Folder } else { Kind::File };
                Entry::new(kind, hit.name.clone(), target)
            })
        })
        .take(MAX_RESULTS)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_query_is_packed_as_everything_expects() {
        let encoded = encode_query(0x1234, COPYDATA_REPLY, 0, 0, 50, "报告");
        let pointer = size_of::<usize>();
        // reply_hwnd, reply_copydata_message, then three DWORDs, then text.
        assert_eq!(encoded.len(), 2 * pointer + 12 + 2 * 3);
        assert_eq!(
            usize::from_ne_bytes(encoded[..pointer].try_into().unwrap()),
            0x1234
        );
        let dword = |at: usize| u32::from_ne_bytes(encoded[at..at + 4].try_into().unwrap());
        assert_eq!(dword(2 * pointer), 0); // search_flags
        assert_eq!(dword(2 * pointer + 4), 0); // offset
        assert_eq!(dword(2 * pointer + 8), 50); // max_results
        let text: Vec<u16> = encoded[2 * pointer + 12..]
            .as_chunks::<2>()
            .0
            .iter()
            .map(|pair| u16::from_ne_bytes(*pair))
            .collect();
        assert_eq!(String::from_utf16_lossy(&text), "报告\0");
    }

    /// Builds an `EVERYTHING_IPC_LISTW` holding `items` (flags, name, path).
    fn list(items: &[(u32, &str, &str)]) -> Vec<u8> {
        let header = 28 + items.len() * 12;
        let mut strings = Vec::new();
        let mut offsets = Vec::new();
        for &(_, name, path) in items {
            let mut pair = Vec::new();
            for text in [name, path] {
                pair.push((header + strings.len()) as u32);
                for unit in text.encode_utf16().chain(std::iter::once(0)) {
                    strings.extend_from_slice(&unit.to_ne_bytes());
                }
            }
            offsets.push(pair);
        }
        let mut out = Vec::new();
        let count = items.len() as u32;
        for value in [0, count, count, 0, count, count, 0] {
            out.extend_from_slice(&value.to_ne_bytes());
        }
        for (index, &(flags, _, _)) in items.iter().enumerate() {
            out.extend_from_slice(&flags.to_ne_bytes());
            out.extend_from_slice(&offsets[index][0].to_ne_bytes());
            out.extend_from_slice(&offsets[index][1].to_ne_bytes());
        }
        out.extend_from_slice(&strings);
        out
    }

    #[test]
    fn a_reply_list_decodes_to_entries_with_paths() {
        let bytes = list(&[
            (0, "报告.docx", "D:\\工作"),
            (ITEM_FOLDER, "照片", "E:\\"),
            (ITEM_FOLDER | ITEM_DRIVE, "C:\\", ""),
            // The same file again, in another case: one row only.
            (0, "报告.DOCX", "d:\\工作"),
        ]);
        let found = entries(&bytes);
        let targets: Vec<&str> = found.iter().map(|entry| entry.target.as_str()).collect();
        assert_eq!(targets, ["D:\\工作\\报告.docx", "E:\\照片", "C:\\"]);
        assert_eq!(found[0].kind, Kind::File);
        assert_eq!(found[1].kind, Kind::Folder);
        assert_eq!(found[0].name, "报告.docx");
    }

    #[test]
    fn a_malformed_reply_is_no_results_not_a_crash() {
        assert!(entries(&[]).is_empty());
        assert!(entries(&[0; 10]).is_empty());
        // Claims items the buffer does not hold.
        let mut lying = list(&[(0, "a.txt", "C:\\")]);
        lying[20..24].copy_from_slice(&999u32.to_ne_bytes());
        assert_eq!(entries(&lying).len(), 1);
        // Offsets pointing outside the buffer are skipped.
        let mut outside = list(&[(0, "a.txt", "C:\\")]);
        outside[32..36].copy_from_slice(&u32::MAX.to_ne_bytes());
        assert!(entries(&outside).is_empty());
    }

    #[test]
    fn typed_words_are_quoted_so_operators_stay_literal() {
        assert_eq!(
            literal_query("Chrome便携版-Pitstop-v1.6.0"),
            "\"Chrome便携版-Pitstop-v1.6.0\""
        );
        assert_eq!(
            literal_query(r"D:\portable\Chrome便携版-Pitstop-v1.6.0"),
            r#""D:\portable\Chrome便携版-Pitstop-v1.6.0""#
        );
        assert_eq!(literal_query("a|b !c *.txt"), "\"a|b\" \"!c\" \"*.txt\"");
        assert_eq!(literal_query("  报告  2026 "), "\"报告\" \"2026\"");
    }

    #[test]
    fn a_path_query_falls_back_to_its_last_segment() {
        assert_eq!(
            last_segment(r"D:\portable\Chrome便携版-Pitstop-v1.6.0").as_deref(),
            Some("Chrome便携版-Pitstop-v1.6.0")
        );
        assert_eq!(last_segment("报告"), None);
        assert_eq!(last_segment(r"D:\\"), None);
    }

    #[test]
    fn only_worthwhile_text_is_asked_about() {
        assert!(!should_query(""));
        assert!(!should_query(" a "));
        assert!(should_query("ab"));
        assert!(should_query("报"));
        assert!(should_query("报告 2026"));
        assert!(!should_query(&"x".repeat(MAX_QUERY_CHARS + 1)));
    }

    #[test]
    fn without_everything_the_worker_still_answers() {
        // On a machine (or CI runner) with no Everything running this is
        // the silent-fallback path: an answer, empty, and no hang. Where
        // Everything is running the same query may legitimately find files,
        // so only the shape is asserted.
        let (requests, responses) = spawn(HWND::default(), 0);
        requests
            .send(Request {
                id: 7,
                text: "muelle-everything-probe".into(),
            })
            .unwrap();
        let response = responses
            .recv_timeout(Duration::from_secs(5))
            .expect("the worker answers even when Everything is absent");
        assert_eq!(response.id, 7);
        assert!(response.files.len() <= MAX_RESULTS);
    }
}

/// The bundled portable Everything, and whether Muelle started it.
///
/// Running mode, deliberately the least privileged one: the current user,
/// no Everything service, no administrator rights, no UAC prompt. NTFS
/// volumes are therefore not read through the MFT (that is what needs the
/// service or elevation); every fixed drive's root is a *folder* index
/// instead, which needs neither. The price is a slower first scan, folders
/// the user cannot read being absent, and changes arriving through folder
/// monitoring plus a daily rescan. Everything of Muelle's lives in the
/// Muelle folder (`everything\Everything.exe`, `data\everything\` for its
/// settings and database), so deleting that folder removes it entirely:
/// nothing is installed anywhere else.
pub struct Bundled {
    child: Option<std::process::Child>,
    exe: std::path::PathBuf,
    ini: std::path::PathBuf,
    db: std::path::PathBuf,
}

impl Bundled {
    /// Starts the bundled copy when `wanted`, unless one is already running
    /// (the user's own, or one started earlier and still alive): that one
    /// is used as it is and never closed by Muelle. A missing bundled exe
    /// (an older package copied over) is silently fine.
    #[must_use]
    pub fn sync(wanted: bool, current: Option<Self>) -> Option<Self> {
        if !wanted {
            if let Some(mut bundled) = current {
                bundled.stop();
            }
            return None;
        }
        if let Some(mut bundled) = current {
            // Ours died (or was closed from its own window): start it again
            // rather than leaving file search silently empty.
            if matches!(bundled.child.as_mut().map(std::process::Child::try_wait), Some(Ok(None))) {
                return Some(bundled);
            }
            bundled.child = None;
            if is_running() {
                return Some(bundled);
            }
            bundled.start();
            return Some(bundled);
        }
        let exe = std::env::current_exe().ok()?.with_file_name("everything").join("Everything.exe");
        if !exe.is_file() {
            return None;
        }
        let data = muelle_config::data_dir().join("everything");
        let mut bundled = Self {
            child: None,
            ini: data.join("Everything.ini"),
            db: data.join("Everything.db"),
            exe,
        };
        if !is_running() {
            bundled.start();
        }
        Some(bundled)
    }

    fn start(&mut self) {
        if let Err(error) = self.prepare() {
            muelle_shell::log::line(&format!("everything: cannot prepare bundled copy: {error}"));
            return;
        }
        // `-startup` runs it in the background with no search window; the
        // tray icon is off in the settings written by `prepare`. It runs
        // with this process's (the user's) rights: no service is installed
        // and nothing is elevated, so there is no UAC prompt to wait on.
        match std::process::Command::new(&self.exe)
            .arg("-startup")
            .arg("-config")
            .arg(&self.ini)
            .arg("-db")
            .arg(&self.db)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .spawn()
        {
            Ok(child) => {
                muelle_shell::log::line(&format!(
                    "everything: bundled copy started (pid {}), folder indexing, no service",
                    child.id()
                ));
                self.child = Some(child);
            }
            Err(error) => {
                // Not fatal: file results are absent and the window says
                // Everything is not running.
                muelle_shell::log::line(&format!("everything: bundled copy failed to start: {error}"));
            }
        }
    }

    /// Writes the settings the bundled copy runs with, keeping any other
    /// keys (and any folders) already in the file.
    fn prepare(&self) -> std::io::Result<()> {
        let data = self.ini.parent().unwrap_or(&self.ini);
        std::fs::create_dir_all(data)?;
        let existing = std::fs::read_to_string(&self.ini).unwrap_or_default();
        std::fs::write(&self.ini, merged_ini(&existing, &fixed_drives()))
    }

    /// Closes only the copy Muelle started. `-exit` with the same settings
    /// lets it save its database; a copy that ignores that is ended.
    pub fn stop(&mut self) {
        let Some(mut child) = self.child.take() else {
            return;
        };
        let _ = std::process::Command::new(&self.exe)
            .arg("-exit")
            .arg("-config")
            .arg(&self.ini)
            .stdin(std::process::Stdio::null())
            .stdout(std::process::Stdio::null())
            .stderr(std::process::Stdio::null())
            .status();
        for _ in 0..40 {
            match child.try_wait() {
                Ok(Some(_)) => return,
                Ok(None) => std::thread::sleep(Duration::from_millis(50)),
                Err(_) => return,
            }
        }
        let _ = child.kill();
        let _ = child.wait();
    }
}

impl Drop for Bundled {
    fn drop(&mut self) {
        self.stop();
    }
}

/// The roots of the fixed drives, `C:\` and the like, for folder indexing.
fn fixed_drives() -> Vec<String> {
    use windows::Win32::Storage::FileSystem::{GetDriveTypeW, GetLogicalDrives};
    let mut drives = Vec::new();
    // SAFETY: Read-only drive queries; the root strings are built here.
    unsafe {
        let mask = GetLogicalDrives();
        for index in 0..26u32 {
            if mask & (1 << index) == 0 {
                continue;
            }
            let root = format!("{}:\\", char::from(b'A' + index as u8));
            let wide: Vec<u16> = root.encode_utf16().chain(std::iter::once(0)).collect();
            // DRIVE_FIXED is 3; removable and network drives are left out,
            // as folder-indexing them would stall on media that comes and goes.
            if GetDriveTypeW(PCWSTR(wide.as_ptr())) == 3 {
                drives.push(root);
            }
        }
    }
    drives
}

/// `existing` Everything settings with Muelle's keys forced and every fixed
/// drive root present in the folder index. Unknown keys are kept; the
/// forced ones are what keep this copy service-free, unelevated, trayless
/// and off the network.
fn merged_ini(existing: &str, drives: &[String]) -> String {
    let mut folders: Vec<String> = Vec::new();
    let mut kept: Vec<String> = Vec::new();
    for line in existing.lines() {
        let line = line.trim();
        if line.is_empty() || line.eq_ignore_ascii_case("[Everything]") {
            continue;
        }
        let (key, value) = line.split_once('=').unwrap_or((line, ""));
        if key.trim().eq_ignore_ascii_case("folders") {
            folders.extend(
                value
                    .split(',')
                    .map(|folder| folder.trim().trim_matches('"').trim())
                    .filter(|folder| !folder.is_empty())
                    .map(str::to_owned),
            );
            continue;
        }
        if FORCED_KEYS
            .iter()
            .any(|forced| key.trim().eq_ignore_ascii_case(forced.0))
            || key.trim().to_ascii_lowercase().starts_with("folder_")
        {
            continue;
        }
        kept.push(line.to_owned());
    }
    for drive in drives {
        if !folders.iter().any(|folder| folder.eq_ignore_ascii_case(drive)) {
            folders.push(drive.clone());
        }
    }
    let count = folders.len();
    let mut out = String::from("[Everything]\n");
    for (key, value) in FORCED_KEYS {
        out.push_str(&format!("{key}={value}\n"));
    }
    // Everything writes folder paths quoted; unquoted roots were not
    // picked up as folder indexes at all on the user's machine.
    let quoted: Vec<String> = folders.iter().map(|f| format!("\"{f}\"")).collect();
    out.push_str(&format!("folders={}\n", quoted.join(",")));
    // Watch every folder for changes, and rescan each once a day at 03:00
    // (folder_update_types: 2 = daily) instead of rescanning constantly.
    out.push_str(&format!(
        "folder_monitor_changes={}\n",
        vec!["1"; count].join(",")
    ));
    out.push_str(&format!(
        "folder_update_types={}\n",
        vec!["2"; count].join(",")
    ));
    out.push_str(&format!("folder_update_days={}\n", vec!["0"; count].join(",")));
    out.push_str(&format!("folder_update_ats={}\n", vec!["3"; count].join(",")));
    out.push_str(&format!(
        "folder_update_intervals={}\n",
        vec!["6"; count].join(",")
    ));
    out.push_str(&format!(
        "folder_update_interval_types={}\n",
        vec!["1"; count].join(",")
    ));
    for line in kept {
        out.push_str(&line);
        out.push('\n');
    }
    out
}

/// Settings forced on the bundled copy. `app_data=0` keeps everything in
/// `data\everything\`; `run_as_admin`/`index_as_admin` and the service stay
/// off, so it never asks for administrator rights; the NTFS volumes are
/// not auto-included, because reading them is what would need the service
/// — the drive roots are folder-indexed instead. The ETP/HTTP servers and
/// update checks stay off: Muelle makes no network connections.
const FORCED_KEYS: &[(&str, &str)] = &[
    ("app_data", "0"),
    ("run_as_admin", "0"),
    ("index_as_admin", "0"),
    ("allow_everything_service", "0"),
    ("show_tray_icon", "0"),
    ("etp_server_enabled", "0"),
    ("http_server_enabled", "0"),
    ("check_for_updates_on_startup", "0"),
    ("auto_include_fixed_volumes", "0"),
    ("ntfs_volume_includes", "0"),
    ("auto_include_removable_volumes", "0"),
    ("auto_include_fixed_refs_volumes", "0"),
    ("auto_include_removable_refs_volumes", "0"),
    ("auto_include_fixed_fat_volumes", "0"),
    ("auto_include_removable_fat_volumes", "0"),
    ("run_on_system_startup", "0"),
    ("start_minimized", "1"),
];

#[cfg(test)]
mod bundled_tests {
    use super::*;

    #[test]
    fn the_bundled_settings_stay_service_free_and_folder_indexed() {
        let ini = merged_ini(
            "[Everything]\nrun_as_admin=1\nfolders=D:\\portable\ncustom_key=keep\n",
            &["C:\\".into(), "D:\\".into()],
        );
        assert!(ini.contains("run_as_admin=0\n"));
        assert!(ini.contains("index_as_admin=0\n"));
        assert!(ini.contains("allow_everything_service=0\n"));
        assert!(ini.contains("app_data=0\n"));
        assert!(ini.contains("show_tray_icon=0\n"));
        assert!(ini.contains("etp_server_enabled=0\n"));
        assert!(ini.contains("auto_include_fixed_volumes=0\n"));
        // The user's folder survives, and both drive roots are indexed.
        assert!(ini.contains("folders=\"D:\\portable\",\"C:\\\",\"D:\\\"\n"), "{ini}");
        assert!(ini.contains("folder_monitor_changes=1,1,1\n"));
        assert!(ini.contains("custom_key=keep\n"));
        // Merging again changes nothing.
        assert_eq!(merged_ini(&ini, &["C:\\".into(), "D:\\".into()]), ini);
    }
}
