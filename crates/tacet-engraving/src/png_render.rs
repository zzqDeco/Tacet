//! High-DPI publication PNG rasterizer powered by `usvg` + `resvg` + `tiny-skia` + bundled `Tuffy.ttf`.

use std::fmt::Write as _;
use std::sync::{Arc, OnceLock};

use tacet_ir::ScoreDocument;

use crate::fonts::{outline_smufl_glyph, EMBEDDED_TEXT_TTF};
use crate::pagination::{paginate_score_with_options, EngravedPage, PageLayoutConfig};
use crate::svg::render_to_svg;
use crate::types::{
    ColorRole, DrawPrimitive, EngraveOptions, EngravedScore, MusicFontTheme, NotationViewMode,
    PathCmdSp,
};
use crate::STAFF_SPACES_PER_EM;

/// Default publication print resolution in Dots Per Inch (`2480 x 3508 px` for A4).
pub const PRINT_DPI_DEFAULT: f32 = 300.0;

static PNG_FONTDB: OnceLock<Arc<usvg::fontdb::Database>> = OnceLock::new();

fn shared_png_fontdb() -> Arc<usvg::fontdb::Database> {
    PNG_FONTDB
        .get_or_init(|| {
            let mut db = usvg::fontdb::Database::new();
            db.load_font_data(EMBEDDED_TEXT_TTF.to_vec());
            db.load_system_fonts();
            db.set_serif_family("Tuffy");
            db.set_sans_serif_family("Tuffy");
            Arc::new(db)
        })
        .clone()
}

fn png_usvg_options() -> usvg::Options<'static> {
    usvg::Options {
        fontdb: shared_png_fontdb(),
        font_family: "Tuffy".to_owned(),
        ..usvg::Options::default()
    }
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

fn format_path_d(commands: &[PathCmdSp], scale: f32) -> String {
    let mut d = String::new();
    for cmd in commands {
        match *cmd {
            PathCmdSp::MoveTo(p) => {
                let _ = write!(d, "M {:.2} {:.2} ", p.x * scale, p.y * scale);
            }
            PathCmdSp::LineTo(p) => {
                let _ = write!(d, "L {:.2} {:.2} ", p.x * scale, p.y * scale);
            }
            PathCmdSp::CubicTo { ctrl1, ctrl2, to } => {
                let _ = write!(
                    d,
                    "C {:.2} {:.2}, {:.2} {:.2}, {:.2} {:.2} ",
                    ctrl1.x * scale,
                    ctrl1.y * scale,
                    ctrl2.x * scale,
                    ctrl2.y * scale,
                    to.x * scale,
                    to.y * scale
                );
            }
            PathCmdSp::Close => d.push_str("Z "),
        }
    }
    d.trim().to_owned()
}

