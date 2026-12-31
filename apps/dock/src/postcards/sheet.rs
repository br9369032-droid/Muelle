//! The bare window that an open card or the album is drawn on: it has the
//! keyboard while it is shown, and takes everything with it when it goes.

use anyhow::Result;
use windows::{
    UI::Composition::{ContainerVisual, Desktop::DesktopWindowTarget, Visual},
    Win32::{
        Foundation::{HWND, LPARAM, LRESULT, RECT, WPARAM},
        System::WinRT::Composition::ICompositorDesktopInterop,
        UI::WindowsAndMessaging::{
            DefWindowProcW, DestroyWindow, HWND_TOPMOST, KillTimer, MA_NOACTIVATE, PostMessageW,
            SW_SHOWNOACTIVATE, SWP_NOACTIVATE, SetTimer, SetWindowPos, ShowWindow, WM_ACTIVATE,
            WM_APP, WM_CANCELMODE, WM_CLOSE, WM_ERASEBKGND, WM_KEYDOWN, WM_LBUTTONUP,
            WM_MOUSEACTIVATE, WM_MOUSEWHEEL, WM_TIMER,
        },
    },
    core::{Interface, w},
};
use windows_numerics::Vector2;

use super::Scene;
use muelle_shell::{launcher::PanelFocus, system};
use windows::Win32::{
    System::LibraryLoader::GetModuleHandleW,
    UI::{
        Input::KeyboardAndMouse::SetFocus,
        WindowsAndMessaging::{
            CreateWindowExW, GetForegroundWindow, GetShellWindow, IDC_ARROW, IsIconic, IsWindow,
            IsWindowVisible, LoadCursorW, RegisterClassW, SetForegroundWindow, WNDCLASSW, WNDPROC,
            WS_EX_NOACTIVATE, WS_EX_NOREDIRECTIONBITMAP, WS_EX_TOOLWINDOW, WS_EX_TOPMOST, WS_POPUP,
        },
    },
};
use windows::core::PCWSTR;

use crate::{
    gfx::Gfx,
    mascot::companion::{Spot, Toward},
    weather::close_tree,
};

/// Keyboard ownership while the sheet is shown: ordinary window messages,
/// no global shortcuts or keyboard interception.
struct FocusKeyboard {
    owner: HWND,
    previous: HWND,
    /// Set when a Windows panel was in front: it closes first.
    panel: Option<PanelFocus>,
}

impl FocusKeyboard {
    fn acquire(owner: HWND) -> Option<Self> {
        // SetForegroundWindow is allowed after the user's explicit click.
        // WS_EX_NOACTIVATE continues protecting other interactions.
        unsafe {
            let previous = GetForegroundWindow();
            let _ = SetForegroundWindow(owner);
            if GetForegroundWindow() != owner {
                // Windows focuses the window itself once it is in front.
                let panel = muelle_shell::launcher::take_focus_from_panel(owner.0 as isize)?;
                return Some(Self {
                    owner,
                    // The closed panel must not get the focus back.
                    previous: HWND::default(),
                    panel: Some(panel),
                });
            }
            let _ = SetFocus(Some(owner));
            Some(Self {
                owner,
                previous,
                panel: None,
            })
        }
    }
    /// The sheet only closes by losing the keyboard: if Windows refuses it,
    /// `owner` gets `WM_CANCELMODE`, as when a panel does not give way.
    fn acquire_or_close(owner: HWND) -> Option<Self> {
        let keyboard = Self::acquire(owner);
        if keyboard.is_none() {
            // SAFETY: Posting to our own window.
            unsafe {
                let _ = PostMessageW(Some(owner), WM_CANCELMODE, WPARAM(0), LPARAM(0));
            }
        }
        keyboard
    }
    /// Whether a Windows panel is still closing to give up the focus.
    fn waiting(&self) -> bool {
        self.panel.as_ref().is_some_and(PanelFocus::waiting)
    }
    fn owns_focus(&self) -> bool {
        unsafe { GetForegroundWindow() == self.owner }
    }
}

