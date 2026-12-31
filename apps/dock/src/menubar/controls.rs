//! Pointer gestures inside the popups: volume dragging and scrolling.

use anyhow::Result;
use muelle_shell::status::Volume;
use std::time::{Duration, Instant};
use windows::Win32::{
    Foundation::POINT,
    UI::{
        Input::KeyboardAndMouse::{GetCapture, ReleaseCapture, SetCapture},
        WindowsAndMessaging::{KillTimer, SetTimer},
    },
};

use crate::gfx::Gfx;

use super::{APP_VOLUME_TIMER, Action, MenuBar, Panel, PanelAction, Span, VOLUME_TIMER, VolumeTrack};

impl MenuBar {
    pub fn press_volume(&mut self, gfx: &Gfx, x: f32, y: f32) -> Result<()> {
        self.suppress_volume_release = false;
        let Some(hit) = self
            .panel_hits
            .iter()
            .find(|hit| hit.at(x, y) && matches!(hit.action, PanelAction::Volume(_)))
        else {
            return Ok(());
        };
        let PanelAction::Volume(span) = hit.action else {
            return Ok(());
        };
        self.volume_drag = Some(span);
        // SAFETY: Capture only for a live slider drag, never to activate the bar.
        unsafe {
            SetCapture(self.hwnd);
        }
        self.queue_volume(span, x, y);
        self.paint_volume_preview(gfx)
    }

    pub fn scroll_at(&mut self, gfx: &Gfx, point: POINT, delta: i16) -> Result<bool> {
        if !self.visible || (self.auto_hide && !self.revealed) || delta == 0 {
            return Ok(false);
        }
        let (x, y) = (
            (point.x - self.bounds.left) as f32,
            (point.y - self.bounds.top) as f32,
        );
        if self.scroll_app_volume_at(gfx, x, y, delta)? {
            return Ok(true);
        }
        if self.scroll_volume_at(gfx, x, y, delta)? {
            return Ok(true);
        }
        Ok(false)
    }

    /// The wheel, or two fingers on a touchpad, over the speaker icon or
    /// the volume capsule changes it without a click.
    fn scroll_volume_at(&mut self, gfx: &Gfx, x: f32, y: f32, delta: i16) -> Result<bool> {
        let bar = (self.bounds.bottom - self.bounds.top) as f32;
        let on_icon = y >= 0.0
            && y < bar
            && self
                .zones
                .iter()
                .any(|(left, right, action)| *action == Action::Sound && x >= *left && x < *right);
        let on_panel = self.panel == Some(Panel::Volume)
            && y >= bar
            && x >= self.panel_span.left
            && x < self.panel_span.right;
        let on_capsule = self.panel_hits.iter().any(|hit| {
            matches!(hit.action, PanelAction::Volume(_) | PanelAction::Mute) && hit.at(x, y)
        });
        if !(on_icon || on_panel || on_capsule) {
            return Ok(false);
        }
        let Some(volume) = self.status.volume else {
            return Ok(false);
        };
        // The capsule shows the level while it changes.
        if on_icon && self.panel != Some(Panel::Volume) {
            self.open_volume_panel(gfx)?;
        }
        // Two fingers on a touchpad go the other way round from the wheel.
        let delta = if from_touchpad(&mut self.touchpad_at, Instant::now(), delta) {
            delta.saturating_neg()
        } else {
            delta
        };
        let change = wheel_percent(&mut self.wheel_remainder, delta);
        if change == 0 {
            return Ok(true);
        }
        // Count on from the last step: the system's notice may still be on its way.
        let now = Instant::now();
        let from = self
            .wheel_level
            .filter(|(at, _)| now.saturating_duration_since(*at) < Duration::from_millis(600))
            .map_or(volume.percent, |(_, level)| level);
        let level = (i32::from(from) + change).clamp(0, 100) as u8;
        self.wheel_level = Some((now, level));
        if let Some(audio) = &mut self.audio {
            audio.set_percent(level)?;
        }
        if let Some(controls) = &mut self.volume_controls {
            controls.paint(gfx, level)?;
        }
        Ok(true)
    }

