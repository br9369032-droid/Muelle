//! The menu bar's volume capsule popup.

use anyhow::Result;
use muelle_shell::status::Volume;
use windows::{UI::Composition::VisualCollection, core::Interface};

use crate::gfx::Gfx;

use super::{
    MenuBar, PanelAction, PanelHit, VolumeControls, VolumeTrack,
    geometry::PanelGeometry,
    glyph,
    paint::{add_rounded_box, add_visual, retained_rounded_box, rgba},
};

/// Mutable surface state borrowed by `MenuBar` while drawing the capsule.
pub(crate) struct VolumeCanvas<'a> {
    pub(crate) panel_hits: &'a mut Vec<PanelHit>,
    pub(crate) volume_controls: &'a mut Option<VolumeControls>,
    pub(crate) volume_target: Option<u8>,
    pub(crate) volume: Option<Volume>,
    pub(crate) capsule_height: f32,
}

impl MenuBar {
    pub(super) fn draw_volume_capsule(
        &mut self,
        gfx: &Gfx,
        layers: &VisualCollection,
        geometry: PanelGeometry,
        capsule_height: f32,
    ) -> Result<()> {
        let mut canvas = VolumeCanvas {
            panel_hits: &mut self.panel_hits,
            volume_controls: &mut self.volume_controls,
            volume_target: self.volume_target,
            volume: self.status.volume,
            capsule_height,
        };
        canvas.draw_volume_capsule(gfx, layers, geometry)
    }
}

impl VolumeCanvas<'_> {
    fn draw_volume_capsule(
        &mut self,
        gfx: &Gfx,
        layers: &VisualCollection,
        geometry: PanelGeometry,
    ) -> Result<()> {
        let px = |v| geometry.px(v);
        let c = &gfx.compositor;
        let ink = geometry.ink();
        if let Some(volume) = self.volume {
            let symbol = if volume.muted {
                glyph::MUTE
            } else {
                glyph::VOLUME[volume.level.min(3) as usize]
            };
            let mute_y = px(self.capsule_height - 25.0);
            let label = gfx.glyph_brush(&[(symbol, 1.0)], geometry.scale, ink)?;
            add_visual(
                c,
                layers,
                &label.brush.cast()?,
                (geometry.width - label.width) / 2.0,
                mute_y - label.height / 2.0,
                label.width,
                label.height,
            )?;
            self.panel_hits.push(geometry.hit(
                (geometry.width - px(28.0)) / 2.0,
                mute_y - px(14.0),
                px(28.0),
                px(28.0),
                PanelAction::Mute,
            ));
            let left = (geometry.width - px(4.0)) / 2.0;
            let top = px(34.0);
            let height = px((self.capsule_height - 84.0).max(48.0));
            let percent = self.volume_target.unwrap_or(volume.percent);
            add_rounded_box(
                c,
                layers,
                left,
                top,
                px(4.0),
                height,
                px(2.0),
                geometry.control_fill(),
                None,
            )?;
            let (_, fill) = retained_rounded_box(
                c,
                layers,
                left,
                top,
                px(4.0),
                height,
                px(2.0),
                if geometry.light {
                    rgba(40, 48, 58, 220)
                } else {
                    rgba(240, 244, 250, 235)
                },
                None,
            )?;
            let label =
                gfx.text_brush_sized(&format!("{percent}%"), geometry.scale, 10.5, false, ink)?;
            let value = add_visual(
                c,
                layers,
                &label.brush.cast()?,
                (geometry.width - label.width) / 2.0,
                px(12.0),
                label.width,
                label.height,
            )?;
            value.SetOpacity(0.8)?;
            let mut controls = VolumeControls {
                fill,
                value: Some(value),
                geometry,
                length: height,
                horizontal: false,
                center_x: None,
                position_percent: None,
                label_percent: percent,
            };
            controls.move_to(percent)?;
            *self.volume_controls = Some(controls);
            self.panel_hits.push(geometry.hit(
                (geometry.width - px(28.0)) / 2.0,
                top - px(8.0),
                px(28.0),
                height + px(16.0),
                PanelAction::Volume(VolumeTrack {
                    start: geometry.top + top + height,
                    end: geometry.top + top,
                    across: geometry.left + geometry.width / 2.0,
                    horizontal: false,
                }),
            ));
        }
        Ok(())
    }

}
