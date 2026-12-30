use std::ops::Range;
use std::sync::Arc;

use tacet_ir::{Clef, EventId, MeasureId};

/// Display & export notation rendering mode.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum NotationViewMode {
    #[default]
    Staff,
    Jianpu,
    Dual,
    StaffTab,
}

impl NotationViewMode {
    pub fn next(self) -> Self {
        match self {
            Self::Staff => Self::Jianpu,
            Self::Jianpu => Self::Dual,
            Self::Dual => Self::StaffTab,
            Self::StaffTab => Self::Staff,
        }
    }

    pub fn pref_key(self) -> &'static str {
        match self {
            Self::Staff => "staff",
            Self::Jianpu => "jianpu",
            Self::Dual => "dual",
            Self::StaffTab => "staff-tab",
        }
    }

    pub fn from_pref_key(s: &str) -> Self {
        match s {
            "jianpu" => Self::Jianpu,
            "dual" => Self::Dual,
            "staff-tab" | "tab-dual" => Self::StaffTab,
            _ => Self::Staff,
        }
    }
}

/// Complete engraving options shared across canvas, pagination, SVG, and PDF pipelines.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub struct EngraveOptions {
    pub view_mode: NotationViewMode,
    /// When `true` on a single-part score (e.g. extracted instrumental part), collapses runs
    /// of 2+ consecutive clean full-measure rests into a single H-bar multi-measure rest.
    pub collapse_multimeasure_rests: bool,
}

/// Available embedded SMuFL music font styles.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
pub enum MusicFontTheme {
    #[default]
    Bravura,
    Petaluma,
}

impl MusicFontTheme {
    pub fn font_family(self) -> &'static str {
        match self {
            Self::Bravura => "Bravura",
            Self::Petaluma => "Petaluma",
        }
    }

    pub fn display_name(self) -> &'static str {
        match self {
            Self::Bravura => "Bravura (Engraved)",
            Self::Petaluma => "Petaluma (Jazz Handwritten)",
        }
    }
}

/// Resolution-independent coordinate in `StaffSpaces` (`1.0 sp` = vertical distance between two adjacent staff lines).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PointSp {
    pub x: f32,
    pub y: f32,
}

impl PointSp {
    pub const fn new(x: f32, y: f32) -> Self {
        Self { x, y }
    }
}

/// Axis-aligned rectangle in `StaffSpaces`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct RectSp {
    pub x: f32,
    pub y: f32,
    pub w: f32,
    pub h: f32,
}

impl RectSp {
    pub const fn new(x: f32, y: f32, w: f32, h: f32) -> Self {
        Self { x, y, w, h }
    }

    pub fn contains(self, p: PointSp) -> bool {
        p.x >= self.x && p.x <= self.x + self.w && p.y >= self.y && p.y <= self.y + self.h
    }
}

/// Semantic ink color role mapped to concrete RGB/HSLA values by the renderer theme.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum ColorRole {
    StaffLine,
    Ink,
    ChordSymbol,
    Lyric,
    Dynamic,
    MeasureNumber,
    Subtle,
}

/// Vector path command in `StaffSpaces`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum PathCmdSp {
    MoveTo(PointSp),
    LineTo(PointSp),
    /// Cubic Bézier curve from current point to `to` with control points `ctrl1`, `ctrl2`.
    CubicTo {
        ctrl1: PointSp,
        ctrl2: PointSp,
        to: PointSp,
    },
    Close,
}

/// Renderer-agnostic engraving display primitive.
#[derive(Debug, Clone, PartialEq)]
pub enum DrawPrimitive {
    SmuflGlyph {
        pos_sp: PointSp,
        glyph: smufl::Glyph,
        codepoint: char,
        scale: f32,
        role: ColorRole,
        event_id: Option<EventId>,
    },
    TextLabel {
        pos_sp: PointSp,
        text: String,
        size_sp: f32,
        bold: bool,
        italic: bool,
        role: ColorRole,
    },
    Rect {
        rect_sp: RectSp,
        role: ColorRole,
        pixel_snap_y: bool,
    },
    FilledPath {
        commands: Vec<PathCmdSp>,
        role: ColorRole,
        event_id: Option<EventId>,
    },
}

/// Hit-testable target recorded during engraving.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum HitTarget {
    Note {
        part_idx: usize,
        measure_id: MeasureId,
        measure_idx: usize,
        voice_idx: usize,
        event_idx: usize,
        event_id: EventId,
        staff_top_y_sp: f32,
        clef: Clef,
    },
    Clef {
        part_idx: usize,
        clef: Clef,
    },
    KeySignature {
        part_idx: usize,
        measure_idx: usize,
    },
    TimeSignature {
        part_idx: usize,
        measure_idx: usize,
    },
    ChordSymbol {
        part_idx: usize,
        measure_idx: usize,
        chord_idx: usize,
    },
    Dynamic {
        part_idx: usize,
        measure_idx: usize,
        event_id: EventId,
    },
    Lyric {
        part_idx: usize,
        measure_idx: usize,
        verse: u8,
    },
    RepeatBarline {
        part_idx: usize,
        measure_idx: usize,
    },
    Measure {
        part_idx: usize,
        measure_id: MeasureId,
        measure_idx: usize,
    },
}

/// Bounding box of one measure within a system (used for active-measure spotlighting).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct MeasureFrameSp {
    pub part_idx: usize,
    pub measure_id: MeasureId,
    pub measure_idx: usize,
    pub bounds_sp: RectSp,
    pub staff_top_y_sp: f32,
    pub clef: Clef,
}

/// Anchor mapping a global quarter-note beat offset to a horizontal X coordinate inside a system.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct BeatAnchorSp {
    pub global_quarter_beat: f64,
    pub x_sp: f32,
    pub top_y_sp: f32,
    pub bottom_y_sp: f32,
}

