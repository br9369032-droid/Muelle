//! Geometry and surface drawing for the menu bar's popups.

use anyhow::Result;
use windows::{
    UI::{
        Color,
        Composition::{
            CompositionBrush, Compositor, SpriteVisual, VisualCollection,
        },
    },
    core::Interface,
};
use windows_numerics::{Vector2, Vector3};

use crate::{gfx::{Gfx, Ink}, scene::Theme};

use super::{Look, Panel, PanelAction, PanelHit, Span, paint::rgba};

#[derive(Clone, Copy)]
pub(crate) struct PanelGeometry {
    pub(crate) left: f32,
    pub(crate) top: f32,
    pub(crate) width: f32,
    pub(crate) scale: f32,
    pub(crate) light: bool,
}

impl PanelGeometry {
    pub(super) fn new(span: Span, top: f32, look: &Look) -> Self {
        Self {
            left: span.left,
            top,
            width: span.width(),
            scale: look.scale,
            light: look.light,
        }
    }

    pub(super) fn hit(
        self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        action: PanelAction,
    ) -> PanelHit {
        let left = self.left + x;
        let top = self.top + y;
        PanelHit {
            bounds: (left, top, left + width, top + height),
            action,
        }
    }

    pub(super) fn px(self, logical: f32) -> f32 {
        (logical * self.scale).round()
    }
    pub(super) fn ink(self) -> Ink {
        if self.light { Ink::Dark } else { Ink::Light }
    }
    pub(super) fn control_fill(self) -> Color {
        if self.light {
            rgba(0, 0, 0, 18)
        } else {
            rgba(255, 255, 255, 27)
        }
    }
    pub(super) fn border(self) -> Color {
        if self.light {
            rgba(35, 57, 83, 31)
        } else {
            rgba(223, 237, 255, 37)
        }
    }
}

/// The panel that can stay open with what the bar can show now: the volume
/// capsule needs an output device.
pub(super) fn available_panel(open: Option<Panel>, has_volume: bool) -> Option<Panel> {
    match open {
        Some(Panel::Volume) if !has_volume => None,
        other => other,
    }
}

pub(super) fn toggle_panel(open: Option<Panel>, clicked: Panel) -> Option<Panel> {
    (open != Some(clicked)).then_some(clicked)
}

pub(super) fn panel_span(trigger: Span, screen_width: f32, desired: f32) -> Span {
    let width = desired.max(trigger.width()).min(screen_width);
    let left = ((trigger.left + trigger.right - width) / 2.0)
        .clamp(0.0, screen_width - width)
        .round();
    Span {
        left,
        right: left + width,
    }
}

pub(crate) fn popup_surface(
    gfx: &Gfx,
    theme: Theme,
    layers: &VisualCollection,
    geometry: PanelGeometry,
    height: f32,
    radius: f32,
) -> Result<VisualCollection> {
    let c = &gfx.compositor;
    let size = Vector2::new(geometry.width, height);
    let panel = theme.panel(gfx, size, radius, geometry.scale)?;
    let popup = c.CreateContainerVisual()?;
    popup.SetSize(size)?;
    popup.SetOffset(Vector3::new(geometry.left.round(), geometry.top, 0.0))?;
    let children = popup.Children()?;
    let mask = c.CreateNineGridBrush()?;
    mask.SetSource(&gfx.rounded_mask(radius)?)?;
    mask.SetInsets(radius.ceil() + 1.0)?;
    children.InsertAtTop(&panel_shadow(c, &mask.cast()?, size, geometry)?)?;
    children.InsertAtTop(&panel)?;
    layers.InsertAtTop(&popup)?;
    Ok(children)
}

pub(super) fn panel_shadow(
    c: &Compositor,
    mask: &CompositionBrush,
    size: Vector2,
    geometry: PanelGeometry,
) -> Result<SpriteVisual> {
    let shadow = c.CreateDropShadow()?;
    shadow.SetMask(mask)?;
    shadow.SetBlurRadius(geometry.px(12.0))?;
    shadow.SetOffset(Vector3::new(0.0, geometry.px(5.0), 0.0))?;
    shadow.SetColor(rgba(0, 0, 0, 92))?;
    let host = c.CreateSpriteVisual()?;
    host.SetSize(size)?;
    host.SetShadow(&shadow)?;
    Ok(host)
}
