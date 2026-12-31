//! Crisp, zero-dependency GPU vector icons for Tacet workbench chrome.
//!
//! All icons are designed on a normalized `16.0 × 16.0` coordinate grid and stroked via GPUI's
//! native `PathBuilder` with rounded caps & joins so every top-bar, tab, sidebar, and search
//! control shares identical optical weight and vertical centering without font-baseline drift.

use gpui::{
    canvas, point, prelude::*, px, Bounds, Hsla, LineCap, LineJoin, Path, PathBuilder, PathStyle,
    Pixels, Point, StrokeOptions,
};

/// Standard workbench chrome icons rendered as crisp GPU vector paths.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum UiIcon {
    Plus,
    Close,
    ChevronDown,
    ChevronUp,
    ChevronRight,
    Search,
    Pin,
    MusicNote,
    SidebarLeft,
    SplitHorizontal,
    Refresh,
    Folder,
    AlertTriangle,
}

impl UiIcon {
    pub const ALL: &'static [UiIcon] = &[
        Self::Plus,
        Self::Close,
        Self::ChevronDown,
        Self::ChevronUp,
        Self::ChevronRight,
        Self::Search,
        Self::Pin,
        Self::MusicNote,
        Self::SidebarLeft,
        Self::SplitHorizontal,
        Self::Refresh,
        Self::Folder,
        Self::AlertTriangle,
    ];
}

/// Standardized icon optical sizing scale.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum IconSize {
    Xs,
    Sm,
    #[default]
    Md,
    Lg,
}

impl IconSize {
    pub const ALL: &'static [IconSize] = &[Self::Xs, Self::Sm, Self::Md, Self::Lg];

    pub const fn px_size(self) -> f32 {
        match self {
            Self::Xs => 11.0,
            Self::Sm => 12.5,
            Self::Md => 14.0,
            Self::Lg => 15.5,
        }
    }
}

/// Maps a point on the normalized `16 × 16` icon grid into pixel coordinates inside `bounds`.
#[inline]
fn map_pt(bounds: Bounds<Pixels>, x: f32, y: f32) -> Point<Pixels> {
    let ox = f32::from(bounds.origin.x);
    let oy = f32::from(bounds.origin.y);
    let w = f32::from(bounds.size.width);
    let h = f32::from(bounds.size.height);
    point(px(ox + (x / 16.0) * w), px(oy + (y / 16.0) * h))
}

/// Appends a mathematically exact 4-segment cubic Bézier circle centered at `(cx, cy)` with radius `r`.
fn add_circle(pb: &mut PathBuilder, bounds: Bounds<Pixels>, cx: f32, cy: f32, r: f32) {
    let k = 0.552_284_8 * r;
    pb.move_to(map_pt(bounds, cx + r, cy));
    pb.cubic_bezier_to(
        map_pt(bounds, cx, cy + r),
        map_pt(bounds, cx + r, cy + k),
        map_pt(bounds, cx + k, cy + r),
    );
    pb.cubic_bezier_to(
        map_pt(bounds, cx - r, cy),
        map_pt(bounds, cx - k, cy + r),
        map_pt(bounds, cx - r, cy + k),
    );
    pb.cubic_bezier_to(
        map_pt(bounds, cx, cy - r),
        map_pt(bounds, cx - r, cy - k),
        map_pt(bounds, cx - k, cy - r),
    );
    pb.cubic_bezier_to(
        map_pt(bounds, cx + r, cy),
        map_pt(bounds, cx + k, cy - r),
        map_pt(bounds, cx + r, cy - k),
    );
    pb.close();
}

/// Appends a rounded rectangle `(x0, y0)..(x1, y1)` with corner radius `r` on the `16 × 16` grid.
fn add_rounded_rect(
    pb: &mut PathBuilder,
    bounds: Bounds<Pixels>,
    x0: f32,
    y0: f32,
    x1: f32,
    y1: f32,
    r: f32,
) {
    let k = 0.552_284_8 * r;
    pb.move_to(map_pt(bounds, x0 + r, y0));
    pb.line_to(map_pt(bounds, x1 - r, y0));
    pb.cubic_bezier_to(
        map_pt(bounds, x1, y0 + r),
        map_pt(bounds, x1 - r + k, y0),
        map_pt(bounds, x1, y0 + r - k),
    );
    pb.line_to(map_pt(bounds, x1, y1 - r));
    pb.cubic_bezier_to(
        map_pt(bounds, x1 - r, y1),
        map_pt(bounds, x1, y1 - r + k),
        map_pt(bounds, x1 - r + k, y1),
    );
    pb.line_to(map_pt(bounds, x0 + r, y1));
    pb.cubic_bezier_to(
        map_pt(bounds, x0, y1 - r),
        map_pt(bounds, x0 + r - k, y1),
        map_pt(bounds, x0, y1 - r + k),
    );
    pb.line_to(map_pt(bounds, x0, y0 + r));
    pb.cubic_bezier_to(
        map_pt(bounds, x0 + r, y0),
        map_pt(bounds, x0, y0 + r - k),
        map_pt(bounds, x0 + r - k, y0),
    );
    pb.close();
}