    pub(super) fn paint_volume_preview(&mut self, gfx: &Gfx) -> Result<()> {
        if let Some(percent) = self.volume_target
            && let Some(controls) = &mut self.volume_controls
        {
            controls.paint(gfx, percent)?;
        }
        Ok(())
    }

    pub(super) fn queue_volume(&mut self, span: VolumeTrack, x: f32, y: f32) {
        let percent = volume_percent(span, x, y);
        self.volume_target = Some(percent);
        if let Some(controls) = &mut self.volume_controls {
            // Optimistic GPU-only feedback is independent of endpoint latency.
            // Audio writes still proceed if device loss interrupts this paint;
            // the existing graphics heartbeat owns recovery.
            let _ = controls.move_to(percent);
        }
        if self.pending_volume == Some(percent)
            || (self.pending_volume.is_none()
                && self
                    .status
                    .volume
                    .is_some_and(|v| v.percent == percent && !v.muted))
        {
            return;
        }
        let arm = self.pending_volume.is_none();
        self.pending_volume = Some(percent);
        if arm {
            // At most 30 endpoint writes/second during dragging; no idle timer.
            unsafe {
                SetTimer(Some(self.hwnd), VOLUME_TIMER, 33, None);
            }
        }
    }

    pub fn flush_volume(&mut self) -> Result<()> {
        // SAFETY: Our own short-lived drag timer.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), VOLUME_TIMER);
        }
        if let Some(percent) = self.pending_volume.take()
            && let Some(audio) = &mut self.audio
        {
            audio.set_percent(percent)?;
        }
        Ok(())
    }

    pub fn release_volume(&mut self, point: Option<(f32, f32)>) -> Result<bool> {
        let Some(span) = self.volume_drag.take() else {
            return Ok(point.is_some() && std::mem::take(&mut self.suppress_volume_release));
        };
        self.suppress_volume_release = true;
        if let Some((x, y)) = point {
            self.queue_volume(span, x, y);
        }
        // Clear state first: ReleaseCapture posts a capture-lost notification.
        unsafe {
            if GetCapture() == self.hwnd {
                let _ = ReleaseCapture();
            }
        }
        if let Err(error) = self.flush_volume() {
            muelle_shell::log::line(&format!("ajustar volumen: {error:#}"));
        }
        self.volume_target = None;
        Ok(true)
    }

    pub fn press_app_volume(&mut self, gfx: &Gfx, x: f32, y: f32) -> Result<bool> {
        self.suppress_app_volume_release = false;
        let Some((idx, track)) = self.panel_hits.iter().find_map(|hit| match hit.action {
            PanelAction::AppVolume(idx, track) if hit.at(x, y) => Some((idx, track)),
            _ => None,
        }) else {
            return Ok(false);
        };
        self.release_volume(None)?;
        self.app_volume_drag = Some((idx, track));
        // SAFETY: Capture only for a live slider drag, never to activate the bar.
        unsafe {
            SetCapture(self.hwnd);
        }
        self.drag_app_volume(gfx, x, y)?;
        Ok(true)
    }

    pub(super) fn drag_app_volume(&mut self, gfx: &Gfx, x: f32, y: f32) -> Result<()> {
        let Some((idx, track)) = self.app_volume_drag else {
            return Ok(());
        };
        let percent = volume_percent(track, x, y);
        let silenced_changed = if let Some(entry) = self.app_sessions.get_mut(idx) {
            if entry.session.percent == percent && (!entry.session.muted || percent == 0) {
                return Ok(());
            }
            let was_silenced =
                super::volume_mixer::app_silenced(entry.session.muted, entry.session.percent);
            entry.session.percent = percent;
            if percent > 0 {
                entry.session.muted = false;
            }
            let now_silenced =
                super::volume_mixer::app_silenced(entry.session.muted, entry.session.percent);
            was_silenced != now_silenced
        } else {
            return Ok(());
        };
        let arm = self.pending_app_volume.is_none();
        self.pending_app_volume = Some((idx, percent));
        if arm {
            // SAFETY: At most ~30 CoreAudio session writes/sec while dragging.
            unsafe {
                SetTimer(Some(self.hwnd), APP_VOLUME_TIMER, 33, None);
            }
        }
        if silenced_changed {
            return self.refresh(gfx);
        }
        if let Some(look) = &mut self.look
            && let Some(entry) = look.app_sessions.get_mut(idx)
        {
            entry.percent = percent;
        }
        if let Some((_, controls)) = self
            .app_volume_controls
            .iter_mut()
            .find(|(slot, _)| *slot == idx)
        {
            controls.paint(gfx, percent)?;
        }
        Ok(())
    }

    pub fn flush_app_volume(&mut self) {
        // SAFETY: Our own short-lived drag timer.
        unsafe {
            let _ = KillTimer(Some(self.hwnd), APP_VOLUME_TIMER);
        }
        if let Some((idx, percent)) = self.pending_app_volume.take()
            && let Some(entry) = self.app_sessions.get(idx)
        {
            self.app_volume_worker
                .set_volume(entry.session.pids.clone(), percent);
        }
    }

    pub fn release_app_volume(&mut self, point: Option<(f32, f32)>) -> bool {
        let Some((idx, track)) = self.app_volume_drag.take() else {
            return point.is_some() && std::mem::take(&mut self.suppress_app_volume_release);
        };
        self.suppress_app_volume_release = true;
        if let Some((x, y)) = point
            && let Some(entry) = self.app_sessions.get_mut(idx)
        {
            let percent = volume_percent(track, x, y);
            entry.session.percent = percent;
            if percent > 0 {
                entry.session.muted = false;
            }
            self.pending_app_volume = Some((idx, percent));
        }
        // SAFETY: Clear state before ReleaseCapture can post WM_CAPTURECHANGED.
        unsafe {
            if GetCapture() == self.hwnd {
                let _ = ReleaseCapture();
            }
        }
        self.flush_app_volume();
        true
    }

    fn scroll_app_volume_at(&mut self, gfx: &Gfx, x: f32, y: f32, delta: i16) -> Result<bool> {
        let Some(idx) = self
            .panel_hits
            .iter()
            .find_map(|hit| match hit.action {
                PanelAction::AppVolume(idx, _) if hit.at(x, y) => Some(idx),
                _ => None,
            })
            .or_else(|| {
                self.app_tip_zones
                    .iter()
                    .find(|(_, (l, t, r, b))| x >= *l && x < *r && y >= *t && y < *b)
                    .map(|(idx, _)| *idx)
            })
        else {
            return Ok(false);
        };
        // Match Master scrolling: invert two-finger touchpad gestures and
        // accumulate fractional deltas.
        let delta = if from_touchpad(&mut self.touchpad_at, Instant::now(), delta) {
            delta.saturating_neg()
        } else {
            delta
        };
        let change = wheel_percent(&mut self.wheel_remainder, delta);
        if change == 0 {
            return Ok(true);
        }
        let (was_silenced, now_silenced, next, pids) = {
            let Some(entry) = self.app_sessions.get_mut(idx) else {
                return Ok(false);
            };
            let next = (i32::from(entry.session.percent) + change).clamp(0, 100) as u8;
            let was_muted = entry.session.muted;
            let was_silenced = super::volume_mixer::app_silenced(was_muted, entry.session.percent);
            let muted = if next > 0 { false } else { was_muted };
            if next == entry.session.percent && muted == was_muted {
                return Ok(true);
            }
            let now_silenced = super::volume_mixer::app_silenced(muted, next);
            entry.session.percent = next;
            entry.session.muted = muted;
            (was_silenced, now_silenced, next, entry.session.pids.clone())
        };
        self.app_volume_worker.set_volume(pids, next);
        if was_silenced == now_silenced
            && let Some((_, controls)) = self
                .app_volume_controls
                .iter_mut()
                .find(|(slot, _)| *slot == idx)
        {
            controls.paint(gfx, next)?;
            if let Some(look) = &mut self.look
                && let Some(entry) = look.app_sessions.get_mut(idx)
            {
                entry.percent = next;
            }
            return Ok(true);
        }
        self.refresh(gfx)?;
        Ok(true)
    }
}

