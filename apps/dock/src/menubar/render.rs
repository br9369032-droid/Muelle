//! Building the bar visuals from its look.

use anyhow::Result;
use muelle_config::MenuBarIcon;
use muelle_shell::{accessories::Kind as AccessoryKind, status::Network, system};
use windows::{
    Foundation::TimeSpan,
    UI::Composition::{
        CompositionSpriteShape, ContainerVisual, SpriteVisual,
    },
    Win32::Foundation::RECT,
    core::{Interface, h},
};
use windows_numerics::{Vector2, Vector3};

use crate::{
    appearance,
    gfx::{Gfx, Ink, LabelBrush},
    scene::Theme,
};

use super::{
    Action, CIRCLE_GAP, CIRCLE_LINE, HEIGHT, HIT_SLOP, ICON_DIP, ICON_MARGIN, ICON_PRESSED_INSET,
    ITEM_GAP, Look, MONITOR_COLUMN_GAP, MONITOR_FONT, MONITOR_TUCK, MenuBar, PANEL_GAP,
    PANEL_SHADOW_MARGIN, Panel, PanelAction, SIDE_MARGIN, SQUARES_GAP, Span, animate_scale,
    geometry::{PanelGeometry, popup_surface},
    glyph, icon_side, icon_time,
    paint::{add_rounded_box, add_visual, retained_rounded_box, rgba},
    pressed_fill, volume_mixer,
    window::{HitZones, set_hit_zones},
};

/// How far the app's name rises above the middle of the bar, in DIPs: the
/// letters sit about this low in their line box at the bar's 13 DIP size.
const NAME_LIFT: f32 = 1.2;

impl MenuBar {
    /// The icon before the app's name, `side` pixels square, as it is while
    /// its menu is `open` or closed; if it `moves`, it gets there from the
    /// other state. The ring fills, Windows' squares turn, and all dip.
    fn menu_icon(
        &self,
        gfx: &Gfx,
        look: &Look,
        shown: MenuBarIcon,
        side: f32,
        open: bool,
        moves: bool,
    ) -> Result<ContainerVisual> {
        let c = &gfx.compositor;
        let scale = look.scale;
        let ink = if look.light {
            rgba(0, 0, 0, 220)
        } else {
            rgba(255, 255, 255, 240)
        };
        let middle = Vector3::new(side / 2.0, side / 2.0, 0.0);
        let icon = c.CreateContainerVisual()?;
        icon.SetSize(Vector2::new(side, side))?;
        icon.SetCenterPoint(middle)?;
        let parts = icon.Children()?;
        match shown {
            MenuBarIcon::Windows => {
                let gap = (SQUARES_GAP * scale).round().max(1.0);
                let square = ((side - gap) / 2.0).floor();
                for column in 0..2u8 {
                    for row in 0..2u8 {
                        add_rounded_box(
                            c,
                            &parts,
                            f32::from(column) * (square + gap),
                            f32::from(row) * (square + gap),
                            square,
                            square,
                            0.0,
                            ink,
                            None,
                        )?;
                    }
                }
                // A quarter turn lands on the same squares.
                if moves {
                    let turn = c.CreateScalarKeyFrameAnimation()?;
                    turn.InsertKeyFrame(0.0, if open { 0.0 } else { 90.0 })?;
                    turn.InsertKeyFrame(1.0, if open { 90.0 } else { 0.0 })?;
                    turn.SetDuration(icon_time())?;
                    icon.StartAnimation(h!("RotationAngleInDegrees"), &turn)?;
                }
            }
            MenuBarIcon::Macos => {
                let brush =
                    gfx.macos_icon_brush(side, if look.light { Ink::Dark } else { Ink::Light })?;
                add_visual(c, &parts, &brush.cast()?, 0.0, 0.0, side, side)?;
            }
            MenuBarIcon::Custom => {
                if let Some((_, image)) = &self.picture {
                    let brush = gfx.icon_brush(image, side as u32)?;
                    add_visual(c, &parts, &brush.cast()?, 0.0, 0.0, side, side)?;
                }
            }
            MenuBarIcon::Ring => {
                let line = CIRCLE_LINE * scale;
                let (ring, outline) = retained_rounded_box(
                    c,
                    &parts,
                    0.0,
                    0.0,
                    side,
                    side,
                    side / 2.0,
                    rgba(0, 0, 0, 0),
                    Some(ink),
                )?;
                // A line thicker than a border's, kept inside the circle.
                outline.SetOffset(Vector2::new(line / 2.0, line / 2.0))?;
                outline.SetSize(Vector2::new(side - line, side - line))?;
                outline.SetCornerRadius(Vector2::new((side - line) / 2.0, (side - line) / 2.0))?;
                ring.Shapes()?
                    .GetAt(0)?
                    .cast::<CompositionSpriteShape>()?
                    .SetStrokeThickness(line)?;
                // Solid while open: a disc that grows from its middle.
                let (disc, _) =
                    retained_rounded_box(c, &parts, 0.0, 0.0, side, side, side / 2.0, ink, None)?;
                disc.SetCenterPoint(middle)?;
                let rest = if open { 1.0 } else { 0.0 };
                disc.SetScale(Vector3::new(rest, rest, 1.0))?;
                if moves {
                    animate_scale(c, &disc.cast()?, &[(0.0, 1.0 - rest), (1.0, rest)])?;
                }
            }
        }
        if moves {
            animate_scale(c, &icon.cast()?, &[(0.0, 1.0), (0.4, ICON_DIP), (1.0, 1.0)])?;
        }
        Ok(icon)
    }

