use std::collections::{BTreeMap, HashMap};

use num_rational::Ratio;
use smufl::Glyph;
use tacet_ir::{
    decompose_duration, decompose_tuplet, duration_to_quarters, ArticulationSet, Clef,
    DiatonicStep, EventId, EventKind, KeySignature, MusicalDuration, ScoreDocument, SlurRole,
    TimeSignature,
};

use crate::fonts::{time_sig_digit_glyph, EngravingMetrics};
use crate::types::{
    BeatAnchorSp, ColorRole, DrawPrimitive, EngravedScore, EngravedSystem, HitTarget,
    MeasureFrameSp, MusicFontTheme, PathCmdSp, PointSp, RectSp,
};

const STAFF_HEIGHT_SP: f32 = 4.0;
const PART_VERTICAL_GAP_SP: f32 = 8.0;
const TOP_MARGIN_SP: f32 = 4.2;
const BOTTOM_MARGIN_SP: f32 = 4.2;
const LEFT_INDENT_SP: f32 = 1.6;
const RIGHT_MARGIN_SP: f32 = 1.4;

/// Runs the 5-stage pure-Rust SMuFL layout pipeline producing a resolution-independent `EngravedScore`.
pub fn engrave_score(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    viewport_width_sp: f32,
) -> EngravedScore {
    let metrics = EngravingMetrics::from_theme(font_theme);
    let usable_width = viewport_width_sp.max(36.0);
    let measure_count = doc.measure_count();

    if measure_count == 0 || doc.parts.is_empty() {
        return EngravedScore {
            title: doc.meta.title.clone(),
            composer: doc.meta.composer.clone(),
            font_theme,
            viewport_width_sp: usable_width,
            systems: Vec::new(),
            total_quarter_beats: 0.0,
        };
    }

    // Precompute global quarter-beat start offset for every measure.
    let mut measure_start_quarters = Vec::with_capacity(measure_count + 1);
    let mut running_quarters = 0.0f64;
    for m_idx in 0..measure_count {
        measure_start_quarters.push(running_quarters);
        let ts = doc.effective_time(0, m_idx);
        running_quarters += duration_to_quarters(ts.measure_duration());
    }
    measure_start_quarters.push(running_quarters);

    // Stage 1: Measure intrinsic spring-rod sizing.
    let sized_measures: Vec<MeasureSizing> = (0..measure_count)
        .map(|m_idx| size_measure(doc, m_idx))
        .collect();

    // Stage 2: Responsive system breaking.
    let system_ranges = break_into_systems(doc, &sized_measures, usable_width);

    // Stage 3 & 4: Geometry & DisplayList generation per system.
    let mut systems = Vec::with_capacity(system_ranges.len());
    for (sys_idx, range) in system_ranges.into_iter().enumerate() {
        let sys = build_system(
            doc,
            &metrics,
            &sized_measures,
            &measure_start_quarters,
            sys_idx,
            range,
            usable_width,
            measure_count,
        );
        systems.push(sys);
    }

    EngravedScore {
        title: doc.meta.title.clone(),
        composer: doc.meta.composer.clone(),
        font_theme,
        viewport_width_sp: usable_width,
        systems,
        total_quarter_beats: running_quarters,
    }
}

struct MeasureSizing {
    /// Unified sorted beat offsets (in whole-note fractions) present across all parts/voices.
    timepoints: Vec<MusicalDuration>,
    /// Minimum spring width between each timepoint and the next (or barline).
    slot_widths_sp: Vec<f32>,
    /// Total minimum content width (excluding system-start preamble).
    content_width_sp: f32,
    /// Mid-measure key/time/clef change width when not at system start.
    inline_attr_width_sp: f32,
}

fn spring_width_for_duration(dur: MusicalDuration) -> f32 {
    let whole_frac = (*dur.numer() as f32) / (*dur.denom() as f32);
    let log_term = (16.0 * whole_frac).max(1.0).log2();
    1.75 + 1.18 * log_term
}

fn size_measure(doc: &ScoreDocument, m_idx: usize) -> MeasureSizing {
    // Collect unified timepoint grid across all parts & voices.
    let mut slot_min_widths: BTreeMap<MusicalDuration, f32> = BTreeMap::new();
    let mut any_events = false;

    for (p_idx, part) in doc.parts.iter().enumerate() {
        let Some(measure) = part.measures.get(m_idx) else {
            continue;
        };
        let key = doc.effective_key(p_idx, m_idx);
        for voice in &measure.voices {
            let mut offset = Ratio::new(0, 1);
            let mut active_acc: HashMap<(DiatonicStep, i8), i8> = HashMap::new();
            for &ev_id in &voice.events {
                let Some(ev) = doc.events.get(ev_id) else {
                    continue;
                };
                any_events = true;
                let mut w = spring_width_for_duration(ev.duration);
                if ev.dots > 0 {
                    w += 0.65 * (ev.dots as f32);
                }
                // Check if any notehead in this event requires an explicit accidental rod.
                let needs_acc = ev.kind.pitches().into_iter().any(|pitch| {
                    let expected = active_acc
                        .get(&(pitch.step, pitch.octave))
                        .copied()
                        .unwrap_or_else(|| key.default_alter_for_step(pitch.step));
                    if pitch.alter != expected {
                        active_acc.insert((pitch.step, pitch.octave), pitch.alter);
                        true
                    } else {
                        false
                    }
                });
                if needs_acc {
                    w += 1.05;
                }
                let entry = slot_min_widths.entry(offset).or_insert(0.0);
                if w > *entry {
                    *entry = w;
                }
                offset += ev.duration;
            }
        }
    }

    if !any_events {
        slot_min_widths.insert(Ratio::new(0, 1), 6.0);
    }

    let timepoints: Vec<MusicalDuration> = slot_min_widths.keys().copied().collect();
    let slot_widths_sp: Vec<f32> = slot_min_widths.values().copied().collect();
    let repeat_pad_sp = doc.parts[0]
        .measures
        .get(m_idx)
        .map(|m| {
            let mut p = 0.0;
            if m.repeat.start {
                p += 1.25;
            }
            if m.repeat.end {
                p += 1.25;
            }
            p
        })
        .unwrap_or(0.0);
    let content_width_sp: f32 = slot_widths_sp.iter().sum::<f32>().max(6.5) + 1.6 + repeat_pad_sp;

    let inline_attr_width_sp = if m_idx > 0 {
        let attrs = doc.parts[0]
            .measures
            .get(m_idx)
            .and_then(|m| m.attributes_change)
            .unwrap_or_default();
        let mut extra = 0.0;
        if attrs.clef.is_some() {
            extra += 3.0;
        }
        if let Some(k) = attrs.key {
            extra += (k.fifths.unsigned_abs() as f32) * 0.95 + 0.8;
        }
        if attrs.time.is_some() {
            extra += 2.6;
        }
        extra
    } else {
        0.0
    };

    MeasureSizing {
        timepoints,
        slot_widths_sp,
        content_width_sp,
        inline_attr_width_sp,
    }
}