pub(super) fn primary_button_pressed() -> bool {
    use windows::Win32::UI::WindowsAndMessaging::{GetSystemMetrics, SM_SWAPBUTTON};
    unsafe {
        let primary = if GetSystemMetrics(SM_SWAPBUTTON) == 0 {
            0x01
        } else {
            0x02
        };
        windows::Win32::UI::Input::KeyboardAndMouse::GetAsyncKeyState(primary) < 0
    }
}

/// Whole percents for a wheel movement, two per notch. Touchpads send small
/// fractions of a notch, which add up in `remainder`.
pub(crate) fn wheel_percent(remainder: &mut f32, delta: i16) -> i32 {
    if *remainder * f32::from(delta) < 0.0 {
        *remainder = 0.0;
    }
    *remainder += f32::from(delta) * 2.0 / 120.0;
    let whole = remainder.trunc();
    *remainder -= whole;
    whole as i32
}

/// Windows reports both as a wheel. A mouse moves in whole notches and a
/// precision touchpad in any amount; the whole ones inside a swipe are still
/// the touchpad's.
pub(crate) fn from_touchpad(seen: &mut Option<Instant>, now: Instant, delta: i16) -> bool {
    let touchpad = delta % 120 != 0
        || seen.is_some_and(|at| now.saturating_duration_since(at) < Duration::from_millis(300));
    if touchpad {
        *seen = Some(now);
    }
    touchpad
}

