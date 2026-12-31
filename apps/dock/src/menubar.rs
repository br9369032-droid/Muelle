//! Minimal macOS-style menu bar across the top of the screen.
//!
//! Hiding the Windows taskbar also hides its clock and status area; this bar
//! brings them back: the name of the app in front, the battery, a control
//! center button (opens the Windows quick settings: network, volume,
//! brightness) and the date and time (opens the notification center).
//!
//! Cost while idle: one timer that fires once a minute, on the minute, to
//! redraw the clock. Everything else is event-driven.
//!
//! With auto-hide on, the bar reserves no space and stays off screen. Resting
//! the pointer briefly at the top edge reveals it.
//!
//! Status items, right to left as on a Mac: clock, control center, search,
//! network, volume, battery, then Task View and Widgets. Search, Task View and
//! Widgets appear only if the user has them on the Windows taskbar. Network
//! and volume changes arrive through separate notifications; nothing polls.

mod clock;
pub(crate) mod controls;
mod events;
pub(crate) mod geometry;
mod lifecycle;
pub(crate) mod paint;
pub(crate) mod panels;
mod render;
mod status_menu;
pub(crate) mod status_tip;
mod tray_drag;
mod visibility;
pub(crate) mod volume_mixer;
mod window;


use anyhow::Result;
use muelle_config::{ClockFormat, Language, MenuBarIcon};
use muelle_shell::{
    accessories::{Kind as AccessoryKind, Snapshot as AccessorySnapshot},
    app_badges::ToastSummary,
    appbar::AppBar,
    status::{AudioWatch, Network, NetworkWatch, Privacy, TaskbarButtons, Volume},
    system::Battery,
    watch::RegistryWatch,
};
use std::{
    sync::atomic::AtomicBool,
    time::{Duration, Instant},
};
use windows::{
    Foundation::TimeSpan,
    UI::Color,
    UI::Composition::{
        CompositionBrush, CompositionRoundedRectangleGeometry, CompositionScopedBatch,
        Compositor, ContainerVisual, Desktop::DesktopWindowTarget,
        SpriteVisual, Visual,
    },
    Win32::{
        Foundation::{HWND, POINT, RECT},
        UI::WindowsAndMessaging::{HHOOK, WM_APP},
    },
    core::{Interface, h},
};
use windows_numerics::{Vector2, Vector3};

use crate::{
    accessories,
    appearance::{self, Glass, Material},
    bluetooth,
    gfx::Gfx,
    mascot,
    scene::Theme,
    tray,
};

pub(crate) use clock::short_date;
use geometry::PanelGeometry;
use paint::rgba;
pub use status_menu::StatusMenu;

// Logical pixels.
const HEIGHT: f32 = 28.0;
const SIDE_MARGIN: f32 = 14.0;
const ITEM_GAP: f32 = 16.0;
/// Left margin and spacing for the system-menu icon before the app's name,
/// tuned to match macOS's Apple menu spacing (issue #177).
const ICON_MARGIN: f32 = 24.0;
const ICON_PRESSED_INSET: f32 = 9.0;
/// The hollow circle before the app's name: its size, the thickness of its
/// line and the room after it.
const CIRCLE: f32 = 12.0;
const CIRCLE_LINE: f32 = 1.5;
const CIRCLE_GAP: f32 = 17.0;
/// The other looks' sizes: Windows' squares, with the room between them, and
/// the user's picture.
const SQUARES: f32 = 13.0;
const SQUARES_GAP: f32 = 1.0;
const MACOS: f32 = 15.0;
const PICTURE: f32 = 16.0;
/// Pixels read from the user's picture, enough for any scale.
const PICTURE_PIXELS: u32 = 64;
/// How long the icon takes to open or close, and how small it gets midway.
const ICON_MS: i64 = 260;
const ICON_DIP: f32 = 0.72;
/// Extra clickable room around an item.
const HIT_SLOP: f32 = 7.0;