fn system_preamble_width_sp(doc: &ScoreDocument, first_m_idx: usize) -> f32 {
    let key = doc.effective_key(0, first_m_idx);
    let clef_w = 3.4;
    let key_w = if key.fifths == 0 {
        0.0
    } else {
        (key.fifths.unsigned_abs() as f32) * 0.95 + 0.9
    };
    let time_w = if first_m_idx == 0
        || doc.parts[0]
            .measures
            .get(first_m_idx)
            .and_then(|m| m.attributes_change)
            .and_then(|a| a.time)
            .is_some()
    {
        2.8
    } else {
        0.0
    };
    clef_w + key_w + time_w + 0.8
}

fn break_into_systems(
    doc: &ScoreDocument,
    sized: &[MeasureSizing],
    usable_width_sp: f32,
) -> Vec<std::ops::Range<usize>> {
    let avail = (usable_width_sp - LEFT_INDENT_SP - RIGHT_MARGIN_SP).max(20.0);
    let mut ranges = Vec::new();
    let mut start = 0usize;

    while start < sized.len() {
        let preamble = system_preamble_width_sp(doc, start);
        let mut used = preamble + sized[start].content_width_sp;
        let mut end = start + 1;
        while end < sized.len() {
            let next_w = sized[end].content_width_sp + sized[end].inline_attr_width_sp;
            if used + next_w > avail {
                break;
            }
            used += next_w;
            end += 1;
        }
        ranges.push(start..end);
        start = end;
    }
    ranges
}

fn staff_pos_to_y(staff_top_y: f32, staff_pos: i32) -> f32 {
    staff_top_y + (8 - staff_pos) as f32 * 0.5
}

