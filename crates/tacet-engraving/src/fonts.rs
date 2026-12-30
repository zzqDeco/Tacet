use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};

use smufl::{Glyph, Metadata, StaffSpaces};

use crate::types::{MusicFontTheme, PathCmdSp, PointSp, RectSp};

const BRAVURA_JSON: &str = include_str!("../../../assets/metadata/bravura_metadata.json");
const PETALUMA_JSON: &str = include_str!("../../../assets/metadata/petaluma_metadata.json");
const BRAVURA_OTF: &[u8] = include_bytes!("../../../assets/fonts/Bravura.otf");
const PETALUMA_OTF: &[u8] = include_bytes!("../../../assets/fonts/Petaluma.otf");

/// Public-Domain `Tuffy.ttf` bundled for exact OpenType `ttf-parser` text measurement,
/// optical Jianpu numeral centering, GPUI fallback registration, and cross-platform Golden PNGs.
pub const EMBEDDED_TEXT_TTF: &[u8] = include_bytes!("../../../assets/fonts/Tuffy.ttf");

struct EmbeddedTextMetrics {
    units_per_em: f32,
    ascii_advance_em: [f32; 128],
    /// Per-ASCII ink bounding box `(x_min, y_min, x_max, y_max)` in OpenType `+Y`-up em units.
    ascii_bbox_em: [Option<(f32, f32, f32, f32)>; 128],
}

static EMBEDDED_TEXT_METRICS: OnceLock<EmbeddedTextMetrics> = OnceLock::new();

fn embedded_text_metrics() -> &'static EmbeddedTextMetrics {
    EMBEDDED_TEXT_METRICS.get_or_init(|| {
        let mut advance_em = [0.55f32; 128];
        let mut bbox_em = [None; 128];
        let mut units_per_em = 2048.0f32;
        if let Ok(face) = ttf_parser::Face::parse(EMBEDDED_TEXT_TTF, 0) {
            units_per_em = f32::from(face.units_per_em()).max(1.0);
            for code in 0u8..128u8 {
                let ch = code as char;
                if let Some(gid) = face.glyph_index(ch) {
                    if let Some(adv) = face.glyph_hor_advance(gid) {
                        advance_em[code as usize] = f32::from(adv) / units_per_em;
                    }
                    if let Some(bb) = face.glyph_bounding_box(gid) {
                        bbox_em[code as usize] = Some((
                            f32::from(bb.x_min) / units_per_em,
                            f32::from(bb.y_min) / units_per_em,
                            f32::from(bb.x_max) / units_per_em,
                            f32::from(bb.y_max) / units_per_em,
                        ));
                    }
                }
            }
        }
        EmbeddedTextMetrics {
            units_per_em,
            ascii_advance_em: advance_em,
            ascii_bbox_em: bbox_em,
        }
    })
}

fn is_cjk_wide_char(ch: char) -> bool {
    let cp = ch as u32;
    (0x2E80..=0x9FFF).contains(&cp)
        || (0xAC00..=0xD7AF).contains(&cp)
        || (0xF900..=0xFAFF).contains(&cp)
        || (0xFF00..=0xFFEF).contains(&cp)
}

/// Computes horizontal advance width in `StaffSpaces` using exact OpenType `hmtx` metrics from
/// `EMBEDDED_TEXT_TTF` (with CJK wide-character fallback).
pub fn measure_embedded_text_advance_sp(text: &str, size_sp: f32) -> f32 {
    let m = embedded_text_metrics();
    let mut adv = 0.0f32;
    for ch in text.chars() {
        let code = ch as u32;
        if code < 128 {
            adv += m.ascii_advance_em[code as usize] * size_sp;
        } else if is_cjk_wide_char(ch) {
            adv += 1.0 * size_sp;
        } else {
            adv += 0.56 * size_sp;
        }
    }
    adv.max(0.35)
}

