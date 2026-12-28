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

use crate::theme::{prefers_serif_latin, ThemePalette};

/// Custom GPUI Element rendering one `EngravedSystem` at 120 FPS with pixel-snapped staves,
/// exact OpenType SMuFL `FillRule::NonZero` vector outlines, GPU vector paths, and live cursor halos.
pub struct ScoreSystemElement {
    pub system: Arc<EngravedSystem>,
    pub font_theme: MusicFontTheme,
    pub palette: ThemePalette,
    pub px_per_sp: f32,
    pub active_measure_frame: Option<RectSp>,
    pub selected_measure_frames: Vec<RectSp>,
    pub active_note_id: Option<EventId>,
    pub playback_cursor_sp: Option<RectSp>,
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
        _bounds: Bounds<Pixels>,
        _request_layout: &mut Self::RequestLayoutState,
        _window: &mut Window,
        _cx: &mut App,
    ) -> Self::PrepaintState {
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
        let origin = bounds.origin;
        let scale = window.scale_factor();

        // 1. Soft rounded spotlight card(s) behind selected / range-selected measure(s).
        if !self.selected_measure_frames.is_empty() {
            for frame_sp in &self.selected_measure_frames {
                let b = self.sp_to_bounds(origin, *frame_sp);
                window.paint_quad(quad(
                    b,
                    Corners::all(px(6.0)),
                    self.palette.accent_soft,
                    Edges::all(px(1.0)),
                    self.palette.accent.opacity(0.35),
                    Default::default(),
                ));
            }
        } else if let Some(frame_sp) = self.active_measure_frame {
            let b = self.sp_to_bounds(origin, frame_sp);
            window.paint_quad(quad(
                b,
                Corners::all(px(6.0)),
                self.palette.accent_soft,
                Edges::all(px(1.0)),
                self.palette.accent.opacity(0.32),
                Default::default(),
            ));
        }

        // 2. Soft halo behind the active/cursor-linked notehead.
        if let Some(note_id) = self.active_note_id {
            if let Some(note_rect) = self.system.event_bounds(note_id) {
                let b = self.sp_to_bounds(origin, note_rect);
                window.paint_quad(quad(
                    b,
                    Corners::all(px(5.0)),
                    self.palette.note_highlight,
                    Edges::all(px(1.25)),
                    self.palette.accent.opacity(0.75),
                    Default::default(),
                ));
            }
        }

        // 3. Paint all display primitives in deterministic engraving order.
        for prim in &self.system.primitives {
            match prim {
                DrawPrimitive::Rect {
                    rect_sp,
                    role,
                    pixel_snap_y,
                } => {
                    let color = self.palette.color_for_role(*role);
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
                        self.palette.accent
                    } else {
                        self.palette.color_for_role(*role)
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
                        self.palette.accent
                    } else {
                        self.palette.color_for_role(*role)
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
                    let color = self.palette.color_for_role(*role);
                    let label: SharedString = text.clone().into();
                    let font_size = px((*size_sp) * self.px_per_sp);
                    let family: SharedString = if prefers_serif_latin(text) {
                        "Georgia".into()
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

        // 4. Smooth animated playback cursor bar when playing inside this system.
        if let Some(cur_sp) = self.playback_cursor_sp {
            let b = self.sp_to_bounds(origin, cur_sp);
            window.paint_quad(quad(
                b,
                Corners::all(px(1.5)),
                self.palette.playback_cursor,
                Edges::all(px(0.0)),
                gpui::transparent_black(),
                Default::default(),
            ));
        }
    }
}
