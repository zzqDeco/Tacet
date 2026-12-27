use std::collections::{BTreeMap, HashMap, HashSet};

use num_rational::Ratio;
use smufl::Glyph;
use tacet_ir::{
    decompose_duration, decompose_tuplet, duration_to_quarters, ArticulationSet, Clef,
    DiatonicStep, DynamicMark, EventId, EventKind, KeySignature, MusicalDuration, NavigationMark,
    OrnamentSet, Pitch, ScoreDocument, SlurRole, SpannerKind, TimeSignature,
};

use crate::fonts::{smufl_glyph_bbox, time_sig_digit_glyph, EngravingMetrics};
use crate::types::{
    BeatAnchorSp, ColorRole, DrawPrimitive, EngravedScore, EngravedSystem, HitTarget,
    MeasureFrameSp, MusicFontTheme, PathCmdSp, PointSp, RectSp,
};

const STAFF_HEIGHT_SP: f32 = 4.0;
const RIGHT_MARGIN_SP: f32 = 1.4;

/// Runs the 5-stage pure-Rust SMuFL layout pipeline producing a resolution-independent `EngravedScore`.
pub fn engrave_score(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    viewport_width_sp: f32,
) -> EngravedScore {
    engrave_score_with_mm_rests(doc, font_theme, viewport_width_sp, false)
}

/// Checks whether measure `m_idx` in a single-part score is a pure-rest bar eligible for
/// multi-measure rest collapsing (no attrs change, repeats, volta, nav, rehearsal, chords, lyrics, or spanners).
pub(crate) fn is_collapsible_rest_measure(doc: &ScoreDocument, m_idx: usize) -> bool {
    if doc.parts.len() != 1 {
        return false;
    }
    let Some(m) = doc.parts[0].measures.get(m_idx) else {
        return false;
    };
    if m.is_pickup
        || m.attributes_change.is_some()
        || !m.repeat.is_empty()
        || !m.navigation.is_empty()
        || m.rehearsal_mark.is_some()
        || !m.chords.is_empty()
        || !m.lyrics.is_empty()
    {
        return false;
    }
    if doc.spanners.iter().any(|sp| {
        let sm = doc.locate_measure(sp.start_measure).map(|(_, i)| i);
        let em = doc.locate_measure(sp.end_measure).map(|(_, i)| i);
        matches!((sm, em), (Some(s), Some(e)) if m_idx >= s && m_idx <= e)
    }) {
        return false;
    }
    if m.voices.len() != 1 || m.voices[0].events.is_empty() {
        return false;
    }
    m.voices[0].events.iter().all(|&eid| {
        doc.events
            .get(eid)
            .is_some_and(|e| matches!(e.kind, EventKind::Rest) && e.dynamic.is_none())
    })
}

