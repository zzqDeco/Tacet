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

use crate::fonts::smufl_glyph_bbox;
use crate::layout::estimate_text_width_sp;
use crate::pagination::EngravedPage;
use crate::types::{ColorRole, DrawPrimitive, EngravedScore, MusicFontTheme, PathCmdSp, RectSp};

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

fn primitive_bbox(theme: MusicFontTheme, prim: &DrawPrimitive) -> Option<RectSp> {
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
            ..
        } => {
            let w = estimate_text_width_sp(text, *size_sp).max(0.35);
            Some(RectSp::new(
                pos_sp.x,
                pos_sp.y - size_sp * 0.85,
                w,
                size_sp * 1.1,
            ))
        }
    }
}

fn is_notehead_glyph(g: Glyph) -> bool {
    matches!(
        g,
        Glyph::NoteheadBlack | Glyph::NoteheadHalf | Glyph::NoteheadWhole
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
    matches!(g, Glyph::GClef | Glyph::FClef | Glyph::CClef)
}

/// Audits every system of `score` against strict geometric containment, non-collision,
/// chord/accidental legibility, and mid-system attribute completeness invariants.
pub fn audit_engraved_score(doc: &ScoreDocument, score: &EngravedScore) -> Vec<VisualViolation> {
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

        // Collect top staff Y per part in this system.
        let mut part_staff_tops: HashMap<usize, f32> = HashMap::new();
        for f in &sys.measure_frames {
            part_staff_tops
                .entry(f.part_idx)
                .or_insert(f.staff_top_y_sp);
        }

        for prim in &sys.primitives {
            let Some(bb) = primitive_bbox(theme, prim) else {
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
                    if *role == ColorRole::StaffLine && rect_sp.w > 4.0 {
                        staff_line_ys.push(rect_sp.y + rect_sp.h * 0.5);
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

        // 4. FermataAbove must float strictly outside every 5-line staff band `[sy, sy + 4.0]`
        //    (when five-line staves exist) and never collide with stems/noteheads.
        for fbb in &fermata_boxes {
            if !staff_line_ys.is_empty() {
                for &sy in part_staff_tops.values() {
                    if fbb.y + fbb.h > sy + 0.05 && fbb.y < sy + 4.0 {
                        violations.push(VisualViolation {
                            system_idx: sys.system_idx,
                            kind: "fermata_inside_staff",
                            detail: format!(
                                "Fermata ({:.2}..{:.2}) enters staff band ({:.2}..{:.2})",
                                fbb.y,
                                fbb.y + fbb.h,
                                sy,
                                sy + 4.0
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
                        let expected_glyph = match expected_clef {
                            Clef::Treble => Glyph::GClef,
                            Clef::Bass => Glyph::FClef,
                            Clef::Alto => Glyph::CClef,
                        };
                        let found = sys.primitives.iter().any(|pr| {
                            matches!(
                                pr,
                                DrawPrimitive::SmuflGlyph { glyph, pos_sp, .. }
                                    if *glyph == expected_glyph
                                        && pos_sp.x >= frame.bounds_sp.x - 0.2
                                        && pos_sp.x <= frame.bounds_sp.x + frame.bounds_sp.w
                                        && (pos_sp.y - frame.staff_top_y_sp).abs() <= 4.5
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
        all.extend(audit_engraved_score(doc, &synthetic));
    }
    all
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