/// Computes the exact OpenType ink bounding box in `StaffSpaces` for `text` at baseline `pos_sp`
/// using `ttf-parser` glyph bounding boxes from `EMBEDDED_TEXT_TTF` (plus italic overhang & bold
/// stroke expansion, and square ink fallback for CJK ideographs).
pub fn measure_embedded_text_bbox_sp(
    text: &str,
    pos_sp: PointSp,
    size_sp: f32,
    bold: bool,
    italic: bool,
) -> RectSp {
    let m = embedded_text_metrics();
    let mut pen_x = pos_sp.x;
    let mut min_x = f32::MAX;
    let mut max_x = f32::MIN;
    let mut min_y = f32::MAX;
    let mut max_y = f32::MIN;

    for ch in text.chars() {
        let code = ch as u32;
        if code < 128 {
            let idx = code as usize;
            let adv = m.ascii_advance_em[idx] * size_sp;
            if let Some((x0, y0, x1, y1)) = m.ascii_bbox_em[idx] {
                let gx0 = pen_x + x0 * size_sp;
                let gx1 = pen_x + x1 * size_sp;
                let gy0 = pos_sp.y - y1 * size_sp;
                let gy1 = pos_sp.y - y0 * size_sp;
                min_x = min_x.min(gx0);
                max_x = max_x.max(gx1);
                min_y = min_y.min(gy0);
                max_y = max_y.max(gy1);
            }
            pen_x += adv;
        } else if !ch.is_whitespace() {
            let adv = if is_cjk_wide_char(ch) {
                1.0 * size_sp
            } else {
                0.56 * size_sp
            };
            min_x = min_x.min(pen_x);
            max_x = max_x.max(pen_x + adv);
            min_y = min_y.min(pos_sp.y - 0.82 * size_sp);
            max_y = max_y.max(pos_sp.y + 0.16 * size_sp);
            pen_x += adv;
        } else {
            pen_x += 0.30 * size_sp;
        }
    }

    if min_x > max_x || min_y > max_y {
        return RectSp::new(pos_sp.x, pos_sp.y - size_sp * 0.75, 0.35, size_sp * 0.9);
    }

    let h = (max_y - min_y).max(0.15);
    if italic {
        max_x += 0.14 * h;
    }
    if bold {
        min_x -= 0.015 * size_sp;
        max_x += 0.015 * size_sp;
    }
    RectSp::new(min_x, min_y, (max_x - min_x).max(0.20), h)
}

/// Returns the optical ink center X ratio `(0.0..1.0)` relative to horizontal advance for an ASCII
/// digit `'0'..='9'` in `EMBEDDED_TEXT_TTF`, so Jianpu octave dots center on true ink geometry.
pub fn digit_optical_center_ratio(digit: char) -> f32 {
    if !digit.is_ascii_digit() {
        return 0.5;
    }
    let m = embedded_text_metrics();
    let idx = digit as usize;
    let adv = m.ascii_advance_em[idx];
    if adv <= 1e-4 {
        return 0.5;
    }
    match m.ascii_bbox_em[idx] {
        Some((x0, _, x1, _)) => (((x0 + x1) * 0.5) / adv).clamp(0.38, 0.62),
        None => 0.5,
    }
}

/// Extracts exact cubic-elevated OpenType vector outlines in `StaffSpaces` from `EMBEDDED_TEXT_TTF`
/// for pure-ASCII text (e.g., Jianpu numerals `"0".."7"`, `"#4"`, `"1 = C"`).
pub fn outline_embedded_text_glyphs(
    text: &str,
    pos_sp: PointSp,
    size_sp: f32,
) -> Option<Vec<PathCmdSp>> {
    let m = embedded_text_metrics();
    let face = ttf_parser::Face::parse(EMBEDDED_TEXT_TTF, 0).ok()?;
    let factor = size_sp / m.units_per_em;
    let mut pen_x = pos_sp.x;
    let mut out = Vec::new();
    for ch in text.chars() {
        let gid = face.glyph_index(ch)?;
        let mut builder = SmuflOutlineBuilder::new(PointSp::new(pen_x, pos_sp.y), factor);
        let _ = face.outline_glyph(gid, &mut builder);
        out.extend(builder.commands);
        let adv = f32::from(face.glyph_hor_advance(gid).unwrap_or(1000)) * factor;
        pen_x += adv;
    }
    (!out.is_empty()).then_some(out)
}

static BRAVURA_META: OnceLock<Metadata> = OnceLock::new();
static PETALUMA_META: OnceLock<Metadata> = OnceLock::new();

/// Loads and caches the parsed SMuFL metadata for the selected embedded music font.
pub fn smufl_metadata(theme: MusicFontTheme) -> &'static Metadata {
    match theme {
        MusicFontTheme::Bravura => BRAVURA_META.get_or_init(|| {
            Metadata::from_reader(BRAVURA_JSON.as_bytes())
                .expect("bundled bravura_metadata.json must be valid SMuFL JSON")
        }),
        MusicFontTheme::Petaluma => PETALUMA_META.get_or_init(|| {
            Metadata::from_reader(PETALUMA_JSON.as_bytes())
                .expect("bundled petaluma_metadata.json must be valid SMuFL JSON")
        }),
    }
}