/// Runs the staff layout pipeline with optional multi-measure rest collapsing for extracted parts.
pub fn engrave_score_with_mm_rests(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    viewport_width_sp: f32,
    collapse_multimeasure_rests: bool,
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
        .map(|m_idx| size_measure(doc, &metrics, m_idx))
        .collect();

    // Stage 2: Responsive system breaking.
    let system_ranges = break_into_systems(doc, &sized_measures, usable_width);

    // Stage 3 & 4: Two-pass collision-free geometry & DisplayList generation per system.
    let mut systems = Vec::with_capacity(system_ranges.len());
    for (sys_idx, range) in system_ranges.into_iter().enumerate() {
        let mut sys = build_system(
            doc,
            font_theme,
            &metrics,
            &sized_measures,
            &measure_start_quarters,
            sys_idx,
            range,
            usable_width,
            measure_count,
        );
        if collapse_multimeasure_rests && doc.parts.len() == 1 {
            collapse_mm_rests_in_system(doc, &mut sys);
        }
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

/// Persistent system-level cache enabling O(dirty_systems) incremental re-engraving on large scores.
#[derive(Debug, Clone, Default)]
pub struct IncrementalEngraveCache {
    font_theme: Option<MusicFontTheme>,
    quantized_width_sp: i32,
    collapse_mm_rests: bool,
    measure_count: usize,
    part_count: usize,
    sized_measures: Vec<MeasureSizing>,
    measure_start_quarters: Vec<f64>,
    system_ranges: Vec<std::ops::Range<usize>>,
    systems: Vec<EngravedSystem>,
}

/// Incrementally re-engraves only systems affected by `dirty_measures` when system breaking is stable;
/// falls back seamlessly to a full rebuild whenever structure, width, theme, or line breaks change.
pub fn engrave_score_incremental(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    viewport_width_sp: f32,
    collapse_multimeasure_rests: bool,
    dirty_measures: &HashSet<usize>,
    cache: &mut IncrementalEngraveCache,
) -> EngravedScore {
    let usable_width = viewport_width_sp.max(36.0);
    let q_width = (usable_width * 2.0).round() as i32;
    let measure_count = doc.measure_count();
    let part_count = doc.parts.len();

    let can_reuse = cache.font_theme == Some(font_theme)
        && cache.quantized_width_sp == q_width
        && cache.collapse_mm_rests == collapse_multimeasure_rests
        && cache.measure_count == measure_count
        && cache.part_count == part_count
        && cache.sized_measures.len() == measure_count
        && cache.systems.len() == cache.system_ranges.len()
        && measure_count > 0
        && part_count > 0;

    if can_reuse && dirty_measures.is_empty() {
        return EngravedScore {
            title: doc.meta.title.clone(),
            composer: doc.meta.composer.clone(),
            font_theme,
            viewport_width_sp: usable_width,
            systems: cache.systems.clone(),
            total_quarter_beats: *cache.measure_start_quarters.last().unwrap_or(&0.0),
        };
    }

    let metrics = EngravingMetrics::from_theme(font_theme);

    if can_reuse {
        for &m_idx in dirty_measures {
            if m_idx < measure_count {
                cache.sized_measures[m_idx] = size_measure(doc, &metrics, m_idx);
            }
        }
        let new_ranges = break_into_systems(doc, &cache.sized_measures, usable_width);
        if new_ranges == cache.system_ranges {
            for (sys_idx, range) in new_ranges.iter().enumerate() {
                let is_dirty = dirty_measures.iter().any(|m| range.contains(m));
                if is_dirty {
                    let mut sys = build_system(
                        doc,
                        font_theme,
                        &metrics,
                        &cache.sized_measures,
                        &cache.measure_start_quarters,
                        sys_idx,
                        range.clone(),
                        usable_width,
                        measure_count,
                    );
                    if collapse_multimeasure_rests && part_count == 1 {
                        collapse_mm_rests_in_system(doc, &mut sys);
                    }
                    cache.systems[sys_idx] = sys;
                }
            }
            return EngravedScore {
                title: doc.meta.title.clone(),
                composer: doc.meta.composer.clone(),
                font_theme,
                viewport_width_sp: usable_width,
                systems: cache.systems.clone(),
                total_quarter_beats: *cache.measure_start_quarters.last().unwrap_or(&0.0),
            };
        }
    }

    // Full rebuild path (populates cache cleanly for subsequent edits).
    let mut measure_start_quarters = Vec::with_capacity(measure_count + 1);
    let mut running_quarters = 0.0f64;
    for m_idx in 0..measure_count {
        measure_start_quarters.push(running_quarters);
        running_quarters += duration_to_quarters(doc.effective_time(0, m_idx).measure_duration());
    }
    measure_start_quarters.push(running_quarters);

    let sized_measures: Vec<MeasureSizing> = (0..measure_count)
        .map(|m_idx| size_measure(doc, &metrics, m_idx))
        .collect();
    let system_ranges = break_into_systems(doc, &sized_measures, usable_width);
    let mut systems = Vec::with_capacity(system_ranges.len());
    for (sys_idx, range) in system_ranges.iter().enumerate() {
        let mut sys = build_system(
            doc,
            font_theme,
            &metrics,
            &sized_measures,
            &measure_start_quarters,
            sys_idx,
            range.clone(),
            usable_width,
            measure_count,
        );
        if collapse_multimeasure_rests && part_count == 1 {
            collapse_mm_rests_in_system(doc, &mut sys);
        }
        systems.push(sys);
    }

    cache.font_theme = Some(font_theme);
    cache.quantized_width_sp = q_width;
    cache.collapse_mm_rests = collapse_multimeasure_rests;
    cache.measure_count = measure_count;
    cache.part_count = part_count;
    cache.sized_measures = sized_measures;
    cache.measure_start_quarters = measure_start_quarters;
    cache.system_ranges = system_ranges;
    cache.systems = systems.clone();

    EngravedScore {
        title: doc.meta.title.clone(),
        composer: doc.meta.composer.clone(),
        font_theme,
        viewport_width_sp: usable_width,
        systems,
        total_quarter_beats: running_quarters,
    }
}

/// Replaces consecutive pure-rest measure runs inside a system with a single H-bar multi-measure rest.
fn collapse_mm_rests_in_system(doc: &ScoreDocument, sys: &mut EngravedSystem) {
    let range = sys.measure_range.clone();
    let mut runs: Vec<(usize, usize)> = Vec::new();
    let mut m = range.start;
    while m < range.end {
        if is_collapsible_rest_measure(doc, m) {
            let start = m;
            while m < range.end && is_collapsible_rest_measure(doc, m) {
                m += 1;
            }
            if m - start >= 2 {
                runs.push((start, m));
            }
        } else {
            m += 1;
        }
    }
    if runs.is_empty() {
        return;
    }
    for (start_m, end_m) in runs {
        let Some(f_start) = sys.measure_frame(0, start_m) else {
            continue;
        };
        let Some(f_end) = sys.measure_frame(0, end_m - 1) else {
            continue;
        };
        let run_count = end_m - start_m;
        let x0 = f_start.bounds_sp.x;
        let x1 = f_end.bounds_sp.x + f_end.bounds_sp.w;
        let staff_top = f_start.staff_top_y_sp;
        let run_event_ids: std::collections::HashSet<EventId> = (start_m..end_m)
            .flat_map(|mi| doc.parts[0].measures[mi].voices[0].events.iter().copied())
            .collect();
        // Remove individual rest glyphs in this run so the H-bar stands cleanly.
        sys.primitives.retain(|p| match p {
            DrawPrimitive::SmuflGlyph {
                event_id: Some(eid),
                ..
            } => !run_event_ids.contains(eid),
            _ => true,
        });
        let bar_x0 = (x0 + 1.1).min(x1 - 1.5);
        let bar_x1 = (x1 - 1.1).max(bar_x0 + 1.5);
        let mid_y = staff_top + 2.0;
        sys.primitives.push(DrawPrimitive::Rect {
            rect_sp: RectSp::new(bar_x0, mid_y - 0.35, bar_x1 - bar_x0, 0.7),
            role: ColorRole::Ink,
            pixel_snap_y: false,
        });
        sys.primitives.push(DrawPrimitive::Rect {
            rect_sp: RectSp::new(bar_x0, mid_y - 1.0, 0.16, 2.0),
            role: ColorRole::Ink,
            pixel_snap_y: false,
        });
        sys.primitives.push(DrawPrimitive::Rect {
            rect_sp: RectSp::new(bar_x1 - 0.16, mid_y - 1.0, 0.16, 2.0),
            role: ColorRole::Ink,
            pixel_snap_y: false,
        });
        let count_str = run_count.to_string();
        let cw = estimate_text_width_sp(&count_str, 1.55);
        sys.primitives.push(DrawPrimitive::TextLabel {
            pos_sp: PointSp::new((bar_x0 + bar_x1 - cw) * 0.5, staff_top - 0.45),
            text: count_str,
            size_sp: 1.55,
            bold: true,
            italic: false,
            role: ColorRole::Ink,
        });
    }
}

#[derive(Debug, Clone)]
struct MeasureSizing {
    /// Unified sorted beat offsets (in whole-note fractions) present across all parts/voices.
    timepoints: Vec<MusicalDuration>,
    /// Minimum spring width between each timepoint and the next (or barline).
    slot_widths_sp: Vec<f32>,
    /// Left clearance needed before slot 0 (accidentals / left-displaced chord noteheads).
    first_slot_left_pad_sp: f32,
    /// Total minimum content width (excluding system-start preamble).
    content_width_sp: f32,
    /// Mid-measure key/time/clef change width when not at system start.
    inline_attr_width_sp: f32,
}

fn left_indent_for_parts(part_count: usize) -> f32 {
    if part_count > 1 {
        2.25
    } else {
        1.6
    }
}

fn spring_width_for_duration(dur: MusicalDuration) -> f32 {
    let whole_frac = (*dur.numer() as f32) / (*dur.denom() as f32);
    let log_term = (16.0 * whole_frac).max(1.0).log2();
    1.95 + 1.18 * log_term
}

pub(crate) fn estimate_text_width_sp(text: &str, size_sp: f32) -> f32 {
    let mut w = 0.0f32;
    for ch in text.chars() {
        let u = ch as u32;
        if u >= 0x2E80 {
            w += size_sp * 1.04;
        } else if ch.is_ascii_uppercase() || ch == 'm' || ch == 'w' || ch == 'M' || ch == 'W' {
            w += size_sp * 0.68;
        } else if ch == 'i' || ch == 'l' || ch == '1' || ch == '.' || ch == '-' || ch == ' ' {
            w += size_sp * 0.36;
        } else {
            w += size_sp * 0.56;
        }
    }
    w
}

/// Assigns non-overlapping accidental columns (right-to-left: col 0 closest to notehead)
/// for a sorted list of staff positions that need explicit accidentals.
fn assign_accidental_columns(staff_positions: &[i32]) -> Vec<usize> {
    let mut col_last_pos: Vec<Vec<i32>> = Vec::new();
    let mut cols = Vec::with_capacity(staff_positions.len());
    for &pos in staff_positions {
        let mut chosen = None;
        for (c_idx, occupied) in col_last_pos.iter_mut().enumerate() {
            if occupied.iter().all(|&p| (p - pos).abs() >= 6) {
                occupied.push(pos);
                chosen = Some(c_idx);
                break;
            }
        }
        if let Some(c) = chosen {
            cols.push(c);
        } else {
            col_last_pos.push(vec![pos]);
            cols.push(col_last_pos.len() - 1);
        }
    }
    cols
}

fn size_measure(doc: &ScoreDocument, metrics: &EngravingMetrics, m_idx: usize) -> MeasureSizing {
    let mut slot_min_widths: BTreeMap<MusicalDuration, f32> = BTreeMap::new();
    let mut slot_left_pads: BTreeMap<MusicalDuration, f32> = BTreeMap::new();
    let mut any_events = false;

    for (p_idx, part) in doc.parts.iter().enumerate() {
        let Some(measure) = part.measures.get(m_idx) else {
            continue;
        };
        let clef = doc.effective_clef(p_idx, m_idx);
        let key = doc.effective_key(p_idx, m_idx);
        let voice_count = measure.voices.len();

        for (v_idx, voice) in measure.voices.iter().enumerate() {
            let mut offset = Ratio::new(0, 1);
            let mut active_acc: HashMap<(DiatonicStep, i8), i8> = HashMap::new();
            for (e_idx, &ev_id) in voice.events.iter().enumerate() {
                let Some(ev) = doc.events.get(ev_id) else {
                    continue;
                };
                any_events = true;
                let mut w = spring_width_for_duration(ev.duration);
                let mut left_pad = 0.0f32;
                if ev.dots > 0 {
                    w += 0.68 * (ev.dots as f32);
                }
                if !ev.grace_notes.is_empty() {
                    left_pad += 0.95 * (ev.grace_notes.len() as f32) + 0.25;
                }
                if ev.ornaments.contains(OrnamentSet::ARPEGGIO) {
                    left_pad += 0.85;
                }

                let mut pitches = ev.kind.pitches();
                if !pitches.is_empty() {
                    pitches.sort_by_key(|p| p.staff_position(clef));
                    let min_pos = pitches.first().unwrap().staff_position(clef);
                    let max_pos = pitches.last().unwrap().staff_position(clef);
                    let avg_pos = (min_pos + max_pos) as f32 * 0.5;
                    let stem_up = if voice_count > 1 {
                        v_idx == 0
                    } else {
                        avg_pos < 4.0
                    };
                    let has_second = pitches.windows(2).any(|win| {
                        (win[1].staff_position(clef) - win[0].staff_position(clef)) == 1
                    });
                    if has_second {
                        if stem_up {
                            w += 1.05;
                        } else {
                            left_pad += 1.05;
                        }
                    }

                    let mut acc_positions = Vec::new();
                    for pitch in &pitches {
                        let expected = active_acc
                            .get(&(pitch.step, pitch.octave))
                            .copied()
                            .unwrap_or_else(|| key.default_alter_for_step(pitch.step));
                        if pitch.alter != expected {
                            active_acc.insert((pitch.step, pitch.octave), pitch.alter);
                            acc_positions.push(pitch.staff_position(clef));
                        }
                    }
                    if !acc_positions.is_empty() {
                        let cols = assign_accidental_columns(&acc_positions);
                        let num_cols = cols.into_iter().max().unwrap_or(0) + 1;
                        left_pad += (num_cols as f32) * metrics.accidental_col_width + 0.12;
                    }
                }

                // Reserve horizontal space for the widest attached lyric syllable across all verses on Voice 0.
                if v_idx == 0 {
                    for lyr in measure.lyrics.iter().filter(|l| l.event_index == e_idx) {
                        let label_w = estimate_text_width_sp(&lyr.text, 1.25)
                            + if lyr.hyphenated { 0.55 } else { 0.0 };
                        w = w.max(label_w + 0.65);
                    }
                }

                let entry = slot_min_widths.entry(offset).or_insert(0.0);
                if w > *entry {
                    *entry = w;
                }
                let pad_entry = slot_left_pads.entry(offset).or_insert(0.0);
                if left_pad > *pad_entry {
                    *pad_entry = left_pad;
                }
                offset += ev.duration;
            }
        }

        // Reserve horizontal space for chord symbols so consecutive chords on close beats never overlap.
        for chord in &measure.chords {
            let cw = estimate_text_width_sp(&chord.text, 1.4) + 0.75;
            if let Some(slot_w) = slot_min_widths.get_mut(&chord.beat_offset) {
                if cw > *slot_w {
                    *slot_w = cw;
                }
            }
        }
    }

    if !any_events {
        slot_min_widths.insert(Ratio::new(0, 1), 6.0);
    }

    let timepoints: Vec<MusicalDuration> = slot_min_widths.keys().copied().collect();
    let mut slot_widths_sp: Vec<f32> = slot_min_widths.values().copied().collect();

    // Propagate each slot's left overhang (accidentals / left-displaced chord heads) into the
    // preceding slot's width (or `first_slot_left_pad_sp` for slot 0) so glyphs never touch!
    let mut first_slot_left_pad_sp = 0.0f32;
    for (idx, tp) in timepoints.iter().enumerate() {
        let lp = slot_left_pads.get(tp).copied().unwrap_or(0.0);
        if idx == 0 {
            first_slot_left_pad_sp = lp;
        } else if lp > 0.0 {
            slot_widths_sp[idx - 1] += lp;
        }
    }

    let repeat_pad_sp = doc
        .parts
        .first()
        .and_then(|p| p.measures.get(m_idx))
        .map(|m| {
            let mut p = 0.0;
            if m.repeat.start {
                p += 1.55;
            }
            if m.repeat.end {
                p += 1.55;
            }
            p
        })
        .unwrap_or(0.0);
    let content_width_sp: f32 =
        slot_widths_sp.iter().sum::<f32>().max(6.5) + first_slot_left_pad_sp + 2.0 + repeat_pad_sp;

    let inline_attr_width_sp = if m_idx > 0 {
        let mut max_extra = 0.0f32;
        for part in &doc.parts {
            let attrs = part
                .measures
                .get(m_idx)
                .and_then(|m| m.attributes_change)
                .unwrap_or_default();
            let mut extra = 0.0f32;
            if attrs.clef.is_some() {
                extra += 2.7;
            }
            if let Some(k) = attrs.key {
                extra += (k.fifths.unsigned_abs() as f32) * 0.95 + 0.9;
            }
            if attrs.time.is_some() {
                extra += 2.7;
            }
            if extra > 0.0 {
                extra += 0.65;
            }
            if extra > max_extra {
                max_extra = extra;
            }
        }
        max_extra
    } else {
        0.0
    };

    MeasureSizing {
        timepoints,
        slot_widths_sp,
        first_slot_left_pad_sp,
        content_width_sp,
        inline_attr_width_sp,
    }
}

fn system_preamble_width_sp(doc: &ScoreDocument, first_m_idx: usize) -> f32 {
    let clef_w = 3.2;
    let max_fifths = (0..doc.parts.len())
        .map(|p| doc.effective_key(p, first_m_idx).fifths.unsigned_abs())
        .max()
        .unwrap_or(0);
    let key_w = if max_fifths == 0 {
        0.0
    } else {
        (max_fifths as f32) * 0.95 + 0.85
    };
    let show_time = first_m_idx == 0
        || (0..doc.parts.len()).any(|p| {
            doc.parts[p]
                .measures
                .get(first_m_idx)
                .and_then(|m| m.attributes_change)
                .and_then(|a| a.time)
                .is_some()
        });
    let time_w = if show_time { 2.9 } else { 0.0 };
    0.7 + clef_w + key_w + time_w + 1.15
}

fn break_into_systems(
    doc: &ScoreDocument,
    sized: &[MeasureSizing],
    usable_width_sp: f32,
) -> Vec<std::ops::Range<usize>> {
    let left_indent = left_indent_for_parts(doc.parts.len());
    let avail = (usable_width_sp - left_indent - RIGHT_MARGIN_SP).max(20.0);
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

fn primitive_y_extents(theme: MusicFontTheme, prim: &DrawPrimitive) -> (f32, f32) {
    match prim {
        DrawPrimitive::Rect { rect_sp, .. } => (rect_sp.y, rect_sp.y + rect_sp.h),
        DrawPrimitive::FilledPath { commands, .. } => {
            let mut min_y = f32::MAX;
            let mut max_y = f32::MIN;
            for cmd in commands {
                match *cmd {
                    PathCmdSp::MoveTo(p) | PathCmdSp::LineTo(p) => {
                        min_y = min_y.min(p.y);
                        max_y = max_y.max(p.y);
                    }
                    PathCmdSp::CubicTo { ctrl1, ctrl2, to } => {
                        for p in [ctrl1, ctrl2, to] {
                            min_y = min_y.min(p.y);
                            max_y = max_y.max(p.y);
                        }
                    }
                    PathCmdSp::Close => {}
                }
            }
            if min_y <= max_y {
                (min_y, max_y)
            } else {
                (0.0, 0.0)
            }
        }
        DrawPrimitive::SmuflGlyph {
            pos_sp,
            codepoint,
            scale,
            ..
        } => {
            if let Some(bb) = smufl_glyph_bbox(theme, *codepoint, *pos_sp, *scale) {
                return (bb.y, bb.y + bb.h);
            }
            (pos_sp.y - 0.6 * scale, pos_sp.y + 0.6 * scale)
        }
        DrawPrimitive::TextLabel {
            pos_sp, size_sp, ..
        } => (pos_sp.y - size_sp * 0.92, pos_sp.y + size_sp * 0.28),
    }
}

fn shift_primitive_y(prim: &mut DrawPrimitive, dy: f32) {
    match prim {
        DrawPrimitive::Rect { rect_sp, .. } => rect_sp.y += dy,
        DrawPrimitive::FilledPath { commands, .. } => {
            for cmd in commands {
                match cmd {
                    PathCmdSp::MoveTo(p) | PathCmdSp::LineTo(p) => p.y += dy,
                    PathCmdSp::CubicTo { ctrl1, ctrl2, to } => {
                        ctrl1.y += dy;
                        ctrl2.y += dy;
                        to.y += dy;
                    }
                    PathCmdSp::Close => {}
                }
            }
        }
        DrawPrimitive::SmuflGlyph { pos_sp, .. } => pos_sp.y += dy,
        DrawPrimitive::TextLabel { pos_sp, .. } => pos_sp.y += dy,
    }
}

fn shift_rect_y(r: RectSp, dy: f32) -> RectSp {
    RectSp::new(r.x, r.y + dy, r.w, r.h)
}

#[derive(Clone)]
struct PendingChordLabel {
    x_sp: f32,
    text: String,
    measure_idx: usize,
    chord_idx: usize,
}

#[derive(Clone)]
struct PendingDynamicLabel {
    x_sp: f32,
    mark: DynamicMark,
    measure_idx: usize,
    event_id: EventId,
}

#[derive(Clone)]
struct PendingLyricLabel {
    x_sp: f32,
    text: String,
    verse: u8,
    measure_idx: usize,
}

#[derive(Clone)]
struct PendingRehearsalMark {
    x_sp: f32,
    label: String,
}

#[derive(Clone)]
struct PendingNavMark {
    x_sp: f32,
    mark: NavigationMark,
}

#[derive(Clone, Copy)]
struct PendingSpannerSlice {
    kind: SpannerKind,
    x_start: f32,
    x_end: f32,
    show_start_label: bool,
    show_end_hook: bool,
}

#[derive(Clone)]
struct PendingVolta {
    x_start: f32,
    width: f32,
    volta: u8,
}

#[derive(Clone, Copy)]
struct PendingFermata {
    center_x: f32,
    event_min_y: f32,
}

#[derive(Clone, Copy)]
struct MeasureXLayout {
    m_idx: usize,
    x_start: f32,
    x_end: f32,
    measure_w: f32,
    attr_w: f32,
    content_start_x: f32,
    rep_start: bool,
    rep_end: bool,
    rep_volta: Option<u8>,
}

#[allow(clippy::too_many_arguments)]
fn build_system(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    metrics: &EngravingMetrics,
    sized: &[MeasureSizing],
    measure_start_quarters: &[f64],
    system_idx: usize,
    measure_range: std::ops::Range<usize>,
    usable_width_sp: f32,
    total_measures: usize,
) -> EngravedSystem {
    let part_count = doc.parts.len();
    let left_indent = left_indent_for_parts(part_count);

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
    let target_inner_w = (usable_width_sp - left_indent - RIGHT_MARGIN_SP).max(20.0);
    let is_last_system = measure_range.end == total_measures;
    let is_only_system = system_idx == 0 && is_last_system;

    let available_for_measures = (target_inner_w - preamble_w).max(10.0);
    let raw_stretch = if natural_measures_w > 0.0 {
        available_for_measures / natural_measures_w
    } else {
        1.0
    };
    let stretch = if is_only_system {
        // On single-system short scores (e.g. a 1–3 bar blank lead sheet), fill the staff gracefully.
        raw_stretch.clamp(0.85, 6.0)
    } else if is_last_system && raw_stretch > 1.38 {
        1.28
    } else {
        raw_stretch.max(0.75)
    };
    let actual_system_right = (left_indent + preamble_w + natural_measures_w * stretch)
        .min(usable_width_sp - RIGHT_MARGIN_SP);

    // Precompute horizontal layout and timepoint X map for every measure in this system.
    let mut measure_layouts: Vec<MeasureXLayout> = Vec::with_capacity(measure_range.len());
    let mut measure_tp_x: Vec<HashMap<MusicalDuration, f32>> =
        Vec::with_capacity(measure_range.len());
    let mut cursor_x = left_indent + preamble_w;

    for m_idx in measure_range.clone() {
        let sizing = &sized[m_idx];
        let attr_w = if m_idx == measure_range.start {
            0.0
        } else {
            sizing.inline_attr_width_sp
        };
        let measure_w = (sizing.content_width_sp + attr_w) * stretch;
        let x_start = cursor_x;
        let x_end = (cursor_x + measure_w).min(actual_system_right);
        let eff_w = (x_end - x_start).max(2.0);

        let rep = doc.parts[0]
            .measures
            .get(m_idx)
            .map(|m| m.repeat)
            .unwrap_or_default();
        let rep_left_pad = if rep.start { 1.55 } else { 0.0 };
        let content_start_x = x_start
            + attr_w
            + rep_left_pad
            + sizing.first_slot_left_pad_sp
            + 1.0 * stretch.min(1.1);
        let mut tp_x = HashMap::new();
        let mut slot_x = content_start_x;
        for (tp, slot_w) in sizing.timepoints.iter().zip(&sizing.slot_widths_sp) {
            tp_x.insert(*tp, slot_x);
            slot_x += slot_w * stretch;
        }

        measure_layouts.push(MeasureXLayout {
            m_idx,
            x_start,
            x_end,
            measure_w: eff_w,
            attr_w,
            content_start_x,
            rep_start: rep.start,
            rep_end: rep.end,
            rep_volta: rep.volta,
        });
        measure_tp_x.push(tp_x);
        cursor_x = x_end;
    }

    // PASS 1: Build every part's notation primitives in part-local Y (`staff_top = 0.0`),
    // tracking exact vertical bounds so chords, voltas, dynamics, and lyrics sit in clean lanes.
    let mut part_primitives: Vec<Vec<DrawPrimitive>> = vec![Vec::new(); part_count];
    let mut part_hits: Vec<Vec<(RectSp, HitTarget)>> = vec![Vec::new(); part_count];
    let mut part_frames: Vec<Vec<MeasureFrameSp>> = vec![Vec::new(); part_count];
    let mut part_chords: Vec<Vec<PendingChordLabel>> = vec![Vec::new(); part_count];
    let mut part_dynamics: Vec<Vec<PendingDynamicLabel>> = vec![Vec::new(); part_count];
    let mut part_lyrics: Vec<Vec<PendingLyricLabel>> = vec![Vec::new(); part_count];
    let mut part_navs: Vec<Vec<PendingNavMark>> = vec![Vec::new(); part_count];
    let mut part_rehearsals: Vec<PendingRehearsalMark> = Vec::new();
    let mut part_spanners: Vec<Vec<PendingSpannerSlice>> = vec![Vec::new(); part_count];
    let mut part_min_y: Vec<f32> = vec![-0.4; part_count];
    let mut part_max_y: Vec<f32> = vec![STAFF_HEIGHT_SP + 0.4; part_count];
    let mut clef_top_y_part0 = -1.2f32;
    let mut pending_voltas: Vec<PendingVolta> = Vec::new();

    for (p_idx, p_prims) in part_primitives.iter_mut().enumerate() {
        // System preamble (clef, key signature, time signature) in local Y = 0.0.
        let mut cx = left_indent + 0.7;
        let clef = doc.effective_clef(p_idx, measure_range.start);
        let clef_start_idx = p_prims.len();
        draw_clef(p_prims, clef, cx, 0.0, 1.0);
        if p_idx == 0 {
            for pr in &p_prims[clef_start_idx..] {
                let (ey0, _) = primitive_y_extents(font_theme, pr);
                clef_top_y_part0 = clef_top_y_part0.min(ey0);
            }
        }
        part_hits[p_idx].push((
            RectSp::new(cx - 0.3, -0.6, 2.6, STAFF_HEIGHT_SP + 1.2),
            HitTarget::Clef {
                part_idx: p_idx,
                clef,
            },
        ));
        cx += 2.75;

        let key = doc.effective_key(p_idx, measure_range.start);
        let key_start_x = cx;
        cx = draw_key_signature(p_prims, key, clef, cx, 0.0);
        if cx > key_start_x || key.fifths == 0 {
            let kw = (cx - key_start_x).max(1.2);
            part_hits[p_idx].push((
                RectSp::new(key_start_x - 0.15, -0.4, kw + 0.25, STAFF_HEIGHT_SP + 0.8),
                HitTarget::KeySignature {
                    part_idx: p_idx,
                    measure_idx: measure_range.start,
                },
            ));
        }

        let show_time = measure_range.start == 0
            || doc.parts[p_idx]
                .measures
                .get(measure_range.start)
                .and_then(|m| m.attributes_change)
                .and_then(|a| a.time)
                .is_some();
        if show_time {
            let ts = doc.effective_time(p_idx, measure_range.start);
            draw_time_signature(p_prims, ts, cx + 0.35, 0.0);
            part_hits[p_idx].push((
                RectSp::new(cx + 0.15, -0.4, 2.2, STAFF_HEIGHT_SP + 0.8),
                HitTarget::TimeSignature {
                    part_idx: p_idx,
                    measure_idx: measure_range.start,
                },
            ));
        }

        // Track open tie & slur endpoints per voice/pitch within this system (local Y).
        let mut open_ties: HashMap<(usize, u8), (PointSp, bool)> = HashMap::new();
        let mut open_slur_from: HashMap<usize, (PointSp, bool)> = HashMap::new();

        for (ml_idx, ml) in measure_layouts.iter().enumerate() {
            let m_idx = ml.m_idx;
            let tp_x = &measure_tp_x[ml_idx];
            let Some(measure) = doc.parts[p_idx].measures.get(m_idx) else {
                continue;
            };

            if p_idx == 0 {
                if let Some(volta) = ml.rep_volta {
                    pending_voltas.push(PendingVolta {
                        x_start: ml.x_start,
                        width: ml.measure_w,
                        volta,
                    });
                }
            }

            let clef = doc.effective_clef(p_idx, m_idx);
            let key = doc.effective_key(p_idx, m_idx);
            let time = doc.effective_time(p_idx, m_idx);

            // Inline mid-system Clef / Key / Time signature changes!
            if m_idx > measure_range.start {
                if let Some(attrs) = measure.attributes_change {
                    let mut ax = ml.x_start + 0.45;
                    if let Some(new_clef) = attrs.clef {
                        draw_clef(p_prims, new_clef, ax, 0.0, 0.80);
                        part_hits[p_idx].push((
                            RectSp::new(ax - 0.25, -0.5, 2.3, STAFF_HEIGHT_SP + 1.0),
                            HitTarget::Clef {
                                part_idx: p_idx,
                                clef: new_clef,
                            },
                        ));
                        ax += 2.45;
                    }
                    if let Some(new_key) = attrs.key {
                        ax = draw_key_signature(p_prims, new_key, clef, ax, 0.0);
                    }
                    if let Some(new_time) = attrs.time {
                        draw_time_signature(p_prims, new_time, ax + 0.2, 0.0);
                    }
                }
            }

            if ml.rep_start {
                part_hits[p_idx].push((
                    RectSp::new(ml.x_start - 0.35, -0.3, 1.35, STAFF_HEIGHT_SP + 0.6),
                    HitTarget::RepeatBarline {
                        part_idx: p_idx,
                        measure_idx: m_idx,
                    },
                ));
            }
            if ml.rep_end {
                part_hits[p_idx].push((
                    RectSp::new(ml.x_end - 1.0, -0.3, 1.35, STAFF_HEIGHT_SP + 0.6),
                    HitTarget::RepeatBarline {
                        part_idx: p_idx,
                        measure_idx: m_idx,
                    },
                ));
            }
            // Clean staff-focused measure frame so spotlight borders never cut through chords or lyrics.
            let frame_rect = RectSp::new(
                ml.x_start + 0.08,
                -0.95,
                (ml.measure_w - 0.16).max(1.0),
                STAFF_HEIGHT_SP + 1.9,
            );
            part_frames[p_idx].push(MeasureFrameSp {
                part_idx: p_idx,
                measure_id: measure.id,
                measure_idx: m_idx,
                bounds_sp: frame_rect,
                staff_top_y_sp: 0.0,
                clef,
            });
            part_hits[p_idx].push((
                frame_rect,
                HitTarget::Measure {
                    part_idx: p_idx,
                    measure_id: measure.id,
                    measure_idx: m_idx,
                },
            ));

            // Queue chord symbols for the dedicated above-staff chord lane.
            for (chord_idx, chord) in measure.chords.iter().enumerate() {
                let ch_x = tp_x
                    .get(&chord.beat_offset)
                    .copied()
                    .unwrap_or(ml.content_start_x);
                part_chords[p_idx].push(PendingChordLabel {
                    x_sp: ch_x,
                    text: chord.text.clone(),
                    measure_idx: m_idx,
                    chord_idx,
                });
            }

            // Queue navigation marks (Segno, Coda, Fine, D.C./D.S., To Coda) on Part 0.
            if p_idx == 0 && !measure.navigation.is_empty() {
                for &nav in &measure.navigation {
                    let nx = match nav {
                        NavigationMark::Fine
                        | NavigationMark::DcAlFine
                        | NavigationMark::DcAlCoda
                        | NavigationMark::DsAlFine
                        | NavigationMark::DsAlCoda
                        | NavigationMark::ToCoda => {
                            let est_w = estimate_text_width_sp(nav.display_label(), 1.06);
                            (ml.x_end - est_w - 0.5)
                                .min((usable_width_sp - est_w - 0.6).max(ml.x_start))
                                .max(ml.x_start + 0.3)
                        }
                        NavigationMark::Segno | NavigationMark::Coda => ml.x_start + 0.45,
                    };
                    part_navs[p_idx].push(PendingNavMark {
                        x_sp: nx,
                        mark: nav,
                    });
                }
            }

            // Queue rehearsal mark (e.g. boxed [A], [B]) on Part 0.
            if p_idx == 0 {
                if let Some(reh) = &measure.rehearsal_mark {
                    part_rehearsals.push(PendingRehearsalMark {
                        x_sp: ml.x_start + 0.35,
                        label: reh.clone(),
                    });
                }
            }

            let voice_count = measure.voices.len();
            let mut pending_fermatas: Vec<PendingFermata> = Vec::new();
            let mut v0_note_positions: HashMap<MusicalDuration, Vec<i32>> = HashMap::new();

            for (v_idx, voice) in measure.voices.iter().enumerate() {
                let mut offset = Ratio::new(0, 1);
                let mut active_acc: HashMap<(DiatonicStep, i8), i8> = HashMap::new();
                let mut placed_events: Vec<PlacedNoteInfo> = Vec::new();

                for (e_idx, &ev_id) in voice.events.iter().enumerate() {
                    let Some(ev) = doc.events.get(ev_id) else {
                        continue;
                    };
                    let x = tp_x.get(&offset).copied().unwrap_or(ml.content_start_x);
                    let (base_denom, dots, tuplet_info) =
                        if let Some((d, dots)) = decompose_duration(ev.duration) {
                            (d, dots, None)
                        } else if let Some((d, actual, normal)) = decompose_tuplet(ev.duration) {
                            (d, 0, Some((actual, normal)))
                        } else {
                            (4, ev.dots, None)
                        };

                    if let Some(dyn_mark) = ev.dynamic {
                        part_dynamics[p_idx].push(PendingDynamicLabel {
                            x_sp: (x - 0.15).max(ml.x_start + 0.35),
                            mark: dyn_mark,
                            measure_idx: m_idx,
                            event_id: ev_id,
                        });
                    }

                    if v_idx == 0 {
                        for lyr in measure.lyrics.iter().filter(|l| l.event_index == e_idx) {
                            let label = if lyr.hyphenated {
                                format!("{}-", lyr.text)
                            } else {
                                lyr.text.clone()
                            };
                            part_lyrics[p_idx].push(PendingLyricLabel {
                                x_sp: (x - 0.1).max(ml.x_start + 0.3),
                                text: label,
                                verse: lyr.verse.max(1),
                                measure_idx: m_idx,
                            });
                        }
                    }

                    match &ev.kind {
                        EventKind::Rest => {
                            let rest_y_offset = if voice_count > 1 {
                                if v_idx == 0 {
                                    -1.0
                                } else {
                                    1.0
                                }
                            } else {
                                0.0
                            };
                            let (glyph, y_sp) = rest_glyph_and_y(base_denom, rest_y_offset);
                            p_prims.push(DrawPrimitive::SmuflGlyph {
                                pos_sp: PointSp::new(x, y_sp),
                                glyph,
                                codepoint: glyph.codepoint(),
                                scale: 1.0,
                                role: ColorRole::Ink,
                                event_id: Some(ev_id),
                            });
                            if dots > 0 {
                                for d in 0..dots {
                                    p_prims.push(DrawPrimitive::SmuflGlyph {
                                        pos_sp: PointSp::new(
                                            x + 1.35 + (d as f32) * 0.55,
                                            1.5 + rest_y_offset,
                                        ),
                                        glyph: Glyph::AugmentationDot,
                                        codepoint: Glyph::AugmentationDot.codepoint(),
                                        scale: 1.0,
                                        role: ColorRole::Ink,
                                        event_id: Some(ev_id),
                                    });
                                }
                            }
                            let hit_rect = RectSp::new(x - 0.25, 0.6, 1.5, 2.8);
                            part_hits[p_idx].push((
                                hit_rect,
                                HitTarget::Note {
                                    part_idx: p_idx,
                                    measure_id: measure.id,
                                    measure_idx: m_idx,
                                    voice_idx: v_idx,
                                    event_idx: e_idx,
                                    event_id: ev_id,
                                    staff_top_y_sp: 0.0,
                                    clef,
                                },
                            ));
                        }
                        EventKind::Note(_) | EventKind::Chord(_) => {
                            let (ottava_vis_steps, _) =
                                doc.ottava_displacement_at(p_idx, m_idx, offset);
                            let vis_pos = |p: Pitch| p.staff_position(clef) + ottava_vis_steps;
                            let mut pitches: Vec<Pitch> = ev.kind.pitches();
                            pitches.sort_by_key(|p| vis_pos(*p));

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

                            let min_pos = vis_pos(*pitches.first().unwrap());
                            let max_pos = vis_pos(*pitches.last().unwrap());
                            let avg_pos = (min_pos + max_pos) as f32 * 0.5;
                            let top_y = staff_pos_to_y(0.0, max_pos);
                            let bot_y = staff_pos_to_y(0.0, min_pos);
                            let stem_up = if voice_count > 1 {
                                v_idx == 0
                            } else {
                                avg_pos < 4.0
                            };

                            // Adjacent 2nd-interval horizontal notehead displacement across the stem.
                            let mut displaced = vec![false; pitches.len()];
                            if pitches.len() >= 2 {
                                if stem_up {
                                    for k in 1..pitches.len() {
                                        if vis_pos(pitches[k]) - vis_pos(pitches[k - 1]) == 1
                                            && !displaced[k - 1]
                                        {
                                            displaced[k] = true;
                                        }
                                    }
                                } else {
                                    for k in (0..pitches.len() - 1).rev() {
                                        if vis_pos(pitches[k + 1]) - vis_pos(pitches[k]) == 1
                                            && !displaced[k + 1]
                                        {
                                            displaced[k] = true;
                                        }
                                    }
                                }
                            }

                            let mut head_xs = Vec::with_capacity(pitches.len());
                            let v_shift = if voice_count > 1 && v_idx > 0 {
                                let collides =
                                    v0_note_positions.get(&offset).is_some_and(|v0_ps| {
                                        pitches.iter().any(|p| {
                                            let vp = vis_pos(*p);
                                            v0_ps.iter().any(|&p0| (vp - p0).abs() <= 1)
                                        })
                                    });
                                if collides {
                                    head_w - metrics.stem_thickness
                                } else {
                                    0.0
                                }
                            } else {
                                0.0
                            };
                            if v_idx == 0 {
                                let entry = v0_note_positions.entry(offset).or_default();
                                for p in &pitches {
                                    entry.push(vis_pos(*p));
                                }
                            }
                            let mut min_head_x = x + v_shift;
                            let mut max_head_right = x + v_shift + head_w;
                            for (k, _) in pitches.iter().enumerate() {
                                let hx = x
                                    + v_shift
                                    + if displaced[k] {
                                        if stem_up {
                                            head_w - metrics.stem_thickness
                                        } else {
                                            -head_w + metrics.stem_thickness
                                        }
                                    } else {
                                        0.0
                                    };
                                min_head_x = min_head_x.min(hx);
                                max_head_right = max_head_right.max(hx + head_w);
                                head_xs.push(hx);
                            }

                            // Collect & stagger all explicit accidentals in this chord.
                            let mut needed_accs: Vec<(i32, i8)> = Vec::new();
                            for pitch in &pitches {
                                let pos = vis_pos(*pitch);
                                let expected = active_acc
                                    .get(&(pitch.step, pitch.octave))
                                    .copied()
                                    .unwrap_or_else(|| key.default_alter_for_step(pitch.step));
                                if pitch.alter != expected {
                                    active_acc.insert((pitch.step, pitch.octave), pitch.alter);
                                    needed_accs.push((pos, pitch.alter));
                                }
                            }
                            let mut leftmost_x = min_head_x;
                            if !needed_accs.is_empty() {
                                let acc_pos_list: Vec<i32> =
                                    needed_accs.iter().map(|(p, _)| *p).collect();
                                let cols = assign_accidental_columns(&acc_pos_list);
                                for ((pos, alter), col) in needed_accs.into_iter().zip(cols) {
                                    let acc_glyph = accidental_glyph(alter);
                                    let acc_x = min_head_x
                                        - metrics.accidental_col_width
                                        - (col as f32) * metrics.accidental_col_width;
                                    leftmost_x = leftmost_x.min(acc_x);
                                    p_prims.push(DrawPrimitive::SmuflGlyph {
                                        pos_sp: PointSp::new(acc_x, staff_pos_to_y(0.0, pos)),
                                        glyph: acc_glyph,
                                        codepoint: acc_glyph.codepoint(),
                                        scale: 1.0,
                                        role: ColorRole::Ink,
                                        event_id: Some(ev_id),
                                    });
                                }
                            }

                            // Draw vertical arpeggio wave beside chord if tagged.
                            if ev.ornaments.contains(OrnamentSet::ARPEGGIO) {
                                let arp_x = leftmost_x - 0.55;
                                leftmost_x = arp_x - 0.25;
                                let mut ay = bot_y;
                                while ay >= top_y - 0.25 {
                                    p_prims.push(DrawPrimitive::SmuflGlyph {
                                        pos_sp: PointSp::new(arp_x, ay),
                                        glyph: Glyph::WiggleArpeggiatoUp,
                                        codepoint: Glyph::WiggleArpeggiatoUp.codepoint(),
                                        scale: 0.9,
                                        role: ColorRole::Ink,
                                        event_id: Some(ev_id),
                                    });
                                    ay -= 1.0;
                                }
                            }

                            // Draw scaled grace notes preceding the principal notehead.
                            if !ev.grace_notes.is_empty() {
                                let g_count = ev.grace_notes.len();
                                let g_scale = 0.62f32;
                                let g_head_w = metrics.notehead_black_width * g_scale;
                                for (gi, gr) in ev.grace_notes.iter().enumerate() {
                                    let gx = leftmost_x - 0.85 * ((g_count - gi) as f32);
                                    let gy = staff_pos_to_y(0.0, vis_pos(gr.pitch));
                                    p_prims.push(DrawPrimitive::SmuflGlyph {
                                        pos_sp: PointSp::new(gx, gy),
                                        glyph: Glyph::NoteheadBlack,
                                        codepoint: Glyph::NoteheadBlack.codepoint(),
                                        scale: g_scale,
                                        role: ColorRole::Ink,
                                        event_id: Some(ev_id),
                                    });
                                    let stem_x = gx + g_head_w - 0.06;
                                    let stem_h = 2.05f32;
                                    p_prims.push(DrawPrimitive::Rect {
                                        rect_sp: RectSp::new(stem_x, gy - stem_h, 0.09, stem_h),
                                        role: ColorRole::Ink,
                                        pixel_snap_y: false,
                                    });
                                    p_prims.push(DrawPrimitive::SmuflGlyph {
                                        pos_sp: PointSp::new(stem_x, gy - stem_h),
                                        glyph: Glyph::Flag8thUp,
                                        codepoint: Glyph::Flag8thUp.codepoint(),
                                        scale: g_scale,
                                        role: ColorRole::Ink,
                                        event_id: Some(ev_id),
                                    });
                                    if gr.slashed {
                                        p_prims.push(DrawPrimitive::FilledPath {
                                            commands: vec![
                                                PathCmdSp::MoveTo(PointSp::new(
                                                    gx - 0.05,
                                                    gy - 0.8,
                                                )),
                                                PathCmdSp::LineTo(PointSp::new(
                                                    gx + 0.03,
                                                    gy - 0.92,
                                                )),
                                                PathCmdSp::LineTo(PointSp::new(
                                                    stem_x + 0.36,
                                                    gy - 1.72,
                                                )),
                                                PathCmdSp::LineTo(PointSp::new(
                                                    stem_x + 0.28,
                                                    gy - 1.6,
                                                )),
                                                PathCmdSp::Close,
                                            ],
                                            role: ColorRole::Ink,
                                            event_id: Some(ev_id),
                                        });
                                    }
                                }
                            }

                            // Draw above-staff ornament glyphs (trill / mordent / turn).
                            let orn_y = top_y.min(0.0) - 0.95;
                            if ev.ornaments.contains(OrnamentSet::TRILL) {
                                p_prims.push(DrawPrimitive::SmuflGlyph {
                                    pos_sp: PointSp::new(x + 0.05, orn_y),
                                    glyph: Glyph::OrnamentTrill,
                                    codepoint: Glyph::OrnamentTrill.codepoint(),
                                    scale: 0.92,
                                    role: ColorRole::Ink,
                                    event_id: Some(ev_id),
                                });
                            }
                            if ev.ornaments.contains(OrnamentSet::MORDENT) {
                                p_prims.push(DrawPrimitive::SmuflGlyph {
                                    pos_sp: PointSp::new(x - 0.1, orn_y),
                                    glyph: Glyph::OrnamentMordent,
                                    codepoint: Glyph::OrnamentMordent.codepoint(),
                                    scale: 0.92,
                                    role: ColorRole::Ink,
                                    event_id: Some(ev_id),
                                });
                            }
                            if ev.ornaments.contains(OrnamentSet::TURN) {
                                p_prims.push(DrawPrimitive::SmuflGlyph {
                                    pos_sp: PointSp::new(x - 0.1, orn_y),
                                    glyph: Glyph::OrnamentTurn,
                                    codepoint: Glyph::OrnamentTurn.codepoint(),
                                    scale: 0.92,
                                    role: ColorRole::Ink,
                                    event_id: Some(ev_id),
                                });
                            }

                            // Draw ledger lines once spanning `[min_head_x, max_head_right]`.
                            draw_ledger_lines(
                                p_prims,
                                metrics,
                                min_head_x,
                                max_head_right - min_head_x,
                                0.0,
                                min_pos,
                                max_pos,
                            );

                            // Draw noteheads & deduplicated augmentation dots.
                            let mut dot_ys_drawn: Vec<i32> = Vec::new();
                            for (k, pitch) in pitches.iter().enumerate() {
                                let pos = vis_pos(*pitch);
                                let y = staff_pos_to_y(0.0, pos);
                                let hx = head_xs[k];

                                p_prims.push(DrawPrimitive::SmuflGlyph {
                                    pos_sp: PointSp::new(hx, y),
                                    glyph: head_glyph,
                                    codepoint: head_glyph.codepoint(),
                                    scale: 1.0,
                                    role: ColorRole::Ink,
                                    event_id: Some(ev_id),
                                });

                                if dots > 0 {
                                    let dot_pos =
                                        if pos.rem_euclid(2) == 0 { pos + 1 } else { pos };
                                    if !dot_ys_drawn.contains(&dot_pos) {
                                        dot_ys_drawn.push(dot_pos);
                                        let dot_y = staff_pos_to_y(0.0, dot_pos);
                                        for d in 0..dots {
                                            p_prims.push(DrawPrimitive::SmuflGlyph {
                                                pos_sp: PointSp::new(
                                                    max_head_right + 0.34 + (d as f32) * 0.52,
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
                            }

                            // Articulations (excluding Fermata, which is placed after stems/beams so it clears both staff & stem tips!).
                            let non_fermata = ev.articulations - ArticulationSet::FERMATA;
                            draw_articulations(
                                p_prims,
                                non_fermata,
                                x + head_w * 0.5,
                                top_y,
                                bot_y,
                                stem_up,
                                voice_count > 1,
                                v_idx,
                            );

                            // Per-pitch tie handling (supports single notes & multi-note chords cleanly).
                            let pitch_count = pitches.len();
                            for (k, pitch) in pitches.iter().enumerate() {
                                let midi = pitch.to_midi();
                                let py = staff_pos_to_y(0.0, pitch.staff_position(clef));
                                let arch_down = if pitch_count > 1 {
                                    k < pitch_count / 2
                                } else {
                                    stem_up
                                };
                                if let Some((prev_pt, prev_down)) = open_ties.remove(&(v_idx, midi))
                                {
                                    let target_y = if prev_down { py + 0.45 } else { py - 0.45 };
                                    let arch = if prev_down { 0.78 } else { -0.78 };
                                    p_prims.push(build_tapered_arc(
                                        prev_pt,
                                        PointSp::new(min_head_x + 0.08, target_y),
                                        arch,
                                        Some(ev_id),
                                    ));
                                }
                                if ev.is_note_tied(k) {
                                    let start_y = if arch_down { py + 0.45 } else { py - 0.45 };
                                    open_ties.insert(
                                        (v_idx, midi),
                                        (PointSp::new(max_head_right - 0.06, start_y), arch_down),
                                    );
                                }
                            }

                            // Slur start/end handling.
                            if matches!(ev.slur, SlurRole::End | SlurRole::StartAndEnd) {
                                if let Some((slur_start, start_up)) = open_slur_from.remove(&v_idx)
                                {
                                    let end_y = if start_up { bot_y + 0.85 } else { top_y - 0.85 };
                                    let arch = if start_up { 1.1 } else { -1.1 };
                                    p_prims.push(build_tapered_arc(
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
                                    v_idx,
                                    (PointSp::new(x + head_w * 0.5, start_y), stem_up),
                                );
                            }

                            let hit_rect = RectSp::new(
                                min_head_x - 0.3,
                                top_y - 0.75,
                                (max_head_right - min_head_x) + 0.6,
                                (bot_y - top_y) + 1.5,
                            );
                            part_hits[p_idx].push((
                                hit_rect,
                                HitTarget::Note {
                                    part_idx: p_idx,
                                    measure_id: measure.id,
                                    measure_idx: m_idx,
                                    voice_idx: v_idx,
                                    event_idx: e_idx,
                                    event_id: ev_id,
                                    staff_top_y_sp: 0.0,
                                    clef,
                                },
                            ));

                            let beat_unit = time.beat_unit();
                            let beat_bucket = (offset / beat_unit).to_integer();
                            let tremolo_strokes = if ev.ornaments.contains(OrnamentSet::TREMOLO_3) {
                                3
                            } else if ev.ornaments.contains(OrnamentSet::TREMOLO_2) {
                                2
                            } else if ev.ornaments.contains(OrnamentSet::TREMOLO_1) {
                                1
                            } else {
                                0
                            };
                            let has_glissando = ev.ornaments.contains(OrnamentSet::GLISSANDO);
                            placed_events.push(PlacedNoteInfo {
                                event_id: ev_id,
                                x: x + v_shift,
                                head_w,
                                top_y,
                                bot_y,
                                avg_pos,
                                base_denom,
                                beat_bucket,
                                stem_up,
                                tuplet: tuplet_info,
                                has_fermata: ev.articulations.contains(ArticulationSet::FERMATA),
                                tremolo_strokes,
                                has_glissando,
                                stem_tip_y: if stem_up { top_y - 3.5 } else { bot_y + 3.5 },
                                is_beamed: false,
                            });
                        }
                    }

                    offset += ev.duration;
                }

                // Draw stems, flags, and beat-grouped beams (recording actual stem tips & beam flags).
                draw_stems_and_beams(p_prims, metrics, &mut placed_events, voice_count > 1, v_idx);
                draw_tuplet_markings(p_prims, &placed_events);

                // Draw tremolo slashes and glissando lines for ornamented notes.
                for (ni, n) in placed_events.iter().enumerate() {
                    if n.tremolo_strokes > 0 && n.base_denom >= 2 {
                        let trem_glyph = match n.tremolo_strokes {
                            1 => Glyph::Tremolo1,
                            2 => Glyph::Tremolo2,
                            _ => Glyph::Tremolo3,
                        };
                        let sx = if n.stem_up {
                            n.x + metrics.stem_up_se.0.min(n.head_w) - metrics.stem_thickness
                        } else {
                            n.x + metrics.stem_down_nw.0
                        };
                        let mid_stem_y = if n.stem_up {
                            n.top_y - 1.75
                        } else {
                            n.bot_y + 1.75
                        };
                        p_prims.push(DrawPrimitive::SmuflGlyph {
                            pos_sp: PointSp::new(sx, mid_stem_y),
                            glyph: trem_glyph,
                            codepoint: trem_glyph.codepoint(),
                            scale: 0.92,
                            role: ColorRole::Ink,
                            event_id: Some(n.event_id),
                        });
                    }
                    if n.has_glissando {
                        if let Some(next_n) = placed_events.get(ni + 1) {
                            let x0 = n.x + n.head_w + 0.25;
                            let y0 = (n.top_y + n.bot_y) * 0.5;
                            let x1 = (next_n.x - 0.35).max(x0 + 0.6);
                            let y1 = (next_n.top_y + next_n.bot_y) * 0.5;
                            let cmds = vec![
                                PathCmdSp::MoveTo(PointSp::new(x0, y0 - 0.08)),
                                PathCmdSp::LineTo(PointSp::new(x1, y1 - 0.08)),
                                PathCmdSp::LineTo(PointSp::new(x1, y1 + 0.08)),
                                PathCmdSp::LineTo(PointSp::new(x0, y0 + 0.08)),
                                PathCmdSp::Close,
                            ];
                            p_prims.push(DrawPrimitive::FilledPath {
                                commands: cmds,
                                role: ColorRole::Ink,
                                event_id: Some(n.event_id),
                            });
                        }
                    }
                }

                // Queue Fermatas with exact stem-tip clearance so they always float above staff + stems.
                for n in &placed_events {
                    if n.has_fermata {
                        let ev_min_y = if n.stem_up && n.base_denom > 1 {
                            n.stem_tip_y.min(n.top_y - 0.6)
                        } else {
                            n.top_y - 0.6
                        };
                        pending_fermatas.push(PendingFermata {
                            center_x: n.x + n.head_w * 0.5,
                            event_min_y: ev_min_y,
                        });
                    }
                }
            }

            // Draw Fermatas strictly above the top staff line and above all stems/noteheads.
            for f in pending_fermatas {
                let fermata_y = f.event_min_y.min(0.0) - 0.85;
                p_prims.push(DrawPrimitive::SmuflGlyph {
                    pos_sp: PointSp::new(f.center_x - 0.72, fermata_y),
                    glyph: Glyph::FermataAbove,
                    codepoint: Glyph::FermataAbove.codepoint(),
                    scale: 1.0,
                    role: ColorRole::Ink,
                    event_id: None,
                });
            }
        }

        // Complete any dangling tie at end of system with a clean half-tie stub.
        for (_, (start_pt, down)) in open_ties {
            let end_pt = PointSp::new((start_pt.x + 1.6).min(actual_system_right), start_pt.y);
            let arch = if down { 0.55 } else { -0.55 };
            p_prims.push(build_tapered_arc(start_pt, end_pt, arch, None));
        }

        // Project all spanners intersecting this system into horizontal slices (auto-splitting across system breaks!).
        for sp in doc.spanners.iter().filter(|s| s.part_idx == p_idx) {
            let (Some((_, sm)), Some((_, em))) = (
                doc.locate_measure(sp.start_measure),
                doc.locate_measure(sp.end_measure),
            ) else {
                continue;
            };
            if em < measure_range.start || sm >= measure_range.end {
                continue;
            }
            let x_for_anchor = |m_idx: usize, beat: MusicalDuration, fallback_end: bool| -> f32 {
                if let Some(pos) = measure_range.clone().position(|i| i == m_idx) {
                    let ml = &measure_layouts[pos];
                    measure_tp_x[pos]
                        .get(&beat)
                        .copied()
                        .unwrap_or(if fallback_end {
                            ml.x_end - 0.35
                        } else {
                            ml.content_start_x
                        })
                } else if fallback_end {
                    actual_system_right - 0.35
                } else {
                    measure_layouts
                        .first()
                        .map(|m| m.content_start_x)
                        .unwrap_or(left_indent + 2.0)
                }
            };
            let x_start = x_for_anchor(sm, sp.start_beat, false);
            let x_end = x_for_anchor(em, sp.end_beat, true).max(x_start + 1.8);
            part_spanners[p_idx].push(PendingSpannerSlice {
                kind: sp.kind,
                x_start,
                x_end,
                show_start_label: sm >= measure_range.start,
                show_end_hook: em < measure_range.end,
            });
        }

        // Measure exact ink vertical extents of this part BEFORE allocating lanes!
        for pr in p_prims.iter() {
            let (y0, y1) = primitive_y_extents(font_theme, pr);
            part_min_y[p_idx] = part_min_y[p_idx].min(y0);
            part_max_y[p_idx] = part_max_y[p_idx].max(y1);
        }

        // 1. BELOW-staff Dynamics lane, followed by Hairpin wedge sub-lane so `mf`/`ff` never collide with `<` / `>`.
        if !part_dynamics[p_idx].is_empty() {
            let dyn_baseline_y = part_max_y[p_idx].max(STAFF_HEIGHT_SP + 0.7) + 1.55;
            for d in &part_dynamics[p_idx] {
                let dw = estimate_text_width_sp(d.mark.as_str(), 1.32).max(1.2);
                part_hits[p_idx].push((
                    RectSp::new(d.x_sp - 0.2, dyn_baseline_y - 1.3, dw + 0.4, 1.7),
                    HitTarget::Dynamic {
                        part_idx: p_idx,
                        measure_idx: d.measure_idx,
                        event_id: d.event_id,
                    },
                ));
                p_prims.push(DrawPrimitive::TextLabel {
                    pos_sp: PointSp::new(d.x_sp, dyn_baseline_y),
                    text: d.mark.as_str().to_owned(),
                    size_sp: 1.32,
                    bold: true,
                    italic: true,
                    role: ColorRole::Dynamic,
                });
            }
            part_max_y[p_idx] = dyn_baseline_y + 0.55;
        }
        let hairpin_slices: Vec<_> = part_spanners[p_idx]
            .iter()
            .copied()
            .filter(|s| {
                matches!(
                    s.kind,
                    SpannerKind::HairpinCrescendo | SpannerKind::HairpinDiminuendo
                )
            })
            .collect();
        if !hairpin_slices.is_empty() {
            let hp_mid_y = part_max_y[p_idx].max(STAFF_HEIGHT_SP + 0.9) + 1.0;
            for sp in hairpin_slices {
                let half_h = 0.42f32;
                let (l_off, r_off) = if sp.kind == SpannerKind::HairpinCrescendo {
                    (0.0, half_h)
                } else {
                    (half_h, 0.0)
                };
                // Upper wedge stroke
                p_prims.push(DrawPrimitive::FilledPath {
                    commands: vec![
                        PathCmdSp::MoveTo(PointSp::new(sp.x_start, hp_mid_y - l_off)),
                        PathCmdSp::LineTo(PointSp::new(sp.x_end, hp_mid_y - r_off)),
                        PathCmdSp::LineTo(PointSp::new(sp.x_end, hp_mid_y - r_off + 0.11)),
                        PathCmdSp::LineTo(PointSp::new(sp.x_start, hp_mid_y - l_off + 0.11)),
                        PathCmdSp::Close,
                    ],
                    role: ColorRole::Dynamic,
                    event_id: None,
                });
                // Lower wedge stroke
                p_prims.push(DrawPrimitive::FilledPath {
                    commands: vec![
                        PathCmdSp::MoveTo(PointSp::new(sp.x_start, hp_mid_y + l_off - 0.11)),
                        PathCmdSp::LineTo(PointSp::new(sp.x_end, hp_mid_y + r_off - 0.11)),
                        PathCmdSp::LineTo(PointSp::new(sp.x_end, hp_mid_y + r_off)),
                        PathCmdSp::LineTo(PointSp::new(sp.x_start, hp_mid_y + l_off)),
                        PathCmdSp::Close,
                    ],
                    role: ColorRole::Dynamic,
                    event_id: None,
                });
            }
            part_max_y[p_idx] = hp_mid_y + 0.6;
        }

        // 2. BELOW-staff Multi-Verse Stacked Lyrics lane (`Verse 1..=N`).
        if !part_lyrics[p_idx].is_empty() {
            let mut verses: Vec<u8> = part_lyrics[p_idx].iter().map(|l| l.verse).collect();
            verses.sort_unstable();
            verses.dedup();
            for v in verses {
                let lyr_baseline_y = part_max_y[p_idx].max(STAFF_HEIGHT_SP + 0.9) + 1.65;
                for l in part_lyrics[p_idx].iter().filter(|l| l.verse == v) {
                    let lw = estimate_text_width_sp(&l.text, 1.25).max(1.2);
                    part_hits[p_idx].push((
                        RectSp::new(l.x_sp - 0.15, lyr_baseline_y - 1.25, lw + 0.3, 1.6),
                        HitTarget::Lyric {
                            part_idx: p_idx,
                            measure_idx: l.measure_idx,
                            verse: v,
                        },
                    ));
                    p_prims.push(DrawPrimitive::TextLabel {
                        pos_sp: PointSp::new(l.x_sp, lyr_baseline_y),
                        text: l.text.clone(),
                        size_sp: 1.25,
                        bold: false,
                        italic: false,
                        role: ColorRole::Lyric,
                    });
                }
                part_max_y[p_idx] = lyr_baseline_y + 0.55;
            }
        }

        // 3. BELOW-staff Pedal lane (`Ped.` ... `*` bracket).
        let pedal_slices: Vec<_> = part_spanners[p_idx]
            .iter()
            .copied()
            .filter(|s| s.kind == SpannerKind::Pedal)
            .collect();
        if !pedal_slices.is_empty() {
            let ped_y = part_max_y[p_idx].max(STAFF_HEIGHT_SP + 1.0) + 1.45;
            for sp in pedal_slices {
                let line_start = if sp.show_start_label {
                    p_prims.push(DrawPrimitive::TextLabel {
                        pos_sp: PointSp::new(sp.x_start, ped_y),
                        text: "Ped.".to_owned(),
                        size_sp: 1.15,
                        bold: true,
                        italic: true,
                        role: ColorRole::Ink,
                    });
                    sp.x_start + 2.4
                } else {
                    sp.x_start
                };
                let line_end = (sp.x_end - 0.15).max(line_start + 0.8);
                p_prims.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(line_start, ped_y - 0.15, line_end - line_start, 0.1),
                    role: ColorRole::Ink,
                    pixel_snap_y: true,
                });
                if sp.show_end_hook {
                    p_prims.push(DrawPrimitive::Rect {
                        rect_sp: RectSp::new(line_end - 0.1, ped_y - 0.65, 0.1, 0.6),
                        role: ColorRole::Ink,
                        pixel_snap_y: false,
                    });
                }
            }
            part_max_y[p_idx] = ped_y + 0.55;
        }

        // 4. ABOVE-staff Ottava lane (`8va` / `8vb` dashed line).
        let ottava_slices: Vec<_> = part_spanners[p_idx]
            .iter()
            .copied()
            .filter(|s| matches!(s.kind, SpannerKind::OttavaUp | SpannerKind::OttavaDown))
            .collect();
        if !ottava_slices.is_empty() {
            let ott_y = part_min_y[p_idx].min(-0.9) - 1.15;
            for sp in ottava_slices {
                let mut dash_x = sp.x_start;
                if sp.show_start_label {
                    let lbl = if sp.kind == SpannerKind::OttavaUp {
                        "8va"
                    } else {
                        "8vb"
                    };
                    p_prims.push(DrawPrimitive::TextLabel {
                        pos_sp: PointSp::new(sp.x_start, ott_y + 0.35),
                        text: lbl.to_owned(),
                        size_sp: 1.08,
                        bold: true,
                        italic: true,
                        role: ColorRole::Ink,
                    });
                    dash_x += 2.25;
                }
                while dash_x + 0.35 < sp.x_end {
                    let dw = (0.48f32).min(sp.x_end - dash_x);
                    p_prims.push(DrawPrimitive::Rect {
                        rect_sp: RectSp::new(dash_x, ott_y, dw, 0.1),
                        role: ColorRole::Ink,
                        pixel_snap_y: true,
                    });
                    dash_x += 0.85;
                }
                if sp.show_end_hook {
                    p_prims.push(DrawPrimitive::Rect {
                        rect_sp: RectSp::new(sp.x_end - 0.1, ott_y, 0.1, 0.6),
                        role: ColorRole::Ink,
                        pixel_snap_y: false,
                    });
                }
            }
            part_min_y[p_idx] = ott_y - 0.9;
        }

        // 5. ABOVE-staff Chord Symbol lane!
        if !part_chords[p_idx].is_empty() {
            let chord_baseline_y = part_min_y[p_idx].min(-0.85) - 0.85;
            for ch in &part_chords[p_idx] {
                let cw = estimate_text_width_sp(&ch.text, 1.4).max(1.6);
                part_hits[p_idx].push((
                    RectSp::new(ch.x_sp - 0.15, chord_baseline_y - 1.4, cw + 0.3, 1.7),
                    HitTarget::ChordSymbol {
                        part_idx: p_idx,
                        measure_idx: ch.measure_idx,
                        chord_idx: ch.chord_idx,
                    },
                ));
                p_prims.push(DrawPrimitive::TextLabel {
                    pos_sp: PointSp::new(ch.x_sp, chord_baseline_y),
                    text: ch.text.clone(),
                    size_sp: 1.4,
                    bold: true,
                    italic: false,
                    role: ColorRole::ChordSymbol,
                });
            }
            part_min_y[p_idx] = chord_baseline_y - 1.55;
        }

        // 6. System-level Volta endings (`1.`, `2.`) placed strictly ABOVE Part 0's chord lane!
        if p_idx == 0 && !pending_voltas.is_empty() {
            let volta_top_y = part_min_y[0].min(-1.5) - 1.7;
            for v in &pending_voltas {
                p_prims.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(v.x_start, volta_top_y, 0.14, 1.15),
                    role: ColorRole::Ink,
                    pixel_snap_y: false,
                });
                p_prims.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(v.x_start, volta_top_y, (v.width - 0.2).max(1.0), 0.14),
                    role: ColorRole::Ink,
                    pixel_snap_y: true,
                });
                p_prims.push(DrawPrimitive::TextLabel {
                    pos_sp: PointSp::new(v.x_start + 0.42, volta_top_y + 1.12),
                    text: format!("{}.", v.volta),
                    size_sp: 1.05,
                    bold: true,
                    italic: false,
                    role: ColorRole::Ink,
                });
            }
            part_min_y[0] = volta_top_y - 0.35;
        }

        // 7. ABOVE-staff Navigation lane (Segno, Coda, Fine, D.C./D.S. al Fine/Coda, To Coda).
        if p_idx == 0 && !part_navs[0].is_empty() {
            let nav_y = part_min_y[0].min(-1.5) - 1.1;
            let mut nav_top = nav_y - 1.25;
            for nv in &part_navs[0] {
                let start_idx = p_prims.len();
                match nv.mark {
                    NavigationMark::Segno => {
                        p_prims.push(DrawPrimitive::SmuflGlyph {
                            pos_sp: PointSp::new(nv.x_sp, nav_y + 0.25),
                            glyph: Glyph::Segno,
                            codepoint: Glyph::Segno.codepoint(),
                            scale: 0.9,
                            role: ColorRole::Ink,
                            event_id: None,
                        });
                    }
                    NavigationMark::Coda => {
                        p_prims.push(DrawPrimitive::SmuflGlyph {
                            pos_sp: PointSp::new(nv.x_sp, nav_y + 0.25),
                            glyph: Glyph::Coda,
                            codepoint: Glyph::Coda.codepoint(),
                            scale: 0.9,
                            role: ColorRole::Ink,
                            event_id: None,
                        });
                    }
                    other => {
                        p_prims.push(DrawPrimitive::TextLabel {
                            pos_sp: PointSp::new(nv.x_sp, nav_y + 0.45),
                            text: other.display_label().to_owned(),
                            size_sp: 1.06,
                            bold: true,
                            italic: true,
                            role: ColorRole::Ink,
                        });
                    }
                }
                for pr in &p_prims[start_idx..] {
                    let (y0, _) = primitive_y_extents(font_theme, pr);
                    nav_top = nav_top.min(y0 - 0.35);
                }
            }
            part_min_y[0] = nav_top;
        }

        // 8. Boxed Rehearsal Marks lane (`[A]`, `[B]`, ...) strictly above navigation/volta.
        if p_idx == 0 && !part_rehearsals.is_empty() {
            let box_h = 1.65;
            let box_top = part_min_y[0].min(-1.5) - 2.1;
            for reh in &part_rehearsals {
                let text_w = estimate_text_width_sp(&reh.label, 1.15);
                let box_w = (text_w + 0.9).max(1.65);
                let bx = reh.x_sp;
                let border = 0.13;
                p_prims.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(bx, box_top, box_w, border),
                    role: ColorRole::Ink,
                    pixel_snap_y: true,
                });
                p_prims.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(bx, box_top + box_h - border, box_w, border),
                    role: ColorRole::Ink,
                    pixel_snap_y: true,
                });
                p_prims.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(bx, box_top, border, box_h),
                    role: ColorRole::Ink,
                    pixel_snap_y: false,
                });
                p_prims.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(bx + box_w - border, box_top, border, box_h),
                    role: ColorRole::Ink,
                    pixel_snap_y: false,
                });
                p_prims.push(DrawPrimitive::TextLabel {
                    pos_sp: PointSp::new(bx + (box_w - text_w) * 0.5, box_top + 1.25),
                    text: reh.label.clone(),
                    size_sp: 1.15,
                    bold: true,
                    italic: false,
                    role: ColorRole::Ink,
                });
            }
            part_min_y[0] = box_top - 0.35;
        }

        // Measure number above the Clef on systems after System 0 (skipping pickup bar number 0!).
        let first_m_num = doc
            .parts
            .first()
            .and_then(|p| p.measures.get(measure_range.start))
            .map(|m| if m.is_pickup { 0 } else { m.number })
            .unwrap_or(0);
        if p_idx == 0 && measure_range.start > 0 && first_m_num > 0 {
            let mnum_y = clef_top_y_part0.min(-1.35) - 0.55;
            p_prims.push(DrawPrimitive::TextLabel {
                pos_sp: PointSp::new(left_indent, mnum_y),
                text: format!("{first_m_num}"),
                size_sp: 1.02,
                bold: false,
                italic: true,
                role: ColorRole::MeasureNumber,
            });
            part_min_y[0] = part_min_y[0].min(mnum_y - 1.05);
        }
    }

    // PASS 2: Compute exact global `staff_tops` and `height_sp` so nothing clips or overlaps across parts!
    let mut staff_tops = vec![0.0f32; part_count];
    staff_tops[0] = (-part_min_y[0] + 0.85).max(3.8);
    for p in 1..part_count {
        staff_tops[p] = staff_tops[p - 1] + part_max_y[p - 1] + (-part_min_y[p]) + 1.75;
    }
    let top_staff_y = staff_tops[0];
    let bottom_staff_y = staff_tops[part_count - 1] + STAFF_HEIGHT_SP;
    let height_sp = staff_tops[part_count - 1] + part_max_y[part_count - 1] + 0.95;

    let mut primitives = Vec::new();
    let mut hit_regions = Vec::new();
    let mut measure_frames = Vec::new();
    let mut beat_anchors = Vec::new();

    // 1. Five-line staves for each part (pixel-snapped horizontal rects).
    for &staff_y in &staff_tops {
        for line in 0..5 {
            let y = staff_y + (line as f32) - metrics.staff_line_thickness * 0.5;
            primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(
                    left_indent,
                    y,
                    actual_system_right - left_indent,
                    metrics.staff_line_thickness,
                ),
                role: ColorRole::StaffLine,
                pixel_snap_y: true,
            });
        }
    }

    // Left system barline spanning all parts + brace for Grand Staff.
    primitives.push(DrawPrimitive::Rect {
        rect_sp: RectSp::new(
            left_indent,
            top_staff_y,
            metrics.barline_thickness,
            bottom_staff_y - top_staff_y,
        ),
        role: ColorRole::Ink,
        pixel_snap_y: false,
    });
    if part_count > 1 {
        primitives.push(build_grand_staff_brace(
            left_indent - 0.35,
            top_staff_y,
            bottom_staff_y,
        ));
    }

    // 2. Shift and emit all part-local primitives, hit regions, and measure frames.
    for p_idx in 0..part_count {
        let dy = staff_tops[p_idx];
        for mut pr in std::mem::take(&mut part_primitives[p_idx]) {
            shift_primitive_y(&mut pr, dy);
            primitives.push(pr);
        }
        for (rect, mut target) in std::mem::take(&mut part_hits[p_idx]) {
            if let HitTarget::Note {
                ref mut staff_top_y_sp,
                ..
            } = target
            {
                *staff_top_y_sp = dy;
            }
            hit_regions.push((shift_rect_y(rect, dy), target));
        }
        for mut frame in std::mem::take(&mut part_frames[p_idx]) {
            frame.bounds_sp = shift_rect_y(frame.bounds_sp, dy);
            frame.staff_top_y_sp = dy;
            measure_frames.push(frame);
        }
    }

    // 3. Emit system-spanning barlines, repeat barlines/dots, and playback beat anchors.
    for (ml_idx, ml) in measure_layouts.iter().enumerate() {
        let m_idx = ml.m_idx;
        let sizing = &sized[m_idx];
        let tp_x = &measure_tp_x[ml_idx];

        let m_start_q = measure_start_quarters[m_idx];
        let m_end_q = measure_start_quarters[m_idx + 1];
        beat_anchors.push(BeatAnchorSp {
            global_quarter_beat: m_start_q,
            x_sp: ml.content_start_x,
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
            x_sp: ml.x_end,
            top_y_sp: top_staff_y,
            bottom_y_sp: bottom_staff_y,
        });

        // Start repeat barline + dots if marked.
        if ml.rep_start {
            let rep_x = ml.x_start + ml.attr_w;
            primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(
                    rep_x,
                    top_staff_y,
                    metrics.thick_barline_thickness,
                    bottom_staff_y - top_staff_y,
                ),
                role: ColorRole::Ink,
                pixel_snap_y: false,
            });
            let thin_x = rep_x + metrics.thick_barline_thickness + metrics.barline_separation;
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

        // Right barline (end-repeat, final double barline, or thin single barline).
        let is_final = m_idx + 1 == total_measures;
        if ml.rep_end {
            let thin_x = ml.x_end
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
                    ml.x_end - metrics.thick_barline_thickness,
                    top_staff_y,
                    metrics.thick_barline_thickness,
                    bottom_staff_y - top_staff_y,
                ),
                role: ColorRole::Ink,
                pixel_snap_y: false,
            });
        } else if is_final {
            let thin_x = ml.x_end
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
                    ml.x_end - metrics.thick_barline_thickness,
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
                    ml.x_end - metrics.barline_thickness * 0.5,
                    top_staff_y,
                    metrics.barline_thickness,
                    bottom_staff_y - top_staff_y,
                ),
                role: ColorRole::Ink,
                pixel_snap_y: false,
            });
        }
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
    has_fermata: bool,
    tremolo_strokes: u8,
    has_glissando: bool,
    stem_tip_y: f32,
    is_beamed: bool,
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