    pub(super) fn build(&mut self, gfx: &Gfx, look: &Look) -> Result<()> {
        let c = &gfx.compositor;
        let scale = look.scale;
        let px = |logical: f32| (logical * scale).round();
        let screen = look.screen;
        let (width, height) = ((screen.right - screen.left) as f32, px(HEIGHT));
        let panel_bottom = height + px(PANEL_GAP) + px(look.panel_height());
        let visual_height = if look.panel.is_some() {
            panel_bottom + px(PANEL_SHADOW_MARGIN)
        } else {
            height
        };
        let ink = if look.light { Ink::Dark } else { Ink::Light };

        let root = c.CreateContainerVisual()?;
        root.SetSize(Vector2 {
            X: width,
            Y: visual_height,
        })?;
        let layers = root.Children()?;
        // Without transparency the bar is solid, as macOS draws it with
        // "Reduce transparency".
        let theme = Theme::for_bar(appearance::Look {
            material: look.material,
            light: look.light,
            glass: look.glass,
        });
        let fills = look
            .tint
            .map_or(theme, |color| theme.tinted(color))
            .fills(gfx)?;
        for brush in &fills {
            let fill = c.CreateSpriteVisual()?;
            fill.SetSize(Vector2 {
                X: width,
                Y: height,
            })?;
            fill.SetBrush(brush)?;
            layers.InsertAtTop(&fill)?;
        }

        // `lift` raises an item above the middle of the bar.
        let place = |layers: &windows::UI::Composition::VisualCollection,
                     item: &LabelBrush,
                     left: f32,
                     lift: f32|
         -> Result<SpriteVisual> {
            let visual = c.CreateSpriteVisual()?;
            visual.SetSize(Vector2 {
                X: item.width,
                Y: item.height,
            })?;
            visual.SetOffset(Vector3 {
                X: left.round(),
                Y: ((height - item.height) / 2.0 - lift).round(),
                Z: 0.0,
            })?;
            visual.SetBrush(&item.brush)?;
            layers.InsertAtTop(&visual)?;
            Ok(visual)
        };

        self.zones.clear();
        let mut left_end = px(if look.widgets.circle {
            ICON_MARGIN
        } else {
            SIDE_MARGIN
        });
        let slop = px(HIT_SLOP);
        // The right edge of the icon, while it shows.
        let mut icon_end = None;
        self.icon_center = None;
        if look.widgets.circle {
            let shown = if look.widgets.icon == MenuBarIcon::Custom && self.picture.is_none() {
                MenuBarIcon::Ring
            } else {
                look.widgets.icon
            };
            let side = px(icon_side(shown));
            if look.held == Some(Action::SystemMenu) {
                let inset = px(ICON_PRESSED_INSET);
                add_rounded_box(
                    c,
                    &layers,
                    left_end - inset,
                    px(3.0),
                    side + inset * 2.0,
                    height - px(6.0),
                    (height - px(6.0)) / 2.0,
                    pressed_fill(look.light),
                    None,
                )?;
            }
            let open = look.held == Some(Action::SystemMenu);
            let was_open = self
                .look
                .as_ref()
                .is_some_and(|old| old.held == Some(Action::SystemMenu));
            let moves = open != was_open && system::animations_enabled();
            let top = ((height - side) / 2.0).round();
            let icon = self.menu_icon(gfx, look, shown, side, open, moves)?;
            icon.SetOffset(Vector3::new(left_end, top, 0.0))?;
            layers.InsertAtTop(&icon)?;
            self.icon_center = Some((left_end + side / 2.0, top + side / 2.0));
            left_end += side;
            icon_end = Some(left_end);
            if !look.app_name.is_empty() {
                left_end += px(CIRCLE_GAP);
            }
        }
        if !look.app_name.is_empty() {
            let name = gfx.text_brush_fitted(
                &look.app_name,
                scale,
                13.0,
                true,
                ink,
                px(220.0).min(width * 0.22),
            )?;
            // Centring the line box leaves the letters low, under the tall
            // ascent of Segoe UI: this centres the capitals on the icon.
            let visual = place(&layers, &name, left_end, px(NAME_LIFT))?;
            if look.dim_app {
                visual.SetOpacity(0.45)?;
            }
            left_end += name.width;
        }

        if let Some(lines) = &look.monitor {
            let brushes = lines
                .iter()
                .map(|line| gfx.text_brush_sized(line, scale, MONITOR_FONT, false, ink))
                .collect::<Result<Vec<_>>>()?;
            if self.monitor_widths.0 != scale {
                self.monitor_widths = (scale, [0.0; 2]);
            }
            for (column, pair) in brushes.chunks(2).enumerate() {
                let widest = pair.iter().map(|brush| brush.width).fold(0.0, f32::max);
                self.monitor_widths.1[column] = self.monitor_widths.1[column].max(widest);
            }
            let widths = self.monitor_widths.1;
            let zone_left = left_end + px(ITEM_GAP);
            let mut left = zone_left;
            for column in 0..2 {
                for (row, brush) in brushes[column * 2..column * 2 + 2].iter().enumerate() {
                    let top = if row == 0 {
                        height / 2.0 - brush.height + px(MONITOR_TUCK)
                    } else {
                        height / 2.0 - px(MONITOR_TUCK)
                    };
                    let visual = c.CreateSpriteVisual()?;
                    visual.SetSize(Vector2 {
                        X: brush.width,
                        Y: brush.height,
                    })?;
                    visual.SetOffset(Vector3 {
                        X: left.round(),
                        Y: top.round(),
                        Z: 0.0,
                    })?;
                    visual.SetBrush(&brush.brush)?;
                    layers.InsertAtTop(&visual)?;
                }
                left += widths[column];
                if column == 0 {
                    left += px(MONITOR_COLUMN_GAP);
                }
            }
            self.zones
                .push((zone_left - slop, left + slop, Action::SystemMonitor));
            left_end = left + px(ITEM_GAP);
        }

        // Concentration time left, where the phrase used to stand.
        if let Some(focus) = &look.focus {
            let label = gfx.text_brush_fitted(
                focus,
                scale * f32::from(look.widgets.clock_size) / 13.0,
                13.0,
                false,
                ink,
                px(220.0).min(width * 0.3),
            )?;
            let at = left_end + px(ITEM_GAP);
            place(&layers, &label, at, 0.0)?;
            left_end = at + label.width;
        }
        let _ = left_end;

        // Right side, from the edge inward.
        let mut right = width - px(SIDE_MARGIN);
        let status = look.status;
        // One chosen size for everything here, text included.
        let size = scale * f32::from(look.widgets.icon_size) / 15.0;
        let spacing = f32::from(look.widgets.icon_spacing);
        let gap = px(spacing);
        // Neighbouring click zones never overlap.
        let reach = slop.min((gap / 2.0).floor());
        let symbol = |layers: &[(char, f32)]| gfx.glyph_brush(layers, size, ink);
        // The bell, the headphones and the switches fill more of their box
        // than the other glyphs, and a tray bitmap less: evened out.
        let tall = |glyph: char| gfx.glyph_brush(&[(glyph, 1.0)], size * 0.87, ink);
        let mut items: Vec<(LabelBrush, Action)> = Vec::new();
        // The notification bell, when chosen, takes the very end of the bar.
        if look.widgets.notifications {
            items.push((
                gfx.notification_bell_brush(
                    glyph::bell(look.notifications_silenced),
                    size * 0.87,
                    ink,
                    look.unread_notifications,
                )?,
                Action::Notifications,
            ));
        }
        items.push((
            gfx.text_brush(
                &look.clock,
                scale * f32::from(look.widgets.clock_size) / 13.0,
                false,
                ink,
            )?,
            Action::Clock,
        ));
        items.push((
            gfx.control_center_brush(size * 0.82, ink)?,
            Action::QuickSettings,
        ));
        // Privacy indicators, as the Windows tray shows them: something is
        // using the microphone or camera right now.
        let privacy = status.privacy;
        for (on, glyph, action) in [
            (privacy.microphone, glyph::MICROPHONE, Action::Microphone),
            (privacy.camera, glyph::CAMERA, Action::Camera),
        ] {
            if on {
                items.push((symbol(&[(glyph, 1.0)])?, action));
            }
        }
        if status.buttons.search {
            items.push((symbol(&[(glyph::SEARCH, 1.0)])?, Action::Search));
        }
        if status.bluetooth_on {
            items.push((symbol(&[(glyph::BLUETOOTH, 1.0)])?, Action::Bluetooth));
        }
        // The control center already opens all of quick settings: the network
        // icon goes straight to the list of networks (issue #55).
        match status.network {
            Network::Wifi { bars, has_internet } => {
                items.push((
                    gfx.wifi_brush(bars, has_internet, size, ink)?,
                    Action::Network,
                ));
            }
            Network::Ethernet => {
                items.push((symbol(&[(glyph::ETHERNET, 1.0)])?, Action::Network));
            }
            Network::Offline => {
                items.push((symbol(&[(glyph::OFFLINE, 1.0)])?, Action::Network));
            }
            Network::Airplane => {
                items.push((symbol(&[(glyph::AIRPLANE, 1.0)])?, Action::Network));
            }
        }
        if let Some(volume) = status.volume {
            let speaker = if volume.muted {
                glyph::MUTE
            } else {
                glyph::VOLUME[usize::from(volume.level.min(3))]
            };
            items.push((symbol(&[(speaker, 1.0)])?, Action::Sound));
        }
        let mut battery_label = None;
        if let Some(battery) = look.battery {
            // Percentage number plus a small battery; both turn red when low.
            battery_label = Some((
                items.len(),
                gfx.battery_label_brush(battery.percent, size, ink)?,
            ));
            items.push((
                gfx.battery_brush(battery.percent, battery.charging, battery.saver, size, ink)?,
                Action::Power,
            ));
        }
        let mut accessory_labels = Vec::new();
        for device in look.accessories.into_iter().flatten().rev() {
            let value = device
                .percent
                .map_or_else(|| "—".to_owned(), |percent| format!("{percent}%"));
            accessory_labels.push((items.len(), gfx.text_brush(&value, size, false, ink)?));
            let icon = match device.kind {
                AccessoryKind::Mouse => glyph::MOUSE,
                AccessoryKind::Keyboard => glyph::KEYBOARD,
                AccessoryKind::Headset => glyph::HEADSET,
            };
            let item = match device.kind {
                AccessoryKind::Headset => tall(icon)?,
                AccessoryKind::Mouse | AccessoryKind::Keyboard => symbol(&[(icon, 1.0)])?,
            };
            items.push((item, Action::AccessoryIndicator));
        }
        if let Some(language) = &look.input {
            items.push((gfx.input_brush(language, size, ink)?, Action::InputLanguage));
        }
        for icon in look.tray.icons().iter().rev() {
            let side = (15.0 * size).round();
            items.push((
                LabelBrush {
                    brush: gfx.icon_brush(&icon.image, side as u32)?,
                    width: side,
                    height: side,
                },
                Action::TrayIcon(icon.id),
            ));
        }
        // The notification area (antivirus, OneDrive, apps in the background)
        // lives only in the hidden taskbar; this arrow opens its flyout.
        items.push((symbol(&[(glyph::HIDDEN_ICONS, 1.0)])?, Action::HiddenIcons));
        if status.buttons.task_view {
            items.push((symbol(&[(glyph::TASK_VIEW, 1.0)])?, Action::TaskView));
        }
        if status.buttons.widgets {
            items.push((symbol(&[(glyph::WIDGETS, 1.0)])?, Action::Widgets));
        }
        let mut speaker = None;
        for (index, (item, action)) in items.iter().enumerate() {
            let zone_right = right;
            if let Some((_, label)) = battery_label
                .iter()
                .chain(accessory_labels.iter())
                .find(|(item_index, _)| *item_index == index)
            {
                right -= label.width;
                place(&layers, label, right, 0.0)?;
                right -= (6.0 * size).round();
            }
            let left = right - item.width;
            place(&layers, item, left, 0.0)?;
            if *action == Action::Sound {
                speaker = Some((left, left + item.width));
            }
            // The battery icon and its percentage form one control.
            // Accessory readings are passive status indicators, not controls.
            if *action != Action::AccessoryIndicator {
                self.zones.push((left - reach, zone_right + reach, *action));
            }
            right = left - gap;
        }

        // From the screen's edge, as macOS's Apple menu, so a flick of the
        // pointer into the corner finds it.
        if let Some(end) = icon_end.filter(|_| look.widgets.circle_menu) {
            self.zones.push((
                0.0,
                end + px(ICON_PRESSED_INSET).max(slop),
                Action::SystemMenu,
            ));
        }

        self.panel_hits.clear();
        self.volume_controls = None;
        self.app_volume_controls.clear();
        self.app_tip_zones.clear();
        self.panel_visual = None;
        self.panel_span = Span::default();
        // The icon the open panel hangs from, if it is one of the icons'.
        let icon_zone = match look.panel {
            Some(Panel::Volume) => speaker.filter(|_| look.status.volume.is_some()),
            _ => None,
        };
        self.icon_row_span = Span::default();
        if let Some((left, right)) = icon_zone {
            let center = (left + right) / 2.0;
            let layout = volume_mixer::vertical_volume_layout(
                center,
                width,
                look.scale,
                look.app_sessions.len(),
                look.volume_mixer_expanded,
            );
            let panel_top = height + px(PANEL_GAP);
            let panel_h = px(look.panel_height());
            let theme = look.popup_theme();
            let panel_group = c.CreateContainerVisual()?;
            let panel_layers = panel_group.Children()?;

            // Master capsule stays 100% original (44x180).
            let master_geometry = PanelGeometry::new(layout.master, panel_top, look);
            let master_content = popup_surface(
                gfx,
                theme,
                &panel_layers,
                master_geometry,
                panel_h,
                layout.master.width() / 2.0,
            )?;
            self.draw_volume_capsule(gfx, &master_content, master_geometry, 180.0)?;
            let mut bounding_span = layout.master;

            let prev_panel = self.look.as_ref().and_then(|prev| prev.panel);
            let prev_volume = self
                .look
                .as_ref()
                .filter(|prev| prev.panel == Some(Panel::Volume));
            let prev_had_apps = prev_volume.map(|prev| !prev.app_sessions.is_empty());
            let prev_expanded = prev_volume.map(|prev| prev.volume_mixer_expanded);

            // Detached side tab or expanded per-app mixer surface.
            if !look.app_sessions.is_empty() {
                let mixer_group = c.CreateContainerVisual()?;
                let mixer_layers = mixer_group.Children()?;
                if let Some(mixer_span) = layout.mixer {
                    let mixer_geometry = PanelGeometry::new(mixer_span, panel_top, look);
                    let mixer_radius = px(22.0);
                    let mixer_content = popup_surface(
                        gfx,
                        theme,
                        &mixer_layers,
                        mixer_geometry,
                        panel_h,
                        mixer_radius,
                    )?;
                    let animate_apps = prev_expanded == Some(false) && look.volume_mixer_expanded;
                    self.draw_detached_app_mixer(
                        gfx,
                        &mixer_content,
                        mixer_geometry,
                        look,
                        layout.side,
                        animate_apps,
                    )?;
                    bounding_span.left = bounding_span.left.min(mixer_span.left);
                    bounding_span.right = bounding_span.right.max(mixer_span.right);
                    if system::animations_enabled()
                        && prev_panel == look.panel
                        && prev_expanded == Some(false)
                    {
                        let _ = volume_mixer::animate_detached_mixer_expand(
                            gfx,
                            &mixer_group,
                            layout,
                            panel_top,
                            panel_h,
                            mixer_radius,
                            look.scale,
                        );
                    }
                } else {
                    let tab_top = panel_top + layout.tab_top_offset;
                    let tab_geometry = PanelGeometry::new(layout.tab, tab_top, look);
                    let tab_content = popup_surface(
                        gfx,
                        theme,
                        &mixer_layers,
                        tab_geometry,
                        layout.tab_height,
                        layout.tab.width() / 2.0,
                    )?;
                    self.draw_detached_mixer_tab(gfx, &tab_content, tab_geometry, layout.side)?;
                    bounding_span.left = bounding_span.left.min(layout.tab.left);
                    bounding_span.right = bounding_span.right.max(layout.tab.right);
                    if system::animations_enabled() && prev_panel == look.panel {
                        if prev_had_apps == Some(false) {
                            let _ = volume_mixer::animate_detached_tab_appear(
                                gfx,
                                &mixer_group,
                                layout.side,
                                px(6.0),
                            );
                        } else if prev_expanded == Some(true) {
                            let _ = volume_mixer::animate_detached_tab_settle(gfx, &mixer_group);
                        }
                    }
                }
                panel_layers.InsertAtTop(&mixer_group)?;
            }

            layers.InsertAtTop(&panel_group)?;
            if system::animations_enabled() && prev_panel != look.panel {
                let anchor_x = center.clamp(
                    bounding_span.left + px(16.0),
                    bounding_span.right - px(16.0),
                );
                let _ = animate_volume_enter(
                    gfx,
                    &panel_group,
                    anchor_x,
                    height,
                    px(6.0),
                    layout.mixer.is_none(),
                );
            }
            self.panel_visual = Some(panel_group);
            self.panel_span = bounding_span;
            self.icon_row_span = Span {
                left: bounding_span.left.min(left),
                right: bounding_span.right.max(right),
            };
        }
        // While the slider is open, a click on the speaker reaches the bar
        // (to close it) instead of dismissing it first from the hook.
        let (speaker_left, speaker_right) = icon_zone.unwrap_or_default();
        if let Some(drag) = self.volume_drag {
            let new_span = self.panel_hits.iter().find_map(|hit| match hit.action {
                PanelAction::Volume(span) => Some(span),
                _ => None,
            });
            if new_span != Some(drag) {
                self.release_volume(None)?;
            }
        }
        if let Some((drag_idx, drag_track)) = self.app_volume_drag {
            let new_track = self.panel_hits.iter().find_map(|hit| match hit.action {
                PanelAction::AppVolume(idx, track) if idx == drag_idx => Some(track),
                _ => None,
            });
            if new_track != Some(drag_track) {
                self.release_app_volume(None);
            }
        }
        self.surface.SetSize(Vector2 {
            X: width,
            Y: visual_height,
        })?;
        let contents = self.surface.Children()?;
        contents.RemoveAll()?;
        contents.InsertAtTop(&root)?;
        self.visual_height = if self.panel_span.width() > 0.0 {
            visual_height
        } else {
            height
        } as i32;
        self.bounds = RECT {
            bottom: screen.top + height as i32,
            ..screen
        };
        self.scale = scale;
        let clickable_height = if self.panel_span.width() > 0.0 {
            panel_bottom
        } else {
            height
        };
        let span = |left: f32, right: f32| (screen.left + left as i32, screen.left + right as i32);
        set_hit_zones(
            self.hwnd.0 as isize,
            Some(HitZones {
                bar_top: screen.top,
                bar_bottom: screen.top + height as i32,
                panel: span(self.panel_span.left, self.panel_span.right),
                panel_bottom: screen.top + clickable_height as i32,
                speaker: span(speaker_left, speaker_right),
            }),
        );
        self.place()
    }

}

