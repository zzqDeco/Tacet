use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use gpui::{
    fill, point, px, quad, size, App, Bounds, Corners, Edges, Element, ElementId, FillOptions,
    FillRule, Font, FontStyle, FontWeight, GlobalElementId, Hsla, LayoutId, PathBuilder, PathStyle,
    Pixels, Point, SharedString, Style, TextAlign, TextRun, Window,
};
use tacet_engraving::{
    with_smufl_unit_outline, DrawPrimitive, EngravedSystem, MusicFontTheme, PathCmdSp, PointSp,
    RectSp,
};
use tacet_ir::EventId;

use tacet_ui::{prefers_serif_latin, ColorTokens, RadiusTokens, TypographyTokens};

use crate::theme::color_for_engraving_role;

/// Translucent hover ghost notehead preview shown over rests/staff lines before click-to-insert.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GhostNotePreview {
    pub system_idx: usize,
    pub x_sp: f32,
    pub y_sp: f32,
    pub staff_top_y_sp: f32,
    pub staff_pos: i32,
    pub denom: u32,
}

/// Custom GPUI Element rendering one `EngravedSystem` at 120 FPS with pixel-snapped staves,
/// exact OpenType SMuFL `FillRule::NonZero` vector outlines, GPU vector paths, and live cursor halos.
pub struct ScoreSystemElement {
    pub system: Arc<EngravedSystem>,
    pub font_theme: MusicFontTheme,
    pub colors: ColorTokens,
    pub px_per_sp: f32,
    pub active_measure_frame: Option<RectSp>,
    pub selected_measure_frames: Vec<RectSp>,
    pub active_note_id: Option<EventId>,
    pub active_tab_cursor: Option<RectSp>,
    pub playback_cursor_sp: Option<RectSp>,
    pub ghost_note: Option<GhostNotePreview>,
    pub drag_pitch_badge: Option<(EventId, String)>,
    pub system_bounds_sink: Arc<Mutex<HashMap<usize, Bounds<Pixels>>>>,
}

impl ScoreSystemElement {
    fn sp_to_point(&self, origin: Point<Pixels>, x_sp: f32, y_sp: f32) -> Point<Pixels> {
        point(
            origin.x + px(x_sp * self.px_per_sp),
            origin.y + px(y_sp * self.px_per_sp),
        )
    }

    fn sp_to_bounds(&self, origin: Point<Pixels>, r: RectSp) -> Bounds<Pixels> {
        Bounds::new(
            self.sp_to_point(origin, r.x, r.y),
            size(px(r.w * self.px_per_sp), px(r.h * self.px_per_sp)),
        )
    }

    fn paint_commands(
        &self,
        origin: Point<Pixels>,
        commands: &[PathCmdSp],
        color: Hsla,
        window: &mut Window,
    ) {
        let mut builder = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
            fill_rule: FillRule::NonZero,
        }));
        for cmd in commands {
            match *cmd {
                PathCmdSp::MoveTo(p) => {
                    builder.move_to(self.sp_to_point(origin, p.x, p.y));
                }
                PathCmdSp::LineTo(p) => {
                    builder.line_to(self.sp_to_point(origin, p.x, p.y));
                }
                PathCmdSp::CubicTo { ctrl1, ctrl2, to } => {
                    // Verified gpui 0.3.0 parameter order: (to, control_a, control_b).
                    builder.cubic_bezier_to(
                        self.sp_to_point(origin, to.x, to.y),
                        self.sp_to_point(origin, ctrl1.x, ctrl1.y),
                        self.sp_to_point(origin, ctrl2.x, ctrl2.y),
                    );
                }
                PathCmdSp::Close => builder.close(),
            }
        }
        if let Ok(path) = builder.build() {
            window.paint_path(path, color);
        }
    }

    fn paint_scaled_commands(
        &self,
        origin: Point<Pixels>,
        pos_sp: PointSp,
        glyph_scale: f32,
        unit_commands: &[PathCmdSp],
        color: Hsla,
        window: &mut Window,
    ) {
        let mut builder = PathBuilder::fill().with_style(PathStyle::Fill(FillOptions {
            fill_rule: FillRule::NonZero,
        }));
        let map = |p: PointSp| {
            self.sp_to_point(
                origin,
                pos_sp.x + p.x * glyph_scale,
                pos_sp.y + p.y * glyph_scale,
            )
        };
        for cmd in unit_commands {
            match *cmd {
                PathCmdSp::MoveTo(p) => builder.move_to(map(p)),
                PathCmdSp::LineTo(p) => builder.line_to(map(p)),
                PathCmdSp::CubicTo { ctrl1, ctrl2, to } => {
                    // Verified gpui 0.3.0 parameter order: (to, control_a, control_b).
                    builder.cubic_bezier_to(map(to), map(ctrl1), map(ctrl2));
                }
                PathCmdSp::Close => builder.close(),
            }
        }
        if let Ok(path) = builder.build() {
            window.paint_path(path, color);
        }
    }
}

