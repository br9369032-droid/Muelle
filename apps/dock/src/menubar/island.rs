//! Geometry and drawing of the island's triggers and popups, shared by the
//! bar and its copies.

use anyhow::Result;
use windows::{
    UI::{
        Color,
        Composition::{
            CompositionBrush, CompositionSurfaceBrush, Compositor, ShapeVisual, SpriteVisual,
            VisualCollection,
        },
    },
    core::Interface,
};
use windows_numerics::{Vector2, Vector3};

use crate::{
    gfx::{Gfx, Ink, LabelBrush},
    media::Track,
    scene::Theme,
    strings,
};

use super::{
    BUBBLE_MUSIC_WIDTH, BUBBLE_VERTICAL_INSET, Island, IslandAction, IslandHit, Look, Span,
    paint::{add_rounded_box, add_visual, rgba},
};

#[derive(Clone, Copy)]
pub(crate) struct IslandGeometry {
    pub(crate) left: f32,
    pub(crate) top: f32,
    pub(crate) width: f32,
    pub(crate) scale: f32,
    pub(crate) light: bool,
}

impl IslandGeometry {
    pub(super) fn new(span: Span, top: f32, look: &Look) -> Self {
        Self {
            left: span.left,
            top,
            width: span.width(),
            scale: look.scale,
            light: look.light,
        }
    }

    pub(super) fn for_island_popup(span: Span, top: f32, look: &Look) -> Self {
        Self {
            light: look.island_popup_light(),
            ..Self::new(span, top, look)
        }
    }