#[allow(clippy::too_many_arguments)]
fn build_system(
    doc: &ScoreDocument,
    metrics: &EngravingMetrics,
    sized: &[MeasureSizing],
    measure_start_quarters: &[f64],
    system_idx: usize,
    measure_range: std::ops::Range<usize>,
    usable_width_sp: f32,
    total_measures: usize,
) -> EngravedSystem {
    let part_count = doc.parts.len();
    let staff_tops: Vec<f32> = (0..part_count)
        .map(|p| TOP_MARGIN_SP + (p as f32) * (STAFF_HEIGHT_SP + PART_VERTICAL_GAP_SP))
        .collect();
    let top_staff_y = staff_tops[0];
    let bottom_staff_y = *staff_tops.last().unwrap() + STAFF_HEIGHT_SP;
    let height_sp = bottom_staff_y + BOTTOM_MARGIN_SP;

    let mut primitives = Vec::new();
    let mut hit_regions = Vec::new();
    let mut measure_frames = Vec::new();
    let mut beat_anchors = Vec::new();

    let preamble_w = system_preamble_width_sp(doc, measure_range.start);
    let natural_measures_w: f32 = measure_range
        .clone()
        .map(|m_idx| {
            sized[m_idx].content_width_sp
                + if m_idx == measure_range.start {
                    0.0
                } else {
                    sized[m_idx].inline_attr_width_sp
                }
        })
        .sum();
    let target_inner_w = (usable_width_sp - LEFT_INDENT_SP - RIGHT_MARGIN_SP).max(20.0);
    let is_last_system = measure_range.end == total_measures;

    // Stretch springs cleanly to fill width; on the final short system, cap stretch so notes don't look overly sparse.
    let available_for_measures = (target_inner_w - preamble_w).max(10.0);
    let raw_stretch = if natural_measures_w > 0.0 {
        available_for_measures / natural_measures_w
    } else {
        1.0
    };
    let stretch = if is_last_system && raw_stretch > 1.38 {
        1.25
    } else {
        raw_stretch.max(0.75)
    };
    let actual_system_right = LEFT_INDENT_SP + preamble_w + natural_measures_w * stretch;

    // 1. Five-line staves for each part (pixel-snapped horizontal rects).
    for &staff_y in &staff_tops {
        for line in 0..5 {
            let y = staff_y + (line as f32) - metrics.staff_line_thickness * 0.5;
            primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(
                    LEFT_INDENT_SP,
                    y,
                    actual_system_right - LEFT_INDENT_SP,
                    metrics.staff_line_thickness,
                ),
                role: ColorRole::StaffLine,
                pixel_snap_y: true,
            });
        }
    }

    // Left system barline spanning all parts + brace/bracket for Grand Staff.
    primitives.push(DrawPrimitive::Rect {
        rect_sp: RectSp::new(
            LEFT_INDENT_SP,
            top_staff_y,
            metrics.barline_thickness,
            bottom_staff_y - top_staff_y,
        ),
        role: ColorRole::Ink,
        pixel_snap_y: false,
    });
    if part_count > 1 {
        primitives.push(build_grand_staff_brace(
            LEFT_INDENT_SP - 0.35,
            top_staff_y,
            bottom_staff_y,
        ));
    }

    // Measure number at start of system (for systems after the first, or measure > 1).
    if measure_range.start > 0 {
        primitives.push(DrawPrimitive::TextLabel {
            pos_sp: PointSp::new(LEFT_INDENT_SP, top_staff_y - 1.3),
            text: format!("{}", measure_range.start + 1),
            size_sp: 1.05,
            bold: false,
            italic: true,
            role: ColorRole::MeasureNumber,
        });
    }

    // 2. System preamble (clef, key signature, time signature) per part.
    for (p_idx, &staff_y) in staff_tops.iter().enumerate() {
        let mut cx = LEFT_INDENT_SP + 0.7;
        let clef = doc.effective_clef(p_idx, measure_range.start);
        draw_clef(&mut primitives, clef, cx, staff_y);
        hit_regions.push((
            RectSp::new(cx - 0.3, staff_y - 0.6, 2.6, STAFF_HEIGHT_SP + 1.2),
            HitTarget::Clef {
                part_idx: p_idx,
                clef,
            },
        ));
        cx += 2.7;

        let key = doc.effective_key(p_idx, measure_range.start);
        cx = draw_key_signature(&mut primitives, key, clef, cx, staff_y);

        let show_time = measure_range.start == 0
            || doc.parts[p_idx]
                .measures
                .get(measure_range.start)
                .and_then(|m| m.attributes_change)
                .and_then(|a| a.time)
                .is_some();
        if show_time {
            let ts = doc.effective_time(p_idx, measure_range.start);
            draw_time_signature(&mut primitives, ts, cx + 0.3, staff_y);
        }
    }

    // 3. Engrave each measure inside this system.
    let mut cursor_x = LEFT_INDENT_SP + preamble_w;
    // Track open tie/slur start coordinates across barlines within the same system:
    let mut open_tie_from: HashMap<(usize, usize), PointSp> = HashMap::new();
    let mut open_slur_from: HashMap<(usize, usize), (PointSp, bool)> = HashMap::new();

    for m_idx in measure_range.clone() {
        let sizing = &sized[m_idx];
        let attr_w = if m_idx == measure_range.start {
            0.0
        } else {
            sizing.inline_attr_width_sp
        };
        let measure_w = (sizing.content_width_sp + attr_w) * stretch;
        let measure_x_start = cursor_x;
        let measure_x_end = cursor_x + measure_w;

        // Compute exact X coordinates for each timepoint inside this measure.
        let rep = doc.parts[0]
            .measures
            .get(m_idx)
            .map(|m| m.repeat)
            .unwrap_or_default();
        let rep_left_pad = if rep.start { 1.25 } else { 0.0 };
        let content_start_x = measure_x_start + attr_w + rep_left_pad + 0.9 * stretch.min(1.1);
        let mut tp_x: HashMap<MusicalDuration, f32> = HashMap::new();
        let mut slot_x = content_start_x;
        for (tp, slot_w) in sizing.timepoints.iter().zip(&sizing.slot_widths_sp) {
            tp_x.insert(*tp, slot_x);
            slot_x += slot_w * stretch;
        }

        // Record beat anchors for playback cursor interpolation (measure start, each timepoint, measure end).
        let m_start_q = measure_start_quarters[m_idx];
        let m_end_q = measure_start_quarters[m_idx + 1];
        beat_anchors.push(BeatAnchorSp {
            global_quarter_beat: m_start_q,
            x_sp: content_start_x,
            top_y_sp: top_staff_y,
            bottom_y_sp: bottom_staff_y,
        });
        for tp in &sizing.timepoints {
            let q = m_start_q + duration_to_quarters(*tp);
            if q > m_start_q + 1e-6 && q < m_end_q - 1e-6 {
                if let Some(&x) = tp_x.get(tp) {
                    beat_anchors.push(BeatAnchorSp {
                        global_quarter_beat: q,
                        x_sp: x,
                        top_y_sp: top_staff_y,
                        bottom_y_sp: bottom_staff_y,
                    });
                }
            }
        }
        beat_anchors.push(BeatAnchorSp {
            global_quarter_beat: m_end_q,
            x_sp: measure_x_end,
            top_y_sp: top_staff_y,
            bottom_y_sp: bottom_staff_y,
        });

        // Engrave each part for this measure.
        for (p_idx, &staff_y) in staff_tops.iter().enumerate() {
            let Some(measure) = doc.parts[p_idx].measures.get(m_idx) else {
                continue;
            };
            let clef = doc.effective_clef(p_idx, m_idx);
            let key = doc.effective_key(p_idx, m_idx);
            let time = doc.effective_time(p_idx, m_idx);

            let frame_rect = RectSp::new(
                measure_x_start,
                staff_y - 2.4,
                measure_w,
                STAFF_HEIGHT_SP + 4.8,
            );
            measure_frames.push(MeasureFrameSp {
                part_idx: p_idx,
                measure_id: measure.id,
                measure_idx: m_idx,
                bounds_sp: frame_rect,
                staff_top_y_sp: staff_y,
                clef,
            });
            hit_regions.push((
                frame_rect,
                HitTarget::Measure {
                    part_idx: p_idx,
                    measure_id: measure.id,
                    measure_idx: m_idx,
                },
            ));

            // Draw chord symbols above top staff.
            for chord in &measure.chords {
                let cx = tp_x
                    .get(&chord.beat_offset)
                    .copied()
                    .unwrap_or(content_start_x);
                primitives.push(DrawPrimitive::TextLabel {
                    pos_sp: PointSp::new(cx, staff_y - 2.35),
                    text: chord.text.clone(),
                    size_sp: 1.45,
                    bold: true,
                    italic: false,
                    role: ColorRole::ChordSymbol,
                });
            }

            // Engrave voices.
            let voice_count = measure.voices.len();
            for (v_idx, voice) in measure.voices.iter().enumerate() {
                let mut offset = Ratio::new(0, 1);
                let mut active_acc: HashMap<(DiatonicStep, i8), i8> = HashMap::new();
                let mut placed_events: Vec<PlacedNoteInfo> = Vec::new();

                for (e_idx, &ev_id) in voice.events.iter().enumerate() {
                    let Some(ev) = doc.events.get(ev_id) else {
                        continue;
                    };
                    let x = tp_x.get(&offset).copied().unwrap_or(content_start_x);
                    let (base_denom, dots, tuplet_info) =
                        if let Some((d, dots)) = decompose_duration(ev.duration) {
                            (d, dots, None)
                        } else if let Some((d, actual, normal)) = decompose_tuplet(ev.duration) {
                            (d, 0, Some((actual, normal)))
                        } else {
                            (4, ev.dots, None)
                        };

                    // Dynamic marking below staff.
                    if let Some(dyn_mark) = ev.dynamic {
                        primitives.push(DrawPrimitive::TextLabel {
                            pos_sp: PointSp::new(x - 0.2, staff_y + STAFF_HEIGHT_SP + 2.1),
                            text: dyn_mark.as_str().to_owned(),
                            size_sp: 1.35,
                            bold: true,
                            italic: true,
                            role: ColorRole::Dynamic,
                        });
                    }

                    // Lyric syllable aligned under Voice 0.
                    if v_idx == 0 {
                        if let Some(lyr) = measure.lyrics.iter().find(|l| l.event_index == e_idx) {
                            let label = if lyr.hyphenated {
                                format!("{}-", lyr.text)
                            } else {
                                lyr.text.clone()
                            };
                            primitives.push(DrawPrimitive::TextLabel {
                                pos_sp: PointSp::new(x - 0.15, staff_y + STAFF_HEIGHT_SP + 3.45),
                                text: label,
                                size_sp: 1.25,
                                bold: false,
                                italic: false,
                                role: ColorRole::Lyric,
                            });
                        }
                    }

                    match &ev.kind {
                        EventKind::Rest => {
                            let (glyph, y_sp) = rest_glyph_and_y(base_denom, staff_y);
                            primitives.push(DrawPrimitive::SmuflGlyph {
                                pos_sp: PointSp::new(x, y_sp),
                                glyph,
                                codepoint: glyph.codepoint(),
                                scale: 1.0,
                                role: ColorRole::Ink,
                                event_id: Some(ev_id),
                            });
                            if dots > 0 {
                                for d in 0..dots {
                                    primitives.push(DrawPrimitive::SmuflGlyph {
                                        pos_sp: PointSp::new(
                                            x + 1.35 + (d as f32) * 0.55,
                                            staff_y + 1.5,
                                        ),
                                        glyph: Glyph::AugmentationDot,
                                        codepoint: Glyph::AugmentationDot.codepoint(),
                                        scale: 1.0,
                                        role: ColorRole::Ink,
                                        event_id: Some(ev_id),
                                    });
                                }
                            }
                            let hit_rect = RectSp::new(x - 0.4, staff_y + 0.5, 1.8, 3.0);
                            hit_regions.push((
                                hit_rect,
                                HitTarget::Note {
                                    part_idx: p_idx,
                                    measure_id: measure.id,
                                    measure_idx: m_idx,
                                    voice_idx: v_idx,
                                    event_idx: e_idx,
                                    event_id: ev_id,
                                    staff_top_y_sp: staff_y,
                                    clef,
                                },
                            ));
                        }
                        EventKind::Note(_) | EventKind::Chord(_) => {
                            let pitches = ev.kind.pitches();
                            let head_glyph = match base_denom {
                                1 => Glyph::NoteheadWhole,
                                2 => Glyph::NoteheadHalf,
                                _ => Glyph::NoteheadBlack,
                            };
                            let head_w = match base_denom {
                                1 => metrics.notehead_whole_width,
                                2 => metrics.notehead_half_width,
                                _ => metrics.notehead_black_width,
                            };

                            let mut min_pos = i32::MAX;
                            let mut max_pos = i32::MIN;
                            for pitch in &pitches {
                                let pos = pitch.staff_position(clef);
                                min_pos = min_pos.min(pos);
                                max_pos = max_pos.max(pos);
                                let y = staff_pos_to_y(staff_y, pos);

                                // Draw explicit accidental if needed.
                                let expected = active_acc
                                    .get(&(pitch.step, pitch.octave))
                                    .copied()
                                    .unwrap_or_else(|| key.default_alter_for_step(pitch.step));
                                if pitch.alter != expected {
                                    active_acc.insert((pitch.step, pitch.octave), pitch.alter);
                                    let acc_glyph = accidental_glyph(pitch.alter);
                                    primitives.push(DrawPrimitive::SmuflGlyph {
                                        pos_sp: PointSp::new(x - 1.05, y),
                                        glyph: acc_glyph,
                                        codepoint: acc_glyph.codepoint(),
                                        scale: 1.0,
                                        role: ColorRole::Ink,
                                        event_id: Some(ev_id),
                                    });
                                }

                                // Ledger lines when outside the 5-line staff.
                                draw_ledger_lines(
                                    &mut primitives,
                                    metrics,
                                    x,
                                    head_w,
                                    staff_y,
                                    pos,
                                );

                                // Notehead glyph.
                                primitives.push(DrawPrimitive::SmuflGlyph {
                                    pos_sp: PointSp::new(x, y),
                                    glyph: head_glyph,
                                    codepoint: head_glyph.codepoint(),
                                    scale: 1.0,
                                    role: ColorRole::Ink,
                                    event_id: Some(ev_id),
                                });

                                // Augmentation dots (shifted up half a space if note sits on a line).
                                if dots > 0 {
                                    let dot_y = if pos.rem_euclid(2) == 0 { y - 0.5 } else { y };
                                    for d in 0..dots {
                                        primitives.push(DrawPrimitive::SmuflGlyph {
                                            pos_sp: PointSp::new(
                                                x + head_w + 0.32 + (d as f32) * 0.52,
                                                dot_y,
                                            ),
                                            glyph: Glyph::AugmentationDot,
                                            codepoint: Glyph::AugmentationDot.codepoint(),
                                            scale: 1.0,
                                            role: ColorRole::Ink,
                                            event_id: Some(ev_id),
                                        });
                                    }
                                }
                            }

                            let avg_pos = (min_pos + max_pos) as f32 * 0.5;
                            let top_y = staff_pos_to_y(staff_y, max_pos);
                            let bot_y = staff_pos_to_y(staff_y, min_pos);
                            let stem_up = if voice_count > 1 {
                                v_idx == 0
                            } else {
                                avg_pos < 4.0
                            };

                            // Articulations above/below notehead.
                            draw_articulations(
                                &mut primitives,
                                ev.articulations,
                                x + head_w * 0.5,
                                top_y,
                                bot_y,
                                stem_up,
                            );

                            // Tie completion from previous note.
                            if let Some(prev_pt) = open_tie_from.remove(&(p_idx, v_idx)) {
                                let target_y = if stem_up { bot_y + 0.45 } else { top_y - 0.45 };
                                let arch = if stem_up { 0.72 } else { -0.72 };
                                primitives.push(build_tapered_arc(
                                    prev_pt,
                                    PointSp::new(x + 0.12, target_y),
                                    arch,
                                    Some(ev_id),
                                ));
                            }
                            if ev.tie_to_next {
                                let start_y = if stem_up { bot_y + 0.45 } else { top_y - 0.45 };
                                open_tie_from.insert(
                                    (p_idx, v_idx),
                                    PointSp::new(x + head_w - 0.08, start_y),
                                );
                            }

                            // Slur start/end handling.
                            if matches!(ev.slur, SlurRole::End | SlurRole::StartAndEnd) {
                                if let Some((slur_start, start_up)) =
                                    open_slur_from.remove(&(p_idx, v_idx))
                                {
                                    let end_y = if start_up { bot_y + 0.85 } else { top_y - 0.85 };
                                    let arch = if start_up { 1.15 } else { -1.15 };
                                    primitives.push(build_tapered_arc(
                                        slur_start,
                                        PointSp::new(x + head_w * 0.5, end_y),
                                        arch,
                                        Some(ev_id),
                                    ));
                                }
                            }
                            if matches!(ev.slur, SlurRole::Start | SlurRole::StartAndEnd) {
                                let start_y = if stem_up { bot_y + 0.85 } else { top_y - 0.85 };
                                open_slur_from.insert(
                                    (p_idx, v_idx),
                                    (PointSp::new(x + head_w * 0.5, start_y), stem_up),
                                );
                            }

                            // Register clickable note hitbox.
                            let hit_rect = RectSp::new(
                                x - 0.35,
                                top_y - 0.8,
                                head_w + 0.7,
                                (bot_y - top_y) + 1.6,
                            );
                            hit_regions.push((
                                hit_rect,
                                HitTarget::Note {
                                    part_idx: p_idx,
                                    measure_id: measure.id,
                                    measure_idx: m_idx,
                                    voice_idx: v_idx,
                                    event_idx: e_idx,
                                    event_id: ev_id,
                                    staff_top_y_sp: staff_y,
                                    clef,
                                },
                            ));

                            let beat_unit = time.beat_unit();
                            let beat_bucket = (offset / beat_unit).to_integer();
                            placed_events.push(PlacedNoteInfo {
                                event_id: ev_id,
                                x,
                                head_w,
                                top_y,
                                bot_y,
                                avg_pos,
                                base_denom,
                                beat_bucket,
                                stem_up,
                                tuplet: tuplet_info,
                            });
                        }
                    }

                    offset += ev.duration;
                }

                // Draw stems, flags, and beat-grouped beams for this voice.
                draw_stems_and_beams(
                    &mut primitives,
                    metrics,
                    &placed_events,
                    voice_count > 1,
                    v_idx,
                );
                draw_tuplet_markings(&mut primitives, &placed_events, staff_y);
            }
        }

        // Start repeat barline + dots if marked.
        if rep.start {
            primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(
                    measure_x_start,
                    top_staff_y,
                    metrics.thick_barline_thickness,
                    bottom_staff_y - top_staff_y,
                ),
                role: ColorRole::Ink,
                pixel_snap_y: false,
            });
            let thin_x =
                measure_x_start + metrics.thick_barline_thickness + metrics.barline_separation;
            primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(
                    thin_x,
                    top_staff_y,
                    metrics.barline_thickness,
                    bottom_staff_y - top_staff_y,
                ),
                role: ColorRole::Ink,
                pixel_snap_y: false,
            });
            for &sy in &staff_tops {
                let dot_x = thin_x + metrics.barline_thickness + 0.35;
                for dot_y in [sy + 1.5, sy + 2.5] {
                    primitives.push(DrawPrimitive::SmuflGlyph {
                        pos_sp: PointSp::new(dot_x, dot_y),
                        glyph: Glyph::RepeatDot,
                        codepoint: Glyph::RepeatDot.codepoint(),
                        scale: 1.0,
                        role: ColorRole::Ink,
                        event_id: None,
                    });
                }
            }
        }

        // Volta ending bracket (`1.`, `2.`) above top staff.
        if let Some(volta) = rep.volta {
            let vy = top_staff_y - 3.35;
            primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(measure_x_start, vy, 0.14, 1.15),
                role: ColorRole::Ink,
                pixel_snap_y: false,
            });
            primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(measure_x_start, vy, measure_w - 0.2, 0.14),
                role: ColorRole::Ink,
                pixel_snap_y: true,
            });
            primitives.push(DrawPrimitive::TextLabel {
                pos_sp: PointSp::new(measure_x_start + 0.45, vy + 1.1),
                text: format!("{volta}."),
                size_sp: 1.15,
                bold: true,
                italic: false,
                role: ColorRole::Ink,
            });
        }

        // Draw right barline for this measure (end-repeat, final double barline, or thin single barline).
        let is_final = m_idx + 1 == total_measures;
        if rep.end {
            let thin_x = measure_x_end
                - metrics.thick_barline_thickness
                - metrics.barline_separation
                - metrics.barline_thickness;
            for &sy in &staff_tops {
                let dot_x = thin_x - 0.65;
                for dot_y in [sy + 1.5, sy + 2.5] {
                    primitives.push(DrawPrimitive::SmuflGlyph {
                        pos_sp: PointSp::new(dot_x, dot_y),
                        glyph: Glyph::RepeatDot,
                        codepoint: Glyph::RepeatDot.codepoint(),
                        scale: 1.0,
                        role: ColorRole::Ink,
                        event_id: None,
                    });
                }
            }
            primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(
                    thin_x,
                    top_staff_y,
                    metrics.barline_thickness,
                    bottom_staff_y - top_staff_y,
                ),
                role: ColorRole::Ink,
                pixel_snap_y: false,
            });
            primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(
                    measure_x_end - metrics.thick_barline_thickness,
                    top_staff_y,
                    metrics.thick_barline_thickness,
                    bottom_staff_y - top_staff_y,
                ),
                role: ColorRole::Ink,
                pixel_snap_y: false,
            });
        } else if is_final {
            let thin_x = measure_x_end
                - metrics.thick_barline_thickness
                - metrics.barline_separation
                - metrics.barline_thickness;
            primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(
                    thin_x,
                    top_staff_y,
                    metrics.barline_thickness,
                    bottom_staff_y - top_staff_y,
                ),
                role: ColorRole::Ink,
                pixel_snap_y: false,
            });
            primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(
                    measure_x_end - metrics.thick_barline_thickness,
                    top_staff_y,
                    metrics.thick_barline_thickness,
                    bottom_staff_y - top_staff_y,
                ),
                role: ColorRole::Ink,
                pixel_snap_y: false,
            });
        } else {
            primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(
                    measure_x_end - metrics.barline_thickness * 0.5,
                    top_staff_y,
                    metrics.barline_thickness,
                    bottom_staff_y - top_staff_y,
                ),
                role: ColorRole::Ink,
                pixel_snap_y: false,
            });
        }

        cursor_x = measure_x_end;
    }

    // Complete any dangling tie at end of system with a clean half-tie stub.
    for (_, start_pt) in open_tie_from {
        let end_pt = PointSp::new((start_pt.x + 1.8).min(actual_system_right), start_pt.y);
        primitives.push(build_tapered_arc(start_pt, end_pt, 0.55, None));
    }

    EngravedSystem {
        system_idx,
        measure_range,
        width_sp: usable_width_sp,
        height_sp,
        primitives,
        hit_regions,
        measure_frames,
        beat_anchors,
    }
}

