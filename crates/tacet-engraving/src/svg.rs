use std::fmt::Write;

use crate::fonts::outline_smufl_glyph;
use crate::types::{ColorRole, DrawPrimitive, EngravedScore, PathCmdSp};
use crate::STAFF_SPACES_PER_EM;

/// Renders a headless `EngravedScore` into a crisp, standalone W3C SVG document.
pub fn render_to_svg(score: &EngravedScore, px_per_sp: f32) -> String {
    let header_h = 72.0f32;
    let system_gap = 20.0f32;
    let total_w = score.viewport_width_sp * px_per_sp + 40.0;
    let systems_h: f32 = score
        .systems
        .iter()
        .map(|s| s.height_sp * px_per_sp + system_gap)
        .sum();
    let total_h = (header_h + systems_h + 40.0).max(160.0);

    let mut svg = String::with_capacity(32 * 1024);
    let _ = writeln!(
        svg,
        r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="{total_w:.1}" height="{total_h:.1}" viewBox="0 0 {total_w:.1} {total_h:.1}">
  <rect width="100%" height="100%" fill="#FAF8F5"/>
  <text x="{cx:.1}" y="36" text-anchor="middle" font-family="Georgia, 'Tuffy', 'Songti SC', 'Hiragino Mincho ProN', 'Noto Serif CJK SC', serif" font-size="24" font-weight="600" fill="#1C1B18">{title}</text>
  <text x="{rx:.1}" y="58" text-anchor="end" font-family="Georgia, 'Tuffy', 'Songti SC', 'Hiragino Mincho ProN', 'Noto Serif CJK SC', serif" font-size="13" font-style="italic" fill="#57534E">{composer}</text>"##,
        cx = total_w * 0.5,
        rx = total_w - 28.0,
        title = escape_xml(&score.title),
        composer = escape_xml(&score.composer),
    );

    let mut y_offset = header_h;
    for sys in &score.systems {
        let _ = writeln!(
            svg,
            r#"  <g data-system="{}" transform="translate(20.0, {:.1})">"#,
            sys.system_idx, y_offset
        );
        for prim in &sys.primitives {
            match prim {
                DrawPrimitive::Rect { rect_sp, role, .. } => {
                    let color = svg_color(*role);
                    let _ = writeln!(
                        svg,
                        r#"    <rect x="{:.2}" y="{:.2}" width="{:.2}" height="{:.2}" fill="{color}"/>"#,
                        rect_sp.x * px_per_sp,
                        rect_sp.y * px_per_sp,
                        rect_sp.w * px_per_sp,
                        (rect_sp.h * px_per_sp).max(0.8),
                    );
                }
                DrawPrimitive::FilledPath { commands, role, .. } => {
                    let color = svg_color(*role);
                    let d = format_svg_path_d(commands, px_per_sp);
                    let _ = writeln!(
                        svg,
                        r#"    <path d="{d}" fill="{color}" fill-rule="nonzero"/>"#
                    );
                }
                DrawPrimitive::SmuflGlyph {
                    pos_sp,
                    codepoint,
                    scale,
                    role,
                    ..
                } => {
                    let color = svg_color(*role);
                    if let Some(commands) =
                        outline_smufl_glyph(score.font_theme, *codepoint, *pos_sp, *scale)
                    {
                        let d = format_svg_path_d(&commands, px_per_sp);
                        let _ = writeln!(
                            svg,
                            r#"    <path d="{d}" fill="{color}" fill-rule="nonzero"/>"#
                        );
                    } else {
                        let font_family = score.font_theme.font_family();
                        let font_size = STAFF_SPACES_PER_EM * px_per_sp * scale;
                        let _ = writeln!(
                            svg,
                            r#"    <text x="{:.2}" y="{:.2}" font-family="{font_family}" font-size="{:.2}" fill="{color}">&#x{:X};</text>"#,
                            pos_sp.x * px_per_sp,
                            pos_sp.y * px_per_sp,
                            font_size,
                            *codepoint as u32,
                        );
                    }
                }
                DrawPrimitive::TextLabel {
                    pos_sp,
                    text,
                    size_sp,
                    bold,
                    italic,
                    role,
                } => {
                    let color = svg_color(*role);
                    let weight = if *bold { "700" } else { "400" };
                    let style = if *italic { "italic" } else { "normal" };
                    let _ = writeln!(
                        svg,
                        r#"    <text x="{:.2}" y="{:.2}" font-family="Georgia, 'Tuffy', 'Songti SC', 'Hiragino Mincho ProN', 'Noto Serif CJK SC', serif" font-size="{:.2}" font-weight="{weight}" font-style="{style}" fill="{color}">{}</text>"#,
                        pos_sp.x * px_per_sp,
                        pos_sp.y * px_per_sp,
                        size_sp * px_per_sp,
                        escape_xml(text),
                    );
                }
            }
        }
        let _ = writeln!(svg, "  </g>");
        y_offset += sys.height_sp * px_per_sp + system_gap;
    }

    svg.push_str("</svg>\n");
    svg
}

fn format_svg_path_d(commands: &[PathCmdSp], px_per_sp: f32) -> String {
    let mut d = String::new();
    for cmd in commands {
        match *cmd {
            PathCmdSp::MoveTo(p) => {
                let _ = write!(d, "M {:.2} {:.2} ", p.x * px_per_sp, p.y * px_per_sp);
            }
            PathCmdSp::LineTo(p) => {
                let _ = write!(d, "L {:.2} {:.2} ", p.x * px_per_sp, p.y * px_per_sp);
            }
            PathCmdSp::CubicTo { ctrl1, ctrl2, to } => {
                let _ = write!(
                    d,
                    "C {:.2} {:.2}, {:.2} {:.2}, {:.2} {:.2} ",
                    ctrl1.x * px_per_sp,
                    ctrl1.y * px_per_sp,
                    ctrl2.x * px_per_sp,
                    ctrl2.y * px_per_sp,
                    to.x * px_per_sp,
                    to.y * px_per_sp
                );
            }
            PathCmdSp::Close => d.push_str("Z "),
        }
    }
    d.trim().to_owned()
}

fn svg_color(role: ColorRole) -> &'static str {
    match role {
        ColorRole::StaffLine => "#3F3D39",
        ColorRole::Ink => "#1C1B18",
        ColorRole::ChordSymbol => "#1D4ED8",
        ColorRole::Lyric => "#334155",
        ColorRole::Dynamic => "#7C2D12",
        ColorRole::MeasureNumber => "#78716C",
        ColorRole::Subtle => "#A8A29E",
    }
}

fn escape_xml(input: &str) -> String {
    input
        .replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
        .replace('\'', "&apos;")
}
