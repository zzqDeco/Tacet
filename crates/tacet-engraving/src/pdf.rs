//! Pure-Rust multi-page vector PDF 1.4 exporter (Flate-compressed streams, exact SMuFL outlines,
//! WinAnsi Type1 text, and optional system CJK vector outline fallback).

use std::fmt::Write as _;
use std::io::Write as _;
use std::path::PathBuf;
use std::sync::OnceLock;

use flate2::write::ZlibEncoder;
use flate2::Compression;
use tacet_ir::ScoreDocument;

use crate::fonts::outline_smufl_glyph;
use crate::pagination::{paginate_score_with_options, PageLayoutConfig};
use crate::types::{
    ColorRole, DrawPrimitive, EngraveOptions, MusicFontTheme, NotationViewMode, PathCmdSp,
};

static SYSTEM_CJK_FONT: OnceLock<Option<Vec<u8>>> = OnceLock::new();

/// Returns ordered platform-aware candidate paths for CJK vector PDF outline fallback.
/// Honors the `TACET_CJK_FONT` environment variable override first when set.
pub fn cjk_font_candidates() -> Vec<PathBuf> {
    let mut paths = Vec::new();
    if let Some(override_path) = std::env::var_os("TACET_CJK_FONT") {
        if !override_path.is_empty() {
            paths.push(PathBuf::from(override_path));
        }
    }

    #[cfg(target_os = "macos")]
    {
        for p in [
            "/System/Library/Fonts/Hiragino Sans GB.ttc",
            "/System/Library/Fonts/PingFang.ttc",
            "/System/Library/Fonts/AppleSDGothicNeo.ttc",
        ] {
            paths.push(PathBuf::from(p));
        }
    }

    #[cfg(target_os = "windows")]
    {
        let windir = std::env::var_os("WINDIR")
            .map(PathBuf::from)
            .unwrap_or_else(|| PathBuf::from(r"C:\Windows"));
        let fonts_dir = windir.join("Fonts");
        for name in [
            "msyh.ttc",
            "msyhbd.ttc",
            "simsun.ttc",
            "YuGothR.ttc",
            "malgun.ttf",
            "msgothic.ttc",
        ] {
            paths.push(fonts_dir.join(name));
        }
    }

    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        for p in [
            "/usr/share/fonts/opentype/noto/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/noto-cjk/NotoSansCJK-Regular.ttc",
            "/usr/share/fonts/truetype/wqy/wqy-zenhei.ttc",
            "/usr/share/fonts/opentype/noto/NotoSerifCJK-Regular.ttc",
        ] {
            paths.push(PathBuf::from(p));
        }
    }

    paths
}

fn load_system_cjk_font() -> Option<&'static [u8]> {
    SYSTEM_CJK_FONT
        .get_or_init(|| {
            for path in cjk_font_candidates() {
                if let Ok(bytes) = std::fs::read(&path) {
                    if ttf_parser::Face::parse(&bytes, 0).is_ok() {
                        return Some(bytes);
                    }
                }
            }
            None
        })
        .as_deref()
}

fn pdf_rgb(role: ColorRole) -> (f32, f32, f32) {
    match role {
        ColorRole::StaffLine => (0.247, 0.239, 0.224),
        ColorRole::Ink => (0.110, 0.106, 0.094),
        ColorRole::ChordSymbol => (0.114, 0.306, 0.847),
        ColorRole::Lyric => (0.200, 0.255, 0.333),
        ColorRole::Dynamic => (0.486, 0.176, 0.071),
        ColorRole::MeasureNumber => (0.471, 0.443, 0.424),
        ColorRole::Subtle => (0.659, 0.635, 0.620),
    }
}

fn winansi_byte(ch: char) -> Option<u8> {
    let code = ch as u32;
    if (0x20..=0x7E).contains(&code) || (0xA0..=0xFF).contains(&code) {
        return Some(code as u8);
    }
    match ch {
        '…' => Some(0x85),
        '‘' => Some(0x91),
        '’' => Some(0x92),
        '“' => Some(0x93),
        '”' => Some(0x94),
        '•' => Some(0x95),
        '–' => Some(0x96),
        '—' => Some(0x97),
        _ => None,
    }
}

