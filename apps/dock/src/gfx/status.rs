//! Menu bar and status pictures: font glyphs, Wi-Fi, bell and battery.

use super::*;

/// Shared font glyphs belong to drawing code, which is also used by the
/// standalone diagnostics without a menu bar or application lifecycle.
mod network_glyph {
    pub const WIFI: [char; 4] = ['\u{E872}', '\u{E873}', '\u{E874}', '\u{E701}'];
    pub const WIFI_FULL: char = '\u{E701}';
}

/// Below this charge the percentage and the battery both turn red.
const BATTERY_LOW_PERCENT: u8 = 20;

/// The battery is drawn in the menu bar's own ink, like every other status
/// icon: the level is the filled share of the body and charging adds a small
/// bolt inside it. Only a low charge recolours it (red, below
/// `BATTERY_LOW_PERCENT`), in either theme.
fn battery_ink(percent: u8, ink: Ink) -> Ink {
    if percent < BATTERY_LOW_PERCENT {
        Ink::Alert
    } else {
        ink
    }
}

fn battery_fill_color(percent: u8, ink: Ink) -> D2D1_COLOR_F {
    battery_ink(percent, ink).color()
}

impl Gfx {
    /// Vector silhouette for `MenuBarIcon::Macos` (26×26 viewBox) rendered crisply
    /// at any display DPI with Direct2D cubic Béziers.
    pub fn macos_icon_brush(&self, side: f32, ink: Ink) -> Result<CompositionSurfaceBrush> {
        let pixels = side.round().max(1.0) as u32;
        let k = pixels as f32 / 26.0;
        let pt = |x: f32, y: f32| Vector2 { X: x * k, Y: y * k };
        self.draw(pixels, pixels, |dc| {
            // SAFETY: The path geometry, sink and solid brush stay alive through FillGeometry.
            unsafe {
                let brush = dc.CreateSolidColorBrush(&ink.color(), None)?;
                let shape = dc.GetFactory()?.CreatePathGeometry()?;
                let sink = shape.Open()?;

                let add_rel =
                    |cx: &mut f32, cy: &mut f32, segs: &[(f32, f32, f32, f32, f32, f32)]| {
                        for &(dx1, dy1, dx2, dy2, dx, dy) in segs {
                            let (x, y) = (*cx, *cy);
                            sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                                point1: pt(x + dx1, y + dy1),
                                point2: pt(x + dx2, y + dy2),
                                point3: pt(x + dx, y + dy),
                            });
                            *cx = x + dx;
                            *cy = y + dy;
                        }
                    };

                // Main body (viewBox 0 0 26 26).
                let (mut cx, mut cy) = (23.934, 18.947);
                sink.BeginFigure(pt(cx, cy), D2D1_FIGURE_BEGIN_FILLED);
                add_rel(
                    &mut cx,
                    &mut cy,
                    &[
                        (-0.598, 1.324, -0.884, 1.916, -1.652, 3.086),
                        (-1.073, 1.634, -2.588, 3.673, -4.461, 3.687),
                        (-1.666, 0.014, -2.096, -1.087, -4.357, -1.069),
                        (-2.261, 0.011, -2.732, 1.089, -4.4, 1.072),
                        (-1.873, -0.017, -3.307, -1.854, -4.381, -3.485),
                        (-3.003, -4.575, -3.32, -9.937, -1.464, -12.79),
                    ],
                );
                sink.AddBezier(&D2D1_BEZIER_SEGMENT {
                    point1: pt(4.532, 7.425),
                    point2: pt(6.61, 6.237),
                    point3: pt(8.561, 6.237),
                });
                (cx, cy) = (8.561, 6.237);
                add_rel(
                    &mut cx,
                    &mut cy,
                    &[
                        (1.987, 0.0, 3.236, 1.092, 4.879, 1.092),
                        (1.594, 0.0, 2.565, -1.095, 4.863, -1.095),
                        (1.738, 0.0, 3.576, 0.947, 4.889, 2.581),
                        (-4.296, 2.354, -3.598, 8.49, 0.742, 10.132),
                    ],
                );
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);

                // Top leaf.
                (cx, cy) = (16.559, 4.408);
                sink.BeginFigure(pt(cx, cy), D2D1_FIGURE_BEGIN_FILLED);
                add_rel(
                    &mut cx,
                    &mut cy,
                    &[
                        (0.836, -1.073, 1.47, -2.587, 1.24, -4.131),
                        (-1.364, 0.093, -2.959, 0.964, -3.891, 2.092),
                        (-0.844, 1.027, -1.544, 2.553, -1.271, 4.029),
                        (1.488, 0.048, 3.028, -0.839, 3.922, -1.99),
                    ],
                );
                sink.EndFigure(D2D1_FIGURE_END_CLOSED);

                sink.Close()?;
                dc.FillGeometry(&shape, &brush, None);
            }
            Ok(())
        })
    }

    /// Symbols from the system icon font (see `icon_font`), centered
    /// in a square. Layers are drawn in order with their opacity, so a dim full
    /// Wi-Fi fan can sit behind the bars actually received.
    pub fn glyph_brush(&self, layers: &[(char, f32)], scale: f32, ink: Ink) -> Result<LabelBrush> {
        let side = (18.0 * scale).round();
        // SAFETY: The format lives for the drawing below.
        let format = unsafe {
            let format = self.dwrite.CreateTextFormat(
                icon_font(),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                15.0 * scale,
                w!(""),
            )?;
            format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            format
        };
        let brush = self.draw(side as u32, side as u32, |dc| {
            let area = D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: side,
                bottom: side,
            };
            // SAFETY: The brush, format and text live for each drawing call.
            unsafe {
                let ink = dc.CreateSolidColorBrush(&ink.color(), None)?;
                for &(glyph, opacity) in layers {
                    let mut units = [0u16; 2];
                    let text = glyph.encode_utf16(&mut units);
                    ink.SetOpacity(opacity);
                    dc.DrawText(
                        text,
                        &format,
                        &area,
                        &ink,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
            }
            Ok(())
        })?;
        Ok(LabelBrush {
            brush,
            width: side,
            height: side,
        })
    }

    /// Notification bell glyph, with a crisp red unread dot when `unread` is true.
    pub fn notification_bell_brush(
        &self,
        glyph: char,
        scale: f32,
        ink: Ink,
        unread: bool,
    ) -> Result<LabelBrush> {
        if !unread {
            return self.glyph_brush(&[(glyph, 1.0)], scale, ink);
        }
        let side = (18.0 * scale).round();
        // SAFETY: The format lives for the drawing below.
        let format = unsafe {
            let format = self.dwrite.CreateTextFormat(
                icon_font(),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                15.0 * scale,
                w!(""),
            )?;
            format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            format
        };
        let brush = self.draw(side as u32, side as u32, |dc| {
            let area = D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: side,
                bottom: side,
            };
            let radius = (2.6 * scale).max(2.0);
            let center = Vector2 {
                X: (side * 0.78).min(side - radius - 0.5),
                Y: (side * 0.24).max(radius + 0.5),
            };
            // SAFETY: Brushes, format and text live for the drawing calls.
            unsafe {
                let ink_brush = dc.CreateSolidColorBrush(&ink.color(), None)?;
                let mut units = [0u16; 2];
                let text = glyph.encode_utf16(&mut units);
                dc.DrawText(
                    text,
                    &format,
                    &area,
                    &ink_brush,
                    D2D1_DRAW_TEXT_OPTIONS_NONE,
                    DWRITE_MEASURING_MODE_NATURAL,
                );
                let dot_color = D2D1_COLOR_F {
                    r: 1.0,
                    g: 0.231,
                    b: 0.188,
                    a: 1.0,
                };
                let dot_brush = dc.CreateSolidColorBrush(&dot_color, None)?;
                dc.FillEllipse(
                    &D2D1_ELLIPSE {
                        point: center,
                        radiusX: radius,
                        radiusY: radius,
                    },
                    &dot_brush,
                );
            }
            Ok(())
        })?;
        Ok(LabelBrush {
            brush,
            width: side,
            height: side,
        })
    }

    /// Wi-Fi icon filled to `bars` with faint fan background.
    /// If `has_internet` is false, an exclamation mark is drawn beside the Wi-Fi icon.
    pub fn wifi_brush(
        &self,
        bars: u8,
        has_internet: bool,
        scale: f32,
        ink: Ink,
    ) -> Result<LabelBrush> {
        let icon_side = (18.0 * scale).round();
        let width = if has_internet {
            icon_side
        } else {
            (icon_side + 7.0 * scale).round()
        };
        let height = icon_side;
        // SAFETY: The format lives for the drawing below.
        let format = unsafe {
            let format = self.dwrite.CreateTextFormat(
                icon_font(),
                None,
                DWRITE_FONT_WEIGHT_NORMAL,
                DWRITE_FONT_STYLE_NORMAL,
                DWRITE_FONT_STRETCH_NORMAL,
                15.0 * scale,
                w!(""),
            )?;
            format.SetTextAlignment(DWRITE_TEXT_ALIGNMENT_CENTER)?;
            format.SetParagraphAlignment(DWRITE_PARAGRAPH_ALIGNMENT_CENTER)?;
            format
        };
        let brush = self.draw(width as u32, height as u32, |dc| {
            let icon_area = D2D_RECT_F {
                left: 0.0,
                top: 0.0,
                right: icon_side,
                bottom: height,
            };
            // SAFETY: The brush, format and text live for each drawing call.
            unsafe {
                let ink_brush = dc.CreateSolidColorBrush(&ink.color(), None)?;
                let wifi_glyph = network_glyph::WIFI[usize::from(bars.clamp(1, 4)) - 1];
                for &(glyph, opacity) in &[(network_glyph::WIFI_FULL, 0.3f32), (wifi_glyph, 1.0f32)]
                {
                    let mut units = [0u16; 2];
                    let text = glyph.encode_utf16(&mut units);
                    ink_brush.SetOpacity(opacity);
                    dc.DrawText(
                        text,
                        &format,
                        &icon_area,
                        &ink_brush,
                        D2D1_DRAW_TEXT_OPTIONS_NONE,
                        DWRITE_MEASURING_MODE_NATURAL,
                    );
                }
                if !has_internet {
                    let warn_color = rgb(0.98, 0.60, 0.0, 1.0);
                    let warn_brush = dc.CreateSolidColorBrush(&warn_color, None)?;
                    let ex_x = icon_side + 2.5 * scale;
                    let stroke = (1.8 * scale).max(1.0);
                    let bar_top = height * 0.22;
                    let bar_bottom = height * 0.58;
                    dc.DrawLine(
                        Vector2 {
                            X: ex_x,
                            Y: bar_top,
                        },
                        Vector2 {
                            X: ex_x,
                            Y: bar_bottom,
                        },
                        &warn_brush,
                        stroke,
                        None,
                    );
                    let dot_radius = (stroke * 0.55).max(1.0);
                    let dot_y = height * 0.74;
                    dc.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2 { X: ex_x, Y: dot_y },
                            radiusX: dot_radius,
                            radiusY: dot_radius,
                        },
                        &warn_brush,
                    );
                }
            }
            Ok(())
        })?;
        Ok(LabelBrush {
            brush,
            width,
            height,
        })
    }

    /// Two switches, one on and one off: the control center glyph.
    pub fn control_center_brush(&self, scale: f32, ink: Ink) -> Result<LabelBrush> {
        let (width, height) = ((19.0 * scale).round(), (16.0 * scale).round());
        let brush = self.draw(width as u32, height as u32, |dc| {
            let pill_height = height * 0.44;
            let radius = pill_height / 2.0;
            let stroke = (1.2 * scale).max(1.0);
            // SAFETY: The brush lives for the drawing calls.
            unsafe {
                let ink = dc.CreateSolidColorBrush(&ink.color(), None)?;
                for (row, knob_right) in [(0.0, true), (height - pill_height, false)] {
                    let pill = D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: stroke / 2.0,
                            top: row + stroke / 2.0,
                            right: width - stroke / 2.0,
                            bottom: row + pill_height - stroke / 2.0,
                        },
                        radiusX: radius,
                        radiusY: radius,
                    };
                    dc.DrawRoundedRectangle(&pill, &ink, stroke, None);
                    let center = if knob_right { width - radius } else { radius };
                    dc.FillEllipse(
                        &D2D1_ELLIPSE {
                            point: Vector2 {
                                X: center,
                                Y: row + radius,
                            },
                            radiusX: radius - stroke * 0.3,
                            radiusY: radius - stroke * 0.3,
                        },
                        &ink,
                    );
                }
            }
            Ok(())
        })?;
        Ok(LabelBrush {
            brush,
            width,
            height,
        })
    }

    /// The percentage beside the battery, in the bar ink, or red with the
    /// battery when the charge is low.
    pub fn battery_label_brush(&self, percent: u8, scale: f32, ink: Ink) -> Result<LabelBrush> {
        self.text_brush(&format!("{percent}%"), scale, false, battery_ink(percent, ink))
    }

    /// Small battery outline filled to `percent`, in the bar ink like the
    /// other status icons (red below `BATTERY_LOW_PERCENT`). Charging cuts a
    /// small bolt through the level; energy saver changes nothing here (the
    /// percentage and tooltip say it).
    pub fn battery_brush(
        &self,
        percent: u8,
        charging: bool,
        _saver: bool,
        scale: f32,
        ink: Ink,
    ) -> Result<LabelBrush> {
        let (width, height) = ((27.0 * scale).round(), (14.0 * scale).round());
        let brush = self.draw(width as u32, height as u32, |dc| {
            let stroke = (1.0 * scale).max(1.0);
            let cap = 2.0 * scale;
            let body_right = width - cap - stroke;
            let ink = battery_ink(percent, ink);
            let level = battery_fill_color(percent, ink);
            // SAFETY: The brushes live for the drawing calls.
            unsafe {
                // Grey, translucent like the neighbouring glyphs on the
                // light-grey bar, not a solid black block; low stays red.
                let mut outline_color = ink.color();
                if percent >= BATTERY_LOW_PERCENT { outline_color.a *= 0.75; }
                let mut level = level;
                if percent >= BATTERY_LOW_PERCENT { level.a *= 0.55; }
                let outline = dc.CreateSolidColorBrush(&outline_color, None)?;
                let fill = dc.CreateSolidColorBrush(&level, None)?;
                dc.DrawRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: stroke / 2.0,
                            top: stroke / 2.0,
                            right: body_right,
                            bottom: height - stroke / 2.0,
                        },
                        radiusX: 3.0 * scale,
                        radiusY: 3.0 * scale,
                    },
                    &outline,
                    stroke,
                    None,
                );
                dc.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: body_right + stroke,
                            top: height * 0.32,
                            right: width,
                            bottom: height * 0.68,
                        },
                        radiusX: scale,
                        radiusY: scale,
                    },
                    &outline,
                );
                let inset = stroke * 1.8;
                let room = body_right - 2.0 * inset;
                let filled = (room * f32::from(percent.min(100)) / 100.0)
                    .max(if percent == 0 { 0.0 } else { 2.0 * scale })
                    .min(room);
                dc.FillRoundedRectangle(
                    &D2D1_ROUNDED_RECT {
                        rect: D2D_RECT_F {
                            left: inset,
                            top: inset,
                            right: inset + filled,
                            bottom: height - inset,
                        },
                        radiusX: 1.5 * scale,
                        radiusY: 1.5 * scale,
                    },
                    &fill,
                );
                if charging {
                    // A bolt over the middle of the body, as on a Mac, with a
                    // clear gap cut around it so it reads over the level.
                    let bolt = dc.GetFactory()?.CreatePathGeometry()?;
                    let sink = bolt.Open()?;
                    let (bolt_width, bolt_height) = (height * 0.48, height * 0.82);
                    let left = (body_right - bolt_width) / 2.0;
                    let top = (height - bolt_height) / 2.0;
                    let at = |x: f32, y: f32| Vector2 {
                        X: left + x * bolt_width,
                        Y: top + y * bolt_height,
                    };
                    sink.BeginFigure(at(0.62, 0.0), D2D1_FIGURE_BEGIN_FILLED);
                    for (x, y) in [
                        (0.08, 0.58),
                        (0.46, 0.58),
                        (0.36, 1.0),
                        (0.92, 0.40),
                        (0.54, 0.40),
                    ] {
                        sink.AddLine(at(x, y));
                    }
                    sink.EndFigure(D2D1_FIGURE_END_CLOSED);
                    sink.Close()?;
                    let clear = dc.CreateSolidColorBrush(&TRANSPARENT, None)?;
                    dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_COPY);
                    dc.DrawGeometry(&bolt, &clear, 1.6 * stroke, None);
                    dc.SetPrimitiveBlend(D2D1_PRIMITIVE_BLEND_SOURCE_OVER);
                    let ink = dc.CreateSolidColorBrush(&ink.color(), None)?;
                    dc.FillGeometry(&bolt, &ink, None);
                }
            }
            Ok(())
        })?;
        Ok(LabelBrush {
            brush,
            width,
            height,
        })
    }
}

#[cfg(test)]
mod battery_color_tests {
    use super::*;

    #[test]
    fn battery_is_the_bar_ink_until_low_then_red() {
        for ink in [Ink::Light, Ink::Dark] {
            for percent in [20, 21, 80, 100] {
                assert_eq!(battery_ink(percent, ink), ink);
                assert_eq!(battery_fill_color(percent, ink), ink.color());
            }
            for percent in [0, 5, 19] {
                assert_eq!(battery_ink(percent, ink), Ink::Alert);
                assert_eq!(battery_fill_color(percent, ink), Ink::Alert.color());
            }
        }
    }
}
