use std::cell::RefCell;
use std::collections::HashMap;
use std::sync::{Arc, OnceLock, RwLock};

use smufl::{Glyph, Metadata, StaffSpaces};

use crate::types::{MusicFontTheme, PathCmdSp, PointSp, RectSp};

const BRAVURA_JSON: &str = include_str!("../../../assets/metadata/bravura_metadata.json");
const PETALUMA_JSON: &str = include_str!("../../../assets/metadata/petaluma_metadata.json");
const BRAVURA_OTF: &[u8] = include_bytes!("../../../assets/fonts/Bravura.otf");
const PETALUMA_OTF: &[u8] = include_bytes!("../../../assets/fonts/Petaluma.otf");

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