fn stroke_builder(bounds: Bounds<Pixels>, stroke_16: f32) -> PathBuilder {
    let scale = f32::from(bounds.size.width).min(f32::from(bounds.size.height)) / 16.0;
    let width = (stroke_16 * scale).max(1.1);
    PathBuilder::default().with_style(PathStyle::Stroke(StrokeOptions {
        line_width: width,
        line_cap: LineCap::Round,
        line_join: LineJoin::Round,
        miter_limit: 4.0,
    }))
}

/// Builds one or more GPU vector paths for `icon` inside `bounds`.
pub(crate) fn build_icon_paths(icon: UiIcon, bounds: Bounds<Pixels>) -> Vec<Path> {
    let mut out = Vec::with_capacity(2);
    match icon {
        UiIcon::Plus => {
            let mut pb = stroke_builder(bounds, 1.55);
            pb.move_to(map_pt(bounds, 8.0, 3.25));
            pb.line_to(map_pt(bounds, 8.0, 12.75));
            pb.move_to(map_pt(bounds, 3.25, 8.0));
            pb.line_to(map_pt(bounds, 12.75, 8.0));
            if let Ok(path) = pb.build() {
                out.push(path);
            }
        }
        UiIcon::Close => {
            let mut pb = stroke_builder(bounds, 1.6);
            pb.move_to(map_pt(bounds, 4.25, 4.25));
            pb.line_to(map_pt(bounds, 11.75, 11.75));
            pb.move_to(map_pt(bounds, 11.75, 4.25));
            pb.line_to(map_pt(bounds, 4.25, 11.75));
            if let Ok(path) = pb.build() {
                out.push(path);
            }
        }
        UiIcon::ChevronDown => {
            let mut pb = stroke_builder(bounds, 1.6);
            pb.move_to(map_pt(bounds, 4.0, 6.25));
            pb.line_to(map_pt(bounds, 8.0, 10.25));
            pb.line_to(map_pt(bounds, 12.0, 6.25));
            if let Ok(path) = pb.build() {
                out.push(path);
            }
        }
        UiIcon::ChevronUp => {
            let mut pb = stroke_builder(bounds, 1.6);
            pb.move_to(map_pt(bounds, 4.0, 10.0));
            pb.line_to(map_pt(bounds, 8.0, 6.0));
            pb.line_to(map_pt(bounds, 12.0, 10.0));
            if let Ok(path) = pb.build() {
                out.push(path);
            }
        }
        UiIcon::ChevronRight => {
            let mut pb = stroke_builder(bounds, 1.6);
            pb.move_to(map_pt(bounds, 6.0, 4.25));
            pb.line_to(map_pt(bounds, 9.75, 8.0));
            pb.line_to(map_pt(bounds, 6.0, 11.75));
            if let Ok(path) = pb.build() {
                out.push(path);
            }
        }
        UiIcon::Search => {
            let mut pb = stroke_builder(bounds, 1.5);
            add_circle(&mut pb, bounds, 7.0, 7.0, 4.1);
            pb.move_to(map_pt(bounds, 10.0, 10.0));
            pb.line_to(map_pt(bounds, 13.25, 13.25));
            if let Ok(path) = pb.build() {
                out.push(path);
            }
        }
        UiIcon::Pin => {
            let mut pb = stroke_builder(bounds, 1.45);
            pb.move_to(map_pt(bounds, 5.4, 3.0));
            pb.line_to(map_pt(bounds, 10.6, 3.0));
            pb.move_to(map_pt(bounds, 6.0, 3.0));
            pb.line_to(map_pt(bounds, 5.0, 8.8));
            pb.line_to(map_pt(bounds, 11.0, 8.8));
            pb.line_to(map_pt(bounds, 10.0, 3.0));
            pb.move_to(map_pt(bounds, 8.0, 8.8));
            pb.line_to(map_pt(bounds, 8.0, 13.2));
            if let Ok(path) = pb.build() {
                out.push(path);
            }
        }
        UiIcon::MusicNote => {
            let mut fill_pb = PathBuilder::fill();
            add_circle(&mut fill_pb, bounds, 4.5, 11.7, 1.85);
            add_circle(&mut fill_pb, bounds, 10.7, 10.5, 1.85);
            if let Ok(path) = fill_pb.build() {
                out.push(path);
            }
            let mut stroke_pb = stroke_builder(bounds, 1.45);
            stroke_pb.move_to(map_pt(bounds, 6.15, 11.45));
            stroke_pb.line_to(map_pt(bounds, 6.15, 4.6));
            stroke_pb.line_to(map_pt(bounds, 12.35, 3.4));
            stroke_pb.line_to(map_pt(bounds, 12.35, 10.25));
            if let Ok(path) = stroke_pb.build() {
                out.push(path);
            }
        }
        UiIcon::SidebarLeft => {
            let mut pb = stroke_builder(bounds, 1.45);
            add_rounded_rect(&mut pb, bounds, 2.25, 3.25, 13.75, 12.75, 1.6);
            pb.move_to(map_pt(bounds, 6.25, 3.25));
            pb.line_to(map_pt(bounds, 6.25, 12.75));
            if let Ok(path) = pb.build() {
                out.push(path);
            }
        }
        UiIcon::SplitHorizontal => {
            let mut pb = stroke_builder(bounds, 1.45);
            add_rounded_rect(&mut pb, bounds, 2.25, 3.25, 13.75, 12.75, 1.6);
            pb.move_to(map_pt(bounds, 8.0, 3.25));
            pb.line_to(map_pt(bounds, 8.0, 12.75));
            if let Ok(path) = pb.build() {
                out.push(path);
            }
        }
        UiIcon::Refresh => {
            let mut pb = stroke_builder(bounds, 1.5);
            let cx = 8.0;
            let cy = 8.0;
            let r = 4.4;
            let k = 0.552_284_8 * r;
            pb.move_to(map_pt(bounds, cx + r, cy));
            pb.cubic_bezier_to(
                map_pt(bounds, cx, cy + r),
                map_pt(bounds, cx + r, cy + k),
                map_pt(bounds, cx + k, cy + r),
            );
            pb.cubic_bezier_to(
                map_pt(bounds, cx - r, cy),
                map_pt(bounds, cx - k, cy + r),
                map_pt(bounds, cx - r, cy + k),
            );
            pb.cubic_bezier_to(
                map_pt(bounds, cx, cy - r),
                map_pt(bounds, cx - r, cy - k),
                map_pt(bounds, cx - k, cy - r),
            );
            pb.move_to(map_pt(bounds, 6.4, 1.9));
            pb.line_to(map_pt(bounds, 9.0, 3.6));
            pb.line_to(map_pt(bounds, 6.4, 5.3));
            if let Ok(path) = pb.build() {
                out.push(path);
            }
        }
        UiIcon::Folder => {
            let mut pb = stroke_builder(bounds, 1.45);
            pb.move_to(map_pt(bounds, 2.2, 4.5));
            pb.line_to(map_pt(bounds, 6.2, 4.5));
            pb.line_to(map_pt(bounds, 7.4, 5.8));
            pb.line_to(map_pt(bounds, 13.8, 5.8));
            pb.line_to(map_pt(bounds, 13.8, 12.4));
            pb.line_to(map_pt(bounds, 2.2, 12.4));
            pb.close();
            if let Ok(path) = pb.build() {
                out.push(path);
            }
        }
        UiIcon::AlertTriangle => {
            let mut pb = stroke_builder(bounds, 1.45);
            pb.move_to(map_pt(bounds, 8.0, 2.8));
            pb.line_to(map_pt(bounds, 13.8, 13.0));
            pb.line_to(map_pt(bounds, 2.2, 13.0));
            pb.close();
            pb.move_to(map_pt(bounds, 8.0, 6.5));
            pb.line_to(map_pt(bounds, 8.0, 9.5));
            if let Ok(path) = pb.build() {
                out.push(path);
            }
            let mut dot_pb = PathBuilder::fill();
            add_circle(&mut dot_pb, bounds, 8.0, 11.4, 0.75);
            if let Ok(path) = dot_pb.build() {
                out.push(path);
            }
        }
    }
    out
}

/// Renders a crisp vector icon inheriting the enclosing element's `text_color` (`currentColor`).
pub fn ui_icon(icon: UiIcon, size: IconSize) -> impl IntoElement {
    let px_sz = size.px_size();
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            let color = window.text_style().color;
            for path in build_icon_paths(icon, bounds) {
                window.paint_path(path, color);
            }
        },
    )
    .flex_none()
    .w(px(px_sz))
    .h(px(px_sz))
}

/// Renders a crisp vector icon with an explicit color override.
pub fn ui_icon_colored(icon: UiIcon, size: IconSize, color: Hsla) -> impl IntoElement {
    let px_sz = size.px_size();
    canvas(
        |_, _, _| (),
        move |bounds, _, window, _| {
            for path in build_icon_paths(icon, bounds) {
                window.paint_path(path, color);
            }
        },
    )
    .flex_none()
    .w(px(px_sz))
    .h(px(px_sz))
}
