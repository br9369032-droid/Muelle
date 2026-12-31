//! Optional lively mascot between events. One one-shot deadline per act;
//! none while hidden, disabled or resting in reduced motion. It lives on
//! the dock (see `mascot::companion`).

use std::time::{Duration, Instant};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use super::{App, COMPANION_TIMER, Outside};
use crate::mascot::{
    Place,
    companion::{Companion, Entrance, Next, Poke},
};

/// The pointer came over the companion or clicked it (see
/// `mascot::companion::create_hit_window`).
pub(crate) fn companion_poke(poke: Poke) {
    super::with_app_then("mascota", |app| Ok(app.poke_companion(poke)));
}

#[derive(Default)]
pub(super) struct State {
    view: Option<Companion>,
    due: Option<Instant>,
    retry_after: Option<Instant>,
    locked: bool,
    /// How it comes on screen next time it is built.
    entrance: Entrance,
    /// A retained Alt+Tab view: deadlines shift by the time spent hidden.
    paused_at: Option<Instant>,
}

impl App {
    pub(super) fn suspend_companion(&mut self) {
        let active = self.companion.view.take().is_some()
            || self.companion.due.is_some()
            || self.companion.paused_at.is_some();
        self.companion.paused_at = None;
        self.companion.due = None;
        if active {
            // SAFETY: This timer belongs to our UI window/thread.
            unsafe {
                let _ = KillTimer(Some(self.input), COMPANION_TIMER);
            }
        }
    }

    /// Just turned on in Settings: it says hello on the dock.
    pub(super) fn greet_companion(&mut self) {
        self.companion.entrance = Entrance::Greet;
        self.companion.retry_after = None;
        self.suspend_companion();
    }

    /// No system reads or visual mutations for an unchanged, visible companion.
    /// The existing render path gives immediate hide/show and geometry updates.
    pub(super) fn sync_companion(&mut self) {
        let wanted = self.config.mascot
            // Without it, it still comes out to hand its postcard over.
            && (self.config.mascot_always_visible || self.focusing() || self.postcard_waiting())
            && !self.companion.locked
            && !self.fullscreen
            && self.mascot.is_none()
            && !self.menu_open;
        if self.switching {
            if wanted {
                self.pause_companion();
            } else {
                self.suspend_companion();
            }
            return;
        }
        // On the dock it needs the dock at rest and left alone.
        let dock_ready = self.moving_since.is_none()
            && self.slide.target == 0.0
            && self.slide.value == 0.0
            && self.slide.is_settled()
            && !self.hovering
            && self.amount.value == 0.0
            && self.press.is_none()
            && self.drag.is_none()
            && !self.drag_over
            && self.preview.is_none()
            && self.group_view.is_none()
            && self.folder_stack.is_none();
        let context = if !wanted {
            None
        } else if dock_ready {
            self.dock_edge()
                .zip(self.stage.as_ref().map(|stage| stage.scale))
                // Owned by the dock's input window: always above the dock.
                .map(|(place, scale)| (place, scale, Some(self.input)))
        } else {
            None
        };
        let character = self.config.mascot_character;
        let Some((place, scale, owner)) = context else {
            self.suspend_companion();
            return;
        };
        let _ = motion;
        match self.reuse_companion(place, scale) {
            Ok(true) => return,
            Ok(false) => {}
            Err(error) => {
                self.companion_failed(&error);
                return;
            }
        }
        self.suspend_companion();
        if self
            .companion
            .retry_after
            .is_some_and(|after| Instant::now() < after)
        {
            return;
        }
        let entrance = std::mem::take(&mut self.companion.entrance);
        let working = self.focusing();
        let mail = !working && self.postcard_waiting();
        let built = (|| -> anyhow::Result<_> {
            let mut view = Companion::new(&self.gfx, character, place, scale, entrance, owner)?;
            view.carry(&self.gfx, mail)?;
            view.work(&self.gfx, working)?;
            let delay = view.set_motion(companion_motion())?;
            Ok((view, delay))
        })();
        match built {
            Ok((view, delay)) => {
                self.companion.view = Some(view);
                self.companion.retry_after = None;
                self.arm_companion(delay);
            }
            Err(error) => {
                self.companion_failed(&error);
            }
        }
    }

    fn pause_companion(&mut self) {
        if self.companion.paused_at.is_some()
            || (self.companion.view.is_none() && self.companion.due.is_none())
        {
            return;
        }
        let at = Instant::now();
        if let Some(view) = self.companion.view.as_mut() {
            if let Err(error) = view.pause() {
                self.companion_failed(&error);
                return;
            }
            self.companion.paused_at = Some(at);
        } else {
            self.companion.due = None;
        }
        // No timer or catch-up work while the switcher covers this companion.
        unsafe {
            let _ = KillTimer(Some(self.input), COMPANION_TIMER);
        }
    }

    fn reuse_companion(&mut self, place: Place, scale: f32) -> anyhow::Result<bool> {
        let Some(view) = self
            .companion
            .view
            .as_mut()
            .filter(|view| view.matches(self.config.mascot_character, place, scale))
        else {
            return Ok(false);
        };
        if let Some(at) = self.companion.paused_at {
            let now = Instant::now();
            let wait = self
                .companion
                .due
                .map(|due| due.saturating_duration_since(at));
            view.resume()?;
            self.companion.paused_at = None;
            let _ = now;
            self.arm_companion(wait);
        }
        self.update_still_companion()?;
        Ok(true)
    }