fn pdf_escape_winansi(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for ch in s.chars() {
        match winansi_byte(ch) {
            Some(b'(') => out.push_str("\\("),
            Some(b')') => out.push_str("\\)"),
            Some(b'\\') => out.push_str("\\\\"),
            Some(b) if (0x20..=0x7E).contains(&b) => out.push(b as char),
            Some(b) => {
                let _ = write!(out, "\\{:03o}", b);
            }
            None => out.push('?'),
        }
    }
    out
}

fn is_winansi(s: &str) -> bool {
    s.chars().all(|c| winansi_byte(c).is_some())
}

struct PdfOutlineDrawer<'a> {
    out: &'a mut String,
    origin_x: f32,
    origin_y_pdf: f32,
    scale: f32,
    cur_x: f32,
    cur_y: f32,
    start_x: f32,
    start_y: f32,
}

impl ttf_parser::OutlineBuilder for PdfOutlineDrawer<'_> {
    fn move_to(&mut self, x: f32, y: f32) {
        let tx = self.origin_x + x * self.scale;
        let ty = self.origin_y_pdf + y * self.scale;
        self.cur_x = tx;
        self.cur_y = ty;
        self.start_x = tx;
        self.start_y = ty;
        let _ = writeln!(self.out, "{tx:.2} {ty:.2} m");
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let tx = self.origin_x + x * self.scale;
        let ty = self.origin_y_pdf + y * self.scale;
        self.cur_x = tx;
        self.cur_y = ty;
        let _ = writeln!(self.out, "{tx:.2} {ty:.2} l");
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let qx = self.origin_x + x1 * self.scale;
        let qy = self.origin_y_pdf + y1 * self.scale;
        let tx = self.origin_x + x * self.scale;
        let ty = self.origin_y_pdf + y * self.scale;
        // Exact quadratic-to-cubic degree elevation for lossless TrueType outlines.
        let c1x = self.cur_x + (2.0 / 3.0) * (qx - self.cur_x);
        let c1y = self.cur_y + (2.0 / 3.0) * (qy - self.cur_y);
        let c2x = tx + (2.0 / 3.0) * (qx - tx);
        let c2y = ty + (2.0 / 3.0) * (qy - ty);
        self.cur_x = tx;
        self.cur_y = ty;
        let _ = writeln!(
            self.out,
            "{c1x:.2} {c1y:.2} {c2x:.2} {c2y:.2} {tx:.2} {ty:.2} c"
        );
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let tx = self.origin_x + x * self.scale;
        let ty = self.origin_y_pdf + y * self.scale;
        self.cur_x = tx;
        self.cur_y = ty;
        let _ = writeln!(
            self.out,
            "{:.2} {:.2} {:.2} {:.2} {tx:.2} {ty:.2} c",
            self.origin_x + x1 * self.scale,
            self.origin_y_pdf + y1 * self.scale,
            self.origin_x + x2 * self.scale,
            self.origin_y_pdf + y2 * self.scale,
        );
    }

    fn close(&mut self) {
        self.cur_x = self.start_x;
        self.cur_y = self.start_y;
        let _ = writeln!(self.out, "h");
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_text_line(
    stream: &mut String,
    text: &str,
    x_pt: f32,
    baseline_y_pdf: f32,
    size_pt: f32,
    font_key: &str,
    rgb: (f32, f32, f32),
    center: bool,
) {
    if text.is_empty() {
        return;
    }
    let (r, g, b) = rgb;
    if is_winansi(text) {
        let est_w = text.chars().count() as f32 * size_pt * 0.48;
        let draw_x = if center { x_pt - est_w * 0.5 } else { x_pt };
        let _ = writeln!(
            stream,
            "{r:.3} {g:.3} {b:.3} rg BT /{font_key} {size_pt:.2} Tf 1 0 0 1 {draw_x:.2} {baseline_y_pdf:.2} Tm ({}) Tj ET",
            pdf_escape_winansi(text)
        );
        return;
    }

    if let Some(font_bytes) = load_system_cjk_font() {
        if let Ok(face) = ttf_parser::Face::parse(font_bytes, 0) {
            let scale = size_pt / f32::from(face.units_per_em()).max(1.0);
            let mut total_w = 0.0f32;
            for ch in text.chars() {
                if let Some(gid) = face.glyph_index(ch) {
                    total_w += f32::from(face.glyph_hor_advance(gid).unwrap_or(1000)) * scale;
                } else {
                    total_w += size_pt * 0.5;
                }
            }
            let mut pen_x = if center { x_pt - total_w * 0.5 } else { x_pt };
            let _ = writeln!(stream, "{r:.3} {g:.3} {b:.3} rg");
            for ch in text.chars() {
                if let Some(gid) = face.glyph_index(ch) {
                    let mut drawer = PdfOutlineDrawer {
                        out: stream,
                        origin_x: pen_x,
                        origin_y_pdf: baseline_y_pdf,
                        scale,
                        cur_x: pen_x,
                        cur_y: baseline_y_pdf,
                        start_x: pen_x,
                        start_y: baseline_y_pdf,
                    };
                    if face.outline_glyph(gid, &mut drawer).is_some() {
                        let _ = writeln!(stream, "f");
                    }
                    pen_x += f32::from(face.glyph_hor_advance(gid).unwrap_or(1000)) * scale;
                } else {
                    pen_x += size_pt * 0.5;
                }
            }
            return;
        }
    }

    // Safe WinAnsi fallback when no system CJK font is available (e.g. headless Linux CI).
    let est_w = text.chars().count() as f32 * size_pt * 0.5;
    let draw_x = if center { x_pt - est_w * 0.5 } else { x_pt };
    let _ = writeln!(
        stream,
        "{r:.3} {g:.3} {b:.3} rg BT /{font_key} {size_pt:.2} Tf 1 0 0 1 {draw_x:.2} {baseline_y_pdf:.2} Tm ({}) Tj ET",
        pdf_escape_winansi(text)
    );
}

fn write_path_commands(
    stream: &mut String,
    commands: &[PathCmdSp],
    origin_x_pt: f32,
    origin_y_pt: f32,
    page_h_pt: f32,
    pt_per_sp: f32,
) {
    for cmd in commands {
        match *cmd {
            PathCmdSp::MoveTo(p) => {
                let x = origin_x_pt + p.x * pt_per_sp;
                let y = page_h_pt - (origin_y_pt + p.y * pt_per_sp);
                let _ = writeln!(stream, "{x:.2} {y:.2} m");
            }
            PathCmdSp::LineTo(p) => {
                let x = origin_x_pt + p.x * pt_per_sp;
                let y = page_h_pt - (origin_y_pt + p.y * pt_per_sp);
                let _ = writeln!(stream, "{x:.2} {y:.2} l");
            }
            PathCmdSp::CubicTo { ctrl1, ctrl2, to } => {
                let x1 = origin_x_pt + ctrl1.x * pt_per_sp;
                let y1 = page_h_pt - (origin_y_pt + ctrl1.y * pt_per_sp);
                let x2 = origin_x_pt + ctrl2.x * pt_per_sp;
                let y2 = page_h_pt - (origin_y_pt + ctrl2.y * pt_per_sp);
                let x = origin_x_pt + to.x * pt_per_sp;
                let y = page_h_pt - (origin_y_pt + to.y * pt_per_sp);
                let _ = writeln!(stream, "{x1:.2} {y1:.2} {x2:.2} {y2:.2} {x:.2} {y:.2} c");
            }
            PathCmdSp::Close => {
                let _ = writeln!(stream, "h");
            }
        }
    }
    let _ = writeln!(stream, "f");
}

/// Renders a `ScoreDocument` into a valid, multi-page, Flate-compressed vector `%PDF-1.4` file.
pub fn render_to_pdf(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    cfg: PageLayoutConfig,
) -> Vec<u8> {
    render_to_pdf_with_view(doc, font_theme, cfg, NotationViewMode::Staff)
}

/// Renders a `ScoreDocument` into PDF in the chosen `NotationViewMode` (`Staff`, `Jianpu`, or `Dual`).
pub fn render_to_pdf_with_view(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    cfg: PageLayoutConfig,
    view_mode: NotationViewMode,
) -> Vec<u8> {
    render_to_pdf_with_options(
        doc,
        font_theme,
        cfg,
        EngraveOptions {
            view_mode,
            collapse_multimeasure_rests: false,
        },
    )
}

/// Renders a `ScoreDocument` into PDF using full `EngraveOptions` (including multi-measure rests).
pub fn render_to_pdf_with_options(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    cfg: PageLayoutConfig,
    opts: EngraveOptions,
) -> Vec<u8> {
    let pages = paginate_score_with_options(doc, font_theme, cfg, opts);
    // Fixed object IDs:
    // 1: Catalog, 2: Pages, 3: F1 Times-Roman, 4: F2 Times-Bold, 5: F3 Times-Italic, 6: F4 Times-BoldItalic
    let mut objects: Vec<Vec<u8>> = vec![
        Vec::new(),
        Vec::new(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Times-Roman /Encoding /WinAnsiEncoding >>"
            .to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Times-Bold /Encoding /WinAnsiEncoding >>"
            .to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Times-Italic /Encoding /WinAnsiEncoding >>"
            .to_vec(),
        b"<< /Type /Font /Subtype /Type1 /BaseFont /Times-BoldItalic /Encoding /WinAnsiEncoding >>"
            .to_vec(),
    ];

    let mut page_obj_ids = Vec::with_capacity(pages.len());

    for page in &pages {
        let mut s = String::with_capacity(16 * 1024);
        let ph = page.height_pt;
        let pw = page.width_pt;
        let pt_per_sp = page.pt_per_sp;

        // Clean paper background
        let _ = writeln!(s, "1.0 1.0 1.0 rg 0 0 {pw:.2} {ph:.2} re f");

        // Header
        if page.page_number == 1 {
            draw_text_line(
                &mut s,
                &page.title,
                pw * 0.5,
                ph - page.margin_pt - 20.0,
                20.0,
                "F2",
                (0.11, 0.106, 0.094),
                true,
            );
            if !page.composer.is_empty() {
                draw_text_line(
                    &mut s,
                    &page.composer,
                    pw - page.margin_pt - 140.0,
                    ph - page.margin_pt - 42.0,
                    11.0,
                    "F3",
                    (0.35, 0.33, 0.30),
                    false,
                );
            }
        } else {
            draw_text_line(
                &mut s,
                &page.title,
                page.margin_pt,
                ph - page.margin_pt - 10.0,
                9.5,
                "F3",
                (0.42, 0.40, 0.38),
                false,
            );
        }

        // Systems
        for (sys_top_pt, sys) in &page.systems {
            let ox = page.margin_pt;
            let oy = *sys_top_pt;
            for prim in &sys.primitives {
                match prim {
                    DrawPrimitive::Rect { rect_sp, role, .. } => {
                        let (r, g, b) = pdf_rgb(*role);
                        let x = ox + rect_sp.x * pt_per_sp;
                        let h = (rect_sp.h * pt_per_sp).max(0.35);
                        let y_pdf = ph - (oy + rect_sp.y * pt_per_sp) - h;
                        let w = rect_sp.w * pt_per_sp;
                        let _ = writeln!(
                            s,
                            "{r:.3} {g:.3} {b:.3} rg {x:.2} {y_pdf:.2} {w:.2} {h:.2} re f"
                        );
                    }
                    DrawPrimitive::FilledPath { commands, role, .. } => {
                        let (r, g, b) = pdf_rgb(*role);
                        let _ = writeln!(s, "{r:.3} {g:.3} {b:.3} rg");
                        write_path_commands(&mut s, commands, ox, oy, ph, pt_per_sp);
                    }
                    DrawPrimitive::SmuflGlyph {
                        pos_sp,
                        codepoint,
                        scale,
                        role,
                        ..
                    } => {
                        if let Some(cmds) =
                            outline_smufl_glyph(page.font_theme, *codepoint, *pos_sp, *scale)
                        {
                            let (r, g, b) = pdf_rgb(*role);
                            let _ = writeln!(s, "{r:.3} {g:.3} {b:.3} rg");
                            write_path_commands(&mut s, &cmds, ox, oy, ph, pt_per_sp);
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
                        let fk = match (*bold, *italic) {
                            (true, true) => "F4",
                            (true, false) => "F2",
                            (false, true) => "F3",
                            (false, false) => "F1",
                        };
                        let x = ox + pos_sp.x * pt_per_sp;
                        let y_pdf = ph - (oy + pos_sp.y * pt_per_sp);
                        draw_text_line(
                            &mut s,
                            text,
                            x,
                            y_pdf,
                            size_sp * pt_per_sp,
                            fk,
                            pdf_rgb(*role),
                            false,
                        );
                    }
                }
            }
        }

        // Page footer
        let footer = format!("{} / {}", page.page_number, page.total_pages);
        draw_text_line(
            &mut s,
            &footer,
            pw * 0.5,
            page.margin_pt - 12.0,
            9.5,
            "F1",
            (0.45, 0.43, 0.40),
            true,
        );

        let mut enc = ZlibEncoder::new(Vec::new(), Compression::default());
        let _ = enc.write_all(s.as_bytes());
        let compressed = enc.finish().unwrap_or_else(|_| s.into_bytes());

        let mut stream_obj = format!(
            "<< /Length {} /Filter /FlateDecode >>\nstream\n",
            compressed.len()
        )
        .into_bytes();
        stream_obj.extend_from_slice(&compressed);
        stream_obj.extend_from_slice(b"\nendstream");

        let content_id = objects.len() + 1;
        objects.push(stream_obj);

        let page_id = objects.len() + 1;
        let page_dict = format!(
            "<< /Type /Page /Parent 2 0 R /MediaBox [0 0 {pw:.2} {ph:.2}] /Resources << /Font << /F1 3 0 R /F2 4 0 R /F3 5 0 R /F4 6 0 R >> >> /Contents {content_id} 0 R >>"
        )
        .into_bytes();
        objects.push(page_dict);
        page_obj_ids.push(page_id);
    }

    let kids = page_obj_ids
        .iter()
        .map(|id| format!("{id} 0 R"))
        .collect::<Vec<_>>()
        .join(" ");
    objects[0] = b"<< /Type /Catalog /Pages 2 0 R >>".to_vec();
    objects[1] = format!(
        "<< /Type /Pages /Kids [{kids}] /Count {} >>",
        page_obj_ids.len()
    )
    .into_bytes();

    // Serialize PDF with exact xref byte offsets.
    let mut pdf = Vec::with_capacity(64 * 1024);
    pdf.extend_from_slice(b"%PDF-1.4\n%\xE2\xE3\xCF\xD3\n");
    let mut offsets = Vec::with_capacity(objects.len() + 1);
    offsets.push(0usize);

    for (idx, body) in objects.iter().enumerate() {
        offsets.push(pdf.len());
        pdf.extend_from_slice(format!("{} 0 obj\n", idx + 1).as_bytes());
        pdf.extend_from_slice(body);
        pdf.extend_from_slice(b"\nendobj\n");
    }

    let xref_offset = pdf.len();
    pdf.extend_from_slice(format!("xref\n0 {}\n", objects.len() + 1).as_bytes());
    pdf.extend_from_slice(b"0000000000 65535 f \n");
    for off in &offsets[1..] {
        pdf.extend_from_slice(format!("{off:010} 00000 n \n").as_bytes());
    }
    pdf.extend_from_slice(
        format!(
            "trailer\n<< /Size {} /Root 1 0 R >>\nstartxref\n{xref_offset}\n%%EOF\n",
            objects.len() + 1
        )
        .as_bytes(),
    );
    pdf
}