pub(crate) fn volume_percent(span: VolumeTrack, x: f32, y: f32) -> u8 {
    let at = if span.horizontal { x } else { y };
    let length = span.end - span.start;
    if length == 0.0 || !at.is_finite() {
        return 0;
    }
    (((at - span.start) / length).clamp(0.0, 1.0) * 100.0).round() as u8
}

/// The volume capsule centred under the speaker icon at `center`, kept on
/// screen.
pub(super) fn volume_span_under(center: f32, width: f32, scale: f32) -> Span {
    let px = |value: f32| (value * scale).round();
    let capsule = px(44.0);
    let margin = px(8.0);
    let left = (center - capsule / 2.0)
        .round()
        .clamp(margin, (width - margin - capsule).max(margin));
    Span {
        left,
        right: left + capsule,
    }
}

pub(super) fn same_volume_indicator(old: Option<Volume>, new: Option<Volume>) -> bool {
    old.map(|v| (v.level, v.muted)) == new.map(|v| (v.level, v.muted))
}

#[cfg(test)]
mod volume_scroll_tests {
    use super::*;

    #[test]
    fn a_swipe_is_told_apart_from_the_wheel() {
        let start = Instant::now();
        let later = |millis| start + Duration::from_millis(millis);
        let mut seen = None;
        assert!(!from_touchpad(&mut seen, start, 120));
        assert!(from_touchpad(&mut seen, later(10), -34));
        assert!(from_touchpad(&mut seen, later(20), -120));
        assert!(!from_touchpad(&mut seen, later(900), -120));
    }

    #[test]
    fn wheel_notches_and_touchpad_fractions_add_up_to_percents() {
        let mut rest = 0.0;
        assert_eq!(wheel_percent(&mut rest, 120), 2);
        assert_eq!(wheel_percent(&mut rest, -120), -2);
        let steps: i32 = (0..12).map(|_| wheel_percent(&mut rest, 10)).sum();
        assert!((1..=2).contains(&steps), "{steps}");
        assert_eq!(wheel_percent(&mut rest, -120), -2);
    }

}