fn draw_tuplet_markings(primitives: &mut Vec<DrawPrimitive>, notes: &[PlacedNoteInfo]) {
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
            let all_beamed = group.iter().all(|n| n.is_beamed);
            let x0 = first.x;
            let x1 = last.x + last.head_w;
            let mid_x = (x0 + x1) * 0.5;
            let glyph = tuplet_numeral_glyph(actual);

            if all_beamed {
                // Classic engraving: continuously beamed tuplet needs only a clean numeral hugging the beam!
                let beam_mid_y = (first.stem_tip_y + last.stem_tip_y) * 0.5;
                let numeral_y = if stem_up {
                    beam_mid_y - 0.55
                } else {
                    beam_mid_y + 1.15
                };
                primitives.push(DrawPrimitive::SmuflGlyph {
                    pos_sp: PointSp::new(mid_x - 0.35, numeral_y),
                    glyph,
                    codepoint: glyph.codepoint(),
                    scale: 0.92,
                    role: ColorRole::Ink,
                    event_id: None,
                });
            } else {
                // Unbeamed or mixed tuplet: draw neat bracket + ticks closely hugging stem tips / noteheads.
                let y_bracket = if stem_up {
                    let min_ink = group
                        .iter()
                        .map(|n| {
                            if n.base_denom > 1 {
                                n.stem_tip_y.min(n.top_y - 0.5)
                            } else {
                                n.top_y - 0.5
                            }
                        })
                        .fold(f32::MAX, f32::min);
                    (min_ink - 0.85).min(-0.85)
                } else {
                    let max_ink = group
                        .iter()
                        .map(|n| {
                            if n.base_denom > 1 {
                                n.stem_tip_y.max(n.bot_y + 0.5)
                            } else {
                                n.bot_y + 0.5
                            }
                        })
                        .fold(f32::MIN, f32::max);
                    (max_ink + 0.85).max(STAFF_HEIGHT_SP + 0.95)
                };
                let tick_h = if stem_up { 0.45 } else { -0.45 };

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
                primitives.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(
                        mid_x + 0.7,
                        y_bracket,
                        (x1 - (mid_x + 0.7)).max(0.2),
                        0.12,
                    ),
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
                primitives.push(DrawPrimitive::SmuflGlyph {
                    pos_sp: PointSp::new(mid_x - 0.35, y_bracket + 0.42),
                    glyph,
                    codepoint: glyph.codepoint(),
                    scale: 0.92,
                    role: ColorRole::Ink,
                    event_id: None,
                });
            }
        }
        i = j;
    }
}

