use smufl::Glyph;
use tacet_ir::{ArticulationSet, Clef, DrumHeadStyle, EventId, KeySignature, TimeSignature};

use crate::fonts::{smufl_glyph_bbox, smufl_metadata, time_sig_digit_glyph, EngravingMetrics};
use crate::types::{ColorRole, DrawPrimitive, MusicFontTheme, PathCmdSp, PointSp, RectSp};

use super::sizing::{staff_pos_to_y, STAFF_HEIGHT_SP, TAB_FRET_GLYPH_SCALE, TAB_STAFF_HEIGHT_SP};

/// Builds a tapered cubic-Bézier ribbon for musical ties and slurs (thick at midpoint, pointed at tips).
pub(crate) fn build_tapered_arc(
    start: PointSp,
    end: PointSp,
    arch_height_sp: f32,
    event_id: Option<EventId>,
) -> DrawPrimitive {
    let dx = end.x - start.x;
    let dy = end.y - start.y;
    let mid_thick = if arch_height_sp >= 0.0 { 0.2 } else { -0.2 };

    let c1_outer = PointSp::new(
        start.x + dx * 0.25,
        start.y + dy * 0.25 + arch_height_sp + mid_thick,
    );
    let c2_outer = PointSp::new(
        start.x + dx * 0.75,
        start.y + dy * 0.75 + arch_height_sp + mid_thick,
    );
    let c1_inner = PointSp::new(start.x + dx * 0.75, start.y + dy * 0.75 + arch_height_sp);
    let c2_inner = PointSp::new(start.x + dx * 0.25, start.y + dy * 0.25 + arch_height_sp);

    DrawPrimitive::FilledPath {
        commands: vec![
            PathCmdSp::MoveTo(start),
            PathCmdSp::CubicTo {
                ctrl1: c1_outer,
                ctrl2: c2_outer,
                to: end,
            },
            PathCmdSp::CubicTo {
                ctrl1: c1_inner,
                ctrl2: c2_inner,
                to: start,
            },
            PathCmdSp::Close,
        ],
        role: ColorRole::Ink,
        event_id,
    }
}

pub(crate) fn build_grand_staff_brace(x: f32, top_y: f32, bot_y: f32) -> DrawPrimitive {
    let mid_y = (top_y + bot_y) * 0.5;
    let w = 0.75;
    DrawPrimitive::FilledPath {
        commands: vec![
            PathCmdSp::MoveTo(PointSp::new(x, top_y)),
            PathCmdSp::CubicTo {
                ctrl1: PointSp::new(x - w * 1.1, top_y + (mid_y - top_y) * 0.3),
                ctrl2: PointSp::new(x + w * 0.2, mid_y - (mid_y - top_y) * 0.15),
                to: PointSp::new(x - w, mid_y),
            },
            PathCmdSp::CubicTo {
                ctrl1: PointSp::new(x + w * 0.2, mid_y + (bot_y - mid_y) * 0.15),
                ctrl2: PointSp::new(x - w * 1.1, bot_y - (bot_y - mid_y) * 0.3),
                to: PointSp::new(x, bot_y),
            },
            PathCmdSp::CubicTo {
                ctrl1: PointSp::new(x - w * 0.75, bot_y - (bot_y - mid_y) * 0.3),
                ctrl2: PointSp::new(x + w * 0.35, mid_y + (bot_y - mid_y) * 0.15),
                to: PointSp::new(x - w * 0.68, mid_y),
            },
            PathCmdSp::CubicTo {
                ctrl1: PointSp::new(x + w * 0.35, mid_y - (mid_y - top_y) * 0.15),
                ctrl2: PointSp::new(x - w * 0.75, top_y + (mid_y - top_y) * 0.3),
                to: PointSp::new(x, top_y),
            },
            PathCmdSp::Close,
        ],
        role: ColorRole::Ink,
        event_id: None,
    }
}