fn render_page_to_svg(page: &EngravedPage, dpi: f32) -> String {
    let pt_to_px = dpi.clamp(72.0, 600.0) / 72.0;
    let pw = (page.width_pt * pt_to_px).round().max(1.0);
    let ph = (page.height_pt * pt_to_px).round().max(1.0);
    let margin = page.margin_pt * pt_to_px;
    let px_per_sp = page.pt_per_sp * pt_to_px;
    let text_fam = "'Tuffy', 'Songti SC', 'Hiragino Sans GB', 'PingFang SC', 'Noto Sans CJK SC', 'Microsoft YaHei', serif";

    let mut svg = String::with_capacity(32 * 1024);
    let _ = writeln!(
        svg,
        r##"<?xml version="1.0" encoding="UTF-8"?>
<svg xmlns="http://www.w3.org/2000/svg" width="{pw:.0}" height="{ph:.0}" viewBox="0 0 {pw:.0} {ph:.0}">
  <rect width="100%" height="100%" fill="#FAF8F5"/>"##
    );

    if page.page_number == 1 {
        let _ = writeln!(
            svg,
            r##"  <text x="{:.2}" y="{:.2}" text-anchor="middle" font-family="{text_fam}" font-size="{:.2}" font-weight="700" fill="#1C1B18">{}</text>"##,
            pw * 0.5,
            margin + 20.0 * pt_to_px,
            20.0 * pt_to_px,
            escape_xml(&page.title)
        );
        if !page.composer.is_empty() {
            let _ = writeln!(
                svg,
                r##"  <text x="{:.2}" y="{:.2}" text-anchor="end" font-family="{text_fam}" font-size="{:.2}" font-style="italic" fill="#57534E">{}</text>"##,
                pw - margin,
                margin + 42.0 * pt_to_px,
                11.0 * pt_to_px,
                escape_xml(&page.composer)
            );
        }
    } else {
        let _ = writeln!(
            svg,
            r##"  <text x="{:.2}" y="{:.2}" font-family="{text_fam}" font-size="{:.2}" font-style="italic" fill="#6B6660">{}</text>"##,
            margin,
            margin + 10.0 * pt_to_px,
            9.5 * pt_to_px,
            escape_xml(&page.title)
        );
    }

    for (sys_top_pt, sys) in &page.systems {
        let oy = *sys_top_pt * pt_to_px;
        let _ = writeln!(
            svg,
            r#"  <g data-system="{}" transform="translate({margin:.2}, {oy:.2})">"#,
            sys.system_idx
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
                        (rect_sp.h * px_per_sp).max(0.9),
                    );
                }
                DrawPrimitive::FilledPath { commands, role, .. } => {
                    let color = svg_color(*role);
                    let d = format_path_d(commands, px_per_sp);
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
                    if let Some(cmds) =
                        outline_smufl_glyph(page.font_theme, *codepoint, *pos_sp, *scale)
                    {
                        let d = format_path_d(&cmds, px_per_sp);
                        let _ = writeln!(
                            svg,
                            r#"    <path d="{d}" fill="{color}" fill-rule="nonzero"/>"#
                        );
                    } else {
                        let font_family = page.font_theme.font_family();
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
                        r#"    <text x="{:.2}" y="{:.2}" font-family="{text_fam}" font-size="{:.2}" font-weight="{weight}" font-style="{style}" fill="{color}">{}</text>"#,
                        pos_sp.x * px_per_sp,
                        pos_sp.y * px_per_sp,
                        size_sp * px_per_sp,
                        escape_xml(text),
                    );
                }
            }
        }
        svg.push_str("  </g>\n");
    }

    let _ = writeln!(
        svg,
        r##"  <text x="{:.2}" y="{:.2}" text-anchor="middle" font-family="{text_fam}" font-size="{:.2}" fill="#736E66">{} / {}</text>
</svg>"##,
        pw * 0.5,
        ph - margin + 12.0 * pt_to_px,
        9.5 * pt_to_px,
        page.page_number,
        page.total_pages
    );
    svg
}

fn rasterize_svg_pixmap(svg: &str, opt: &usvg::Options<'_>) -> tiny_skia::Pixmap {
    let tree = usvg::Tree::from_str(svg, opt).expect("usvg parse generated SVG");
    let size = tree.size().to_int_size();
    let mut pixmap = tiny_skia::Pixmap::new(size.width().max(1), size.height().max(1))
        .expect("allocate tiny_skia Pixmap");
    pixmap.fill(tiny_skia::Color::from_rgba8(0xFA, 0xF8, 0xF5, 0xFF));
    resvg::render(&tree, tiny_skia::Transform::default(), &mut pixmap.as_mut());
    pixmap
}

fn encode_pixmap_png(pixmap: &tiny_skia::Pixmap) -> Vec<u8> {
    let mut out = Vec::with_capacity((pixmap.width() * pixmap.height()) as usize / 2);
    {
        let mut encoder = png::Encoder::new(&mut out, pixmap.width(), pixmap.height());
        encoder.set_color(png::ColorType::Rgba);
        encoder.set_depth(png::BitDepth::Eight);
        let mut writer = encoder.write_header().expect("write PNG header");
        let mut raw = vec![0u8; (pixmap.width() * pixmap.height() * 4) as usize];
        for (i, p) in pixmap.pixels().iter().enumerate() {
            let a = p.alpha();
            let (r, g, b) = if a == 0 {
                (0, 0, 0)
            } else if a == 255 {
                (p.red(), p.green(), p.blue())
            } else {
                let af = f32::from(a) / 255.0;
                (
                    (f32::from(p.red()) / af).round().clamp(0.0, 255.0) as u8,
                    (f32::from(p.green()) / af).round().clamp(0.0, 255.0) as u8,
                    (f32::from(p.blue()) / af).round().clamp(0.0, 255.0) as u8,
                )
            };
            raw[i * 4] = r;
            raw[i * 4 + 1] = g;
            raw[i * 4 + 2] = b;
            raw[i * 4 + 3] = a;
        }
        writer.write_image_data(&raw).expect("encode PNG frame");
    }
    out
}

/// Renders a continuous `EngravedScore` into high-DPI RGBA8 PNG bytes (`px_per_sp = 24.0` ~= 300 DPI).
pub fn render_to_png(score: &EngravedScore, px_per_sp: f32) -> Vec<u8> {
    let svg = render_to_svg(score, px_per_sp.clamp(6.0, 48.0));
    let opt = png_usvg_options();
    let pixmap = rasterize_svg_pixmap(&svg, &opt);
    encode_pixmap_png(&pixmap)
}