fn animate_volume_enter(
    gfx: &Gfx,
    visual: &ContainerVisual,
    anchor_x: f32,
    anchor_y: f32,
    lift_px: f32,
    vertical_only: bool,
) -> Result<()> {
    let c = &gfx.compositor;
    visual.SetCenterPoint(Vector3::new(anchor_x, anchor_y, 0.0))?;
    let ease =
        c.CreateCubicBezierEasingFunction(Vector2::new(0.22, 1.0), Vector2::new(0.36, 1.0))?;

    let motion = TimeSpan {
        Duration: 210 * 10_000,
    };
    let scale = c.CreateVector3KeyFrameAnimation()?;
    scale.SetDuration(motion)?;
    scale.InsertKeyFrame(
        0.0,
        Vector3::new(if vertical_only { 1.0 } else { 0.92 }, 0.86, 1.0),
    )?;
    scale.InsertKeyFrameWithEasingFunction(1.0, Vector3::new(1.0, 1.0, 1.0), &ease)?;

    let slide = c.CreateScalarKeyFrameAnimation()?;
    slide.SetDuration(motion)?;
    slide.InsertKeyFrame(0.0, -lift_px)?;
    slide.InsertKeyFrameWithEasingFunction(1.0, 0.0, &ease)?;

    let fade = c.CreateScalarKeyFrameAnimation()?;
    fade.SetDuration(TimeSpan {
        Duration: 130 * 10_000,
    })?;
    fade.InsertKeyFrame(0.0, 0.0)?;
    fade.InsertKeyFrameWithEasingFunction(1.0, 1.0, &ease)?;

    visual.StartAnimation(h!("Scale"), &scale)?;
    visual.StartAnimation(h!("Offset.Y"), &slide)?;
    visual.StartAnimation(h!("Opacity"), &fade)?;
    Ok(())
}