/// Resolved engraving metrics extracted from SMuFL metadata with sensible spec defaults.
#[derive(Debug, Clone, Copy)]
pub struct EngravingMetrics {
    pub staff_line_thickness: f32,
    pub stem_thickness: f32,
    pub barline_thickness: f32,
    pub thick_barline_thickness: f32,
    pub barline_separation: f32,
    pub beam_thickness: f32,
    pub beam_spacing: f32,
    pub leger_line_thickness: f32,
    pub leger_line_extension: f32,
    pub notehead_black_width: f32,
    pub notehead_half_width: f32,
    pub notehead_whole_width: f32,
    pub accidental_col_width: f32,
    /// Minimum vertical staff-position separation (in diatonic steps, `1 step = 0.5 sp`) required
    /// for two accidentals to share the same horizontal column without bounding-box overlap.
    pub accidental_min_step_gap: i32,
    pub stem_up_se: (f32, f32),
    pub stem_down_nw: (f32, f32),
}

impl EngravingMetrics {
    pub fn from_theme(theme: MusicFontTheme) -> Self {
        let meta = smufl_metadata(theme);
        let d = &meta.engraving_defaults;

        let sp = |opt: Option<StaffSpaces>, fallback: f32| -> f32 {
            opt.map(|s| s.0 as f32).unwrap_or(fallback)
        };

        let width_of = |g: Glyph, fallback: f32| -> f32 {
            meta.advance_widths
                .get(g)
                .map(|w| w.0 as f32)
                .or_else(|| {
                    meta.bounding_boxes
                        .get(g)
                        .map(|bb| (bb.ne.x().0 - bb.sw.x().0) as f32)
                })
                .unwrap_or(fallback)
        };

        let height_of = |g: Glyph, fallback: f32| -> f32 {
            meta.bounding_boxes
                .get(g)
                .map(|bb| (bb.ne.y().0 - bb.sw.y().0) as f32)
                .unwrap_or(fallback)
        };
        let max_acc_h = height_of(Glyph::AccidentalSharp, 2.8)
            .max(height_of(Glyph::AccidentalNatural, 2.8))
            .max(height_of(Glyph::AccidentalFlat, 2.5));
        let accidental_min_step_gap = ((max_acc_h * 2.0).ceil() as i32).max(6);

        let black_anchors = meta.anchors.get(Glyph::NoteheadBlack);
        let stem_up_se = black_anchors
            .and_then(|a| a.stem_up_se)
            .map(|c| (c.x().0 as f32, c.y().0 as f32))
            .unwrap_or((1.18, 0.168));
        let stem_down_nw = black_anchors
            .and_then(|a| a.stem_down_nw)
            .map(|c| (c.x().0 as f32, c.y().0 as f32))
            .unwrap_or((0.0, -0.168));

        Self {
            staff_line_thickness: sp(d.staff_line_thickness, 0.13),
            stem_thickness: sp(d.stem_thickness, 0.12),
            barline_thickness: sp(d.thin_barline_thickness, 0.16),
            thick_barline_thickness: sp(d.thick_barline_thickness, 0.5),
            barline_separation: sp(d.barline_separation, 0.4),
            beam_thickness: sp(d.beam_thickness, 0.5),
            beam_spacing: sp(d.beam_spacing, 0.25),
            leger_line_thickness: sp(d.leger_line_thickness, 0.16),
            leger_line_extension: sp(d.leger_line_extension, 0.4),
            notehead_black_width: width_of(Glyph::NoteheadBlack, 1.18),
            notehead_half_width: width_of(Glyph::NoteheadHalf, 1.18),
            notehead_whole_width: width_of(Glyph::NoteheadWhole, 1.68),
            accidental_col_width: width_of(Glyph::AccidentalSharp, 1.02)
                .max(width_of(Glyph::AccidentalFlat, 0.92))
                + 0.18,
            accidental_min_step_gap,
            stem_up_se,
            stem_down_nw,
        }
    }
}

pub fn time_sig_digit_glyph(digit: u8) -> Glyph {
    match digit {
        0 => Glyph::TimeSig0,
        1 => Glyph::TimeSig1,
        2 => Glyph::TimeSig2,
        3 => Glyph::TimeSig3,
        4 => Glyph::TimeSig4,
        5 => Glyph::TimeSig5,
        6 => Glyph::TimeSig6,
        7 => Glyph::TimeSig7,
        8 => Glyph::TimeSig8,
        _ => Glyph::TimeSig9,
    }
}