const TRAY_CHANGED: u32 = WM_APP + 52;
const TRAY_REGISTRY_CHANGED: u32 = WM_APP + 53;
const VOLUME_CAPTURE_LOST: u32 = WM_APP + 31;
const AUDIO_CHANGED: u32 = WM_APP + 32;
const AUDIO_TICK: u32 = WM_APP + 33;
const BLUETOOTH_CHANGED: u32 = WM_APP + 34;
const VOLUME_TIMER: usize = 4;
/// The system monitor's samples (issue #64): every 2 s while it shows, and
/// a first one soon after it appears.
const MONITOR_TIMER: usize = 6;
const MONITOR_EVERY_MS: u32 = 2_000;
const MONITOR_FIRST_MS: u32 = 500;
/// Its two lines per column, smaller than the bar's text so both fit.
const MONITOR_FONT: f32 = 10.0;
/// How far each line reaches past the middle of the bar, in logical pixels.
const MONITOR_TUCK: f32 = 1.0;
const MONITOR_COLUMN_GAP: f32 = 8.0;
/// The network lost this long is worth a word from the mascot; shorter
/// drops (Wi-Fi roaming, a router restarting) say nothing.
const NETWORK_TIMER: usize = 7;
pub(crate) const OFFLINE_GRACE: Duration = Duration::from_secs(8);
const PANEL_CLOSE_TIMER: usize = 10;
/// Keyboard layout switches via Alt+Shift / Win+Space do not reliably fire
/// `HSHELL_LANGUAGE` on Windows 11, and IME mode toggles ("KO:한" to "KO:A")
/// fire no layout event at all. While the bar is visible and shows a language
/// indicator, re-check on this timer and redraw only on change.
const INPUT_TIMER: usize = 11;
const INPUT_EVERY_MS: u32 = 250;
/// Redraws the clock each second while Windows shows seconds in the taskbar
/// clock; the minute tick still does the rest.
const SECONDS_TIMER: usize = 13;
/// Throttles per-app CoreAudio volume writes during mixer slider dragging.
const APP_VOLUME_TIMER: usize = 14;
const PANEL_CLOSE_MS: u32 = 140;
const PANEL_CLOSE_FALLBACK_MS: u32 = PANEL_CLOSE_MS + 140;
const PANEL_CLOSE_DONE: u32 = WM_APP + 36;
/// Deferred shrink of the bar HWND after a popup closes, so WinRT's
/// `Compositor` commits the bar-only tree before `SetWindowPos` reduces height.
const SHRINK_WINDOW: u32 = WM_APP + 55;
const ACCESSORIES_CHANGED: u32 = WM_APP + 30;
/// Posted by `AppVolumeWorker` when background session/icon loading finishes.
const APP_SESSIONS_LOADED: u32 = WM_APP + 58;