/// Paginates `doc` and renders each A4 / US Letter page independently as high-DPI PNG bytes.
pub fn render_pages_to_png_with_options(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    cfg: PageLayoutConfig,
    opts: EngraveOptions,
    dpi: f32,
) -> Vec<Vec<u8>> {
    let pages = paginate_score_with_options(doc, font_theme, cfg, opts);
    let usvg_opt = png_usvg_options();
    pages
        .iter()
        .map(|page| {
            let svg = render_page_to_svg(page, dpi);
            let pm = rasterize_svg_pixmap(&svg, &usvg_opt);
            encode_pixmap_png(&pm)
        })
        .collect()
}

/// Paginates `doc` and returns one complete publication PNG sheet:
/// - For a 1-page score: an exact `dpi` A4 / US Letter page PNG (`2480 x 3508 px` at 300 DPI);
/// - For a multi-page score: all pages stacked vertically onto a `#EAE6DF` backdrop with subtle
///   inter-page dividers (scaling DPI gracefully when > 6 pages so total height stays `<= 24,000 px`).
pub fn render_document_to_png_sheet_with_options(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    cfg: PageLayoutConfig,
    opts: EngraveOptions,
    dpi: f32,
) -> Vec<u8> {
    let pages = paginate_score_with_options(doc, font_theme, cfg, opts);
    let usvg_opt = png_usvg_options();
    let clamped_dpi = dpi.clamp(72.0, 600.0);
    if pages.len() <= 1 {
        let Some(page) = pages.first() else {
            return Vec::new();
        };
        let svg = render_page_to_svg(page, clamped_dpi);
        let pm = rasterize_svg_pixmap(&svg, &usvg_opt);
        return encode_pixmap_png(&pm);
    }

    let (_, page_h_pt) = cfg.page_size.dimensions_pt();
    let max_total_h_px = 24_000.0f32;
    let est_h_per_page = page_h_pt * (clamped_dpi / 72.0);
    let effective_dpi = if est_h_per_page * (pages.len() as f32) > max_total_h_px {
        ((max_total_h_px / (pages.len() as f32)) / page_h_pt * 72.0).clamp(96.0, clamped_dpi)
    } else {
        clamped_dpi
    };

    let page_pixmaps: Vec<tiny_skia::Pixmap> = pages
        .iter()
        .map(|page| {
            let svg = render_page_to_svg(page, effective_dpi);
            rasterize_svg_pixmap(&svg, &usvg_opt)
        })
        .collect();

    let gap_px: u32 = 24;
    let out_w = page_pixmaps.iter().map(|p| p.width()).max().unwrap_or(1);
    let out_h: u32 = page_pixmaps.iter().map(|p| p.height()).sum::<u32>()
        + gap_px * (page_pixmaps.len().saturating_sub(1) as u32);

    let mut composite =
        tiny_skia::Pixmap::new(out_w, out_h.max(1)).expect("allocate composite multi-page Pixmap");
    composite.fill(tiny_skia::Color::from_rgba8(0xEA, 0xE6, 0xDF, 0xFF));

    let mut y_cursor = 0i32;
    for pm in &page_pixmaps {
        let x_off = ((out_w.saturating_sub(pm.width())) / 2) as i32;
        composite.draw_pixmap(
            x_off,
            y_cursor,
            pm.as_ref(),
            &tiny_skia::PixmapPaint::default(),
            tiny_skia::Transform::identity(),
            None,
        );
        y_cursor += pm.height() as i32 + gap_px as i32;
    }

    encode_pixmap_png(&composite)
}

/// Convenience wrapper exporting a `Staff`-view 300-DPI PNG sheet.
pub fn render_to_png_sheet(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    cfg: PageLayoutConfig,
) -> Vec<u8> {
    render_to_png_sheet_with_view(doc, font_theme, cfg, NotationViewMode::Staff)
}

/// Convenience wrapper exporting a 300-DPI PNG sheet in `view_mode` (`Staff`, `Jianpu`, or `Dual`).
pub fn render_to_png_sheet_with_view(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    cfg: PageLayoutConfig,
    view_mode: NotationViewMode,
) -> Vec<u8> {
    render_document_to_png_sheet_with_options(
        doc,
        font_theme,
        cfg,
        EngraveOptions {
            view_mode,
            collapse_multimeasure_rests: false,
        },
        PRINT_DPI_DEFAULT,
    )
}