/// Engraved system (one horizontal line of staves spanning `measure_range`).
#[derive(Debug, Clone)]
pub struct EngravedSystem {
    pub system_idx: usize,
    pub measure_range: Range<usize>,
    pub width_sp: f32,
    pub height_sp: f32,
    pub primitives: Vec<DrawPrimitive>,
    pub hit_regions: Vec<(RectSp, HitTarget)>,
    pub measure_frames: Vec<MeasureFrameSp>,
    pub beat_anchors: Vec<BeatAnchorSp>,
}

impl EngravedSystem {
    /// Performs spatial hit-testing, prioritizing notes and explicit symbols over surrounding measure frames.
    pub fn hit_test(&self, pt: PointSp) -> Option<HitTarget> {
        for (rect, target) in &self.hit_regions {
            if !matches!(target, HitTarget::Measure { .. }) && rect.contains(pt) {
                return Some(*target);
            }
        }
        for (rect, target) in &self.hit_regions {
            if rect.contains(pt) {
                return Some(*target);
            }
        }
        None
    }

    /// Finds the visual bounding box of a specific event inside this system.
    pub fn event_bounds(&self, event_id: EventId) -> Option<RectSp> {
        self.hit_regions
            .iter()
            .find_map(|(rect, target)| match target {
                HitTarget::Note { event_id: id, .. } if *id == event_id => Some(*rect),
                _ => None,
            })
    }

    /// Finds the bounding frame of a measure in this system.
    pub fn measure_frame(&self, part_idx: usize, measure_idx: usize) -> Option<MeasureFrameSp> {
        self.measure_frames
            .iter()
            .copied()
            .find(|f| f.part_idx == part_idx && f.measure_idx == measure_idx)
    }

    /// Computes the interpolated playback cursor rectangle `RectSp` within this system
    /// when `global_beat` falls inside this system's `[first, last]` beat anchor span.
    pub fn cursor_for_global_quarter_beat(&self, global_beat: f64) -> Option<RectSp> {
        let anchors = &self.beat_anchors;
        let (Some(first), Some(last)) = (anchors.first(), anchors.last()) else {
            return None;
        };
        if global_beat < first.global_quarter_beat || global_beat > last.global_quarter_beat {
            return None;
        }
        // Linearly interpolate between surrounding beat anchors.
        for win in anchors.windows(2) {
            let a = win[0];
            let b = win[1];
            if global_beat >= a.global_quarter_beat && global_beat <= b.global_quarter_beat {
                let span = (b.global_quarter_beat - a.global_quarter_beat).max(1e-6);
                let t = ((global_beat - a.global_quarter_beat) / span).clamp(0.0, 1.0) as f32;
                let x = a.x_sp + (b.x_sp - a.x_sp) * t;
                return Some(RectSp::new(
                    x - 0.08,
                    a.top_y_sp - 0.8,
                    0.16,
                    a.bottom_y_sp - a.top_y_sp + 1.6,
                ));
            }
        }
        Some(RectSp::new(
            last.x_sp - 0.08,
            last.top_y_sp - 0.8,
            0.16,
            last.bottom_y_sp - last.top_y_sp + 1.6,
        ))
    }
}

/// Complete resolution-independent engraved score ready for GPUI or SVG rendering.
#[derive(Debug, Clone)]
pub struct EngravedScore {
    pub title: String,
    pub composer: String,
    pub font_theme: MusicFontTheme,
    pub viewport_width_sp: f32,
    pub systems: Vec<Arc<EngravedSystem>>,
    pub total_quarter_beats: f64,
}

impl EngravedScore {
    pub fn system_index_for_measure(&self, measure_idx: usize) -> Option<usize> {
        self.systems
            .iter()
            .position(|s| s.measure_range.contains(&measure_idx))
    }

    /// Computes interpolated playback cursor rectangle `(system_idx, RectSp)` for a global quarter beat.
    pub fn cursor_for_global_quarter_beat(&self, global_beat: f64) -> Option<(usize, RectSp)> {
        self.systems.iter().find_map(|sys| {
            sys.cursor_for_global_quarter_beat(global_beat)
                .map(|rect| (sys.system_idx, rect))
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn engraved_system_cursor_interpolates_monotonically_within_beat_span() {
        let sys = EngravedSystem {
            system_idx: 2,
            measure_range: 4..6,
            width_sp: 80.0,
            height_sp: 12.0,
            primitives: Vec::new(),
            hit_regions: Vec::new(),
            measure_frames: Vec::new(),
            beat_anchors: vec![
                BeatAnchorSp {
                    global_quarter_beat: 16.0,
                    x_sp: 10.0,
                    top_y_sp: 2.0,
                    bottom_y_sp: 6.0,
                },
                BeatAnchorSp {
                    global_quarter_beat: 20.0,
                    x_sp: 50.0,
                    top_y_sp: 2.0,
                    bottom_y_sp: 6.0,
                },
            ],
        };
        assert!(sys.cursor_for_global_quarter_beat(15.9).is_none());
        assert!(sys.cursor_for_global_quarter_beat(20.1).is_none());
        let start = sys.cursor_for_global_quarter_beat(16.0).unwrap();
        let mid = sys.cursor_for_global_quarter_beat(18.0).unwrap();
        let end = sys.cursor_for_global_quarter_beat(20.0).unwrap();
        assert!((start.x - (10.0 - 0.08)).abs() < 1e-4);
        assert!((mid.x - (30.0 - 0.08)).abs() < 1e-4);
        assert!((end.x - (50.0 - 0.08)).abs() < 1e-4);
        assert!(start.x < mid.x && mid.x < end.x);
    }
}