struct PlacedNoteInfo {
    event_id: EventId,
    x: f32,
    head_w: f32,
    top_y: f32,
    bot_y: f32,
    avg_pos: f32,
    base_denom: u32,
    beat_bucket: u32,
    stem_up: bool,
    tuplet: Option<(u8, u8)>,
}

fn tuplet_numeral_glyph(actual: u8) -> Glyph {
    match actual {
        2 => Glyph::Tuplet2,
        3 => Glyph::Tuplet3,
        4 => Glyph::Tuplet4,
        5 => Glyph::Tuplet5,
        6 => Glyph::Tuplet6,
        7 => Glyph::Tuplet7,
        8 => Glyph::Tuplet8,
        9 => Glyph::Tuplet9,
        _ => Glyph::Tuplet3,
    }
}

fn draw_tuplet_markings(
    primitives: &mut Vec<DrawPrimitive>,
    notes: &[PlacedNoteInfo],
    staff_top_y: f32,
) {
    let mut i = 0usize;
    while i < notes.len() {
        let Some((actual, normal)) = notes[i].tuplet else {
            i += 1;
            continue;
        };
        let target_len = actual as usize;
        let mut j = i + 1;
        while j < notes.len() && j - i < target_len && notes[j].tuplet == Some((actual, normal)) {
            j += 1;
        }
        let group = &notes[i..j];
        if group.len() >= 2 {
            let first = group.first().unwrap();
            let last = group.last().unwrap();
            let stem_up = group.iter().filter(|n| n.stem_up).count() * 2 >= group.len();
            let y_bracket = if stem_up {
                let min_top = group.iter().map(|n| n.top_y).fold(f32::MAX, f32::min);
                (min_top - 4.35).min(staff_top_y - 0.85)
            } else {
                let max_bot = group.iter().map(|n| n.bot_y).fold(f32::MIN, f32::max);
                (max_bot + 4.55).max(staff_top_y + STAFF_HEIGHT_SP + 1.2)
            };
            let x0 = first.x;
            let x1 = last.x + last.head_w;
            let mid_x = (x0 + x1) * 0.5;
            let tick_h = if stem_up { 0.45 } else { -0.45 };

            // Left bracket arm + tick
            primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(x0, y_bracket.min(y_bracket + tick_h), 0.12, tick_h.abs()),
                role: ColorRole::Ink,
                pixel_snap_y: false,
            });
            primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(x0, y_bracket, (mid_x - 0.7 - x0).max(0.2), 0.12),
                role: ColorRole::Ink,
                pixel_snap_y: true,
            });
            // Right bracket arm + tick
            primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(mid_x + 0.7, y_bracket, (x1 - (mid_x + 0.7)).max(0.2), 0.12),
                role: ColorRole::Ink,
                pixel_snap_y: true,
            });
            primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(
                    x1 - 0.12,
                    y_bracket.min(y_bracket + tick_h),
                    0.12,
                    tick_h.abs(),
                ),
                role: ColorRole::Ink,
                pixel_snap_y: false,
            });
            // SMuFL tuplet numeral
            let glyph = tuplet_numeral_glyph(actual);
            primitives.push(DrawPrimitive::SmuflGlyph {
                pos_sp: PointSp::new(mid_x - 0.35, y_bracket + 0.42),
                glyph,
                codepoint: glyph.codepoint(),
                scale: 0.92,
                role: ColorRole::Ink,
                event_id: None,
            });
        }
        i = j;
    }
}