/// Builds a crisp orchestral / chamber-ensemble square bracket `[` with tapered top and bottom hooks.
pub(crate) fn build_ensemble_bracket(x: f32, top_y: f32, bot_y: f32) -> DrawPrimitive {
    let spine_l = x - 0.42;
    let spine_r = x - 0.14;
    let top_ext = top_y - 0.28;
    let bot_ext = bot_y + 0.28;
    let hook_tip_x = x + 0.22;
    DrawPrimitive::FilledPath {
        commands: vec![
            PathCmdSp::MoveTo(PointSp::new(spine_l, top_ext)),
            PathCmdSp::LineTo(PointSp::new(hook_tip_x, top_ext - 0.22)),
            PathCmdSp::LineTo(PointSp::new(hook_tip_x, top_ext - 0.02)),
            PathCmdSp::LineTo(PointSp::new(spine_r, top_y + 0.08)),
            PathCmdSp::LineTo(PointSp::new(spine_r, bot_y - 0.08)),
            PathCmdSp::LineTo(PointSp::new(hook_tip_x, bot_ext + 0.02)),
            PathCmdSp::LineTo(PointSp::new(hook_tip_x, bot_ext + 0.22)),
            PathCmdSp::LineTo(PointSp::new(spine_l, bot_ext)),
            PathCmdSp::Close,
        ],
        role: ColorRole::Ink,
        event_id: None,
    }
}

pub(super) fn draw_clef(
    primitives: &mut Vec<DrawPrimitive>,
    clef: Clef,
    x: f32,
    staff_top_y: f32,
    scale: f32,
) {
    let (glyph, y, eff_scale) = match clef {
        Clef::Treble => (Glyph::GClef, staff_pos_to_y(staff_top_y, 2), scale),
        Clef::Bass => (Glyph::FClef, staff_pos_to_y(staff_top_y, 6), scale),
        Clef::Alto => (Glyph::CClef, staff_pos_to_y(staff_top_y, 4), scale),
        Clef::Percussion => (
            Glyph::UnpitchedPercussionClef1,
            staff_pos_to_y(staff_top_y, 4),
            scale,
        ),
        Clef::Tab => (
            Glyph::_6StringTabClef,
            staff_top_y + TAB_STAFF_HEIGHT_SP * 0.5,
            scale * 1.04,
        ),
    };
    primitives.push(DrawPrimitive::SmuflGlyph {
        pos_sp: PointSp::new(x, y),
        glyph,
        codepoint: glyph.codepoint(),
        scale: eff_scale,
        role: ColorRole::Ink,
        event_id: None,
    });
}

pub(super) fn draw_guitar_octave_treble_clef(
    primitives: &mut Vec<DrawPrimitive>,
    x: f32,
    staff_top_y: f32,
    scale: f32,
) {
    primitives.push(DrawPrimitive::SmuflGlyph {
        pos_sp: PointSp::new(x, staff_pos_to_y(staff_top_y, 2)),
        glyph: Glyph::GClef8Vb,
        codepoint: Glyph::GClef8Vb.codepoint(),
        scale,
        role: ColorRole::Ink,
        event_id: None,
    });
}

pub(super) fn fingering_digit_glyph(digit: u8) -> Glyph {
    match digit {
        0 => Glyph::Fingering0,
        1 => Glyph::Fingering1,
        2 => Glyph::Fingering2,
        3 => Glyph::Fingering3,
        4 => Glyph::Fingering4,
        5 => Glyph::Fingering5,
        6 => Glyph::Fingering6,
        7 => Glyph::Fingering7,
        8 => Glyph::Fingering8,
        _ => Glyph::Fingering9,
    }
}