struct SmuflOutlineBuilder {
    pos_sp: PointSp,
    factor: f32,
    commands: Vec<PathCmdSp>,
    subpath_start: PointSp,
    last_pt: PointSp,
}

impl SmuflOutlineBuilder {
    fn new(pos_sp: PointSp, factor: f32) -> Self {
        Self {
            pos_sp,
            factor,
            commands: Vec::with_capacity(32),
            subpath_start: pos_sp,
            last_pt: pos_sp,
        }
    }

    #[inline]
    fn map_pt(&self, x: f32, y: f32) -> PointSp {
        // OpenType glyph coordinates use +Y upward; StaffSpaces use +Y downward.
        PointSp::new(
            self.pos_sp.x + x * self.factor,
            self.pos_sp.y - y * self.factor,
        )
    }
}

impl ttf_parser::OutlineBuilder for SmuflOutlineBuilder {
    fn move_to(&mut self, x: f32, y: f32) {
        let p = self.map_pt(x, y);
        self.subpath_start = p;
        self.last_pt = p;
        self.commands.push(PathCmdSp::MoveTo(p));
    }

    fn line_to(&mut self, x: f32, y: f32) {
        let p = self.map_pt(x, y);
        self.last_pt = p;
        self.commands.push(PathCmdSp::LineTo(p));
    }

    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        let p0 = self.last_pt;
        let q1 = self.map_pt(x1, y1);
        let p = self.map_pt(x, y);
        // Exact degree elevation from quadratic Bezier (p0, q1, p) to cubic Bezier.
        let ctrl1 = PointSp::new(
            p0.x + (2.0 / 3.0) * (q1.x - p0.x),
            p0.y + (2.0 / 3.0) * (q1.y - p0.y),
        );
        let ctrl2 = PointSp::new(
            p.x + (2.0 / 3.0) * (q1.x - p.x),
            p.y + (2.0 / 3.0) * (q1.y - p.y),
        );
        self.last_pt = p;
        self.commands.push(PathCmdSp::CubicTo {
            ctrl1,
            ctrl2,
            to: p,
        });
    }

    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        let ctrl1 = self.map_pt(x1, y1);
        let ctrl2 = self.map_pt(x2, y2);
        let p = self.map_pt(x, y);
        self.last_pt = p;
        self.commands.push(PathCmdSp::CubicTo {
            ctrl1,
            ctrl2,
            to: p,
        });
    }

    fn close(&mut self) {
        self.last_pt = self.subpath_start;
        self.commands.push(PathCmdSp::Close);
    }
}

struct CachedGlyph {
    unit_commands: Vec<PathCmdSp>,
    unit_bbox: RectSp,
}

type GlyphCacheMap = HashMap<(MusicFontTheme, char), Option<Arc<CachedGlyph>>>;

static GLYPH_CACHE: OnceLock<RwLock<GlyphCacheMap>> = OnceLock::new();

thread_local! {
    static TLS_GLYPH_CACHE: RefCell<GlyphCacheMap> = RefCell::new(HashMap::new());
}

fn compute_commands_bbox(commands: &[PathCmdSp]) -> Option<RectSp> {
    let mut min_x = f32::MAX;
    let mut max_x = f32::MIN;
    let mut min_y = f32::MAX;
    let mut max_y = f32::MIN;
    for cmd in commands {
        match *cmd {
            PathCmdSp::MoveTo(p) | PathCmdSp::LineTo(p) => {
                min_x = min_x.min(p.x);
                max_x = max_x.max(p.x);
                min_y = min_y.min(p.y);
                max_y = max_y.max(p.y);
            }
            PathCmdSp::CubicTo { ctrl1, ctrl2, to } => {
                for p in [ctrl1, ctrl2, to] {
                    min_x = min_x.min(p.x);
                    max_x = max_x.max(p.x);
                    min_y = min_y.min(p.y);
                    max_y = max_y.max(p.y);
                }
            }
            PathCmdSp::Close => {}
        }
    }
    (min_x <= max_x && min_y <= max_y)
        .then(|| RectSp::new(min_x, min_y, max_x - min_x, max_y - min_y))
}

