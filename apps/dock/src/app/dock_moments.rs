//! What the Dock tells without the menu bar: the mascot's reactions to the
//! network.

use std::time::{Duration, Instant};

use muelle_shell::status::{self, Network, NetworkWatch};
use windows::Win32::UI::WindowsAndMessaging::{KillTimer, SetTimer};

use super::{App, DOCK_NETWORK_TIMER, STATUS_NETWORK_CHANGED};
use crate::{mascot::Act, menubar::OFFLINE_GRACE};

#[derive(Default)]
pub(super) struct State {
    network: Option<NetworkWatch>,
    online: Option<bool>,
    offline_since: Option<Instant>,
    offline_told: bool,
}

impl App {
    /// Starts or stops what has to be told here, as the settings are now.
    pub(super) fn sync_dock_moments(&mut self) {
        let told = self.tells_network();
        if told {
            if self.dock_moments.network.is_none() {
                self.dock_moments.network =
                    NetworkWatch::new(self.input.0 as isize, STATUS_NETWORK_CHANGED);
            }
            self.watch_dock_network();
        } else {
            self.dock_moments.network = None;
            self.forget_dock_network();
        }
    }

    fn tells_network(&self) -> bool {
        self.config.mascot && !self.config.menu_bar
    }

    fn forget_dock_network(&mut self) {
        let state = &mut self.dock_moments;
        state.online = None;
        state.offline_told = false;
        if state.offline_since.take().is_some() {
            // SAFETY: A timer on our own window.
            unsafe {
                let _ = KillTimer(Some(self.input), DOCK_NETWORK_TIMER);
            }
        }
    }

    /// The network gone for a few seconds, or back after that, as the bar's
    /// `watch_network`: brief drops say nothing.
    pub(super) fn watch_dock_network(&mut self) {
        if !self.tells_network() {
            return;
        }
        let online = !matches!(status::network(), Network::Offline | Network::Airplane);
        let state = &mut self.dock_moments;
        let before = state.online.replace(online);
        if online {
            let told = std::mem::take(&mut state.offline_told);
            if state.offline_since.take().is_some() {
                // SAFETY: A timer on our own window.
                unsafe {
                    let _ = KillTimer(Some(self.input), DOCK_NETWORK_TIMER);
                }
            }
            if told {
                self.perform_on_dock(Act::Online);
            }
        } else if before == Some(true) {
            state.offline_since = Some(Instant::now());
            // SAFETY: A timer on our own window.
            unsafe {
                SetTimer(
                    Some(self.input),
                    DOCK_NETWORK_TIMER,
                    OFFLINE_GRACE.as_millis() as u32,
                    None,
                );
            }
        } else if !state.offline_told
            && state
                .offline_since
                .is_some_and(|since| since.elapsed() + Duration::from_millis(250) >= OFFLINE_GRACE)
        {
            state.offline_told = true;
            // SAFETY: A timer on our own window.
            unsafe {
                let _ = KillTimer(Some(self.input), DOCK_NETWORK_TIMER);
            }
            self.perform_on_dock(Act::Offline);
        }
    }

    /// The mascot acts along the Dock's rim.
    pub(super) fn perform_on_dock(&mut self, act: Act) {
        if !self.can_perform() {
            return;
        }
        if let Some(place) = self.dock_edge() {
            self.perform(act, place);
        }
    }

    /// The network watcher fired.
    pub(super) fn dock_network_changed(&mut self) -> anyhow::Result<()> {
        self.watch_dock_network();
        Ok(())
    }
}