/// Emits a guitar TAB fret numeral (`0..=29`) as pure SMuFL lining-figure glyphs
/// (`Glyph::Fingering0..=Fingering9`), optically centered horizontally on `col_cx` and
/// vertically on string line `sy` with `0.000 sp` drift across GPUI, SVG, PNG, and PDF.
/// Returns the exact ink horizontal span `(ink_left, ink_right)` in `StaffSpaces`.
pub(super) fn emit_tab_fret_numeral(
    primitives: &mut Vec<DrawPrimitive>,
    font_theme: MusicFontTheme,
    fret: u8,
    col_cx: f32,
    sy: f32,
    event_id: EventId,
) -> (f32, f32) {
    let fret_str = fret.to_string();
    let mut digits: Vec<(Glyph, RectSp)> = Vec::with_capacity(fret_str.len());
    for ch in fret_str.chars() {
        let d = ch.to_digit(10).unwrap_or(0) as u8;
        let glyph = fingering_digit_glyph(d);
        let bb = smufl_glyph_bbox(
            font_theme,
            glyph.codepoint(),
            PointSp::new(0.0, 0.0),
            TAB_FRET_GLYPH_SCALE,
        )
        .unwrap_or(RectSp::new(0.0, -1.0, 0.65, 1.0));
        digits.push((glyph, bb));
    }
    let gap = 0.12f32;
    let total_w: f32 = digits.iter().map(|(_, bb)| bb.w).sum::<f32>()
        + gap * (digits.len().saturating_sub(1) as f32);
    let ink_l = col_cx - total_w * 0.5;
    let mut cur_x = ink_l;
    for (glyph, bb) in digits {
        let gx = cur_x - bb.x;
        let gy = sy - (bb.y + bb.h * 0.5);
        primitives.push(DrawPrimitive::SmuflGlyph {
            pos_sp: PointSp::new(gx, gy),
            glyph,
            codepoint: glyph.codepoint(),
            scale: TAB_FRET_GLYPH_SCALE,
            role: ColorRole::Ink,
            event_id: Some(event_id),
        });
        cur_x += bb.w + gap;
    }
    (ink_l, ink_l + total_w)
}

pub(super) fn draw_key_signature(
    primitives: &mut Vec<DrawPrimitive>,
    key: KeySignature,
    clef: Clef,
    start_x: f32,
    staff_top_y: f32,
) -> f32 {
    if key.fifths == 0 || clef.suppresses_key_and_accidentals() {
        return start_x;
    }
    let (glyph, positions): (Glyph, [i32; 7]) = if key.fifths > 0 {
        match clef {
            Clef::Treble => (Glyph::AccidentalSharp, [8, 5, 9, 6, 3, 7, 4]),
            Clef::Bass => (Glyph::AccidentalSharp, [6, 3, 7, 4, 1, 5, 2]),
            Clef::Alto => (Glyph::AccidentalSharp, [7, 4, 8, 5, 2, 6, 3]),
            Clef::Percussion | Clef::Tab => return start_x,
        }
    } else {
        match clef {
            Clef::Treble => (Glyph::AccidentalFlat, [4, 7, 3, 6, 2, 5, 1]),
            Clef::Bass => (Glyph::AccidentalFlat, [2, 5, 1, 4, 0, 3, -1]),
            Clef::Alto => (Glyph::AccidentalFlat, [3, 6, 2, 5, 1, 4, 0]),
            Clef::Percussion | Clef::Tab => return start_x,
        }
    };
    let count = key.fifths.unsigned_abs() as usize;
    let mut x = start_x;
    for &pos in positions.iter().take(count) {
        primitives.push(DrawPrimitive::SmuflGlyph {
            pos_sp: PointSp::new(x, staff_pos_to_y(staff_top_y, pos)),
            glyph,
            codepoint: glyph.codepoint(),
            scale: 1.0,
            role: ColorRole::Ink,
            event_id: None,
        });
        x += 0.95;
    }
    x + 0.5
}

pub(super) fn draw_time_signature_for_clef(
    primitives: &mut Vec<DrawPrimitive>,
    ts: TimeSignature,
    clef: Clef,
    x: f32,
    staff_top_y: f32,
) {
    let (scale, col_step, y_num, y_den) = if clef.is_tab() {
        (1.28, 1.45, staff_top_y + 2.05, staff_top_y + 4.70)
    } else {
        (1.0, 1.15, staff_top_y + 1.0, staff_top_y + 3.0)
    };
    let num_s = ts.num.to_string();
    let den_s = ts.den.to_string();
    let max_cols = num_s.len().max(den_s.len());
    let draw_number = |primitives: &mut Vec<DrawPrimitive>, s: &str, y: f32| {
        let row_offset = (max_cols - s.len()) as f32 * col_step * 0.5;
        for (idx, ch) in s.chars().enumerate() {
            let d = ch.to_digit(10).unwrap_or(4) as u8;
            let glyph = time_sig_digit_glyph(d);
            primitives.push(DrawPrimitive::SmuflGlyph {
                pos_sp: PointSp::new(x + row_offset + (idx as f32) * col_step, y),
                glyph,
                codepoint: glyph.codepoint(),
                scale,
                role: ColorRole::Ink,
                event_id: None,
            });
        }
    };
    draw_number(primitives, &num_s, y_num);
    draw_number(primitives, &den_s, y_den);
}