fn cached_unit_glyph(theme: MusicFontTheme, codepoint: char) -> Option<Arc<CachedGlyph>> {
    if let Some(hit) = TLS_GLYPH_CACHE.with(|tls| tls.borrow().get(&(theme, codepoint)).cloned()) {
        return hit;
    }

    let cache = GLYPH_CACHE.get_or_init(|| RwLock::new(HashMap::new()));
    if let Ok(guard) = cache.read() {
        if let Some(entry) = guard.get(&(theme, codepoint)) {
            let cloned = entry.clone();
            TLS_GLYPH_CACHE.with(|tls| {
                tls.borrow_mut().insert((theme, codepoint), cloned.clone());
            });
            return cloned;
        }
    }

    let otf_bytes = match theme {
        MusicFontTheme::Bravura => BRAVURA_OTF,
        MusicFontTheme::Petaluma => PETALUMA_OTF,
    };
    let extracted = ttf_parser::Face::parse(otf_bytes, 0).ok().and_then(|face| {
        let units_per_sp = (f32::from(face.units_per_em()) / crate::STAFF_SPACES_PER_EM).max(1.0);
        let glyph_id = face.glyph_index(codepoint)?;
        let mut builder = SmuflOutlineBuilder::new(PointSp::new(0.0, 0.0), 1.0 / units_per_sp);
        face.outline_glyph(glyph_id, &mut builder)?;
        if builder.commands.is_empty() {
            return None;
        }
        let unit_bbox = compute_commands_bbox(&builder.commands)?;
        Some(Arc::new(CachedGlyph {
            unit_commands: builder.commands,
            unit_bbox,
        }))
    });

    if let Ok(mut guard) = cache.write() {
        guard.insert((theme, codepoint), extracted.clone());
    }
    TLS_GLYPH_CACHE.with(|tls| {
        tls.borrow_mut()
            .insert((theme, codepoint), extracted.clone());
    });
    extracted
}

/// Visits the cached unit-scale OpenType outline slice for a SMuFL glyph with zero lock
/// contention on repeated render-thread lookups and zero per-call `Vec` allocation.
pub fn with_smufl_unit_outline<R>(
    theme: MusicFontTheme,
    codepoint: char,
    f: impl FnOnce(&[PathCmdSp]) -> R,
) -> Option<R> {
    let glyph = cached_unit_glyph(theme, codepoint)?;
    Some(f(&glyph.unit_commands))
}

/// Returns the cached OpenType vector outline bounding box in `StaffSpaces` in O(1) time.
pub fn smufl_glyph_bbox(
    theme: MusicFontTheme,
    codepoint: char,
    pos_sp: PointSp,
    scale: f32,
) -> Option<RectSp> {
    let glyph = cached_unit_glyph(theme, codepoint)?;
    let b = glyph.unit_bbox;
    Some(RectSp::new(
        pos_sp.x + b.x * scale,
        pos_sp.y + b.y * scale,
        b.w * scale,
        b.h * scale,
    ))
}

/// Extracts exact OpenType vector outline commands in `StaffSpaces` for a SMuFL glyph from the
/// bundled `Bravura.otf` or `Petaluma.otf` font (with unit-outline memoization for 120 FPS rendering).
///
/// Rendering SMuFL outlines directly as `FillRule::NonZero` vector geometry works identically on
/// macOS, Linux, Windows, and standalone SVG export—without relying on system font loaders that
/// reject music fonts lacking ASCII glyphs (such as GPUI's `AppleTextSystem` `'m'` check).
pub fn outline_smufl_glyph(
    theme: MusicFontTheme,
    codepoint: char,
    pos_sp: PointSp,
    scale: f32,
) -> Option<Vec<PathCmdSp>> {
    let glyph = cached_unit_glyph(theme, codepoint)?;
    let map = |p: PointSp| PointSp::new(pos_sp.x + p.x * scale, pos_sp.y + p.y * scale);
    let mut out = Vec::with_capacity(glyph.unit_commands.len());
    for cmd in &glyph.unit_commands {
        match *cmd {
            PathCmdSp::MoveTo(p) => out.push(PathCmdSp::MoveTo(map(p))),
            PathCmdSp::LineTo(p) => out.push(PathCmdSp::LineTo(map(p))),
            PathCmdSp::CubicTo { ctrl1, ctrl2, to } => out.push(PathCmdSp::CubicTo {
                ctrl1: map(ctrl1),
                ctrl2: map(ctrl2),
                to: map(to),
            }),
            PathCmdSp::Close => out.push(PathCmdSp::Close),
        }
    }
    Some(out)
}