fn draw_stems_and_beams(
    primitives: &mut Vec<DrawPrimitive>,
    metrics: &EngravingMetrics,
    notes: &[PlacedNoteInfo],
    multi_voice: bool,
    voice_idx: usize,
) {
    let mut i = 0usize;
    while i < notes.len() {
        let n = &notes[i];
        if n.base_denom == 1 {
            i += 1;
            continue; // Whole notes have no stem.
        }

        // Collect contiguous beamable notes (`base_denom >= 8`) within the same beat group.
        if n.base_denom >= 8 {
            let group_beat = n.beat_bucket;
            let mut j = i + 1;
            while j < notes.len() && notes[j].base_denom >= 8 && notes[j].beat_bucket == group_beat
            {
                j += 1;
            }
            if j - i >= 2 {
                draw_beamed_group(primitives, metrics, &notes[i..j], multi_voice, voice_idx);
                i = j;
                continue;
            }
        }

        // Single stemmed note (quarter, half, or isolated flagged eighth/sixteenth).
        let stem_up = n.stem_up;
        let (stem_x, stem_start_y, stem_end_y) = if stem_up {
            let sx = n.x + metrics.stem_up_se.0.min(n.head_w) - metrics.stem_thickness;
            let sy_bot = n.bot_y - metrics.stem_up_se.1;
            let sy_top = n.top_y - 3.5;
            (sx, sy_top, sy_bot)
        } else {
            let sx = n.x + metrics.stem_down_nw.0;
            let sy_top = n.top_y - metrics.stem_down_nw.1;
            let sy_bot = n.bot_y + 3.5;
            (sx, sy_top, sy_bot)
        };

        primitives.push(DrawPrimitive::Rect {
            rect_sp: RectSp::new(
                stem_x,
                stem_start_y,
                metrics.stem_thickness,
                (stem_end_y - stem_start_y).max(0.5),
            ),
            role: ColorRole::Ink,
            pixel_snap_y: false,
        });

        if n.base_denom >= 8 {
            let flag_glyph = match (n.base_denom, stem_up) {
                (8, true) => Glyph::Flag8thUp,
                (8, false) => Glyph::Flag8thDown,
                (_, true) => Glyph::Flag16thUp,
                (_, false) => Glyph::Flag16thDown,
            };
            let flag_y = if stem_up { stem_start_y } else { stem_end_y };
            primitives.push(DrawPrimitive::SmuflGlyph {
                pos_sp: PointSp::new(stem_x, flag_y),
                glyph: flag_glyph,
                codepoint: flag_glyph.codepoint(),
                scale: 1.0,
                role: ColorRole::Ink,
                event_id: Some(n.event_id),
            });
        }
        i += 1;
    }
}