impl Element for ScoreSystemElement {
    type RequestLayoutState = ();
    type PrepaintState = ();

    fn id(&self) -> Option<ElementId> {
        None
    }

    fn source_location(&self) -> Option<&'static core::panic::Location<'static>> {
        None
    }

    fn request_layout(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        window: &mut Window,
        cx: &mut App,
    ) -> (LayoutId, Self::RequestLayoutState) {
        let mut style = Style::default();
        style.size.width = px(self.system.width_sp * self.px_per_sp).into();
        style.size.height = px(self.system.height_sp * self.px_per_sp).into();
        (window.request_layout(style, [], cx), ())
    }

    fn prepaint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
        if let Ok(mut map) = self.system_bounds_sink.lock() {
            map.insert(self.system.system_idx, bounds);
        }
    }

    fn paint(
        &mut self,
        _id: Option<&GlobalElementId>,
        _inspector_id: Option<&gpui::InspectorElementId>,
        bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _prepaint: &mut Self::PrepaintState,
        window: &mut Window,
        cx: &mut App,
    ) {
        if let Ok(mut map) = self.system_bounds_sink.lock() {
            map.insert(self.system.system_idx, bounds);
        }
        let vp = window.viewport_size();
        if bounds.bottom() < px(-32.0)
            || bounds.top() > vp.height + px(32.0)
            || bounds.right() < px(-32.0)
            || bounds.left() > vp.width + px(32.0)
        {
            return;
        }
        let origin = bounds.origin;
        let scale = window.scale_factor();

        // 1. Soft rounded spotlight card(s) behind selected / range-selected measure(s).
        if !self.selected_measure_frames.is_empty() {
            for frame_sp in &self.selected_measure_frames {
                let b = self.sp_to_bounds(origin, *frame_sp);
                window.paint_quad(quad(
                    b,
                    Corners::all(px(RadiusTokens::SM)),
                    self.colors.score.spotlight_bg,
                    Edges::all(px(1.0)),
                    self.colors.score.spotlight_range_border,
                    Default::default(),
                ));
            }
        } else if let Some(frame_sp) = self.active_measure_frame {
            let b = self.sp_to_bounds(origin, frame_sp);
            window.paint_quad(quad(
                b,
                Corners::all(px(RadiusTokens::SM)),
                self.colors.score.spotlight_bg,
                Edges::all(px(1.0)),
                self.colors.score.spotlight_border,
                Default::default(),
            ));
        }

        // 2. Soft halo behind the active/cursor-linked notehead.
        if let Some(note_id) = self.active_note_id {
            if let Some(note_rect) = self.system.event_bounds(note_id) {
                let b = self.sp_to_bounds(origin, note_rect);
                window.paint_quad(quad(
                    b,
                    Corners::all(px(RadiusTokens::XS)),
                    self.colors.score.note_halo_bg,
                    Edges::all(px(1.25)),
                    self.colors.score.note_halo_border,
                    Default::default(),
                ));
            }
        }
        // 2b. Subtle armed-string pill on TAB staves so direct 0–29 fret typing is unmistakable.
        if let Some(tab_cursor_sp) = self.active_tab_cursor {
            let b = self.sp_to_bounds(origin, tab_cursor_sp);
            window.paint_quad(quad(
                b,
                Corners::all(px(RadiusTokens::XS)),
                self.colors.score.note_halo_bg,
                Edges::all(px(1.5)),
                self.colors.score.note_halo_border,
                Default::default(),
            ));
        }

        // 3. Paint all display primitives in deterministic engraving order.
        for prim in &self.system.primitives {
            match prim {
                DrawPrimitive::Rect {
                    rect_sp,
                    role,
                    pixel_snap_y,
                } => {
                    let color = color_for_engraving_role(&self.colors.score, *role);
                    let raw_x: f32 = f32::from(origin.x) + rect_sp.x * self.px_per_sp;
                    let raw_y: f32 = f32::from(origin.y) + rect_sp.y * self.px_per_sp;
                    let raw_w = rect_sp.w * self.px_per_sp;
                    let raw_h = rect_sp.h * self.px_per_sp;

                    let (y_px, h_px) = if *pixel_snap_y {
                        let sy = (raw_y * scale).round() / scale;
                        let sh = (raw_h * scale).round().max(1.0) / scale;
                        (px(sy), px(sh))
                    } else {
                        (px(raw_y), px(raw_h.max(1.0 / scale)))
                    };

                    let rect = Bounds::new(
                        point(px(raw_x), y_px),
                        size(px(raw_w.max(1.0 / scale)), h_px),
                    );
                    window.paint_quad(fill(rect, color));
                }
                DrawPrimitive::FilledPath {
                    commands,
                    role,
                    event_id,
                } => {
                    let color = if *event_id == self.active_note_id && event_id.is_some() {
                        self.colors.text.accent
                    } else {
                        color_for_engraving_role(&self.colors.score, *role)
                    };
                    self.paint_commands(origin, commands, color, window);
                }
                DrawPrimitive::SmuflGlyph {
                    pos_sp,
                    codepoint,
                    scale: glyph_scale,
                    role,
                    event_id,
                    ..
                } => {
                    let color = if *event_id == self.active_note_id && event_id.is_some() {
                        self.colors.text.accent
                    } else {
                        color_for_engraving_role(&self.colors.score, *role)
                    };
                    let _ = with_smufl_unit_outline(self.font_theme, *codepoint, |unit_cmds| {
                        self.paint_scaled_commands(
                            origin,
                            *pos_sp,
                            *glyph_scale,
                            unit_cmds,
                            color,
                            window,
                        );
                    });
                }
                DrawPrimitive::TextLabel {
                    pos_sp,
                    text,
                    size_sp,
                    bold,
                    italic,
                    role,
                } => {
                    let color = color_for_engraving_role(&self.colors.score, *role);
                    let label: SharedString = text.clone().into();
                    let font_size = px((*size_sp) * self.px_per_sp);
                    let family: SharedString = if prefers_serif_latin(text) {
                        TypographyTokens::FONT_EDITORIAL_SERIF.into()
                    } else {
                        window.text_style().font().family
                    };
                    let run = TextRun {
                        len: label.len(),
                        font: Font {
                            family,
                            weight: if *bold {
                                FontWeight::BOLD
                            } else {
                                FontWeight::NORMAL
                            },
                            style: if *italic {
                                FontStyle::Italic
                            } else {
                                FontStyle::Normal
                            },
                            ..Default::default()
                        },
                        color,
                        background_color: None,
                        underline: None,
                        strikethrough: None,
                    };
                    let shaped = window
                        .text_system()
                        .shape_line(label, font_size, &[run], None);
                    let anchor = self.sp_to_point(origin, pos_sp.x, pos_sp.y);
                    let lh = shaped.ascent + shaped.descent;
                    let _ = shaped.paint(
                        point(anchor.x, anchor.y - shaped.ascent),
                        lh,
                        TextAlign::Left,
                        None,
                        window,
                        cx,
                    );
                }
            }
        }

        // 4. Translucent hover ghost notehead + ledger lines when hovering over a rest/staff slot.
        if let Some(g) = self.ghost_note {
            if g.system_idx == self.system.system_idx {
                let ledger_color = self.colors.score.spotlight_border;
                let ledger_h = 0.12;
                let ledger_x = g.x_sp - 0.32;
                let ledger_w = 1.85;
                if g.staff_pos <= -2 {
                    let mut pos = -2;
                    while pos >= g.staff_pos {
                        let ly = g.staff_top_y_sp + (8 - pos) as f32 * 0.5;
                        let r = self.sp_to_bounds(
                            origin,
                            RectSp::new(ledger_x, ly - ledger_h * 0.5, ledger_w, ledger_h),
                        );
                        window.paint_quad(fill(r, ledger_color));
                        pos -= 2;
                    }
                } else if g.staff_pos >= 10 {
                    let mut pos = 10;
                    while pos <= g.staff_pos {
                        let ly = g.staff_top_y_sp + (8 - pos) as f32 * 0.5;
                        let r = self.sp_to_bounds(
                            origin,
                            RectSp::new(ledger_x, ly - ledger_h * 0.5, ledger_w, ledger_h),
                        );
                        window.paint_quad(fill(r, ledger_color));
                        pos += 2;
                    }
                }
                let codepoint = match g.denom {
                    1 => '\u{E0A2}',
                    2 => '\u{E0A3}',
                    _ => '\u{E0A4}',
                };
                let _ = with_smufl_unit_outline(self.font_theme, codepoint, |unit_cmds| {
                    self.paint_scaled_commands(
                        origin,
                        PointSp::new(g.x_sp, g.y_sp),
                        1.0,
                        unit_cmds,
                        self.colors.score.spotlight_range_border,
                        window,
                    );
                });
            }
        }

        // 5. Floating live pitch pill beside the dragged notehead during vertical drag.
        if let Some((drag_ev_id, ref badge_text)) = self.drag_pitch_badge {
            if let Some(note_rect) = self.system.event_bounds(drag_ev_id) {
                let label: SharedString = badge_text.clone().into();
                let font_size = px(TypographyTokens::MICRO_SIZE);
                let run = TextRun {
                    len: label.len(),
                    font: Font {
                        family: TypographyTokens::FONT_MONO.into(),
                        weight: FontWeight::BOLD,
                        style: FontStyle::Normal,
                        ..Default::default()
                    },
                    color: self.colors.text.accent,
                    background_color: None,
                    underline: None,
                    strikethrough: None,
                };
                let shaped = window
                    .text_system()
                    .shape_line(label, font_size, &[run], None);
                let pad_x = px(5.0);
                let pad_y = px(2.0);
                let pill_w = shaped.width + pad_x * 2.0;
                let pill_h = (shaped.ascent + shaped.descent) + pad_y * 2.0;
                let nb = self.sp_to_bounds(origin, note_rect);
                let max_x = (bounds.right() - pill_w - px(2.0)).max(bounds.left());
                let px_x = (nb.right() + px(6.0)).clamp(bounds.left(), max_x);
                let max_y = (bounds.bottom() - pill_h - px(2.0)).max(bounds.top());
                let px_y = (nb.top() - px(4.0)).clamp(bounds.top(), max_y);
                let pill_bounds = Bounds::new(point(px_x, px_y), size(pill_w, pill_h));
                window.paint_quad(quad(
                    pill_bounds,
                    Corners::all(px(RadiusTokens::XS)),
                    self.colors.surface.chrome_bg,
                    Edges::all(px(1.0)),
                    self.colors.score.note_halo_border,
                    Default::default(),
                ));
                let lh = shaped.ascent + shaped.descent;
                let _ = shaped.paint(
                    point(px_x + pad_x, px_y + pad_y),
                    lh,
                    TextAlign::Left,
                    None,
                    window,
                    cx,
                );
            }
        }

        // 6. Smooth animated playback cursor bar when playing inside this system.
        if let Some(cur_sp) = self.playback_cursor_sp {
            let b = self.sp_to_bounds(origin, cur_sp);
            window.paint_quad(quad(
                b,
                Corners::all(px(1.5)),
                self.colors.score.playback_cursor,
                Edges::all(px(0.0)),
                gpui::transparent_black(),
                Default::default(),
            ));
        }
    }
}