const CLOCK_TIMER: usize = 1;
const POINTER_TIMER: usize = 2;
const POINTER_CHECK_MS: u32 = 100;
const HIDE_ANIMATION_TIMER: usize = 3;
const REVEAL_MS: u32 = 180;
const HIDE_MS: u32 = 130;
// Recovery only; normal completion comes from the compositor, not this timer.
const HIDE_FALLBACK_MS: u32 = HIDE_MS + 250;
const HIDE_ANIMATION_DONE: u32 = WM_APP + 29;
const PANEL_GAP: f32 = 5.0;
pub(crate) const PANEL_RADIUS: f32 = 18.0;
pub(crate) const PANEL_SHADOW_MARGIN: f32 = 20.0;
const WM_POWERBROADCAST: u32 = 0x0218;
const WM_MOUSELEAVE: u32 = 0x02A3;
/// AppBar notifications need a message id; the bar ignores them.
const APPBAR_CALLBACK: u32 = WM_APP + 20;
/// Posted by the network watch; audio uses its own coalesced notification.
const STATUS_CHANGED: u32 = WM_APP + 21;
/// Posted by the bar to itself to update from the message loop.
const TICK: u32 = WM_APP + 22;
const DISMISS_PANEL: u32 = WM_APP + 24;
/// Privacy activity or the user's taskbar preferences changed.
const REGISTRY_CHANGED: u32 = WM_APP + 25;
/// `wParam` of WM_SETTINGCHANGE when the work area changes, which every
/// AppBar reservation (the dock's, this bar's) causes.
const SPI_SETWORKAREA: usize = 0x002F;
/// A `TICK` is already posted.
static TICK_PENDING: AtomicBool = AtomicBool::new(false);
static AUDIO_TICK_PENDING: AtomicBool = AtomicBool::new(false);
/// Segoe Fluent Icons code points.
pub(crate) mod glyph {
    pub const ETHERNET: char = '\u{E839}';
    pub const OFFLINE: char = '\u{F384}';
    pub const AIRPLANE: char = '\u{E709}';
    pub const VOLUME: [char; 4] = ['\u{E992}', '\u{E993}', '\u{E994}', '\u{E995}'];
    pub const MUTE: char = '\u{E74F}';
    pub const SEARCH: char = '\u{E721}';
    pub const TASK_VIEW: char = '\u{E7C4}';
    pub const WIDGETS: char = '\u{F246}';
    /// The taskbar's "show hidden icons" arrow, pointing down: the icons open
    /// below a bar at the top of the screen.
    pub const HIDDEN_ICONS: char = '\u{E70D}';
    pub const MICROPHONE: char = '\u{E720}';
    pub const CAMERA: char = '\u{E722}';
    pub const MOUSE: char = '\u{E962}';
    pub const KEYBOARD: char = '\u{E765}';
    pub const HEADSET: char = '\u{E95B}';
    pub const BLUETOOTH: char = '\u{E702}';
    /// The bell of the Windows 11 notification center ("Ringer").
    pub const NOTIFICATIONS: char = '\u{EA8F}';
    /// The same bell crossed out ("RingerSilent").
    pub const NOTIFICATIONS_SILENCED: char = '\u{E7ED}';