fn draw_beamed_group(
    primitives: &mut Vec<DrawPrimitive>,
    metrics: &EngravingMetrics,
    group: &[PlacedNoteInfo],
    multi_voice: bool,
    voice_idx: usize,
) {
    let mean_pos: f32 = group.iter().map(|n| n.avg_pos).sum::<f32>() / (group.len() as f32);
    let stem_up = if multi_voice {
        voice_idx == 0
    } else {
        mean_pos < 4.0
    };

    let stem_xs: Vec<f32> = group
        .iter()
        .map(|n| {
            if stem_up {
                n.x + metrics.stem_up_se.0.min(n.head_w) - metrics.stem_thickness
            } else {
                n.x + metrics.stem_down_nw.0
            }
        })
        .collect();

    let first_x = *stem_xs.first().unwrap();
    let last_x = *stem_xs.last().unwrap();
    let span_x = (last_x - first_x).max(0.1);

    let first_ref_y = if stem_up {
        group.first().unwrap().top_y - 3.5
    } else {
        group.first().unwrap().bot_y + 3.5
    };
    let last_ref_y = if stem_up {
        group.last().unwrap().top_y - 3.5
    } else {
        group.last().unwrap().bot_y + 3.5
    };

    // Damped slope clamped to classical engraving aesthetics (<= 0.45 sp per sp).
    let raw_slope = (last_ref_y - first_ref_y) / span_x;
    let slope = raw_slope.clamp(-0.42, 0.42);
    let mid_y = (first_ref_y + last_ref_y) * 0.5;
    let mut y0 = mid_y - slope * span_x * 0.5;

    // Ensure every stem in the group keeps at least 2.4 sp clearance from its notehead.
    for (idx, n) in group.iter().enumerate() {
        let beam_y_at_x = y0 + slope * (stem_xs[idx] - first_x);
        if stem_up {
            let max_y = n.top_y - 2.6;
            if beam_y_at_x > max_y {
                y0 -= beam_y_at_x - max_y;
            }
        } else {
            let min_y = n.bot_y + 2.6;
            if beam_y_at_x < min_y {
                y0 += min_y - beam_y_at_x;
            }
        }
    }
    let y1 = y0 + slope * span_x;

    // Draw individual stems up/down to the beam line.
    for (idx, n) in group.iter().enumerate() {
        let sx = stem_xs[idx];
        let beam_y = y0 + slope * (sx - first_x);
        let (sy_top, sy_bot) = if stem_up {
            (beam_y, n.bot_y - metrics.stem_up_se.1)
        } else {
            (n.top_y - metrics.stem_down_nw.1, beam_y)
        };
        primitives.push(DrawPrimitive::Rect {
            rect_sp: RectSp::new(
                sx,
                sy_top,
                metrics.stem_thickness,
                (sy_bot - sy_top).max(0.5),
            ),
            role: ColorRole::Ink,
            pixel_snap_y: false,
        });
    }

    // Primary beam polygon (8th beam).
    let thick = metrics.beam_thickness;
    let dir = if stem_up { 1.0 } else { -1.0 };
    primitives.push(build_beam_quad(
        first_x,
        y0,
        last_x + metrics.stem_thickness,
        y1,
        thick * dir,
    ));

    // Secondary 16th beams where consecutive notes are >= 16th.
    let offset_2 = (thick + metrics.beam_spacing) * dir;
    let mut k = 0usize;
    while k < group.len() {
        if group[k].base_denom >= 16 {
            let mut m = k + 1;
            while m < group.len() && group[m].base_denom >= 16 {
                m += 1;
            }
            let x_a = stem_xs[k];
            let (x_b, y_a, y_b) = if m - k >= 2 {
                let xb = stem_xs[m - 1] + metrics.stem_thickness;
                (
                    xb,
                    y0 + slope * (x_a - first_x) + offset_2,
                    y0 + slope * (stem_xs[m - 1] - first_x) + offset_2,
                )
            } else {
                // Single 16th hook pointing inward toward neighbor.
                let hook_len = 0.9;
                let (xa, xb) = if k + 1 < group.len() {
                    (x_a, x_a + hook_len)
                } else {
                    (x_a - hook_len, x_a + metrics.stem_thickness)
                };
                let ya = y0 + slope * (xa - first_x) + offset_2;
                let yb = y0 + slope * (xb - first_x) + offset_2;
                primitives.push(build_beam_quad(xa, ya, xb, yb, thick * dir));
                k = m;
                continue;
            };
            primitives.push(build_beam_quad(x_a, y_a, x_b, y_b, thick * dir));
            k = m;
        } else {
            k += 1;
        }
    }
}

