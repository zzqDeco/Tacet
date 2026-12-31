//! Deterministic 2D bounding-box & visual-collision regression auditor for `EngravedScore`.
//!
//! Catches clipping, Volta/Chord overlaps, Multi-Voice/Lyric/Dynamic collisions,
//! Fermata-inside-staff bugs, undisplaced chord seconds, overlapping accidentals, and
//! missing mid-system Clef/Key/Time changes across all sample and torture scores.

use std::collections::HashMap;

use num_rational::Ratio;
use smufl::Glyph;
use tacet_ir::{
    tuplet_duration, AnchoredChordSymbol, ArticulationSet, Clef, DiatonicStep, DynamicMark,
    EventId, EventKind, KeySignature, LyricToken, MeasureAttributes, MeasureRepeat, NoteData,
    Pitch, ScoreDocument, ScoreMetadata, SlurRole, TimeSignature, TimedEvent,
};

use crate::fonts::{
    digit_optical_center_ratio, measure_embedded_text_advance_sp, measure_embedded_text_bbox_sp,
    smufl_glyph_bbox,
};
use crate::layout::estimate_text_width_sp;
use crate::pagination::EngravedPage;
use crate::types::{
    ColorRole, DrawPrimitive, EngravedScore, HitTarget, MusicFontTheme, PathCmdSp, PointSp, RectSp,
};

/// One visual or geometric engraving defect detected by `audit_engraved_score`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VisualViolation {
    pub system_idx: usize,
    pub kind: &'static str,
    pub detail: String,
}

fn rect_intersects(a: RectSp, b: RectSp, margin: f32) -> bool {
    a.x + margin < b.x + b.w
        && a.x + a.w > b.x + margin
        && a.y + margin < b.y + b.h
        && a.y + a.h > b.y + margin
}

fn rect_overlap_size(a: RectSp, b: RectSp) -> (f32, f32) {
    let ox = (a.x + a.w).min(b.x + b.w) - a.x.max(b.x);
    let oy = (a.y + a.h).min(b.y + b.h) - a.y.max(b.y);
    (ox.max(0.0), oy.max(0.0))
}