    pub const fn bell(silenced: bool) -> char {
        if silenced {
            NOTIFICATIONS_SILENCED
        } else {
            NOTIFICATIONS
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Action {
    /// The circle at the left end: the menu like macOS's Apple menu.
    SystemMenu,
    AccessoryIndicator,
    QuickSettings,
    Notifications,
    /// The clock: the user's own target, or the notification center.
    Clock,
    /// The battery: power settings.
    Power,
    /// The Wi-Fi, Ethernet or offline icon: the list of networks.
    Network,
    Sound,
    Search,
    TaskView,
    Widgets,
    HiddenIcons,
    TrayIcon(u64),
    InputLanguage,
    Microphone,
    Camera,
    Bluetooth,
    /// The system monitor: Task Manager, which lists what uses each.
    SystemMonitor,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct MenuBarWidgets {
    /// The notification bell at the right end (`Config::menu_bar_notifications`).
    pub notifications: bool,
    /// CPU, memory and network speed (`Config::menu_bar_system_monitor`).
    pub system_monitor: bool,
    /// A circle before the app's name (`Config::menu_bar_circle`).
    pub circle: bool,
    /// The circle opens a menu (`Config::menu_bar_circle_menu`).
    pub circle_menu: bool,
    /// What it looks like (`Config::menu_bar_icon`).
    pub icon: MenuBarIcon,
    /// Takes the colour of the maximized window (`Config::menu_bar_window_tint`).
    pub window_tint: bool,
    /// Size and spacing of the items on the right, in logical pixels.
    pub icon_size: u8,
    pub icon_spacing: u8,
    pub clock_format: ClockFormat,
    pub clock_size: u8,
}

impl Default for MenuBarWidgets {
    fn default() -> Self {
        Self {
            notifications: false,
            system_monitor: false,
            circle: true,
            circle_menu: true,
            icon: MenuBarIcon::Ring,
            window_tint: false,
            icon_size: 15,
            icon_spacing: 16,
            clock_format: ClockFormat::Full,
            clock_size: 13,
        }
    }
}

/// Network, volume and taskbar buttons, read only when Windows reports a change.
#[derive(Clone, Copy, PartialEq, Eq)]
struct Status {
    bluetooth_on: bool,
    network: Network,
    volume: Option<Volume>,
    buttons: TaskbarButtons,
    privacy: Privacy,
    clock_seconds: bool,
}

/// What the bar was last drawn for.
#[derive(Clone, PartialEq)]
struct Look {
    tray: tray::Snapshot,
    accessories: [Option<AccessoryReading>; 3],
    /// The system monitor's lines (see `MenuBar::monitor_lines`) while on.
    monitor: Option<[String; 4]>,
    language: Language,
    screen: RECT,
    scale: f32,
    /// The theme's material; `light` and `glass` are its other two halves
    /// (see `appearance::Look`).
    material: Material,
    light: bool,
    /// See `appearance::Look::glass`.
    glass: Glass,
    app_name: String,
    /// The colour of the maximized window under the bar, while tinting.
    tint: Option<[u8; 3]>,
    /// The app in front is on another display: its name shows dimmed here,
    /// as macOS does on the menu bars of the other displays.
    dim_app: bool,
    clock: String,
    /// Concentration time left, while a session runs.
    focus: Option<String>,
    /// The input language indicator, when more than one is installed.
    input: Option<String>,
    battery: Option<Battery>,
    status: Status,
    widgets: MenuBarWidgets,
    panel: Option<Panel>,
    /// The button whose panel is open: it shows pressed.
    held: Option<Action>,
    /// The file of the user's picture, while one is loaded.
    picture: Option<String>,
    /// Unread Windows toast notifications are waiting in Notification Center.
    unread_notifications: bool,
    /// Do not disturb, or notifications off: the bell is crossed out.
    notifications_silenced: bool,
    volume_mixer_expanded: bool,
    app_sessions: Vec<volume_mixer::AppSessionView>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) struct AccessoryReading {
    pub(crate) kind: AccessoryKind,
    pub(crate) percent: Option<u8>,
}

/// How large each look of the icon is, in logical pixels.
const fn icon_side(icon: MenuBarIcon) -> f32 {
    match icon {
        MenuBarIcon::Ring => CIRCLE,
        MenuBarIcon::Windows => SQUARES,
        MenuBarIcon::Macos => MACOS,
        MenuBarIcon::Custom => PICTURE,
    }
}

const fn icon_time() -> TimeSpan {
    TimeSpan {
        Duration: ICON_MS * 10_000,
    }
}

/// Scales `visual` through `keys`: how far along, and how large.
fn animate_scale(c: &Compositor, visual: &Visual, keys: &[(f32, f32)]) -> Result<()> {
    let animation = c.CreateVector3KeyFrameAnimation()?;
    for &(at, scale) in keys {
        animation.InsertKeyFrame(at, Vector3::new(scale, scale, 1.0))?;
    }
    animation.SetDuration(icon_time())?;
    visual.StartAnimation(h!("Scale"), &animation)?;
    Ok(())
}

/// Behind a button whose panel is open.
fn pressed_fill(light: bool) -> Color {
    if light {
        rgba(0, 0, 0, 30)
    } else {
        rgba(255, 255, 255, 50)
    }
}

// Compare only visible readings: unrelated names/devices do not redraw the bar.
pub(crate) fn accessory_readings(snapshot: &AccessorySnapshot) -> [Option<AccessoryReading>; 3] {
    snapshot.compact().map(|device| {
        device.map(|device| AccessoryReading {
            kind: device.kind,
            percent: device.percent,
        })
    })
}

impl Look {
    fn popup_theme(&self) -> Theme {
        Theme::for_popup_look(appearance::Look {
            material: self.material,
            light: self.light,
            glass: self.glass,
        })
    }
    fn panel_height(&self) -> f32 {
        match self.panel {
            Some(Panel::Volume) => volume_mixer::VERTICAL_PANEL_HEIGHT,
            None => 0.0,
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(crate) enum Panel {
    /// The volume slider under the speaker icon.
    Volume,
}

#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub(crate) struct Span {
    pub(crate) left: f32,
    pub(crate) right: f32,
}

impl Span {
    pub(crate) fn width(self) -> f32 {
        self.right - self.left
    }
    pub(crate) fn fraction(self, x: f32) -> Option<f64> {
        (x.is_finite() && self.width() > 0.0)
            .then(|| f64::from(((x - self.left) / self.width()).clamp(0.0, 1.0)))
    }
}

/// A volume slider in window pixels, from `start` (0 %) to `end` (100 %):
/// upwards for the speaker's capsule, rightwards for the player card's.
/// `across` is its centre on the other axis: a slider that moved sideways is
/// another slider, and a redraw ends a drag on the old one.
#[derive(Clone, Copy, Default, PartialEq)]
pub(crate) struct VolumeTrack {
    pub(crate) start: f32,
    pub(crate) end: f32,
    pub(crate) across: f32,
    pub(crate) horizontal: bool,
}

#[derive(Clone, Copy)]
pub(crate) enum PanelAction {
    Toggle(Panel),
    Volume(VolumeTrack),
    AppVolume(usize, VolumeTrack),
    ToggleAppMute(usize),
    ToggleVerticalMixer,
    Mute,
}

#[derive(Clone, Copy)]
pub(crate) struct PanelHit {
    pub(crate) bounds: (f32, f32, f32, f32),
    pub(crate) action: PanelAction,
}

impl PanelHit {
    pub(crate) fn at(&self, x: f32, y: f32) -> bool {
        let (left, top, right, bottom) = self.bounds;
        x >= left && x < right && y >= top && y < bottom
    }
}

struct ExitAnimation {
    batch: CompositionScopedBatch,
    completed: i64,
}

/// Only these retained visuals move during a volume gesture. Album artwork,
/// track labels and the rest of the menu bar keep their existing visual tree.
pub(crate) struct VolumeControls {
    pub(crate) fill: CompositionRoundedRectangleGeometry,
    /// The capsule's percentage; the player card shows none.
    pub(crate) value: Option<SpriteVisual>,
    pub(crate) geometry: PanelGeometry,
    pub(crate) length: f32,
    pub(crate) horizontal: bool,
    /// Optional column center X when rendered inside the expanded vertical mixer.
    pub(crate) center_x: Option<f32>,
    pub(crate) position_percent: Option<u8>,
    pub(crate) label_percent: u8,
}

/// GPU-retained vertical slider for a per-app volume column.
pub(crate) struct AppSliderControls {
    pub(crate) fill: CompositionRoundedRectangleGeometry,
    pub(crate) value: SpriteVisual,
    pub(crate) geometry: PanelGeometry,
    pub(crate) length: f32,
    pub(crate) center_x: f32,
    pub(crate) top_y: f32,
    pub(crate) position_percent: Option<u8>,
    pub(crate) label_percent: u8,
}

impl AppSliderControls {
    pub(crate) fn move_to(&mut self, percent: u8) -> Result<()> {
        if self.position_percent == Some(percent) {
            return Ok(());
        }
        let px = |v| self.geometry.px(v);
        let filled = self.length * f32::from(percent.min(100)) / 100.0;
        self.fill.SetSize(Vector2::new(px(4.0), filled))?;
        self.fill
            .SetOffset(Vector2::new(0.0, self.length - filled))?;
        self.fill
            .SetCornerRadius(Vector2::new(px(2.0), px(2.0).min(filled / 2.0)))?;
        self.position_percent = Some(percent);
        Ok(())
    }

    pub(crate) fn paint(&mut self, gfx: &Gfx, percent: u8) -> Result<()> {
        self.move_to(percent)?;
        if self.label_percent != percent {
            let label = gfx.text_brush_sized(
                &format!("{percent}%"),
                self.geometry.scale,
                10.5,
                false,
                self.geometry.ink(),
            )?;
            self.value
                .SetBrush(&label.brush.cast::<CompositionBrush>()?)?;
            self.value
                .SetSize(Vector2::new(label.width, label.height))?;
            self.value.SetOffset(Vector3::new(
                self.center_x - label.width / 2.0,
                self.top_y,
                0.0,
            ))?;
            self.label_percent = percent;
        }
        Ok(())
    }
}

impl VolumeControls {
    pub(crate) fn move_to(&mut self, percent: u8) -> Result<()> {
        if self.position_percent == Some(percent) {
            return Ok(());
        }
        let px = |v| self.geometry.px(v);
        let filled = self.length * f32::from(percent) / 100.0;
        if self.horizontal {
            self.fill.SetSize(Vector2::new(filled, px(4.0)))?;
            self.fill
                .SetCornerRadius(Vector2::new(px(2.0).min(filled / 2.0), px(2.0)))?;
        } else {
            self.fill.SetSize(Vector2::new(px(4.0), filled))?;
            self.fill
                .SetOffset(Vector2::new(0.0, self.length - filled))?;
            self.fill
                .SetCornerRadius(Vector2::new(px(2.0), px(2.0).min(filled / 2.0)))?;
        }
        self.position_percent = Some(percent);
        Ok(())
    }

    pub(crate) fn paint(&mut self, gfx: &Gfx, percent: u8) -> Result<()> {
        self.move_to(percent)?;
        if let Some(value) = &self.value
            && self.label_percent != percent
        {
            let label = gfx.text_brush_sized(
                &format!("{percent}%"),
                self.geometry.scale,
                10.5,
                false,
                self.geometry.ink(),
            )?;
            value.SetBrush(&label.brush.cast::<CompositionBrush>()?)?;
            value.SetSize(Vector2::new(label.width, label.height))?;
            let center_x = self.center_x.unwrap_or(self.geometry.width / 2.0);
            value.SetOffset(Vector3::new(
                center_x - label.width / 2.0,
                self.geometry.px(12.0),
                0.0,
            ))?;
            self.label_percent = percent;
        }
        Ok(())
    }
}

impl Drop for ExitAnimation {
    fn drop(&mut self) {
        let _ = self.batch.RemoveCompleted(self.completed);
    }
}

/// Never attach `CreateHostBackdropBrush()` to a menu bar HWND whose host
/// backdrop failed to arm (e.g. on Windows 10 when early logon or DWM
/// rejected `SetWindowCompositionAttribute`); doing so renders a solid black
/// strip across the top of the screen (#438).
pub(super) fn effective_bar_glass(
    material: appearance::Material,
    glass: appearance::Glass,
    backdrop_armed: bool,
) -> appearance::Glass {
    if !glass.has_backdrop() || backdrop_armed {
        return glass;
    }
    match material {
        appearance::Material::Standard => appearance::Glass::Solid,
        appearance::Material::Frosted
        | appearance::Material::Clear
        | appearance::Material::LiquidGlass => appearance::Glass::Translucent,
    }
}

pub struct MenuBar {
    bluetooth: Option<bluetooth::Monitor>,
    /// In the bar row, where the pointer keeps the volume slider open: the
    /// speaker and the width of the slider under it. Empty while closed.
    /// The icon a panel was opened from and that panel, side by side: the
    /// pointer may rest anywhere along them.
    icon_row_span: Span,
    /// The button whose menu hangs from the bar, which stays on screen
    /// for it.
    held: Option<Action>,
    /// The user's picture for the icon, with the file it came from.
    picture: Option<(String, muelle_shell::icons::IconImage)>,
    /// The middle of the icon, in window pixels, while it shows.
    icon_center: Option<(f32, f32)>,
    /// Windows' tooltip of the battery, the speaker and the clock, made
    /// the first time the pointer rests on one.
    status_tip: Option<status_tip::StatusTip>,
    accessories: Option<accessories::Monitor>,
    accessories_enabled: bool,
    accessory_retry_at: Instant,
    /// The system monitor's counters, only while it samples (issue #64).
    monitor: Option<muelle_shell::monitor::Sampler>,
    monitor_reading: muelle_shell::monitor::Reading,
    /// Widest each monitor column has been at this scale: digits changing
    /// width must not shift the rest of the bar every two seconds.
    monitor_widths: (f32, [f32; 2]),
    hwnd: HWND,
    /// Whether `enable_host_backdrop` succeeded on `hwnd` before binding
    /// `DesktopWindowTarget`. When `false`, `CreateHostBackdropBrush()` would
    /// render solid black, so `effective_bar_glass` skips it (#438).
    backdrop_armed: bool,
    _target: DesktopWindowTarget,
    /// Stable parent: content refreshes must not restart reveal animations.
    surface: ContainerVisual,
    /// Parent of `surface` that dims the bar of a display not in use
    /// (`set_dimmed`), apart from the reveal fades on `surface`.
    dimmer: ContainerVisual,
    dimmed: bool,
    appbar: Option<AppBar>,
    app_name: String,
    look: Option<Look>,
    tray: Option<tray::Watch>,
    tray_registry: Option<RegistryWatch>,
    /// Clickable spans, in window pixels.
    zones: Vec<(f32, f32, Action)>,
    visible: bool,
    /// Whether the bar hides now, until the pointer reaches the top edge:
    /// always with "Automatically hide", and with "Intelligent" while the
    /// window in front reaches under it (`covered`).
    auto_hide: bool,
    /// The user's choice of hiding (`Config::menu_bar_auto_hide`).
    hide_setting: bool,
    /// Intelligent hiding (`Config::menu_bar_smart_hide`, issue #61): like
    /// the dock's, the bar hides only while the window in front reaches
    /// under it. It reserves no strip of the screen then, or each switch
    /// would resize every maximized window.
    smart: bool,
    /// The window in front reaches under the bar (see `set_covered`).
    covered: bool,
    /// With auto-hide on: the pointer is at the top edge, so the bar shows.
    revealed: bool,
    hide_until: Option<Instant>,
    animation_epoch: usize,
    exit_animation: Option<ExitAnimation>,
    /// Where the full bar goes on screen.
    bounds: RECT,
    /// Current display scale (updated during `build` before `place` runs).
    scale: f32,
    status: Status,
    widgets: MenuBarWidgets,
    /// What the clock opens (`Config::menu_bar_clock_target`). Not drawn, so
    /// it lives outside `widgets` and changing it redraws nothing.
    clock_target: Option<String>,
    /// The time left to concentrate.
    focus: Option<String>,
    /// A moment for the mascot, waiting for the dock (see `take_cue`).
    cue: Option<(mascot::Act, i32)>,
    /// Whether the network was up at the last reading (`None` before the
    /// first), since when it is down, and whether that was told.
    online: Option<bool>,
    offline_since: Option<Instant>,
    offline_told: bool,
    volume_drag: Option<VolumeTrack>,
    pending_volume: Option<u8>,
    volume_target: Option<u8>,
    /// What the wheel has not yet turned into a whole percent, and the last
    /// level it set.
    wheel_remainder: f32,
    wheel_level: Option<(Instant, u8)>,
    /// The last movement of a touchpad over the volume.
    touchpad_at: Option<Instant>,
    volume_controls: Option<VolumeControls>,
    suppress_volume_release: bool,
    panel: Option<Panel>,
    panel_visual: Option<ContainerVisual>,
    panel_exit: Option<ExitAnimation>,
    panel_epoch: usize,
    /// The maximized window the bar takes its colour from, and that colour.
    window_source: isize,
    window_color: Option<[u8; 3]>,
    visual_height: i32,
    /// The user's order of the tray icons, by their Windows id.
    tray_order: Vec<u64>,
    tray_drag: Option<tray_drag::TrayDrag>,
    /// A drag changed `tray_order`, or ended, and the other displays and the
    /// configuration do not know yet.
    tray_moved: bool,
    /// Last window rectangle and visibility applied via `SetWindowPos`.
    placed_window: Option<(RECT, bool)>,
    /// Whether `SHRINK_WINDOW` is queued to trim the HWND back to `visual_height`.
    pending_shrink: bool,
    panel_span: Span,
    panel_hits: Vec<PanelHit>,
    outside_click_hook: Option<HHOOK>,
    /// Held for their callbacks; dropping them unsubscribes.
    _network: Option<NetworkWatch>,
    /// Hears when apps start or stop using the microphone or camera.
    privacy_watch: Option<RegistryWatch>,
    /// Windows' taskbar preferences, including the battery percentage.
    settings_watch: Option<RegistryWatch>,
    /// Search uses its own Windows preference key.
    search_watch: Option<RegistryWatch>,
    /// Airplane mode on or off, which may not change any connection.
    airplane_watch: Option<RegistryWatch>,
    /// Energy saver on or off arrives as `WM_POWERBROADCAST`; glass follows.
    _saver_watch: Option<muelle_shell::power::SaverWatch>,
    audio: Option<AudioWatch>,
    /// Set on a copy of the bar for another display (see `create_mirror`):
    /// it draws what the primary bar reads and reads nothing itself.
    mirror: Option<Mirror>,
    /// The copies on the other displays, kept in step by `apply_look`.
    mirrors: Vec<MenuBar>,
    /// The display of the window in front, when known: the app name is
    /// dimmed on the bars of the other displays.
    active_display: Option<RECT>,
    /// Tracks whether `INPUT_TIMER` is currently armed on this window.
    input_timer_active: bool,
    /// Active Windows toast notifications and the newest id seen by clicking the bell.
    notifications: ToastSummary,
    notifications_seen: i64,
    notifications_silenced: bool,
    /// Vertical per-app volume mixer state (loaded off the UI thread).
    app_volume_worker: volume_mixer::AppVolumeWorker,
    app_sessions: Vec<volume_mixer::LoadedAppSession>,
    volume_mixer_expanded: bool,
    app_volume_drag: Option<(usize, VolumeTrack)>,
    suppress_app_volume_release: bool,
    app_volume_controls: Vec<(usize, AppSliderControls)>,
    pending_app_volume: Option<(usize, u8)>,
    app_tip_zones: Vec<(usize, (f32, f32, f32, f32))>,
}

/// What a copy of the bar on another display needs of its own.
struct Mirror {
    /// The display it is on, as its screen rectangle.
    display: RECT,
    /// What it last drew, from the primary bar's look: redrawn as is when
    /// it shows again, without reading anything.
    source: Option<Look>,
}

/// What reaches a copy of the bar on another display (see `mirror_proc`).
pub enum MirrorEvent {
    /// Button down: a seek or volume drag may start.
    Press(f32, f32),
    /// Button up: ends a drag, or else is a click.
    Release(f32, f32),
    Context(f32, f32),
    /// The mouse capture was lost during a drag.
    CaptureLost,
    PointerMoved(f32, f32),
    CheckPointer,
    FinishHide(Option<usize>),
    FinishPanelClose(Option<usize>),
    FinishWindowShrink,
    Scroll(POINT, i16),
    VolumeFlush,
    AppVolumeFlush,
    AppSessionsLoaded,
    Dismiss,
    /// The secondary display's DPI changed; refresh this copy at its new scale.
    DpiChanged,
}