    pub(super) fn hit(
        self,
        x: f32,
        y: f32,
        width: f32,
        height: f32,
        action: IslandAction,
    ) -> IslandHit {
        let left = self.left + x;
        let top = self.top + y;
        IslandHit {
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

pub(super) fn toggle_panel(open: Option<Island>, clicked: Island) -> Option<Island> {
    (open != Some(clicked)).then_some(clicked)
}

pub(super) fn available_panel(
    open: Option<Island>,
    music: bool,
    volume: bool,
) -> Option<Island> {
    open.filter(|island| match island {
        Island::Music => music,
        Island::Volume => volume,
        // Drawn only while the shelf is on; otherwise the bar closes it.
        Island::Notice | Island::Shelf => true,
    })
}

#[cfg(test)]
pub(super) fn trigger_layout(
    bounds: Span,
    center: f32,
    scale: f32,
    music: bool,
) -> Option<Span> {
    let px = |v: f32| (v * scale).round();
    trigger_layout_sized(bounds, center, scale, music.then(|| px(214.0)))
}

/// The music trigger, centred on `center` as far as `bounds` allows, at the
/// width the track's title wants; `None` without a track, or when the free
/// room is too narrow to show anything worth clicking.
pub(super) fn trigger_layout_sized(
    bounds: Span,
    center: f32,
    scale: f32,
    music_desired: Option<f32>,
) -> Option<Span> {
    let px = |v: f32| (v * scale).round();
    let desired = music_desired?.clamp(px(92.0), px(214.0));
    let width = bounds.width().min(desired);
    if width < px(42.0) {
        return None;
    }
    let left = (center - width / 2.0)
        .clamp(bounds.left, (bounds.right - width).max(bounds.left))
        .round();
    Some(Span {
        left,
        right: left + width,
    })
}

/// The music bubble, against the right end of `bounds` (by the status
/// icons); `None` without a track, or when the room is too narrow.
pub(super) fn bubble_trigger_layout(
    bounds: Span,
    scale: f32,
    music_width: Option<f32>,
) -> Option<Span> {
    let px = |v: f32| (v * scale).round();
    let desired = music_width?.clamp(px(36.0), px(BUBBLE_MUSIC_WIDTH));
    let width = bounds.width().min(desired);
    if width < px(36.0) {
        return None;
    }
    let left = (bounds.right - width).max(bounds.left).round();
    Some(Span {
        left,
        right: left + width,
    })
}

/// Moves the laid out trigger to be centred on `middle`, as far as the
/// free room from `left` to `right` allows.
pub(super) fn move_trigger(
    trigger: Option<Span>,
    left: f32,
    right: f32,
    middle: f32,
) -> Option<Span> {
    let span = trigger?;
    let width = span.width();
    let by = (middle - width / 2.0)
        .clamp(left, (right - width).max(left))
        .round()
        - span.left;
    Some(Span {
        left: span.left + by,
        right: span.right + by,
    })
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

pub(super) fn bubble_panel_span(anchor: Span, screen_width: f32, desired: f32) -> Span {
    let width = desired.max(anchor.width()).min(screen_width);
    let left = (anchor.right - width)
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
    geometry: IslandGeometry,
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
    children.InsertAtTop(&island_shadow(c, &mask.cast()?, size, geometry)?)?;
    children.InsertAtTop(&panel)?;
    layers.InsertAtTop(&popup)?;
    Ok(children)
}

pub(super) fn island_shadow(
    c: &Compositor,
    mask: &CompositionBrush,
    size: Vector2,
    geometry: IslandGeometry,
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

pub(super) fn island_surface(
    gfx: &Gfx,
    look: &Look,
    layers: &VisualCollection,
    geometry: IslandGeometry,
    island_height: f32,
) -> Result<VisualCollection> {
    let c = &gfx.compositor;
    let px = |v| geometry.px(v);
    let island_left = geometry.left;
    let island_width = geometry.width;
    let scale = geometry.scale;
    let size = Vector2::new(island_width, island_height);
    let island = c.CreateContainerVisual()?;
    island.SetSize(size)?;
    island.SetOffset(Vector3::new(island_left.round(), 0.0, 0.0))?;
    let content = island.Children()?;
    let silhouette = gfx.island_mask(island_width, island_height, scale)?;
    content.InsertAtTop(&island_shadow(c, &silhouette.cast()?, size, geometry)?)?;

    let tint = match (look.light, look.glass.is_translucent()) {
        (true, true) => rgba(247, 249, 252, 243),
        (false, true) => rgba(7, 9, 13, 242),
        (true, false) => rgba(247, 249, 252, 255),
        (false, false) => rgba(10, 12, 17, 255),
    };
    if look.glass.has_backdrop() {
        // The backdrop cannot be used as a mask-brush source. Inset its
        // rounded clip so it stays entirely inside the curved silhouette.
        let inset = (12.0 * scale)
            .min(island_width / 5.0)
            .min(island_height / 2.0);
        let glass_width = island_width - inset * 2.0;
        let glass = c.CreateContainerVisual()?;
        glass.SetSize(Vector2 {
            X: glass_width,
            Y: island_height,
        })?;
        glass.SetOffset(Vector3 {
            X: inset,
            Y: 0.0,
            Z: 0.0,
        })?;
        let outline = c.CreateRoundedRectangleGeometry()?;
        let lift = px(22.0);
        outline.SetSize(Vector2 {
            X: glass_width,
            Y: island_height + lift,
        })?;
        outline.SetOffset(Vector2 { X: 0.0, Y: -lift })?;
        outline.SetCornerRadius(Vector2 { X: lift, Y: lift })?;
        glass.SetClip(&c.CreateGeometricClipWithGeometry(&outline)?)?;
        add_visual(
            c,
            &glass.Children()?,
            &c.CreateHostBackdropBrush()?.cast()?,
            0.0,
            0.0,
            glass_width,
            island_height,
        )?;
        content.InsertAtTop(&glass)?;
    }
    let masked = c.CreateMaskBrush()?;
    masked.SetSource(&c.CreateColorBrushWithColor(tint)?)?;
    masked.SetMask(&silhouette)?;
    add_visual(
        c,
        &content,
        &masked.cast()?,
        0.0,
        0.0,
        island_width,
        island_height,
    )?;

    layers.InsertAtTop(&island)?;
    Ok(content)
}

pub(super) fn bubble_surface(
    gfx: &Gfx,
    look: &Look,
    layers: &VisualCollection,
    geometry: IslandGeometry,
    bar_height: f32,
) -> Result<(VisualCollection, f32)> {
    let c = &gfx.compositor;
    let inset_y = geometry.px(BUBBLE_VERTICAL_INSET);
    let pill_height = (bar_height - 2.0 * inset_y).max(1.0);
    let radius = pill_height / 2.0;
    let size = Vector2::new(geometry.width, pill_height);
    let bubble = c.CreateContainerVisual()?;
    bubble.SetSize(size)?;
    bubble.SetOffset(Vector3::new(geometry.left.round(), inset_y, 0.0))?;
    let content = bubble.Children()?;

    let tint = match (look.light, look.glass.is_translucent()) {
        (true, true) => rgba(247, 249, 252, 243),
        (false, true) => rgba(7, 9, 13, 242),
        (true, false) => rgba(247, 249, 252, 255),
        (false, false) => rgba(10, 12, 17, 255),
    };
    if look.glass.has_backdrop() {
        let glass = c.CreateContainerVisual()?;
        glass.SetSize(size)?;
        let outline = c.CreateRoundedRectangleGeometry()?;
        outline.SetSize(size)?;
        outline.SetCornerRadius(Vector2 {
            X: radius,
            Y: radius,
        })?;
        glass.SetClip(&c.CreateGeometricClipWithGeometry(&outline)?)?;
        add_visual(
            c,
            &glass.Children()?,
            &c.CreateHostBackdropBrush()?.cast()?,
            0.0,
            0.0,
            geometry.width,
            pill_height,
        )?;
        content.InsertAtTop(&glass)?;
    }
    add_rounded_box(
        c,
        &content,
        0.0,
        0.0,
        geometry.width,
        pill_height,
        radius,
        tint,
        None,
    )?;

    layers.InsertAtTop(&bubble)?;
    Ok((content, pill_height))
}

pub(crate) fn track_title(track: &Track) -> &str {
    if track.title.trim().is_empty() {
        // Muelle's own player kept on screen before any track plays must not
        // read as playing (#307).
        if track.player == crate::media::LOCAL_PLAYER_ID && !track.playing {
            strings::text().media_idle
        } else {
            strings::text().media_title
        }
    } else {
        &track.title
    }
}

/// Width reserved on the right side of the compact music trigger for the
/// 4-bar equalizer visualizer (4 × 2px bars + 3 × 2px gaps + 8px leading gap).
const VISUALIZER_ROOM: f32 = 22.0;

pub(super) fn prepare_notch_music_width(
    gfx: &Gfx,
    look: &Look,
    track: &Track,
) -> Result<f32> {
    let px = |v: f32| (v * look.scale).round();
    let ink = if look.light { Ink::Dark } else { Ink::Light };
    let side = px(18.0);
    let left_pad = px(18.0);
    let text_gap = px(5.0);
    let viz_room = if look.widgets.music_visualizer {
        px(VISUALIZER_ROOM)
    } else {
        0.0
    };
    // Music is the only segment, so match the left curve inset: the
    // visualizer / title never clips into the right ear.
    let right_pad = px(22.0);
    let max_text = (px(214.0) - left_pad - side - text_gap - viz_room - right_pad).max(px(18.0));
    let label = gfx.text_brush_fitted(track_title(track), look.scale, 11.5, true, ink, max_text)?;
    Ok(
        (left_pad + side + text_gap + label.width + viz_room + right_pad)
            .clamp(px(100.0), px(214.0))
            .ceil(),
    )
}

/// Four recent output peaks. The worker only changes their scale; there is no
/// fabricated animation, PCM capture or per-frame visual-tree rebuild.
pub(super) fn draw_music_visualizer(
    gfx: &Gfx,
    layers: &VisualCollection,
    geometry: IslandGeometry,
    left: f32,
    height: f32,
    playing: bool,
) -> Result<Vec<ShapeVisual>> {
    let c = &gfx.compositor;
    let px = |v| geometry.px(v);
    let bar_w = px(2.0).max(2.0);
    let bar_gap = px(2.0).max(2.0);
    let max_h = px(12.0).max(8.0);
    let top = ((height - max_h) * 0.5).round();
    let color = if geometry.light {
        rgba(24, 34, 48, if playing { 215 } else { 115 })
    } else {
        rgba(255, 255, 255, if playing { 225 } else { 110 })
    };
    let brush = c.CreateColorBrushWithColor(color)?;
    let mut bars = Vec::with_capacity(4);
    for i in 0..4 {
        let rect = c.CreateRoundedRectangleGeometry()?;
        rect.SetSize(Vector2::new(bar_w, max_h))?;
        rect.SetCornerRadius(Vector2::new(bar_w * 0.5, bar_w * 0.5))?;
        let shape = c.CreateSpriteShapeWithGeometry(&rect)?;
        shape.SetFillBrush(&brush)?;
        let visual = c.CreateShapeVisual()?;
        visual.SetSize(Vector2::new(bar_w, max_h))?;
        visual.SetOffset(Vector3::new(left + i as f32 * (bar_w + bar_gap), top, 0.0))?;
        visual.SetCenterPoint(Vector3::new(bar_w * 0.5, max_h * 0.5, 0.0))?;
        visual.Shapes()?.Append(&shape)?;
        visual.SetScale(Vector3::new(1.0, 0.2, 1.0))?;
        layers.InsertAtTop(&visual)?;
        bars.push(visual);
    }
    Ok(bars)
}

pub(super) fn draw_compact_player(
    gfx: &Gfx,
    layers: &VisualCollection,
    geometry: IslandGeometry,
    height: f32,
    track: &Track,
    cover: Option<&CompositionSurfaceBrush>,
    look: &Look,
) -> Result<Vec<ShapeVisual>> {
    let width = geometry.width;
    let c = &gfx.compositor;
    let px = |v| geometry.px(v);
    let ink = geometry.ink();
    let side = px(18.0).min(height).min(width);
    let x = px(23.0) + side;
    let right_pad = px(22.0);
    let viz_room = if look.widgets.music_visualizer && width >= x + right_pad + px(28.0) {
        px(VISUALIZER_ROOM)
    } else {
        0.0
    };
    let show_title = width > x + viz_room + right_pad + px(14.0);
    let note_x = if show_title {
        px(18.0)
    } else {
        (width - side) / 2.0
    };
    if let Some(cover) = cover {
        add_visual(
            c,
            layers,
            &cover.cast()?,
            note_x,
            (height - side) / 2.0,
            side,
            side,
        )?
        .SetOpacity(if track.playing { 1.0 } else { 0.7 })?;
    }
    if show_title {
        let label = gfx.text_brush_fitted(
            track_title(track),
            geometry.scale,
            11.5,
            true,
            ink,
            width - x - viz_room - right_pad,
        )?;
        add_visual(
            c,
            layers,
            &label.brush.cast()?,
            x,
            (height - label.height) / 2.0,
            label.width,
            label.height,
        )?;
    }
    if viz_room > 0.0 {
        let viz_w = px(14.0);
        let viz_left = width - right_pad - viz_w;
        return draw_music_visualizer(gfx, layers, geometry, viz_left, height, track.playing);
    }
    Ok(Vec::new())
}

pub(super) struct BubbleMusic {
    pub(super) artwork_size: f32,
    pub(super) label: LabelBrush,
    pub(super) width: f32,
    /// Room kept at the right for the equalizer (`Config::menu_bar_music_visualizer`),
    /// as in the notch; 0 when it is off.
    pub(super) visualizer_room: f32,
}

pub(super) fn prepare_bubble_music(gfx: &Gfx, look: &Look, track: &Track) -> Result<BubbleMusic> {
    let px = |v: f32| (v * look.scale).round();
    let ink = if look.light { Ink::Dark } else { Ink::Light };
    let artwork_size = px(18.0);
    let left_pad = px(10.0);
    let gap = px(6.0);
    let right_pad = px(8.0);
    let visualizer_room = if look.widgets.music_visualizer {
        px(VISUALIZER_ROOM)
    } else {
        0.0
    };
    // The pill keeps its maximum width: the title gives up the room.
    let max_text =
        (px(BUBBLE_MUSIC_WIDTH) - left_pad - artwork_size - gap - visualizer_room - right_pad)
            .max(px(18.0));
    let label = gfx.text_brush_fitted(track_title(track), look.scale, 11.5, true, ink, max_text)?;
    let width = (left_pad + artwork_size + gap + label.width + visualizer_room + right_pad)
        .min(px(BUBBLE_MUSIC_WIDTH))
        .ceil();
    Ok(BubbleMusic {
        artwork_size,
        label,
        width,
        visualizer_room,
    })
}

/// Visualizer width kept inside a bubble music pill, or `0.0` when disabled
/// or when a narrow bar squeezes the pill too tightly for cover + bars.
pub(super) fn bubble_visualizer_room(
    width: f32,
    side: f32,
    scale: f32,
    visualizer_room: f32,
) -> f32 {
    let px = |v: f32| (v * scale).round();
    if visualizer_room > 0.0 && width >= px(10.0) + side + visualizer_room + px(8.0) {
        visualizer_room
    } else {
        0.0
    }
}

/// Draws the bubble's song and returns the equalizer bars, if any, for the
/// level events to scale (`MenuBar::music_bars`), exactly as the notch does.
pub(super) fn draw_bubble_player(
    gfx: &Gfx,
    layers: &VisualCollection,
    geometry: IslandGeometry,
    height: f32,
    track: &Track,
    prepared: &BubbleMusic,
    cover: Option<&CompositionSurfaceBrush>,
) -> Result<Vec<ShapeVisual>> {
    let width = geometry.width;
    let c = &gfx.compositor;
    let px = |v| geometry.px(v);
    let ink = geometry.ink();
    let side = prepared.artwork_size.min(height).min(width);
    let left_pad = px(10.0);
    let gap = px(6.0);
    let right_pad = px(8.0);
    // A pill squeezed by a narrow bar drops the bars before the cover.
    let viz_room = bubble_visualizer_room(width, side, geometry.scale, prepared.visualizer_room);
    let text_x = left_pad + side + gap;
    let max_label_width = width - text_x - viz_room - right_pad;
    let show_title = max_label_width > 0.0 && max_label_width >= prepared.label.width.min(px(18.0));
    let note_x = if show_title || viz_room > 0.0 {
        left_pad
    } else {
        (width - side) / 2.0
    };
    if let Some(cover) = cover {
        add_visual(
            c,
            layers,
            &cover.cast()?,
            note_x,
            (height - side) / 2.0,
            side,
            side,
        )?
        .SetOpacity(if track.playing { 1.0 } else { 0.7 })?;
    }
    if show_title {
        let fitted;
        let label = if prepared.label.width <= max_label_width {
            &prepared.label
        } else {
            fitted = gfx.text_brush_fitted(
                track_title(track),
                geometry.scale,
                11.5,
                true,
                ink,
                max_label_width,
            )?;
            &fitted
        };
        add_visual(
            c,
            layers,
            &label.brush.cast()?,
            text_x,
            (height - label.height) / 2.0,
            label.width,
            label.height,
        )?;
    }
    if viz_room > 0.0 {
        let viz_w = px(2.0).max(2.0) * 7.0;
        let viz_left = width - right_pad - viz_w;
        return draw_music_visualizer(gfx, layers, geometry, viz_left, height, track.playing);
    }
    Ok(Vec::new())
}