impl Drop for FocusKeyboard {
    fn drop(&mut self) {
        // Closing by Escape restores the former app; clicking/Alt-Tabbing to
        // another window must never activate an unrelated app over it.
        unsafe {
            if self.owns_focus() {
                let previous = self
                    .panel
                    .as_ref()
                    .and_then(PanelFocus::previous)
                    .map_or(self.previous, |window| HWND(window as *mut _));
                let target = if previous != self.owner
                    && IsWindow(Some(previous)).as_bool()
                    && IsWindowVisible(previous).as_bool()
                    && !IsIconic(previous).as_bool()
                {
                    previous
                } else {
                    GetShellWindow()
                };
                let _ = SetForegroundWindow(target);
            }
        }
    }
}

/// A hidden window for the sheet, over everything and never activated by a
/// click.
fn create_window(class: PCWSTR, title: PCWSTR, procedure: WNDPROC) -> Result<HWND> {
    // SAFETY: Standard class registration and window creation on the UI
    // thread; the sheet destroys the window. Registering an existing class
    // fails harmlessly.
    unsafe {
        let instance = GetModuleHandleW(None)?;
        RegisterClassW(&WNDCLASSW {
            lpfnWndProc: procedure,
            hInstance: instance.into(),
            hCursor: LoadCursorW(None, IDC_ARROW).unwrap_or_default(),
            lpszClassName: class,
            ..Default::default()
        });
        let hwnd = CreateWindowExW(
            WS_EX_NOREDIRECTIONBITMAP | WS_EX_TOPMOST | WS_EX_TOOLWINDOW | WS_EX_NOACTIVATE,
            class,
            title,
            WS_POPUP,
            0,
            0,
            0,
            0,
            None,
            None,
            Some(instance.into()),
            None,
        )?;
        let _ = system::enable_host_backdrop(hwnd.0 as isize);
        system::set_window_transitions(hwnd.0 as isize, false);
        Ok(hwnd)
    }
}

const TURN_TIMER: usize = 1;
const FOCUS_LOST: u32 = WM_APP + 1;

#[derive(Clone, Copy, Debug, PartialEq)]
pub enum Event {
    Click(f32, f32),
    /// To another page: 1 forward, -1 back.
    Page(i32),
    /// Time to show the message, unless it was turned already.
    Turn,
    FocusLost,
    Close,
}

/// What an event leaves to do.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Next {
    Stay,
    Close,
    Album,
    Show(Scene),
}

pub struct Sheet {
    pub hwnd: HWND,
    pub root: ContainerVisual,
    /// The window's corner on screen.
    pub corner: (i32, i32),
    target: DesktopWindowTarget,
    keyboard: Option<FocusKeyboard>,
}

impl Sheet {
    /// Still hidden and empty, `size` pixels, next to `from`.
    pub fn new(gfx: &Gfx, from: Spot, size: (f32, f32), screen: RECT) -> Result<Self> {
        let (width, height) = (size.0 as i32, size.1 as i32);
        let corner = place(from, (width, height), screen);
        let root = gfx.compositor.CreateContainerVisual()?;
        root.SetSize(Vector2::new(size.0, size.1))?;
        let hwnd = create_window(w!("MuellePostcard"), w!("Muelle"), Some(procedure))?;
        // SAFETY: Our own live window; the position is only a move.
        let target = unsafe {
            SetWindowPos(
                hwnd,
                Some(HWND_TOPMOST),
                corner.0,
                corner.1,
                width,
                height,
                SWP_NOACTIVATE,
            )
            .map_err(anyhow::Error::from)
            .and_then(|()| {
                Ok(gfx
                    .compositor
                    .cast::<ICompositorDesktopInterop>()?
                    .CreateDesktopWindowTarget(hwnd, true)?)
            })
            .inspect_err(|_| {
                let _ = DestroyWindow(hwnd);
            })?
        };
        // From here on, dropping it closes the window.
        let sheet = Self {
            hwnd,
            root,
            corner,
            target,
            keyboard: None,
        };
        sheet.target.SetRoot(&sheet.root)?;
        Ok(sheet)
    }