pub(super) fn drum_notehead_glyph(style: DrumHeadStyle, base_denom: u32) -> Glyph {
    match (style, base_denom) {
        (DrumHeadStyle::Normal, 1) => Glyph::NoteheadWhole,
        (DrumHeadStyle::Normal, 2) => Glyph::NoteheadHalf,
        (DrumHeadStyle::Normal, _) => Glyph::NoteheadBlack,
        (DrumHeadStyle::Cross, 1) => Glyph::NoteheadXWhole,
        (DrumHeadStyle::Cross, 2) => Glyph::NoteheadXHalf,
        (DrumHeadStyle::Cross, _) => Glyph::NoteheadXBlack,
        (DrumHeadStyle::CircleCross, 1) => Glyph::NoteheadCircleXWhole,
        (DrumHeadStyle::CircleCross, 2) => Glyph::NoteheadCircleXHalf,
        (DrumHeadStyle::CircleCross, _) => Glyph::NoteheadCircleX,
        (DrumHeadStyle::Diamond, 1) => Glyph::NoteheadDiamondWhole,
        (DrumHeadStyle::Diamond, 2) => Glyph::NoteheadDiamondHalf,
        (DrumHeadStyle::Diamond, _) => Glyph::NoteheadDiamondBlack,
    }
}

pub(super) fn drum_notehead_width(
    metrics: &EngravingMetrics,
    theme: MusicFontTheme,
    glyph: Glyph,
    base_denom: u32,
) -> f32 {
    let meta = smufl_metadata(theme);
    meta.advance_widths
        .get(glyph)
        .map(|w| w.0 as f32)
        .or_else(|| {
            meta.bounding_boxes
                .get(glyph)
                .map(|bb| (bb.ne.x().0 - bb.sw.x().0) as f32)
        })
        .unwrap_or(match base_denom {
            1 => metrics.notehead_whole_width,
            2 => metrics.notehead_half_width,
            _ => metrics.notehead_black_width,
        })
}

pub(super) fn drum_stem_anchor_y(
    style: DrumHeadStyle,
    metrics: &EngravingMetrics,
    stem_up: bool,
) -> f32 {
    match (style, stem_up) {
        (DrumHeadStyle::Normal, true) => metrics.stem_up_se.1,
        (DrumHeadStyle::Normal, false) => metrics.stem_down_nw.1,
        (DrumHeadStyle::Cross, true) => 0.42,
        (DrumHeadStyle::Cross, false) => -0.42,
        (DrumHeadStyle::CircleCross | DrumHeadStyle::Diamond, _) => 0.0,
    }
}

pub(super) fn draw_ledger_lines(
    primitives: &mut Vec<DrawPrimitive>,
    metrics: &EngravingMetrics,
    note_x: f32,
    span_w: f32,
    staff_top_y: f32,
    min_pos: i32,
    max_pos: i32,
) {
    let ext = metrics.leger_line_extension;
    if min_pos <= -2 {
        let mut p = -2;
        while p >= min_pos {
            let y = staff_pos_to_y(staff_top_y, p) - metrics.leger_line_thickness * 0.5;
            primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(
                    note_x - ext,
                    y,
                    span_w + 2.0 * ext,
                    metrics.leger_line_thickness,
                ),
                role: ColorRole::StaffLine,
                pixel_snap_y: true,
            });
            p -= 2;
        }
    }
    if max_pos >= 10 {
        let mut p = 10;
        while p <= max_pos {
            let y = staff_pos_to_y(staff_top_y, p) - metrics.leger_line_thickness * 0.5;
            primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(
                    note_x - ext,
                    y,
                    span_w + 2.0 * ext,
                    metrics.leger_line_thickness,
                ),
                role: ColorRole::StaffLine,
                pixel_snap_y: true,
            });
            p += 2;
        }
    }
}