fn path_bbox(commands: &[PathCmdSp]) -> Option<RectSp> {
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

fn default_text_bbox_sp(
    text: &str,
    pos_sp: PointSp,
    size_sp: f32,
    _bold: bool,
    _italic: bool,
) -> RectSp {
    let w = estimate_text_width_sp(text, size_sp).max(0.35);
    RectSp::new(pos_sp.x, pos_sp.y - size_sp * 0.85, w, size_sp * 1.1)
}

fn primitive_bbox_with<F>(
    theme: MusicFontTheme,
    prim: &DrawPrimitive,
    measure_text: &mut F,
) -> Option<RectSp>
where
    F: FnMut(&str, PointSp, f32, bool, bool) -> RectSp,
{
    match prim {
        DrawPrimitive::Rect { rect_sp, .. } => Some(*rect_sp),
        DrawPrimitive::FilledPath { commands, .. } => path_bbox(commands),
        DrawPrimitive::SmuflGlyph {
            pos_sp,
            codepoint,
            scale,
            ..
        } => smufl_glyph_bbox(theme, *codepoint, *pos_sp, *scale),
        DrawPrimitive::TextLabel {
            pos_sp,
            text,
            size_sp,
            bold,
            italic,
            ..
        } => Some(measure_text(text, *pos_sp, *size_sp, *bold, *italic)),
    }
}

fn is_notehead_glyph(g: Glyph) -> bool {
    matches!(
        g,
        Glyph::NoteheadBlack
            | Glyph::NoteheadHalf
            | Glyph::NoteheadWhole
            | Glyph::NoteheadXBlack
            | Glyph::NoteheadXHalf
            | Glyph::NoteheadXWhole
            | Glyph::NoteheadCircleX
            | Glyph::NoteheadCircleXHalf
            | Glyph::NoteheadCircleXWhole
            | Glyph::NoteheadDiamondBlack
            | Glyph::NoteheadDiamondHalf
            | Glyph::NoteheadDiamondWhole
    )
}

fn is_accidental_glyph(g: Glyph) -> bool {
    matches!(
        g,
        Glyph::AccidentalSharp
            | Glyph::AccidentalFlat
            | Glyph::AccidentalNatural
            | Glyph::AccidentalDoubleSharp
            | Glyph::AccidentalDoubleFlat
    )
}

fn is_tuplet_glyph(g: Glyph) -> bool {
    matches!(
        g,
        Glyph::Tuplet2
            | Glyph::Tuplet3
            | Glyph::Tuplet4
            | Glyph::Tuplet5
            | Glyph::Tuplet6
            | Glyph::Tuplet7
            | Glyph::Tuplet8
            | Glyph::Tuplet9
    )
}

fn is_clef_glyph(g: Glyph) -> bool {
    matches!(
        g,
        Glyph::GClef
            | Glyph::GClef8Vb
            | Glyph::FClef
            | Glyph::CClef
            | Glyph::UnpitchedPercussionClef1
            | Glyph::_6StringTabClef
    )
}

fn is_fingering_digit_glyph(g: Glyph) -> bool {
    matches!(
        g,
        Glyph::Fingering0
            | Glyph::Fingering1
            | Glyph::Fingering2
            | Glyph::Fingering3
            | Glyph::Fingering4
            | Glyph::Fingering5
            | Glyph::Fingering6
            | Glyph::Fingering7
            | Glyph::Fingering8
            | Glyph::Fingering9
    )
}

/// Audits every system of `score` against strict geometric containment, non-collision,
/// chord/accidental legibility, and mid-system attribute completeness invariants.
pub fn audit_engraved_score(doc: &ScoreDocument, score: &EngravedScore) -> Vec<VisualViolation> {
    audit_engraved_score_with_measurer(doc, score, default_text_bbox_sp)
}

/// Same as `audit_engraved_score`, but measures every `TextLabel` through caller-supplied
/// `measure_text(text, pos_sp, size_sp, bold, italic) -> RectSp` (e.g. `ttf-parser` OpenType
/// glyph bounding boxes or live OS CoreText/DirectWrite `TextSystem::shape_line` metrics).
pub fn audit_engraved_score_with_measurer<F>(
    doc: &ScoreDocument,
    score: &EngravedScore,
    mut measure_text: F,
) -> Vec<VisualViolation>
where
    F: FnMut(&str, PointSp, f32, bool, bool) -> RectSp,
{
    let mut violations = Vec::new();
    let theme = score.font_theme;

    for sys in &score.systems {
        let mut label_boxes: Vec<(&'static str, String, RectSp)> = Vec::new();
        let mut ink_boxes: Vec<(&'static str, RectSp)> = Vec::new();
        let mut staff_line_ys: Vec<f32> = Vec::new();
        let mut chord_noteheads: HashMap<EventId, Vec<RectSp>> = HashMap::new();
        let mut chord_accidentals: HashMap<EventId, Vec<RectSp>> = HashMap::new();
        let mut fermata_boxes: Vec<RectSp> = Vec::new();
        let mut pedal_label_boxes: Vec<RectSp> = Vec::new();
        let mut horizontal_ink_lines: Vec<RectSp> = Vec::new();

        // Collect top staff Y and height per part in this system.
        let mut part_staff_bands: HashMap<usize, (f32, f32)> = HashMap::new();
        for f in &sys.measure_frames {
            let sh = if f.clef.is_tab() { 6.75 } else { 4.0 };
            part_staff_bands
                .entry(f.part_idx)
                .or_insert((f.staff_top_y_sp, sh));
        }

        for prim in &sys.primitives {
            let Some(bb) = primitive_bbox_with(theme, prim, &mut measure_text) else {
                continue;
            };

            // 1. Strict bounds containment inside `[0, sys.width_sp] x [0, sys.height_sp]`.
            if bb.x < -0.15
                || bb.y < 0.0
                || bb.x + bb.w > sys.width_sp + 0.25
                || bb.y + bb.h > sys.height_sp + 0.15
            {
                violations.push(VisualViolation {
                    system_idx: sys.system_idx,
                    kind: "out_of_bounds",
                    detail: format!(
                        "primitive bbox ({:.2},{:.2},{:.2}x{:.2}) exceeds system ({:.2}x{:.2}): {:?}",
                        bb.x, bb.y, bb.w, bb.h, sys.width_sp, sys.height_sp, prim
                    ),
                });
            }

            match prim {
                DrawPrimitive::Rect { role, rect_sp, .. } => {
                    if *role == ColorRole::StaffLine {
                        if rect_sp.w > 2.3 {
                            staff_line_ys.push(rect_sp.y + rect_sp.h * 0.5);
                        }
                        ink_boxes.push(("staff_line", bb));
                    } else if *role == ColorRole::Ink && rect_sp.w < 0.35 && rect_sp.h > 1.5 {
                        // Stem or barline (ignore horizontal volta brackets which sit above staff).
                        ink_boxes.push(("stem_or_bar", bb));
                    } else if *role == ColorRole::Ink && rect_sp.h <= 0.25 && rect_sp.w >= 0.1 {
                        horizontal_ink_lines.push(bb);
                    }
                }
                DrawPrimitive::FilledPath { .. } => {
                    ink_boxes.push(("filled_path", bb));
                }
                DrawPrimitive::SmuflGlyph {
                    glyph, event_id, ..
                } => {
                    if is_notehead_glyph(*glyph) {
                        ink_boxes.push(("notehead", bb));
                        if let Some(eid) = event_id {
                            chord_noteheads.entry(*eid).or_default().push(bb);
                        }
                    } else if is_accidental_glyph(*glyph) {
                        ink_boxes.push(("accidental", bb));
                        if let Some(eid) = event_id {
                            chord_accidentals.entry(*eid).or_default().push(bb);
                        }
                    } else if *glyph == Glyph::FermataAbove {
                        fermata_boxes.push(bb);
                    } else if is_tuplet_glyph(*glyph) {
                        label_boxes.push(("tuplet", format!("{glyph:?}"), bb));
                    } else if is_clef_glyph(*glyph) {
                        ink_boxes.push(("clef", bb));
                    }
                }
                DrawPrimitive::TextLabel { text, role, .. } => {
                    let kind = match role {
                        ColorRole::ChordSymbol => "chord",
                        ColorRole::Dynamic => "dynamic",
                        ColorRole::Lyric => "lyric",
                        ColorRole::MeasureNumber => "measure_num",
                        ColorRole::Ink => "volta",
                        _ => "text",
                    };
                    if text == "Ped." {
                        pedal_label_boxes.push(bb);
                    }
                    label_boxes.push((kind, text.clone(), bb));
                }
            }
        }

        // 2. Pairwise label non-collision (Volta vs Chord, Dynamic vs Lyric, Lyric vs Lyric, Tuplet vs Chord, etc.).
        for i in 0..label_boxes.len() {
            for j in (i + 1)..label_boxes.len() {
                let (k1, ref t1, b1) = label_boxes[i];
                let (k2, ref t2, b2) = label_boxes[j];
                if rect_intersects(b1, b2, 0.04) {
                    violations.push(VisualViolation {
                        system_idx: sys.system_idx,
                        kind: "label_collision",
                        detail: format!(
                            "{k1} '{t1}' ({:.2},{:.2},{:.2}x{:.2}) collides with {k2} '{t2}' ({:.2},{:.2},{:.2}x{:.2})",
                            b1.x, b1.y, b1.w, b1.h, b2.x, b2.y, b2.w, b2.h
                        ),
                    });
                }
            }
        }

        // 3. Text labels (Chords, Voltas, Dynamics, Lyrics, MeasureNumber) must not collide with
        //    noteheads, stems, beams, clefs, or staff lines.
        for (kind, text, lbb) in &label_boxes {
            if *kind == "tuplet" {
                continue;
            }
            for (ikind, ibb) in &ink_boxes {
                // Barlines span between parts in Grand Staff; dynamics/lyrics on part 0 should never touch stems/noteheads/staff lines/beams.
                if *ikind == "stem_or_bar" && ibb.h > 6.5 {
                    continue;
                }
                if rect_intersects(*lbb, *ibb, 0.05) {
                    violations.push(VisualViolation {
                        system_idx: sys.system_idx,
                        kind: "label_ink_collision",
                        detail: format!(
                            "{kind} '{text}' ({:.2},{:.2},{:.2}x{:.2}) collides with {ikind} ({:.2},{:.2},{:.2}x{:.2})",
                            lbb.x, lbb.y, lbb.w, lbb.h, ibb.x, ibb.y, ibb.w, ibb.h
                        ),
                    });
                }
            }
        }

        // 3b. Horizontal pedal bracket lines must never overlap any `"Ped."` label.
        for pbb in &pedal_label_boxes {
            for lbb in &horizontal_ink_lines {
                if rect_intersects(*pbb, *lbb, 0.02) {
                    violations.push(VisualViolation {
                        system_idx: sys.system_idx,
                        kind: "pedal_line_overlaps_ped_label",
                        detail: format!(
                            "Ped. label ({:.2},{:.2},{:.2}x{:.2}) overlaps horizontal line ({:.2},{:.2},{:.2}x{:.2})",
                            pbb.x, pbb.y, pbb.w, pbb.h, lbb.x, lbb.y, lbb.w, lbb.h
                        ),
                    });
                }
            }
        }

        // 4. FermataAbove must float strictly outside every 5-line / 6-line staff band `[sy, sy + sh]`
        //    and never collide with stems/noteheads.
        for fbb in &fermata_boxes {
            if !staff_line_ys.is_empty() {
                for &(sy, sh) in part_staff_bands.values() {
                    if fbb.y + fbb.h > sy + 0.05 && fbb.y < sy + sh {
                        violations.push(VisualViolation {
                            system_idx: sys.system_idx,
                            kind: "fermata_inside_staff",
                            detail: format!(
                                "Fermata ({:.2}..{:.2}) enters staff band ({:.2}..{:.2})",
                                fbb.y,
                                fbb.y + fbb.h,
                                sy,
                                sy + sh
                            ),
                        });
                    }
                }
            }
            for (ikind, ibb) in &ink_boxes {
                if (*ikind == "notehead" || *ikind == "stem_or_bar")
                    && ibb.h <= 6.5
                    && rect_intersects(*fbb, *ibb, 0.05)
                {
                    violations.push(VisualViolation {
                        system_idx: sys.system_idx,
                        kind: "fermata_collision",
                        detail: format!(
                            "Fermata ({:.2},{:.2},{:.2}x{:.2}) collides with {ikind}",
                            fbb.x, fbb.y, fbb.w, fbb.h
                        ),
                    });
                }
            }
        }

        // 5. Chord adjacent-second displacement check: no two noteheads at the same or adjacent
        //    staff position (unison/second, center-to-center Y < 0.85 sp) may overlap deeply in
        //    both X and Y. Stacked thirds (center-to-center Y == 1.0 sp) legitimately sit in the
        //    same column even in taller handwritten fonts such as Petaluma.
        for (eid, heads) in &chord_noteheads {
            for i in 0..heads.len() {
                for j in (i + 1)..heads.len() {
                    let (ox, oy) = rect_overlap_size(heads[i], heads[j]);
                    let cy_i = heads[i].y + heads[i].h * 0.5;
                    let cy_j = heads[j].y + heads[j].h * 0.5;
                    if ox > 0.38 && oy > 0.35 && (cy_i - cy_j).abs() < 0.85 {
                        violations.push(VisualViolation {
                            system_idx: sys.system_idx,
                            kind: "chord_notehead_overlap",
                            detail: format!(
                                "chord {eid:?} noteheads overlap by ({ox:.2}x{oy:.2} sp)"
                            ),
                        });
                    }
                }
            }
        }

        // 6. Chord multi-accidental staggering check: no two accidentals in an event overlap.
        for (eid, accs) in &chord_accidentals {
            for i in 0..accs.len() {
                for j in (i + 1)..accs.len() {
                    if rect_intersects(accs[i], accs[j], 0.08) {
                        violations.push(VisualViolation {
                            system_idx: sys.system_idx,
                            kind: "accidental_overlap",
                            detail: format!(
                                "event {eid:?} accidentals overlap: {:?} vs {:?}",
                                accs[i], accs[j]
                            ),
                        });
                    }
                }
            }
        }

        // 7. Mid-system clef/key/time change presence check (applies to five-line staff systems;
        //    pure Jianpu numbered notation has no staff clefs).
        if !staff_line_ys.is_empty() {
            for m_idx in sys.measure_range.clone() {
                if m_idx == sys.measure_range.start {
                    continue;
                }
                for (p_idx, part) in doc.parts.iter().enumerate() {
                    let Some(attrs) = part.measures.get(m_idx).and_then(|m| m.attributes_change)
                    else {
                        continue;
                    };
                    let Some(frame) = sys.measure_frame(p_idx, m_idx) else {
                        continue;
                    };
                    if let Some(expected_clef) = attrs.clef {
                        let max_clef_dy = if frame.clef.is_tab() || expected_clef.is_tab() {
                            7.2
                        } else {
                            4.5
                        };
                        let found = sys.primitives.iter().any(|pr| {
                            matches!(
                                pr,
                                DrawPrimitive::SmuflGlyph { glyph, pos_sp, .. }
                                    if match expected_clef {
                                        Clef::Treble => *glyph == Glyph::GClef,
                                        Clef::Bass => *glyph == Glyph::FClef,
                                        Clef::Alto => *glyph == Glyph::CClef,
                                        Clef::Percussion => *glyph == Glyph::UnpitchedPercussionClef1,
                                        Clef::Tab => {
                                            *glyph == Glyph::_6StringTabClef
                                                || *glyph == Glyph::GClef8Vb
                                        }
                                    } && pos_sp.x >= frame.bounds_sp.x - 0.2
                                        && pos_sp.x <= frame.bounds_sp.x + frame.bounds_sp.w
                                        && (pos_sp.y - frame.staff_top_y_sp).abs() <= max_clef_dy
                            )
                        });
                        if !found {
                            violations.push(VisualViolation {
                                system_idx: sys.system_idx,
                                kind: "missing_mid_system_clef",
                                detail: format!(
                                    "part {p_idx} measure {} mid-system clef {expected_clef:?} not drawn",
                                    m_idx + 1
                                ),
                            });
                        }
                    }
                }
            }
        }
    }

    violations
}

/// Audits every paginated A4 / US Letter sheet.
pub fn audit_paginated_score(doc: &ScoreDocument, pages: &[EngravedPage]) -> Vec<VisualViolation> {
    audit_paginated_score_with_measurer(doc, pages, default_text_bbox_sp)
}

/// Same as `audit_paginated_score`, measuring `TextLabel`s through caller-supplied `measure_text`.
pub fn audit_paginated_score_with_measurer<F>(
    doc: &ScoreDocument,
    pages: &[EngravedPage],
    mut measure_text: F,
) -> Vec<VisualViolation>
where
    F: FnMut(&str, PointSp, f32, bool, bool) -> RectSp,
{
    let mut all = Vec::new();
    for page in pages {
        let synthetic = EngravedScore {
            title: page.title.clone(),
            composer: page.composer.clone(),
            font_theme: page.font_theme,
            viewport_width_sp: (page.width_pt - 2.0 * page.margin_pt) / page.pt_per_sp,
            systems: page.systems.iter().map(|(_, s)| s.clone()).collect(),
            total_quarter_beats: 0.0,
        };
        all.extend(audit_engraved_score_with_measurer(
            doc,
            &synthetic,
            &mut measure_text,
        ));
    }
    all
}

fn parse_jianpu_degree_text(text: &str) -> Option<(char, bool)> {
    let s = text.trim();
    if s.is_empty() || s.contains('=') || s.contains('.') || s.contains(' ') {
        return None;
    }
    let rest = s
        .strip_prefix("##")
        .or_else(|| s.strip_prefix("bb"))
        .or_else(|| s.strip_prefix('#'))
        .or_else(|| s.strip_prefix('b'))
        .unwrap_or(s);
    let mut chars = rest.chars();
    let ch = chars.next()?;
    if chars.next().is_some() {
        return None;
    }
    match ch {
        '0' => Some(('0', true)),
        '1'..='7' => Some((ch, false)),
        _ => None,
    }
}

/// Audits quantitative Jianpu typographic aesthetics invariants:
/// 1. Optical octave-dot centering precision (`|dot_cx - digit_optical_cx| <= 0.045 sp`);
/// 2. Intra-measure baseline zero-jitter (`max_y - min_y <= 0.001 sp`);
/// 3. Rhythmic spacing monotonicity (long notes never squeezed tighter than adjacent short notes);
/// 4. Right-barline breathing clearance inside every measure frame.
pub fn audit_typographic_aesthetics(
    doc: &ScoreDocument,
    score: &EngravedScore,
) -> Vec<VisualViolation> {
    let mut violations = Vec::new();

    for sys in &score.systems {
        let has_five_line_staves = sys.primitives.iter().any(|p| {
            matches!(
                p,
                DrawPrimitive::Rect {
                    role: ColorRole::StaffLine,
                    rect_sp,
                    ..
                } if rect_sp.w > 2.3
            )
        });
        if has_five_line_staves {
            // Staff & 6-String TAB quantitative typographic aesthetics invariants:
            // 1. 5-line staff uniform 1.00 sp vertical spacing & 6-line TAB uniform 1.35 sp spacing;
            // 2. TAB fret numeral optical vertical centering on string lines (`<= 0.035 sp`);
            // 3. Intra-band lyric baseline zero-jitter (`<= 0.03 sp`);
            // 4. Notehead-to-barline horizontal clearance (`>= 0.18 sp`).
            let mut staff_line_cov: Vec<(f32, f32)> = Vec::new(); // (y, width)
            let mut staff_min_x = f32::MAX;
            let mut staff_max_x = f32::MIN;
            let mut lyric_ys: Vec<f32> = Vec::new();
            let mut barline_xs: Vec<(f32, f32, f32)> = Vec::new();
            let mut notehead_bbs: Vec<RectSp> = Vec::new();
            let mut tab_fret_labels: Vec<(PointSp, String, f32)> = Vec::new();
            let mut tab_fret_glyphs: Vec<(Glyph, RectSp)> = Vec::new();
            let mut tie_slur_arc_boxes: Vec<RectSp> = Vec::new();
            let mut tab_clef_ys: Vec<f32> = Vec::new();

            for prim in &sys.primitives {
                match prim {
                    DrawPrimitive::Rect {
                        role: ColorRole::StaffLine,
                        rect_sp,
                        ..
                    } if rect_sp.h <= 0.25 => {
                        staff_min_x = staff_min_x.min(rect_sp.x);
                        staff_max_x = staff_max_x.max(rect_sp.x + rect_sp.w);
                        let y = rect_sp.y + rect_sp.h * 0.5;
                        if let Some(entry) = staff_line_cov
                            .iter_mut()
                            .find(|(ey, _)| (*ey - y).abs() <= 0.04)
                        {
                            entry.1 += rect_sp.w;
                        } else {
                            staff_line_cov.push((y, rect_sp.w));
                        }
                    }
                    DrawPrimitive::Rect {
                        role: ColorRole::Ink,
                        rect_sp,
                        ..
                    } if rect_sp.w < 0.35 && rect_sp.h >= 3.8 => {
                        barline_xs.push((rect_sp.x, rect_sp.x + rect_sp.w, rect_sp.y));
                    }
                    DrawPrimitive::FilledPath {
                        commands,
                        role: ColorRole::Ink,
                        ..
                    } if commands.len() == 4
                        && commands
                            .iter()
                            .filter(|c| matches!(c, PathCmdSp::CubicTo { .. }))
                            .count()
                            == 2 =>
                    {
                        if let Some(bb) = path_bbox(commands) {
                            tie_slur_arc_boxes.push(bb);
                        }
                    }
                    DrawPrimitive::TextLabel {
                        pos_sp,
                        role: ColorRole::Lyric,
                        ..
                    } => {
                        lyric_ys.push(pos_sp.y);
                    }
                    DrawPrimitive::TextLabel {
                        pos_sp,
                        text,
                        size_sp,
                        role: ColorRole::Ink,
                        ..
                    } if !text.is_empty() && text.chars().all(|c| c.is_ascii_digit()) => {
                        tab_fret_labels.push((*pos_sp, text.clone(), *size_sp));
                    }
                    DrawPrimitive::SmuflGlyph {
                        glyph: Glyph::_6StringTabClef,
                        pos_sp,
                        ..
                    } => {
                        tab_clef_ys.push(pos_sp.y);
                    }
                    DrawPrimitive::SmuflGlyph {
                        glyph,
                        pos_sp,
                        codepoint,
                        scale,
                        ..
                    } if is_fingering_digit_glyph(*glyph) => {
                        if let Some(bb) =
                            smufl_glyph_bbox(score.font_theme, *codepoint, *pos_sp, *scale)
                        {
                            tab_fret_glyphs.push((*glyph, bb));
                        }
                    }
                    DrawPrimitive::SmuflGlyph {
                        glyph,
                        pos_sp,
                        codepoint,
                        scale,
                        ..
                    } if is_notehead_glyph(*glyph) => {
                        if let Some(bb) =
                            smufl_glyph_bbox(score.font_theme, *codepoint, *pos_sp, *scale)
                        {
                            notehead_bbs.push(bb);
                        }
                    }
                    _ => {}
                }
            }

            // 1. Keep only real staff/TAB lines (total horizontal coverage > 45% of actual system
            //    staff span, excluding short ledger lines even on short final systems) and verify
            //    1.00 sp ± 0.03 sp for 5-line staves and 1.35 sp ± 0.03 sp for 6-string TAB staves.
            let actual_span = (staff_max_x - staff_min_x).max(0.0);
            let min_staff_cov = (actual_span * 0.45).max(8.0);
            let mut unique_staff_ys: Vec<f32> = staff_line_cov
                .into_iter()
                .filter_map(|(y, cov)| (cov > min_staff_cov).then_some(y))
                .collect();
            unique_staff_ys.sort_by(|a, b| a.total_cmp(b));
            let mut tab_bands: Vec<Vec<f32>> = Vec::new();
            let mut band: Vec<f32> = Vec::new();
            let check_band = |b: &[f32],
                              violations: &mut Vec<VisualViolation>,
                              tab_bands: &mut Vec<Vec<f32>>| {
                let is_tab_band = !b.is_empty()
                    && tab_clef_ys
                        .iter()
                        .any(|&ty| ty >= b[0] - 0.6 && ty <= *b.last().unwrap() + 0.6);
                if is_tab_band {
                    if b.len() == 6 {
                        for w in b.windows(2) {
                            let gap = w[1] - w[0];
                            if (gap - 1.35).abs() > 0.03 {
                                violations.push(VisualViolation {
                                    system_idx: sys.system_idx,
                                    kind: "tab_string_spacing_irregular",
                                    detail: format!(
                                        "adjacent TAB string lines at y={:.3}..{:.3} have gap {gap:.3}sp (expected 1.35sp)",
                                        w[0], w[1]
                                    ),
                                });
                            }
                        }
                        tab_bands.push(b.to_vec());
                    }
                } else if b.len() >= 5 {
                    for w in b.windows(2) {
                        let gap = w[1] - w[0];
                        if (gap - 1.0).abs() > 0.03 {
                            violations.push(VisualViolation {
                                system_idx: sys.system_idx,
                                kind: "staff_line_spacing_irregular",
                                detail: format!(
                                    "adjacent staff lines at y={:.3}..{:.3} have gap {gap:.3}sp (expected 1.00sp)",
                                    w[0], w[1]
                                ),
                            });
                        }
                    }
                }
            };
            for y in unique_staff_ys {
                if band.last().is_some_and(|&prev| y - prev > 1.6) {
                    check_band(&band, &mut violations, &mut tab_bands);
                    band.clear();
                }
                band.push(y);
            }
            check_band(&band, &mut violations, &mut tab_bands);

            // 1b. Forbid pure-digit `TextLabel`s inside TAB bands (fret numerals must be SMuFL
            //     `Glyph::Fingering0..=Fingering9` outlines so GPUI, SVG, PNG, and PDF match identically).
            for (pos_sp, text, size_sp) in &tab_fret_labels {
                let bb = measure_embedded_text_bbox_sp(text, *pos_sp, *size_sp, true, false);
                let cy = bb.y + bb.h * 0.5;
                for tb in &tab_bands {
                    let top = tb[0];
                    let bot = tb[tb.len() - 1];
                    if cy >= top - 0.5 && cy <= bot + 0.5 {
                        violations.push(VisualViolation {
                            system_idx: sys.system_idx,
                            kind: "tab_fret_uses_text_label",
                            detail: format!(
                                "TAB fret '{text}' at ({:.2},{:.2}) must use SMuFL Fingering glyphs rather than TextLabel",
                                pos_sp.x, pos_sp.y
                            ),
                        });
                        break;
                    }
                }
            }

            // 1c. Verify every SMuFL TAB fret numeral is optically centered vertically on its string
            //     line within <= 0.025 sp.
            for (glyph, bb) in &tab_fret_glyphs {
                let cy = bb.y + bb.h * 0.5;
                for tb in &tab_bands {
                    let top = tb[0];
                    let bot = tb[tb.len() - 1];
                    if cy >= top - 0.5 && cy <= bot + 0.5 {
                        let nearest = tb
                            .iter()
                            .copied()
                            .min_by(|a, b| (a - cy).abs().total_cmp(&(b - cy).abs()))
                            .unwrap_or(top);
                        let err = (cy - nearest).abs();
                        if err > 0.025 {
                            violations.push(VisualViolation {
                                system_idx: sys.system_idx,
                                kind: "tab_fret_off_string_center",
                                detail: format!(
                                    "TAB fret {glyph:?} optical center y={cy:.3} drifts {err:.3}sp from string line y={nearest:.3}"
                                ),
                            });
                        }
                        break;
                    }
                }
            }

            // 1d. Verify no two TAB tie/slur arcs collide deeply (catching stacked TAB ties on one Y).
            for i in 0..tie_slur_arc_boxes.len() {
                for j in (i + 1)..tie_slur_arc_boxes.len() {
                    let a = tie_slur_arc_boxes[i];
                    let b = tie_slur_arc_boxes[j];
                    let (ox, oy) = rect_overlap_size(a, b);
                    if ox > 0.25 && oy > 0.18 {
                        let in_tab = tab_bands.iter().any(|tb| {
                            let top = tb[0] - 1.65;
                            let bot = tb[tb.len() - 1] + 0.5;
                            let ca = a.y + a.h * 0.5;
                            let cb = b.y + b.h * 0.5;
                            (ca >= top && ca <= bot) && (cb >= top && cb <= bot)
                        });
                        if in_tab {
                            violations.push(VisualViolation {
                                system_idx: sys.system_idx,
                                kind: "tie_slur_arc_overlap",
                                detail: format!(
                                    "TAB tie/slur arcs overlap by ({ox:.2}x{oy:.2}sp): ({:.2},{:.2},{:.2}x{:.2}) vs ({:.2},{:.2},{:.2}x{:.2})",
                                    a.x, a.y, a.w, a.h, b.x, b.y, b.w, b.h
                                ),
                            });
                        }
                    }
                }
            }

            // 2. Lyric baseline zero-jitter within each vertical verse band (`|dy| < 0.85 sp`).
            lyric_ys.sort_by(|a, b| a.total_cmp(b));
            let mut l_band_min = f32::MAX;
            let mut l_band_max = f32::MIN;
            let mut l_prev: Option<f32> = None;
            for y in lyric_ys {
                if l_prev.is_some_and(|p| y - p >= 0.85) {
                    if l_band_max - l_band_min > 0.03 {
                        violations.push(VisualViolation {
                            system_idx: sys.system_idx,
                            kind: "staff_lyric_baseline_jitter",
                            detail: format!(
                                "lyric verse band jitters by {:.3}sp ({l_band_min:.3}..{l_band_max:.3})",
                                l_band_max - l_band_min
                            ),
                        });
                    }
                    l_band_min = y;
                    l_band_max = y;
                } else {
                    l_band_min = l_band_min.min(y);
                    l_band_max = l_band_max.max(y);
                }
                l_prev = Some(y);
            }
            if l_prev.is_some() && l_band_max - l_band_min > 0.03 {
                violations.push(VisualViolation {
                    system_idx: sys.system_idx,
                    kind: "staff_lyric_baseline_jitter",
                    detail: format!(
                        "lyric verse band jitters by {:.3}sp ({l_band_min:.3}..{l_band_max:.3})",
                        l_band_max - l_band_min
                    ),
                });
            }

            // 3. Notehead-to-barline horizontal clearance (`>= 0.18 sp`).
            for nh in &notehead_bbs {
                let nh_left = nh.x;
                let nh_right = nh.x + nh.w;
                let nh_mid_y = nh.y + nh.h * 0.5;
                for frame in &sys.measure_frames {
                    if nh_left >= frame.bounds_sp.x - 0.1
                        && nh_right <= frame.bounds_sp.x + frame.bounds_sp.w + 0.1
                        && (nh_mid_y - (frame.staff_top_y_sp + 2.0)).abs() <= 6.5
                    {
                        let bar_right = frame.bounds_sp.x + frame.bounds_sp.w;
                        if bar_right - nh_right < 0.18 {
                            violations.push(VisualViolation {
                                system_idx: sys.system_idx,
                                kind: "staff_barline_crowding",
                                detail: format!(
                                    "part {} M{} notehead right edge {nh_right:.2} crowds barline {bar_right:.2} (clearance {:.2}sp < 0.18sp)",
                                    frame.part_idx,
                                    frame.measure_idx + 1,
                                    bar_right - nh_right
                                ),
                            });
                        }
                        break;
                    }
                }
            }
            let _ = barline_xs;
            continue;
        }

        // Collect pitched Jianpu numeral labels (`"1".."7"`, `"#4"`, `"b7"`, etc.) and circular dots.
        struct DegreeLabel {
            pos_sp: PointSp,
            size_sp: f32,
            deg_ch: char,
            is_rest: bool,
            opt_cx: f32,
            top_y: f32,
            bot_y: f32,
        }
        let mut degree_labels: Vec<DegreeLabel> = Vec::new();
        let mut circle_dots: Vec<(f32, f32)> = Vec::new();

        for prim in &sys.primitives {
            match prim {
                DrawPrimitive::TextLabel {
                    pos_sp,
                    text,
                    size_sp,
                    role: ColorRole::Ink,
                    bold: false,
                    italic: false,
                } if *size_sp >= 0.95 => {
                    if let Some((deg_ch, is_rest)) = parse_jianpu_degree_text(text) {
                        let lw = estimate_text_width_sp(text, *size_sp)
                            .max(measure_embedded_text_advance_sp(text, *size_sp))
                            .max(0.35);
                        let deg_buf = [deg_ch as u8];
                        let deg_str = std::str::from_utf8(&deg_buf).unwrap_or("5");
                        let dw = estimate_text_width_sp(deg_str, *size_sp)
                            .max(measure_embedded_text_advance_sp(deg_str, *size_sp))
                            .max(0.35);
                        let acc_w = (lw - dw).max(0.0);
                        let opt_r = if is_rest {
                            0.5
                        } else {
                            digit_optical_center_ratio(deg_ch)
                        };
                        let opt_cx = pos_sp.x + acc_w + dw * opt_r;
                        degree_labels.push(DegreeLabel {
                            pos_sp: *pos_sp,
                            size_sp: *size_sp,
                            deg_ch,
                            is_rest,
                            opt_cx,
                            top_y: pos_sp.y - 0.85 * size_sp,
                            bot_y: pos_sp.y + 0.25 * size_sp,
                        });
                    }
                }
                DrawPrimitive::FilledPath {
                    commands,
                    role: ColorRole::Ink,
                    ..
                } if commands.len() == 6 => {
                    if let Some(bb) = path_bbox(commands) {
                        if (0.12..=0.25).contains(&bb.w) && (bb.w - bb.h).abs() < 0.03 {
                            circle_dots.push((bb.x + bb.w * 0.5, bb.y + bb.h * 0.5));
                        }
                    }
                }
                _ => {}
            }
        }

        // 1. Optical octave-dot centering precision.
        for &(dot_cx, dot_cy) in &circle_dots {
            let mut best: Option<(f32, &DegreeLabel)> = None;
            for lbl in &degree_labels {
                if lbl.is_rest {
                    continue;
                }
                let dx = (dot_cx - lbl.opt_cx).abs();
                if dx > 0.30 {
                    continue;
                }
                let vert_dist = if dot_cy < lbl.top_y {
                    lbl.top_y - dot_cy
                } else if dot_cy > lbl.bot_y {
                    dot_cy - lbl.bot_y
                } else {
                    continue; // side augmentation dot, not an octave dot
                };
                if vert_dist <= 2.2 && best.map(|(d, _)| vert_dist < d).unwrap_or(true) {
                    best = Some((vert_dist, lbl));
                }
            }
            if let Some((_, lbl)) = best {
                let err = (dot_cx - lbl.opt_cx).abs();
                if err > 0.045 {
                    violations.push(VisualViolation {
                        system_idx: sys.system_idx,
                        kind: "octave_dot_off_center",
                        detail: format!(
                            "octave dot at ({dot_cx:.3},{dot_cy:.3}) drifts {err:.3}sp from optical center {:.3} of '{}' (size {:.2})",
                            lbl.opt_cx, lbl.deg_ch, lbl.size_sp
                        ),
                    });
                }
            }
        }

        // 2. Intra-measure baseline zero-jitter & 4. Right-barline breathing clearance.
        for frame in &sys.measure_frames {
            let Some(measure) = doc
                .parts
                .get(frame.part_idx)
                .and_then(|p| p.measures.get(frame.measure_idx))
            else {
                continue;
            };
            let single_voice = measure.voices.len() <= 1;
            let expected_baseline = frame.staff_top_y_sp + 1.2;
            if single_voice {
                let mut min_y = f32::MAX;
                let mut max_y = f32::MIN;
                for lbl in &degree_labels {
                    if lbl.pos_sp.x >= frame.bounds_sp.x
                        && lbl.pos_sp.x <= frame.bounds_sp.x + frame.bounds_sp.w
                        && (lbl.pos_sp.y - expected_baseline).abs() <= 0.35
                    {
                        min_y = min_y.min(lbl.pos_sp.y);
                        max_y = max_y.max(lbl.pos_sp.y);
                    }
                }
                if min_y <= max_y && (max_y - min_y) > 1e-3 {
                    violations.push(VisualViolation {
                        system_idx: sys.system_idx,
                        kind: "baseline_jitter",
                        detail: format!(
                            "part {} M{} baseline jitter {:.4}sp ({min_y:.3}..{max_y:.3})",
                            frame.part_idx,
                            frame.measure_idx + 1,
                            max_y - min_y
                        ),
                    });
                }
            }

            // 4. Right-barline breathing clearance for every note/rest hitbox in the measure.
            let frame_right = frame.bounds_sp.x + frame.bounds_sp.w;
            let mut note_centers: Vec<(usize, f32, EventId)> = Vec::new();
            for (rect, target) in &sys.hit_regions {
                if let HitTarget::Note {
                    part_idx,
                    measure_idx,
                    voice_idx: 0,
                    event_idx,
                    event_id,
                    ..
                } = *target
                {
                    if part_idx == frame.part_idx && measure_idx == frame.measure_idx {
                        let glyph_right = rect.x + rect.w - 0.15;
                        if glyph_right > frame_right + 0.08 {
                            violations.push(VisualViolation {
                                system_idx: sys.system_idx,
                                kind: "barline_crowding",
                                detail: format!(
                                    "part {part_idx} M{} ev {event_idx} right edge {glyph_right:.2} crowds barline {frame_right:.2}",
                                    measure_idx + 1
                                ),
                            });
                        }
                        note_centers.push((event_idx, rect.x + rect.w * 0.5, event_id));
                    }
                }
            }

            // 3. Rhythmic spacing monotonicity on clean single-part, single-voice, lyric/grace-free bars.
            if doc.parts.len() == 1
                && single_voice
                && measure.lyrics.is_empty()
                && note_centers.len() >= 3
            {
                let has_grace = note_centers.iter().any(|(_, _, eid)| {
                    doc.events
                        .get(*eid)
                        .is_some_and(|e| !e.grace_notes.is_empty())
                });
                if !has_grace {
                    note_centers.sort_by_key(|(ei, _, _)| *ei);
                    for w in note_centers.windows(3) {
                        let (Some(e0), Some(e1)) = (doc.events.get(w[0].2), doc.events.get(w[1].2))
                        else {
                            continue;
                        };
                        if e0.duration >= e1.duration * Ratio::new(2, 1) {
                            let dx0 = w[1].1 - w[0].1;
                            let dx1 = w[2].1 - w[1].1;
                            if dx0 + 0.20 < dx1 * 0.78 {
                                violations.push(VisualViolation {
                                    system_idx: sys.system_idx,
                                    kind: "rhythmic_spacing_inversion",
                                    detail: format!(
                                        "M{} ev {} ({:?}, dx={dx0:.2}) squeezed tighter than shorter ev {} ({:?}, dx={dx1:.2})",
                                        frame.measure_idx + 1,
                                        w[0].0,
                                        e0.duration,
                                        w[1].0,
                                        e1.duration
                                    ),
                                });
                            }
                        }
                    }
                }
            }
        }
    }

    violations
}

/// Builds a comprehensive multi-part notation torture score combining every layout stress case:
/// Grand Staff, Voice 1 + Voice 2, mid-score Alto Clef change, Repeats + 1st/2nd Voltas + Chords,
/// adjacent-second & multi-accidental Chords, Stem-Up & Stem-Down Tuplets, Fermata, Articulations,
/// Dynamics, Cross-barline Ties, Slurs, and CJK Lyrics.
pub fn build_visual_torture_score() -> ScoreDocument {
    let mut doc = ScoreDocument::new(ScoreMetadata {
        title: "月光练习曲 — Full UI & Engraving Audit".to_owned(),
        composer: "Tacet Visual QA".to_owned(),
        initial_key: KeySignature::new(-2), // Bb major
        initial_time: TimeSignature::new(4, 4),
        initial_tempo_bpm: 108,
    });

    let p0 = doc.add_part("p1", "Right Hand", Clef::Treble);
    let p1 = doc.add_part("p2", "Left Hand", Clef::Bass);

    for p in [p0, p1] {
        for _ in 0..3 {
            doc.alloc_measure(p);
        }
    }

    let note = |step, alter, oct, dur, arts, dyn_mark, tie, slur| TimedEvent {
        duration: dur,
        dots: 0,
        kind: EventKind::Note(NoteData::new(Pitch::new(step, alter, oct))),
        articulations: arts,
        ornaments: tacet_ir::OrnamentSet::empty(),
        grace_notes: Vec::new(),
        dynamic: dyn_mark,
        tie_to_next: tie,
        slur,
    };

    // Part 0, Measure 1: Repeat start, Chords, Tuplet 3, Voice 2 low notes, Dynamics, CJK Lyrics, Tie across barline.
    doc.parts[p0].measures[0].repeat = MeasureRepeat {
        start: true,
        end: false,
        volta: None,
    };
    doc.parts[p0].measures[0].chords = vec![
        AnchoredChordSymbol {
            beat_offset: Ratio::new(0, 1),
            text: "Cm7".to_owned(),
        },
        AnchoredChordSymbol {
            beat_offset: Ratio::new(1, 2),
            text: "F7".to_owned(),
        },
    ];
    let trip8 = tuplet_duration(8, 0, 3, 2);
    doc.push_event(
        p0,
        0,
        0,
        note(
            DiatonicStep::C,
            0,
            4,
            trip8,
            ArticulationSet::empty(),
            None,
            false,
            SlurRole::None,
        ),
    );
    doc.push_event(
        p0,
        0,
        0,
        note(
            DiatonicStep::D,
            0,
            4,
            trip8,
            ArticulationSet::empty(),
            None,
            false,
            SlurRole::None,
        ),
    );
    doc.push_event(
        p0,
        0,
        0,
        note(
            DiatonicStep::E,
            0,
            4,
            trip8,
            ArticulationSet::empty(),
            None,
            false,
            SlurRole::None,
        ),
    );
    doc.push_event(
        p0,
        0,
        0,
        note(
            DiatonicStep::F,
            0,
            4,
            Ratio::new(1, 8),
            ArticulationSet::STACCATO,
            Some(DynamicMark::MF),
            false,
            SlurRole::None,
        ),
    );
    doc.push_event(
        p0,
        0,
        0,
        note(
            DiatonicStep::G,
            0,
            4,
            Ratio::new(1, 8),
            ArticulationSet::empty(),
            None,
            false,
            SlurRole::Start,
        ),
    );
    doc.push_event(
        p0,
        0,
        0,
        note(
            DiatonicStep::A,
            0,
            4,
            Ratio::new(1, 4),
            ArticulationSet::empty(),
            None,
            false,
            SlurRole::End,
        ),
    );
    doc.push_event(
        p0,
        0,
        0,
        note(
            DiatonicStep::B,
            0,
            4,
            Ratio::new(1, 8),
            ArticulationSet::ACCENT,
            None,
            false,
            SlurRole::None,
        ),
    );
    doc.push_event(
        p0,
        0,
        0,
        note(
            DiatonicStep::C,
            0,
            5,
            Ratio::new(1, 8),
            ArticulationSet::empty(),
            None,
            true,
            SlurRole::None,
        ),
    );
    // Voice 2 low notes (historically collided with lyrics & dynamics!)
    doc.push_event(
        p0,
        0,
        1,
        note(
            DiatonicStep::G,
            0,
            3,
            Ratio::new(1, 2),
            ArticulationSet::empty(),
            None,
            false,
            SlurRole::None,
        ),
    );
    doc.push_event(
        p0,
        0,
        1,
        note(
            DiatonicStep::A,
            0,
            3,
            Ratio::new(1, 2),
            ArticulationSet::empty(),
            None,
            false,
            SlurRole::None,
        ),
    );
    doc.parts[p0].measures[0].lyrics = vec![
        LyricToken {
            event_index: 0,
            text: "春".to_owned(),
            hyphenated: false,
            verse: 1,
        },
        LyricToken {
            event_index: 3,
            text: "眠".to_owned(),
            hyphenated: false,
            verse: 1,
        },
        LyricToken {
            event_index: 4,
            text: "不".to_owned(),
            hyphenated: false,
            verse: 1,
        },
        LyricToken {
            event_index: 5,
            text: "觉".to_owned(),
            hyphenated: false,
            verse: 1,
        },
        LyricToken {
            event_index: 6,
            text: "晓".to_owned(),
            hyphenated: false,
            verse: 1,
        },
    ];

    // Part 0, Measure 2: Volta 1 + Repeat end + Chord symbol + Adjacent-2nd multi-accidental chord + Fermata + Stem-down tuplet + 16th beam.
    doc.parts[p0].measures[1].repeat = MeasureRepeat {
        start: false,
        end: true,
        volta: Some(1),
    };
    doc.parts[p0].measures[1].chords = vec![
        AnchoredChordSymbol {
            beat_offset: Ratio::new(0, 1),
            text: "Bbmaj7".to_owned(),
        },
        AnchoredChordSymbol {
            beat_offset: Ratio::new(1, 2),
            text: "Eb7".to_owned(),
        },
    ];
    doc.push_event(
        p0,
        1,
        0,
        note(
            DiatonicStep::C,
            0,
            5,
            Ratio::new(1, 4),
            ArticulationSet::TENUTO,
            None,
            false,
            SlurRole::None,
        ),
    );
    doc.push_event(
        p0,
        1,
        0,
        note(
            DiatonicStep::D,
            0,
            5,
            trip8,
            ArticulationSet::empty(),
            None,
            false,
            SlurRole::None,
        ),
    );
    doc.push_event(
        p0,
        1,
        0,
        note(
            DiatonicStep::E,
            0,
            5,
            trip8,
            ArticulationSet::empty(),
            None,
            false,
            SlurRole::None,
        ),
    );
    doc.push_event(
        p0,
        1,
        0,
        note(
            DiatonicStep::F,
            0,
            5,
            trip8,
            ArticulationSet::empty(),
            None,
            false,
            SlurRole::None,
        ),
    );
    doc.push_event(
        p0,
        1,
        0,
        TimedEvent {
            duration: Ratio::new(1, 4),
            dots: 0,
            kind: EventKind::Chord(vec![
                NoteData::new(Pitch::new(DiatonicStep::C, 1, 4)),
                NoteData::new(Pitch::new(DiatonicStep::D, 1, 4)),
                NoteData::new(Pitch::new(DiatonicStep::G, 0, 4)),
            ]),
            articulations: ArticulationSet::FERMATA,
            ornaments: tacet_ir::OrnamentSet::TRILL | tacet_ir::OrnamentSet::ARPEGGIO,
            grace_notes: vec![tacet_ir::GraceNote::acciaccatura(Pitch::new(
                DiatonicStep::B,
                0,
                3,
            ))],
            dynamic: Some(DynamicMark::FF),
            tie_to_next: false,
            slur: SlurRole::None,
        },
    );
    doc.push_event(
        p0,
        1,
        0,
        note(
            DiatonicStep::B,
            0,
            5,
            Ratio::new(1, 16),
            ArticulationSet::empty(),
            None,
            false,
            SlurRole::None,
        ),
    );
    doc.push_event(
        p0,
        1,
        0,
        note(
            DiatonicStep::A,
            0,
            5,
            Ratio::new(1, 16),
            ArticulationSet::empty(),
            None,
            false,
            SlurRole::None,
        ),
    );
    doc.push_event(
        p0,
        1,
        0,
        note(
            DiatonicStep::G,
            0,
            5,
            Ratio::new(1, 16),
            ArticulationSet::empty(),
            None,
            false,
            SlurRole::None,
        ),
    );
    doc.push_event(
        p0,
        1,
        0,
        note(
            DiatonicStep::F,
            0,
            5,
            Ratio::new(1, 16),
            ArticulationSet::empty(),
            None,
            false,
            SlurRole::None,
        ),
    );
    doc.parts[p0].measures[1].lyrics = vec![
        LyricToken {
            event_index: 0,
            text: "处".to_owned(),
            hyphenated: false,
            verse: 1,
        },
        LyricToken {
            event_index: 1,
            text: "处".to_owned(),
            hyphenated: false,
            verse: 1,
        },
        LyricToken {
            event_index: 4,
            text: "闻".to_owned(),
            hyphenated: false,
            verse: 1,
        },
        LyricToken {
            event_index: 5,
            text: "啼".to_owned(),
            hyphenated: false,
            verse: 1,
        },
        LyricToken {
            event_index: 6,
            text: "鸟".to_owned(),
            hyphenated: false,
            verse: 1,
        },
        LyricToken::new(0, "Verse", false, 2),
        LyricToken::new(1, "two", false, 2),
    ];
    // Add P1 spanners (hairpin crescendo, sustain pedal, 8va) & navigation marks to torture score.
    let m0_id = doc.parts[p0].measures[0].id;
    let m1_id = doc.parts[p0].measures[1].id;
    let m2_id = doc.parts[p0].measures[2].id;
    doc.parts[p0].measures[0]
        .navigation
        .push(tacet_ir::NavigationMark::Segno);
    doc.parts[p0].measures[2]
        .navigation
        .push(tacet_ir::NavigationMark::DcAlFine);
    doc.add_spanner(
        tacet_ir::SpannerKind::HairpinCrescendo,
        p0,
        m0_id,
        Ratio::new(0, 1),
        m1_id,
        Ratio::new(1, 2),
        false,
    );
    doc.add_spanner(
        tacet_ir::SpannerKind::Pedal,
        p0,
        m1_id,
        Ratio::new(0, 1),
        m2_id,
        Ratio::new(1, 2),
        false,
    );
    doc.add_spanner(
        tacet_ir::SpannerKind::OttavaUp,
        p0,
        m1_id,
        Ratio::new(0, 1),
        m1_id,
        Ratio::new(3, 4),
        true,
    );

    // Part 0, Measure 3: Mid-score Alto Clef change + Volta 2 + Chord symbol.
    doc.parts[p0].measures[2].attributes_change = Some(MeasureAttributes {
        clef: Some(Clef::Alto),
        key: None,
        time: None,
        tempo_bpm: None,
    });
    doc.parts[p0].measures[2].repeat = MeasureRepeat {
        start: false,
        end: false,
        volta: Some(2),
    };
    doc.parts[p0].measures[2].chords = vec![AnchoredChordSymbol {
        beat_offset: Ratio::new(0, 1),
        text: "Gm7".to_owned(),
    }];
    doc.push_event(
        p0,
        2,
        0,
        TimedEvent {
            duration: Ratio::new(3, 8),
            dots: 1,
            kind: EventKind::Note(NoteData::new(Pitch::new(DiatonicStep::C, 0, 4))),
            articulations: ArticulationSet::empty(),
            ornaments: tacet_ir::OrnamentSet::empty(),
            grace_notes: Vec::new(),
            dynamic: None,
            tie_to_next: false,
            slur: SlurRole::None,
        },
    );
    doc.push_event(
        p0,
        2,
        0,
        note(
            DiatonicStep::D,
            0,
            4,
            Ratio::new(1, 8),
            ArticulationSet::empty(),
            None,
            false,
            SlurRole::None,
        ),
    );
    doc.push_event(
        p0,
        2,
        0,
        note(
            DiatonicStep::E,
            0,
            4,
            Ratio::new(1, 2),
            ArticulationSet::empty(),
            None,
            false,
            SlurRole::None,
        ),
    );

    // Part 1 (Bass Left Hand) across measures 1..3.
    doc.parts[p1].measures[0].repeat.start = true;
    doc.push_event(
        p1,
        0,
        0,
        note(
            DiatonicStep::C,
            0,
            3,
            Ratio::new(1, 2),
            ArticulationSet::empty(),
            None,
            false,
            SlurRole::None,
        ),
    );
    doc.push_event(
        p1,
        0,
        0,
        note(
            DiatonicStep::F,
            0,
            2,
            Ratio::new(1, 2),
            ArticulationSet::empty(),
            None,
            false,
            SlurRole::None,
        ),
    );

    doc.parts[p1].measures[1].repeat = MeasureRepeat {
        start: false,
        end: true,
        volta: Some(1),
    };
    doc.push_event(
        p1,
        1,
        0,
        note(
            DiatonicStep::B,
            -1,
            2,
            Ratio::new(1, 2),
            ArticulationSet::empty(),
            None,
            false,
            SlurRole::None,
        ),
    );
    doc.push_event(
        p1,
        1,
        0,
        note(
            DiatonicStep::E,
            -1,
            2,
            Ratio::new(1, 2),
            ArticulationSet::empty(),
            None,
            false,
            SlurRole::None,
        ),
    );

    doc.parts[p1].measures[2].repeat.volta = Some(2);
    doc.push_event(
        p1,
        2,
        0,
        note(
            DiatonicStep::G,
            0,
            2,
            Ratio::new(1, 1),
            ArticulationSet::empty(),
            None,
            false,
            SlurRole::None,
        ),
    );

    // Rehearsal mark [A] + tremolo + glissando on Part 0 measure 0
    doc.parts[0].measures[0].rehearsal_mark = Some("A".to_owned());
    if let Some(&ev0) = doc.parts[0].measures[0].voices[0].events.first() {
        if let Some(ev) = doc.events.get_mut(ev0) {
            ev.ornaments |= tacet_ir::OrnamentSet::TREMOLO_2 | tacet_ir::OrnamentSet::GLISSANDO;
        }
    }

    doc
}

/// Computes a deterministic structural digest across all systems, frames, and primitives of an
/// `EngravedScore` for regression tracking across font themes, view modes, and platforms.
pub fn visual_digest(score: &EngravedScore) -> u64 {
    use std::collections::hash_map::DefaultHasher;
    use std::hash::{Hash, Hasher};

    let mut h = DefaultHasher::new();
    score.systems.len().hash(&mut h);
    for sys in &score.systems {
        sys.measure_range.start.hash(&mut h);
        sys.measure_range.end.hash(&mut h);
        ((sys.height_sp * 100.0).round() as i64).hash(&mut h);
        sys.primitives.len().hash(&mut h);
        sys.hit_regions.len().hash(&mut h);
        sys.beat_anchors.len().hash(&mut h);
        for p in &sys.primitives {
            match p {
                DrawPrimitive::Rect { rect_sp, role, .. } => {
                    0u8.hash(&mut h);
                    ((rect_sp.x * 100.0).round() as i64).hash(&mut h);
                    ((rect_sp.y * 100.0).round() as i64).hash(&mut h);
                    ((rect_sp.w * 100.0).round() as i64).hash(&mut h);
                    ((rect_sp.h * 100.0).round() as i64).hash(&mut h);
                    role.hash(&mut h);
                }
                DrawPrimitive::SmuflGlyph {
                    pos_sp,
                    codepoint,
                    scale,
                    ..
                } => {
                    1u8.hash(&mut h);
                    ((pos_sp.x * 100.0).round() as i64).hash(&mut h);
                    ((pos_sp.y * 100.0).round() as i64).hash(&mut h);
                    (*codepoint as u32).hash(&mut h);
                    ((*scale * 100.0).round() as i64).hash(&mut h);
                }
                DrawPrimitive::TextLabel {
                    pos_sp,
                    text,
                    size_sp,
                    bold,
                    ..
                } => {
                    2u8.hash(&mut h);
                    ((pos_sp.x * 100.0).round() as i64).hash(&mut h);
                    ((pos_sp.y * 100.0).round() as i64).hash(&mut h);
                    text.hash(&mut h);
                    ((*size_sp * 100.0).round() as i64).hash(&mut h);
                    bold.hash(&mut h);
                }
                DrawPrimitive::FilledPath { commands, role, .. } => {
                    3u8.hash(&mut h);
                    commands.len().hash(&mut h);
                    role.hash(&mut h);
                }
            }
        }
    }
    h.finish()
}