    /// Shows it and takes the keyboard, or closes (`Event::Close`) without it.
    pub fn show(&mut self) {
        // SAFETY: Our own live window.
        unsafe {
            let _ = ShowWindow(self.hwnd, SW_SHOWNOACTIVATE);
        }
        self.keyboard = FocusKeyboard::acquire_or_close(self.hwnd);
    }

    pub fn has_keyboard(&self) -> bool {
        self.keyboard.is_some()
    }

    pub fn lost_focus(&self) -> bool {
        self.keyboard
            .as_ref()
            .is_some_and(|keyboard| !keyboard.waiting() && !keyboard.owns_focus())
    }

    /// One `Event::Turn`, after `wait` milliseconds or never.
    pub fn turn_after(&self, wait: Option<u64>) {
        // SAFETY: A timer of our own live window, which ends with it.
        unsafe {
            match wait {
                Some(wait) => {
                    SetTimer(Some(self.hwnd), TURN_TIMER, wait as u32, None);
                }
                None => {
                    let _ = KillTimer(Some(self.hwnd), TURN_TIMER);
                }
            }
        }
    }
}

impl Drop for Sheet {
    fn drop(&mut self) {
        // Hands the focus back while the window still has it.
        self.keyboard = None;
        let _ = self.target.SetRoot(None::<&Visual>);
        let _ = self.target.Close();
        close_tree(&self.root);
        // SAFETY: Our own window, on its thread; its timer goes with it.
        unsafe {
            let _ = DestroyWindow(self.hwnd);
        }
    }
}

/// The window's corner: next to `from`, on the side it opens to, and inside
/// `screen`.
pub fn place(from: Spot, size: (i32, i32), screen: RECT) -> (i32, i32) {
    let fit = |at: i32, low: i32, high: i32| at.min(high).max(low);
    let (x, y) = (from.at.x, from.at.y);
    let (left, top) = match from.toward {
        Toward::Up => (x - size.0 / 2, y - size.1),
        Toward::Down => (x - size.0 / 2, y),
        Toward::Right => (x, y - size.1 / 2),
        Toward::Left => (x - size.0, y - size.1 / 2),
    };
    (
        fit(left, screen.left, screen.right - size.0),
        fit(top, screen.top, screen.bottom - size.1),
    )
}

unsafe extern "system" fn procedure(hwnd: HWND, msg: u32, w: WPARAM, l: LPARAM) -> LRESULT {
    let event = match msg {
        WM_MOUSEACTIVATE => return LRESULT(MA_NOACTIVATE as isize),
        WM_ERASEBKGND => return LRESULT(1),
        // Windows, or its panel in front, did not give up the focus.
        WM_CLOSE | WM_CANCELMODE => Event::Close,
        // Look again once the focus has settled.
        WM_ACTIVATE if w.0 & 0xffff == 0 => {
            // SAFETY: Posting to our own window.
            unsafe {
                let _ = PostMessageW(Some(hwnd), FOCUS_LOST, WPARAM(0), LPARAM(0));
            }
            return LRESULT(0);
        }
        FOCUS_LOST => Event::FocusLost,
        // Escape, and the arrows.
        WM_KEYDOWN if w.0 == 0x1b => Event::Close,
        WM_KEYDOWN if w.0 == 0x25 => Event::Page(-1),
        WM_KEYDOWN if w.0 == 0x27 => Event::Page(1),
        WM_MOUSEWHEEL => Event::Page(-i32::from((w.0 >> 16) as i16).signum()),
        WM_TIMER if w.0 == TURN_TIMER => Event::Turn,
        WM_LBUTTONUP => Event::Click(f32::from(l.0 as i16), f32::from((l.0 >> 16) as i16)),
        // SAFETY: Standard forwarding of unhandled messages.
        _ => return unsafe { DefWindowProcW(hwnd, msg, w, l) },
    };
    crate::app::postcard_event(hwnd, event);
    LRESULT(0)
}