fn build_beam_quad(x0: f32, y0: f32, x1: f32, y1: f32, dy: f32) -> DrawPrimitive {
    DrawPrimitive::FilledPath {
        commands: vec![
            PathCmdSp::MoveTo(PointSp::new(x0, y0)),
            PathCmdSp::LineTo(PointSp::new(x1, y1)),
            PathCmdSp::LineTo(PointSp::new(x1, y1 + dy)),
            PathCmdSp::LineTo(PointSp::new(x0, y0 + dy)),
            PathCmdSp::Close,
        ],
        role: ColorRole::Ink,
        event_id: None,
    }
}

/// Builds a tapered cubic-Bézier ribbon for musical ties and slurs (thick at midpoint, pointed at tips).
fn build_tapered_arc(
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

fn build_grand_staff_brace(x: f32, top_y: f32, bot_y: f32) -> DrawPrimitive {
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

fn draw_clef(primitives: &mut Vec<DrawPrimitive>, clef: Clef, x: f32, staff_top_y: f32) {
    let (glyph, line_pos) = match clef {
        Clef::Treble => (Glyph::GClef, 2), // G4 line
        Clef::Bass => (Glyph::FClef, 6),   // F3 line
        Clef::Alto => (Glyph::CClef, 4),   // C4 middle line
    };
    primitives.push(DrawPrimitive::SmuflGlyph {
        pos_sp: PointSp::new(x, staff_pos_to_y(staff_top_y, line_pos)),
        glyph,
        codepoint: glyph.codepoint(),
        scale: 1.0,
        role: ColorRole::Ink,
        event_id: None,
    });
}

fn draw_key_signature(
    primitives: &mut Vec<DrawPrimitive>,
    key: KeySignature,
    clef: Clef,
    start_x: f32,
    staff_top_y: f32,
) -> f32 {
    if key.fifths == 0 {
        return start_x;
    }
    let (glyph, positions): (Glyph, [i32; 7]) = if key.fifths > 0 {
        match clef {
            Clef::Treble => (Glyph::AccidentalSharp, [8, 5, 9, 6, 3, 7, 4]),
            Clef::Bass => (Glyph::AccidentalSharp, [6, 3, 7, 4, 1, 5, 2]),
            Clef::Alto => (Glyph::AccidentalSharp, [7, 4, 8, 5, 2, 6, 3]),
        }
    } else {
        match clef {
            Clef::Treble => (Glyph::AccidentalFlat, [4, 7, 3, 6, 2, 5, 1]),
            Clef::Bass => (Glyph::AccidentalFlat, [2, 5, 1, 4, 0, 3, -1]),
            Clef::Alto => (Glyph::AccidentalFlat, [3, 6, 2, 5, 1, 4, 0]),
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

fn draw_time_signature(
    primitives: &mut Vec<DrawPrimitive>,
    ts: TimeSignature,
    x: f32,
    staff_top_y: f32,
) {
    let draw_number = |primitives: &mut Vec<DrawPrimitive>, val: u8, y: f32| {
        let s = val.to_string();
        for (idx, ch) in s.chars().enumerate() {
            let d = ch.to_digit(10).unwrap_or(4) as u8;
            let glyph = time_sig_digit_glyph(d);
            primitives.push(DrawPrimitive::SmuflGlyph {
                pos_sp: PointSp::new(x + (idx as f32) * 1.15, y),
                glyph,
                codepoint: glyph.codepoint(),
                scale: 1.0,
                role: ColorRole::Ink,
                event_id: None,
            });
        }
    };
    draw_number(primitives, ts.num, staff_top_y + 1.0);
    draw_number(primitives, ts.den, staff_top_y + 3.0);
}

fn draw_ledger_lines(
    primitives: &mut Vec<DrawPrimitive>,
    metrics: &EngravingMetrics,
    note_x: f32,
    head_w: f32,
    staff_top_y: f32,
    staff_pos: i32,
) {
    let ext = metrics.leger_line_extension;
    if staff_pos <= -2 {
        let mut p = -2;
        while p >= staff_pos {
            let y = staff_pos_to_y(staff_top_y, p) - metrics.leger_line_thickness * 0.5;
            primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(
                    note_x - ext,
                    y,
                    head_w + 2.0 * ext,
                    metrics.leger_line_thickness,
                ),
                role: ColorRole::StaffLine,
                pixel_snap_y: true,
            });
            p -= 2;
        }
    } else if staff_pos >= 10 {
        let mut p = 10;
        while p <= staff_pos {
            let y = staff_pos_to_y(staff_top_y, p) - metrics.leger_line_thickness * 0.5;
            primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(
                    note_x - ext,
                    y,
                    head_w + 2.0 * ext,
                    metrics.leger_line_thickness,
                ),
                role: ColorRole::StaffLine,
                pixel_snap_y: true,
            });
            p += 2;
        }
    }
}

fn draw_articulations(
    primitives: &mut Vec<DrawPrimitive>,
    arts: ArticulationSet,
    center_x: f32,
    top_y: f32,
    bot_y: f32,
    stem_up: bool,
) {
    if arts.is_empty() {
        return;
    }
    let y_base = if stem_up { bot_y + 0.9 } else { top_y - 0.9 };
    if arts.contains(ArticulationSet::STACCATO) {
        primitives.push(DrawPrimitive::SmuflGlyph {
            pos_sp: PointSp::new(center_x - 0.16, y_base),
            glyph: Glyph::AugmentationDot,
            codepoint: Glyph::AugmentationDot.codepoint(),
            scale: 0.9,
            role: ColorRole::Ink,
            event_id: None,
        });
    }
    if arts.contains(ArticulationSet::TENUTO) {
        primitives.push(DrawPrimitive::Rect {
            rect_sp: RectSp::new(center_x - 0.55, y_base - 0.08, 1.1, 0.16),
            role: ColorRole::Ink,
            pixel_snap_y: true,
        });
    }
    if arts.contains(ArticulationSet::ACCENT) {
        primitives.push(DrawPrimitive::FilledPath {
            commands: vec![
                PathCmdSp::MoveTo(PointSp::new(center_x - 0.55, y_base - 0.25)),
                PathCmdSp::LineTo(PointSp::new(center_x + 0.55, y_base)),
                PathCmdSp::LineTo(PointSp::new(center_x - 0.55, y_base + 0.25)),
                PathCmdSp::LineTo(PointSp::new(center_x - 0.55, y_base + 0.1)),
                PathCmdSp::LineTo(PointSp::new(center_x + 0.22, y_base)),
                PathCmdSp::LineTo(PointSp::new(center_x - 0.55, y_base - 0.1)),
                PathCmdSp::Close,
            ],
            role: ColorRole::Ink,
            event_id: None,
        });
    }
    if arts.contains(ArticulationSet::FERMATA) {
        primitives.push(DrawPrimitive::SmuflGlyph {
            pos_sp: PointSp::new(center_x - 0.7, top_y - 1.5),
            glyph: Glyph::FermataAbove,
            codepoint: Glyph::FermataAbove.codepoint(),
            scale: 1.0,
            role: ColorRole::Ink,
            event_id: None,
        });
    }
}

fn rest_glyph_and_y(base_denom: u32, staff_top_y: f32) -> (Glyph, f32) {
    match base_denom {
        1 => (Glyph::RestWhole, staff_top_y + 1.0),
        2 => (Glyph::RestHalf, staff_top_y + 2.0),
        4 => (Glyph::RestQuarter, staff_top_y + 2.0),
        8 => (Glyph::Rest8th, staff_top_y + 2.0),
        16 => (Glyph::Rest16th, staff_top_y + 2.0),
        _ => (Glyph::Rest32nd, staff_top_y + 2.0),
    }
}

fn accidental_glyph(alter: i8) -> Glyph {
    match alter {
        -2 => Glyph::AccidentalDoubleFlat,
        -1 => Glyph::AccidentalFlat,
        0 => Glyph::AccidentalNatural,
        1 => Glyph::AccidentalSharp,
        _ => Glyph::AccidentalDoubleSharp,
    }
}