    /// With motion, the next act brings its laptop and its postcard up to
    /// date. Without it there is no next act.
    fn update_still_companion(&mut self) -> anyhow::Result<()> {
        if (self.companion.view.as_ref()).is_none_or(Companion::motion) {
            return Ok(());
        }
        let working = self.focusing();
        let mail = !working && self.postcard_waiting();
        if let Some(view) = self.companion.view.as_mut() {
            view.carry(&self.gfx, mail)?;
            view.work(&self.gfx, working)?;
        }
        Ok(())
    }

    fn arm_companion(&mut self, delay: Option<Duration>) {
        self.companion.due = delay.map(|delay| Instant::now() + delay);
        // SAFETY: Only our UI thread arms/removes this window's timer. WM_TIMER
        // is repeating at the API level; companion_tick kills it before work.
        unsafe {
            let _ = KillTimer(Some(self.input), COMPANION_TIMER);
            if let Some(delay) = delay
                && SetTimer(
                    Some(self.input),
                    COMPANION_TIMER,
                    delay.as_millis().clamp(10, u128::from(u32::MAX)) as u32,
                    None,
                ) == 0
            {
                self.companion_failed(&anyhow::anyhow!("no se pudo programar la mascota"));
            }
        }
    }

    fn companion_failed(&mut self, error: &anyhow::Error) {
        self.suspend_companion();
        // Never retry a broken graphics/window resource on each render frame.
        self.companion.retry_after = Some(Instant::now() + Duration::from_secs(60));
        muelle_shell::log::line(&format!("mascota permanente: {error:#}"));
    }

    pub(super) fn companion_tick(&mut self) -> anyhow::Result<()> {
        // SAFETY: Our own timer; stale queued messages do not advance an act.
        unsafe {
            let _ = KillTimer(Some(self.input), COMPANION_TIMER);
        }
        self.sync_companion();
        if self.companion.paused_at.is_some() || self.switching {
            return Ok(());
        }
        let Some(due) = self.companion.due else {
            return Ok(());
        };
        if let Some(remaining) = due.checked_duration_since(Instant::now()) {
            self.arm_companion(Some(remaining));
            return Ok(());
        }
        // Between two acts: midnight brings the next one.
        let working = self.focusing();
        // Its postcard waits until the work is done.
        let mail = !working && self.postcard_waiting();
        let result = self.companion.view.as_mut().map(|view| {
            view.carry(&self.gfx, mail)?;
            view.work(&self.gfx, working)?;
            view.advance(&self.gfx)
        });
        match result {
            Some(Ok(Next::Wait(delay))) => {
                self.arm_companion((delay != Duration::MAX).then_some(delay));
            }
            Some(Ok(Next::Travel)) => {}
            Some(Err(error)) => self.companion_failed(&error),
            None => {}
        }
        Ok(())
    }

    fn poke_companion(&mut self, poke: Poke) -> Option<Outside> {
        if self.companion.paused_at.is_some() || self.switching {
            return None;
        }
        let view = self.companion.view.as_mut()?;
        if poke == Poke::Menu {
            let (spot, scale) = (view.stands_at()?, view.scale());
            return Some(self.mascot_menu(spot, scale));
        }
        if let Some(spot) = view.hands_over().filter(|_| poke == Poke::Click) {
            let scale = view.scale();
            if let Err(error) = self.open_postcard(spot, scale) {
                crate::recovery::graphics_error(&error);
                muelle_shell::log::line(&format!("abrir la postal: {error:#}"));
            }
            return None;
        }
        match view.react(&self.gfx, poke) {
            // Its next act waits until the reaction is over.
            Ok(Some(time)) => {
                let until = Instant::now() + time;
                if self.companion.due.is_none_or(|due| due < until) {
                    self.arm_companion(Some(time));
                }
            }
            Ok(None) => {}
            Err(error) => self.companion_failed(&error),
        }
        None
    }

    /// Called by the existing power/settings notification path, never per
    /// animation frame. Saver and reduced-motion changes cancel the patrol.
    pub(super) fn refresh_companion_motion(&mut self) {
        if self.companion.paused_at.is_some()
            && self
                .companion
                .view
                .as_ref()
                .is_some_and(|view| view.motion() != companion_motion())
        {
            self.suspend_companion();
            self.sync_companion();
            return;
        }
        if let Some(view) = &mut self.companion.view {
            let enabled = companion_motion();
            if view.motion() != enabled {
                match view.set_motion(enabled) {
                    Ok(delay) => self.arm_companion(delay),
                    Err(error) => self.companion_failed(&error),
                }
            }
        }
    }

    pub(super) fn companion_locked(&mut self, locked: bool) {
        self.companion.locked = locked;
        self.suspend_companion();
        if !locked {
            self.sync_companion();
        }
    }
}

pub(super) fn companion_motion() -> bool {
    muelle_shell::system::animations_enabled() && !muelle_shell::system::energy_saver_on()
}

#[cfg(test)]
mod tests;