fn draw_stems_and_beams(
    primitives: &mut Vec<DrawPrimitive>,
    metrics: &EngravingMetrics,
    notes: &mut [PlacedNoteInfo],
    multi_voice: bool,
    voice_idx: usize,
) {
    let mut i = 0usize;
    while i < notes.len() {
        if notes[i].base_denom == 1 {
            i += 1;
            continue;
        }

        if notes[i].base_denom >= 8 {
            let group_beat = notes[i].beat_bucket;
            let mut j = i + 1;
            while j < notes.len() && notes[j].base_denom >= 8 && notes[j].beat_bucket == group_beat
            {
                j += 1;
            }
            if j - i >= 2 {
                draw_beamed_group(
                    primitives,
                    metrics,
                    &mut notes[i..j],
                    multi_voice,
                    voice_idx,
                );
                i = j;
                continue;
            }
        }

        let n = &mut notes[i];
        let stem_up = n.stem_up;
        let (stem_x, stem_start_y, stem_end_y) = if stem_up {
            let sx = n.x + metrics.stem_up_se.0.min(n.head_w) - metrics.stem_thickness;
            let sy_bot = n.bot_y - metrics.stem_up_se.1;
            let sy_top = n.top_y - 3.5;
            n.stem_tip_y = sy_top;
            (sx, sy_top, sy_bot)
        } else {
            let sx = n.x + metrics.stem_down_nw.0;
            let sy_top = n.top_y - metrics.stem_down_nw.1;
            let sy_bot = n.bot_y + 3.5;
            n.stem_tip_y = sy_bot;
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
    group: &mut [PlacedNoteInfo],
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

    let raw_slope = (last_ref_y - first_ref_y) / span_x;
    let slope = raw_slope.clamp(-0.40, 0.40);
    let mid_y = (first_ref_y + last_ref_y) * 0.5;
    let mut y0 = mid_y - slope * span_x * 0.5;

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
    let full_span_x = (last_x + metrics.stem_thickness) - first_x;
    let y1 = y0 + slope * full_span_x;

    for (idx, n) in group.iter_mut().enumerate() {
        let sx = stem_xs[idx];
        let beam_y = y0 + slope * (sx - first_x);
        n.stem_up = stem_up;
        n.stem_tip_y = beam_y;
        n.is_beamed = true;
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

    let thick = metrics.beam_thickness;
    let dir = if stem_up { 1.0 } else { -1.0 };
    primitives.push(build_beam_quad(
        first_x,
        y0,
        last_x + metrics.stem_thickness,
        y1,
        thick * dir,
    ));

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
                    y0 + slope * (xb - first_x) + offset_2,
                )
            } else {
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

fn draw_clef(
    primitives: &mut Vec<DrawPrimitive>,
    clef: Clef,
    x: f32,
    staff_top_y: f32,
    scale: f32,
) {
    let (glyph, line_pos) = match clef {
        Clef::Treble => (Glyph::GClef, 2),
        Clef::Bass => (Glyph::FClef, 6),
        Clef::Alto => (Glyph::CClef, 4),
    };
    primitives.push(DrawPrimitive::SmuflGlyph {
        pos_sp: PointSp::new(x, staff_pos_to_y(staff_top_y, line_pos)),
        glyph,
        codepoint: glyph.codepoint(),
        scale,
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
fn clear_staff_line_y(mut y: f32, place_below: bool) -> f32 {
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
fn draw_articulations(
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