/// Nudges an articulation Y away from any staff line (`0.0, 1.0, 2.0, 3.0, 4.0`) into the nearest
/// space center or outside the staff so dots and tenuto dashes never vanish on a staff line.
pub(super) fn clear_staff_line_y(mut y: f32, place_below: bool) -> f32 {
    if (-0.25..=STAFF_HEIGHT_SP + 0.25).contains(&y) {
        let nearest_line = y.round();
        if (0.0..=STAFF_HEIGHT_SP).contains(&nearest_line) && (y - nearest_line).abs() < 0.28 {
            y = if place_below {
                nearest_line + 0.5
            } else {
                nearest_line - 0.5
            };
        }
    }
    y
}

#[allow(clippy::too_many_arguments)]
pub(super) fn draw_articulations(
    primitives: &mut Vec<DrawPrimitive>,
    arts: ArticulationSet,
    center_x: f32,
    top_y: f32,
    bot_y: f32,
    stem_up: bool,
    multi_voice: bool,
    voice_idx: usize,
) {
    if arts.is_empty() {
        return;
    }
    let place_below = if multi_voice { voice_idx > 0 } else { stem_up };
    let dir = if place_below { 1.0 } else { -1.0 };
    let mut y = if place_below {
        (bot_y + 0.92).max(STAFF_HEIGHT_SP + 0.55)
    } else {
        (top_y - 0.92).min(-0.55)
    };
    y = clear_staff_line_y(y, place_below);

    if arts.contains(ArticulationSet::STACCATO) {
        primitives.push(DrawPrimitive::SmuflGlyph {
            pos_sp: PointSp::new(center_x - 0.16, y),
            glyph: Glyph::AugmentationDot,
            codepoint: Glyph::AugmentationDot.codepoint(),
            scale: 0.9,
            role: ColorRole::Ink,
            event_id: None,
        });
        y = clear_staff_line_y(y + dir * 0.58, place_below);
    }
    if arts.contains(ArticulationSet::TENUTO) {
        primitives.push(DrawPrimitive::Rect {
            rect_sp: RectSp::new(center_x - 0.55, y - 0.08, 1.1, 0.16),
            role: ColorRole::Ink,
            pixel_snap_y: true,
        });
        y = clear_staff_line_y(y + dir * 0.62, place_below);
    }
    if arts.contains(ArticulationSet::ACCENT) {
        primitives.push(DrawPrimitive::FilledPath {
            commands: vec![
                PathCmdSp::MoveTo(PointSp::new(center_x - 0.55, y - 0.25)),
                PathCmdSp::LineTo(PointSp::new(center_x + 0.55, y)),
                PathCmdSp::LineTo(PointSp::new(center_x - 0.55, y + 0.25)),
                PathCmdSp::LineTo(PointSp::new(center_x - 0.55, y + 0.1)),
                PathCmdSp::LineTo(PointSp::new(center_x + 0.22, y)),
                PathCmdSp::LineTo(PointSp::new(center_x - 0.55, y - 0.1)),
                PathCmdSp::Close,
            ],
            role: ColorRole::Ink,
            event_id: None,
        });
    }
}

pub(super) fn rest_glyph_and_y(base_denom: u32, staff_top_y: f32) -> (Glyph, f32) {
    match base_denom {
        1 => (Glyph::RestWhole, staff_top_y + 1.0),
        2 => (Glyph::RestHalf, staff_top_y + 2.0),
        4 => (Glyph::RestQuarter, staff_top_y + 2.0),
        8 => (Glyph::Rest8th, staff_top_y + 2.0),
        16 => (Glyph::Rest16th, staff_top_y + 2.0),
        _ => (Glyph::Rest32nd, staff_top_y + 2.0),
    }
}

pub(super) fn accidental_glyph(alter: i8) -> Glyph {
    match alter {
        -2 => Glyph::AccidentalDoubleFlat,
        -1 => Glyph::AccidentalFlat,
        0 => Glyph::AccidentalNatural,
        1 => Glyph::AccidentalSharp,
        _ => Glyph::AccidentalDoubleSharp,
    }
}
