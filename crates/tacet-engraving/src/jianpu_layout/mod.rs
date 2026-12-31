//! Headless resolution-independent Jianpu (numbered notation) engraving engine
//! and notehead-synchronized Five-Line Staff + Jianpu Dual View composition.

mod render;

use std::collections::{BTreeMap, HashMap};
use std::ops::Range;
use std::sync::Arc;

use num_rational::Ratio;
use smufl::Glyph;
use tacet_ir::{duration_to_quarters, MusicalDuration, NavigationMark, ScoreDocument, SpannerKind};

use crate::layout::{
    build_ensemble_bracket, build_grand_staff_brace, engrave_score_with_dual_jianpu,
    engrave_score_with_dual_tab, engrave_score_with_mm_rests, estimate_text_width_sp,
    primitive_y_extents, resolve_measure_beat_x, shift_primitive_y, shift_rect_y, MeasureXLayout,
};
use crate::types::{
    BeatAnchorSp, ColorRole, DrawPrimitive, EngraveOptions, EngravedScore, EngravedSystem,
    HitTarget, MeasureFrameSp, MusicFontTheme, NotationViewMode, PathCmdSp, PointSp, RectSp,
};

use self::render::{
    build_filled_circle, finish_row_outgoing_tie, format_degree_label, jianpu_key_display,
    render_jianpu_voice_cell, JianpuCellConfig, PendingJianpuDynamic, PendingJianpuLyric,
    RowCurveState,
};

/// Engraves `doc` using full `EngraveOptions` (view mode + optional multi-measure rest collapsing).
pub fn engrave_score_with_options(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    viewport_width_sp: f32,
    opts: EngraveOptions,
) -> EngravedScore {
    match opts.view_mode {
        NotationViewMode::Staff => engrave_score_with_mm_rests(
            doc,
            font_theme,
            viewport_width_sp,
            opts.collapse_multimeasure_rests,
        ),
        NotationViewMode::Jianpu => engrave_jianpu_score(doc, font_theme, viewport_width_sp),
        NotationViewMode::Dual => engrave_dual_score(doc, font_theme, viewport_width_sp),
        NotationViewMode::StaffTab => engrave_staff_tab_score(doc, font_theme, viewport_width_sp),
    }
}

/// Engraves `doc` according to `view_mode` (`Staff`, `Jianpu`, or synchronized `Dual`).
pub fn engrave_score_with_view(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    viewport_width_sp: f32,
    view_mode: NotationViewMode,
) -> EngravedScore {
    engrave_score_with_options(
        doc,
        font_theme,
        viewport_width_sp,
        EngraveOptions {
            view_mode,
            collapse_multimeasure_rests: false,
        },
    )
}

/// Standalone multi-part, multi-voice publication-grade Jianpu engraving in `StaffSpaces`.
pub fn engrave_jianpu_score(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    viewport_width_sp: f32,
) -> EngravedScore {
    let usable_w = viewport_width_sp.max(36.0);
    let m_count = doc.measure_count();
    if m_count == 0 || doc.parts.is_empty() {
        return EngravedScore {
            title: doc.meta.title.clone(),
            composer: doc.meta.composer.clone(),
            font_theme,
            viewport_width_sp: usable_w,
            systems: Vec::new(),
            total_quarter_beats: 0.0,
        };
    }

    let mut measure_starts = Vec::with_capacity(m_count + 1);
    let mut acc_q = 0.0f64;
    for m_idx in 0..m_count {
        measure_starts.push(acc_q);
        acc_q += duration_to_quarters(doc.effective_measure_duration(m_idx));
    }
    measure_starts.push(acc_q);

    let sized: Vec<JianpuMeasureSizing> = (0..m_count)
        .map(|m_idx| size_jianpu_measure(doc, m_idx))
        .collect();

    let left_indent = if doc.parts.len() > 1 { 2.35 } else { 1.6 };
    let right_margin = 1.4;
    let max_bars_per_sys = ((usable_w - left_indent - right_margin) / 13.0)
        .floor()
        .clamp(1.0, 4.0) as usize;

    let mut systems = Vec::new();
    let mut m_cursor = 0usize;
    let mut sys_idx = 0usize;
    while m_cursor < m_count {
        let header_w = jianpu_preamble_width(doc, m_cursor);
        let avail_w = (usable_w - left_indent - right_margin - header_w).max(16.0);
        let mut take = 1usize;
        let mut req_w = sized[m_cursor].min_width_sp;
        while take < max_bars_per_sys && m_cursor + take < m_count {
            let next_m = m_cursor + take;
            let next_w = sized[next_m].min_width_sp + sized[next_m].inline_attr_w;
            if req_w + next_w > avail_w {
                break;
            }
            req_w += next_w;
            take += 1;
        }
        let end = (m_cursor + take).min(m_count);
        let sys = build_jianpu_system(
            doc,
            font_theme,
            &sized,
            sys_idx,
            m_cursor..end,
            &measure_starts,
            usable_w,
            m_count,
        );
        systems.push(Arc::new(sys));
        m_cursor = end;
        sys_idx += 1;
    }

    EngravedScore {
        title: doc.meta.title.clone(),
        composer: doc.meta.composer.clone(),
        font_theme,
        viewport_width_sp: usable_w,
        systems,
        total_quarter_beats: acc_q,
    }
}

/// Synchronized Staff + Jianpu Dual View: every part in every system displays its five-line staff
/// above with a notehead-aligned Jianpu strip directly underneath sharing unified `BeatAnchorSp`s.
pub fn engrave_dual_score(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    viewport_width_sp: f32,
) -> EngravedScore {
    engrave_score_with_dual_jianpu(doc, font_theme, viewport_width_sp)
}

/// Synchronized 5-Line Staff + 6-String Guitar TAB Dual View: every pitched 5-line part displays
/// a notehead-aligned 6-line Guitar TAB strip directly underneath sharing unified `BeatAnchorSp`s.
pub fn engrave_staff_tab_score(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    viewport_width_sp: f32,
) -> EngravedScore {
    engrave_score_with_dual_tab(doc, font_theme, viewport_width_sp)
}

/// Discovers all active `(part_idx, voice_idx)` rows needed for `part_idx` across `measure_range`.
/// Voice 0 is always present; any secondary voice `v >= 1` with at least one pitched event in
/// `measure_range` receives its own aligned sub-row beneath voice 0.
fn active_voices_for_part_in_range(
    doc: &ScoreDocument,
    p_idx: usize,
    measure_range: Range<usize>,
) -> Vec<usize> {
    let Some(part) = doc.parts.get(p_idx) else {
        return Vec::new();
    };
    let mut max_v = 1usize;
    for m_idx in measure_range.clone() {
        if let Some(m) = part.measures.get(m_idx) {
            max_v = max_v.max(m.voices.len());
        }
    }
    let mut active = vec![0usize];
    for v_idx in 1..max_v {
        let has_pitched = measure_range.clone().any(|m_idx| {
            part.measures
                .get(m_idx)
                .and_then(|m| m.voices.get(v_idx))
                .is_some_and(|v| {
                    v.events.iter().any(|&eid| {
                        doc.events
                            .get(eid)
                            .is_some_and(|ev| !ev.kind.pitches().is_empty())
                    })
                })
        });
        if has_pitched {
            active.push(v_idx);
        }
    }
    active
}

/// Appends a notehead-aligned Jianpu strip directly below part `p_idx`'s five-line staff inside
/// `layout/mod.rs`'s PASS 1 (part-local Y where `staff_top = 0.0`), returning the updated `part_max_y`.
#[allow(clippy::too_many_arguments)]
pub(crate) fn append_aligned_dual_jianpu_for_part(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    p_idx: usize,
    measure_layouts: &[MeasureXLayout],
    measure_tp_x: &[HashMap<MusicalDuration, f32>],
    left_indent: f32,
    current_part_max_y: f32,
    part_primitives: &mut Vec<DrawPrimitive>,
    part_hits: &mut Vec<(RectSp, HitTarget)>,
) -> f32 {
    if measure_layouts.is_empty() || p_idx >= doc.parts.len() {
        return current_part_max_y;
    }
    let first_m = measure_layouts[0].m_idx;
    let last_m = measure_layouts[measure_layouts.len() - 1].m_idx;
    let voices = active_voices_for_part_in_range(doc, p_idx, first_m..(last_m + 1));
    if voices.is_empty() {
        return current_part_max_y;
    }

    let mut cur_y_floor = current_part_max_y + 0.95;
    let mut dummy_dyns = Vec::new();
    let mut dummy_lyrs = Vec::new();

    for (vr_idx, &v_idx) in voices.iter().enumerate() {
        let mut row_prims: Vec<DrawPrimitive> = Vec::new();
        let mut row_hits: Vec<(RectSp, HitTarget)> = Vec::new();
        let mut curves = RowCurveState::new();

        for (ml_idx, ml) in measure_layouts.iter().enumerate() {
            let m_idx = ml.m_idx;
            let tp_x = &measure_tp_x[ml_idx];
            let m_dur = doc.effective_measure_duration(m_idx);
            let is_final_bar = m_idx + 1 == doc.measure_count();
            let left_pad = if ml.rep_start { 1.35 } else { 0.42 } + ml.attr_w * 0.85;
            let right_pad = if ml.rep_end || is_final_bar {
                1.30
            } else {
                0.45
            };
            let cell_left = (ml.x_start + left_pad).min(ml.content_start_x);
            let cell_right = (ml.x_end - right_pad).max(cell_left + 1.0);

            render_jianpu_voice_cell(
                doc,
                JianpuCellConfig {
                    p_idx,
                    v_idx,
                    m_idx,
                    cell_left,
                    cell_right,
                    base_scale: 0.86,
                    draw_lyrics: false,
                    draw_dynamics: false,
                    draw_articulations: false,
                    draw_fermata: false,
                    draw_tuplets: false,
                    is_first_measure_in_system: ml_idx == 0,
                },
                tp_x,
                m_dur,
                &mut row_prims,
                &mut row_hits,
                &mut dummy_dyns,
                &mut dummy_lyrs,
                &mut curves,
            );
        }
        let sys_right = measure_layouts.last().map_or(20.0, |m| m.x_end);
        finish_row_outgoing_tie(&mut curves, sys_right, &mut row_prims);

        let mut r_min = -1.25f32;
        let mut r_max = 0.85f32;
        for pr in &row_prims {
            let (y0, y1) = primitive_y_extents(font_theme, pr);
            r_min = r_min.min(y0);
            r_max = r_max.max(y1);
        }
        let baseline_y = cur_y_floor + (-r_min) + 0.15;

        // Compact `1=X` marker on the left preamble of voice 0's Dual strip.
        if vr_idx == 0 {
            let key = doc.effective_key(p_idx, first_m);
            let key_tag = format!("1={}", jianpu_key_display(key));
            let key_x = left_indent + 0.35;
            let key_w = estimate_text_width_sp(&key_tag, 0.94);
            if key_x + key_w + 0.25 < measure_layouts[0].x_start {
                part_primitives.push(DrawPrimitive::TextLabel {
                    pos_sp: PointSp::new(key_x, baseline_y),
                    text: key_tag,
                    size_sp: 0.94,
                    bold: true,
                    italic: false,
                    role: ColorRole::MeasureNumber,
                });
            }
            // Subtle measure bar dividers inside the Jianpu strip.
            for ml in measure_layouts {
                part_primitives.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(ml.x_start, baseline_y - 0.95, 0.08, 1.35),
                    role: ColorRole::Subtle,
                    pixel_snap_y: false,
                });
            }
        }

        for mut pr in row_prims {
            shift_primitive_y(&mut pr, baseline_y);
            part_primitives.push(pr);
        }
        for (rect, target) in row_hits {
            part_hits.push((shift_rect_y(rect, baseline_y), target));
        }

        cur_y_floor = baseline_y + r_max + 0.70;
    }

    cur_y_floor
}

struct JianpuMeasureSizing {
    timepoints: Vec<MusicalDuration>,
    slot_widths_sp: Vec<f32>,
    min_width_sp: f32,
    inline_attr_w: f32,
}

fn jianpu_preamble_width(doc: &ScoreDocument, start_m: usize) -> f32 {
    let mut key_w = 0.0f32;
    for p_idx in 0..doc.parts.len().max(1) {
        let key = doc.effective_key(p_idx, start_m);
        let key_lbl = format!("1 = {}", jianpu_key_display(key));
        key_w = key_w.max(estimate_text_width_sp(&key_lbl, 1.30) + 0.9);
    }
    let show_time = start_m == 0
        || doc
            .parts
            .first()
            .and_then(|p| p.measures.get(start_m))
            .and_then(|m| m.attributes_change)
            .and_then(|a| a.time)
            .is_some();
    if start_m == 0 || show_time {
        (key_w + 2.65).max(7.2)
    } else {
        (key_w + 0.5).max(4.6)
    }
}

fn size_jianpu_measure(doc: &ScoreDocument, m_idx: usize) -> JianpuMeasureSizing {
    let m_dur = doc.effective_measure_duration(m_idx);
    let m_quarters = duration_to_quarters(m_dur).max(0.25);
    let time = doc.effective_time(0, m_idx);
    let mut tp_min_w: BTreeMap<MusicalDuration, f32> = BTreeMap::new();
    tp_min_w.insert(Ratio::new(0, 1), 1.45);

    // Seed metric beat grid so dashes (`-`) & rests (`0. 0.` in 6/8..12/8 or `0 0 0 0` in 4/4) stay beat-aligned.
    if time.den == 8 && time.num >= 6 && time.num.is_multiple_of(3) {
        let compound_groups = (time.num as u32) / 3;
        for b in 1..compound_groups {
            let bt = Ratio::new(3 * b, 8);
            if bt < m_dur {
                tp_min_w.entry(bt).or_insert(1.35);
            }
        }
    } else if time.den == 8 {
        for b in 1..(time.num as u32) {
            let bt = Ratio::new(b, 8);
            if bt < m_dur {
                tp_min_w.entry(bt).or_insert(1.15);
            }
        }
    } else {
        let whole_beats = m_quarters.floor() as u32;
        for b in 1..whole_beats {
            let bt = Ratio::new(b, 4);
            if bt < m_dur {
                tp_min_w.entry(bt).or_insert(1.15);
            }
        }
    }

    let mut inline_attr_w = 0.0f32;
    if m_idx > 0 {
        if let Some(attrs) = doc
            .parts
            .first()
            .and_then(|p| p.measures.get(m_idx))
            .and_then(|m| m.attributes_change)
        {
            if let Some(k) = attrs.key {
                inline_attr_w +=
                    estimate_text_width_sp(&format!("1={}", jianpu_key_display(k)), 1.02) + 0.85;
            }
            if attrs.time.is_some() {
                inline_attr_w += 1.65;
            }
        }
    }

    for (p_idx, part) in doc.parts.iter().enumerate() {
        let Some(measure) = part.measures.get(m_idx) else {
            continue;
        };
        let key = doc.effective_key(p_idx, m_idx);
        for (v_idx, voice) in measure.voices.iter().enumerate() {
            let mut off = Ratio::new(0, 1);
            for (e_idx, &eid) in voice.events.iter().enumerate() {
                let Some(ev) = doc.events.get(eid) else {
                    continue;
                };
                let mut w = 1.55f32;
                for &p in &ev.kind.pitches() {
                    let (lbl, _, _) = format_degree_label(key, p);
                    w = w.max(estimate_text_width_sp(&lbl, 1.38) + 0.80);
                }
                if ev.dots > 0 {
                    w += 0.45 * (ev.dots as f32);
                }
                if !ev.grace_notes.is_empty() {
                    w += (ev.grace_notes.len() as f32) * 0.92 + 0.25;
                }
                if v_idx == 0 {
                    for lyr in measure.lyrics.iter().filter(|l| l.event_index == e_idx) {
                        let lw = estimate_text_width_sp(&lyr.text, 1.15)
                            + if lyr.hyphenated { 0.45 } else { 0.0 }
                            + 0.45;
                        w = w.max(lw);
                    }
                }
                let entry = tp_min_w.entry(off).or_insert(1.45);
                *entry = entry.max(w);
                off += ev.duration;
            }
        }
    }

    let timepoints: Vec<MusicalDuration> = tp_min_w.keys().copied().collect();
    let slot_widths_sp: Vec<f32> = timepoints
        .iter()
        .enumerate()
        .map(|(i, &tp)| {
            let next_tp = timepoints.get(i + 1).copied().unwrap_or(m_dur);
            let dq = if next_tp > tp {
                duration_to_quarters(next_tp - tp).max(0.125) as f32
            } else {
                0.25
            };
            let rhythmic = 1.15 + 0.95 * dq.sqrt();
            tp_min_w[&tp].max(rhythmic)
        })
        .collect();

    let chord_w: f32 = doc
        .parts
        .first()
        .and_then(|p| p.measures.get(m_idx))
        .map(|m| {
            m.chords
                .iter()
                .map(|c| estimate_text_width_sp(&c.text, 1.22) + 0.9)
                .sum()
        })
        .unwrap_or(0.0);
    let rep = doc
        .parts
        .first()
        .and_then(|p| p.measures.get(m_idx))
        .map(|m| m.repeat)
        .unwrap_or_default();
    let rep_pad = (if rep.start { 1.1 } else { 0.0 }) + (if rep.end { 1.1 } else { 0.0 });

    let sum_slots: f32 = slot_widths_sp.iter().sum();
    let min_width_sp = (sum_slots + 1.6 + rep_pad).max(chord_w + 1.5).max(9.5);

    JianpuMeasureSizing {
        timepoints,
        slot_widths_sp,
        min_width_sp,
        inline_attr_w,
    }
}

#[derive(Clone, Copy)]
struct JianpuRowSpec {
    p_idx: usize,
    v_idx: usize,
}

#[derive(Clone, Copy)]
struct PendingSpannerBar {
    kind: SpannerKind,
    x_start: f32,
    x_end: f32,
    show_start_label: bool,
    show_end_hook: bool,
}

#[allow(clippy::too_many_arguments)]
fn build_jianpu_system(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    sized: &[JianpuMeasureSizing],
    system_idx: usize,
    measure_range: Range<usize>,
    measure_starts: &[f64],
    usable_w: f32,
    total_measures: usize,
) -> EngravedSystem {
    let part_count = doc.parts.len();
    let left_indent = if part_count > 1 { 2.35 } else { 1.6 };
    let right_margin = 1.4;
    let preamble_w = jianpu_preamble_width(doc, measure_range.start);

    // Discover all `(part_idx, voice_idx)` rows active in this system.
    let mut rows: Vec<JianpuRowSpec> = Vec::new();
    let mut part_first_row: Vec<usize> = vec![0; part_count];
    let mut part_last_row: Vec<usize> = vec![0; part_count];
    for p_idx in 0..part_count {
        part_first_row[p_idx] = rows.len();
        for v_idx in active_voices_for_part_in_range(doc, p_idx, measure_range.clone()) {
            rows.push(JianpuRowSpec { p_idx, v_idx });
        }
        part_last_row[p_idx] = rows.len().saturating_sub(1);
    }

    // Compute horizontal bar layout & shared `tp_x` maps across all rows.
    let natural_w: f32 = measure_range
        .clone()
        .map(|m| {
            sized[m].min_width_sp
                + if m == measure_range.start {
                    0.0
                } else {
                    sized[m].inline_attr_w
                }
        })
        .sum();
    let avail_w = (usable_w - left_indent - right_margin - preamble_w).max(14.0);
    let is_last_sys = measure_range.end == total_measures;
    let raw_stretch = if natural_w > 0.01 {
        avail_w / natural_w
    } else {
        1.0
    };
    let stretch = if measure_range.len() == 1 && raw_stretch < 0.85 {
        raw_stretch.max(0.32)
    } else if system_idx == 0 && is_last_sys {
        raw_stretch.clamp(0.85, 5.0)
    } else if is_last_sys && raw_stretch > 1.38 {
        1.28
    } else {
        raw_stretch.max(0.75)
    };
    let sys_right_x = (left_indent + preamble_w + natural_w * stretch).min(usable_w - right_margin);

    let mut m_layouts: Vec<MeasureXLayout> = Vec::with_capacity(measure_range.len());
    let mut m_tp_x: Vec<HashMap<MusicalDuration, f32>> = Vec::with_capacity(measure_range.len());
    let mut cursor_x = left_indent + preamble_w;
    for m_idx in measure_range.clone() {
        let s = &sized[m_idx];
        let attr_w = if m_idx == measure_range.start {
            0.0
        } else {
            s.inline_attr_w
        };
        let mw = (s.min_width_sp + attr_w) * stretch;
        let x_start = cursor_x;
        let x_end = (cursor_x + mw).min(sys_right_x);
        let eff_w = (x_end - x_start).max(2.0);
        let rep = doc.parts[0]
            .measures
            .get(m_idx)
            .map(|m| m.repeat)
            .unwrap_or_default();
        let pad_s = stretch.min(1.0);
        let is_final_m = m_idx + 1 == total_measures;
        let left_pad = 0.72 * pad_s + attr_w * pad_s + if rep.start { 1.15 * pad_s } else { 0.0 };
        let right_pad = 0.70 * pad_s
            + if rep.end {
                1.15 * pad_s
            } else if is_final_m {
                0.75 * pad_s
            } else {
                0.0
            };
        let content_start_x = (x_start + left_pad).min(x_end - 0.8);
        let max_slot_x = (x_end - right_pad).max(content_start_x + 0.5);

        let raw_span: f32 = s.slot_widths_sp.iter().sum::<f32>() * stretch;
        let avail_span = (max_slot_x - content_start_x).max(0.5);
        let slot_scale = if raw_span > avail_span && s.timepoints.len() > 1 {
            avail_span / raw_span
        } else {
            1.0
        };
        let mut tp_map = HashMap::new();
        let mut sx = content_start_x;
        for (&tp, &sw) in s.timepoints.iter().zip(&s.slot_widths_sp) {
            tp_map.insert(tp, sx.min(max_slot_x));
            sx += sw * stretch * slot_scale;
        }

        m_layouts.push(MeasureXLayout {
            m_idx,
            x_start,
            x_end,
            measure_w: eff_w,
            attr_w: attr_w * pad_s,
            content_start_x,
            rep_start: rep.start,
            rep_end: rep.end,
            rep_volta: rep.volta,
        });
        m_tp_x.push(tp_map);
        cursor_x = x_end;
    }

    // PASS 1: Render each `(part_idx, voice_idx)` row in local Y (`baseline = 0.0`).
    let row_count = rows.len();
    let mut row_prims: Vec<Vec<DrawPrimitive>> = vec![Vec::new(); row_count];
    let mut row_hits: Vec<Vec<(RectSp, HitTarget)>> = vec![Vec::new(); row_count];
    let mut row_min_y: Vec<f32> = vec![-1.25; row_count];
    let mut row_max_y: Vec<f32> = vec![0.85; row_count];

    for (r_idx, rspec) in rows.iter().enumerate() {
        let mut curves = RowCurveState::new();
        let mut pending_dyns: Vec<PendingJianpuDynamic> = Vec::new();
        let mut pending_lyrs: Vec<PendingJianpuLyric> = Vec::new();

        for (ml_idx, ml) in m_layouts.iter().enumerate() {
            let m_idx = ml.m_idx;
            let tp_x = &m_tp_x[ml_idx];
            let m_dur = doc.effective_measure_duration(m_idx);

            // Inline mid-system Key / Time changes on voice 0 of each part.
            if ml_idx > 0 && rspec.v_idx == 0 {
                if let Some(attrs) = doc
                    .parts
                    .get(rspec.p_idx)
                    .and_then(|p| p.measures.get(m_idx))
                    .and_then(|m| m.attributes_change)
                {
                    let mut ax = ml.x_start + 0.35;
                    if let Some(nk) = attrs.key {
                        let txt = format!("1={}", jianpu_key_display(nk));
                        let tw = estimate_text_width_sp(&txt, 1.0);
                        row_prims[r_idx].push(DrawPrimitive::TextLabel {
                            pos_sp: PointSp::new(ax, 0.0),
                            text: txt,
                            size_sp: 1.0,
                            bold: true,
                            italic: false,
                            role: ColorRole::Ink,
                        });
                        ax += tw + 0.35;
                    }
                    if let Some(nt) = attrs.time {
                        draw_jianpu_time_sig(&mut row_prims[r_idx], ax, 0.0, nt.num, nt.den, 0.88);
                    }
                }
            }

            let cell_left = ml.content_start_x;
            let right_clear = if ml.rep_end {
                1.15
            } else if m_idx + 1 == total_measures {
                0.75
            } else {
                0.38
            };
            let cell_right = (ml.x_end - right_clear).max(cell_left + 1.0);

            render_jianpu_voice_cell(
                doc,
                JianpuCellConfig {
                    p_idx: rspec.p_idx,
                    v_idx: rspec.v_idx,
                    m_idx,
                    cell_left,
                    cell_right,
                    base_scale: 1.0,
                    draw_lyrics: rspec.v_idx == 0,
                    draw_dynamics: rspec.v_idx == 0,
                    draw_articulations: true,
                    draw_fermata: true,
                    draw_tuplets: true,
                    is_first_measure_in_system: ml_idx == 0,
                },
                tp_x,
                m_dur,
                &mut row_prims[r_idx],
                &mut row_hits[r_idx],
                &mut pending_dyns,
                &mut pending_lyrs,
                &mut curves,
            );
        }
        finish_row_outgoing_tie(&mut curves, sys_right_x, &mut row_prims[r_idx]);

        // Measure exact ink vertical extents of all notes/chords/dots/ties in this row.
        for pr in &row_prims[r_idx] {
            let (y0, y1) = primitive_y_extents(font_theme, pr);
            row_min_y[r_idx] = row_min_y[r_idx].min(y0);
            row_max_y[r_idx] = row_max_y[r_idx].max(y1);
        }

        // Below-row Lyrics lane (multi-verse, de-crowded per verse).
        if !pending_lyrs.is_empty() {
            let mut verses: Vec<u8> = pending_lyrs.iter().map(|l| l.verse).collect();
            verses.sort_unstable();
            verses.dedup();
            for v in verses {
                let mut v_items: Vec<&PendingJianpuLyric> =
                    pending_lyrs.iter().filter(|l| l.verse == v).collect();
                v_items.sort_by(|a, b| {
                    a.x_sp
                        .partial_cmp(&b.x_sp)
                        .unwrap_or(std::cmp::Ordering::Equal)
                });
                let base_ly = row_max_y[r_idx] + 1.45;
                let mut lane_right: Vec<f32> = Vec::new();
                let mut max_ly = base_ly;
                for l in v_items {
                    let lw = estimate_text_width_sp(&l.text, 1.15).max(0.35);
                    let lx = l.x_sp.min((sys_right_x - lw - 0.15).max(left_indent));
                    let sub_lane = match lane_right.iter().position(|&rx| lx >= rx) {
                        Some(li) => {
                            lane_right[li] = lx + lw + 0.22;
                            li
                        }
                        None => {
                            lane_right.push(lx + lw + 0.22);
                            lane_right.len() - 1
                        }
                    };
                    let ly = base_ly + (sub_lane as f32) * 1.42;
                    max_ly = max_ly.max(ly);
                    row_prims[r_idx].push(DrawPrimitive::TextLabel {
                        pos_sp: PointSp::new(lx, ly),
                        text: l.text.clone(),
                        size_sp: 1.15,
                        bold: false,
                        italic: false,
                        role: ColorRole::Lyric,
                    });
                    row_hits[r_idx].push((
                        RectSp::new(lx - 0.1, ly - 1.1, lw + 0.2, 1.4),
                        HitTarget::Lyric {
                            part_idx: rspec.p_idx,
                            measure_idx: l.measure_idx,
                            verse: v,
                        },
                    ));
                }
                row_max_y[r_idx] = max_ly + 0.45;
            }
        }

        // Below-row Dynamics lane (de-crowded).
        if !pending_dyns.is_empty() {
            pending_dyns.sort_by(|a, b| {
                a.x_sp
                    .partial_cmp(&b.x_sp)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let dyn_y0 = row_max_y[r_idx] + 1.45;
            let mut lane_right: Vec<f32> = Vec::new();
            let mut max_dy = dyn_y0;
            for d in &pending_dyns {
                let tw = estimate_text_width_sp(d.mark.as_str(), 1.24).max(0.35);
                let dx = d.x_sp.min((sys_right_x - tw - 0.15).max(left_indent));
                let sub_lane = match lane_right.iter().position(|&rx| dx >= rx) {
                    Some(li) => {
                        lane_right[li] = dx + tw + 0.28;
                        li
                    }
                    None => {
                        lane_right.push(dx + tw + 0.28);
                        lane_right.len() - 1
                    }
                };
                let dy = dyn_y0 + (sub_lane as f32) * 1.48;
                max_dy = max_dy.max(dy);
                row_prims[r_idx].push(DrawPrimitive::TextLabel {
                    pos_sp: PointSp::new(dx, dy),
                    text: d.mark.as_str().to_owned(),
                    size_sp: 1.24,
                    bold: true,
                    italic: true,
                    role: ColorRole::Dynamic,
                });
                row_hits[r_idx].push((
                    RectSp::new(dx - 0.15, dy - 1.15, tw.max(1.0) + 0.3, 1.5),
                    HitTarget::Dynamic {
                        part_idx: rspec.p_idx,
                        measure_idx: d.measure_idx,
                        event_id: d.event_id,
                    },
                ));
            }
            row_max_y[r_idx] = max_dy + 0.45;
        }

        // Below-row Spanners (Hairpins `<`/`>`, Pedal `Ped.`, Rit/Accel) attached to the last voice row of each part.
        if r_idx == part_last_row[rspec.p_idx] {
            let spanners = collect_part_spanners(doc, rspec.p_idx, &m_layouts, &m_tp_x);

            let mut hairpins: Vec<PendingSpannerBar> = spanners
                .iter()
                .copied()
                .filter(|s| {
                    matches!(
                        s.kind,
                        SpannerKind::HairpinCrescendo | SpannerKind::HairpinDiminuendo
                    )
                })
                .collect();
            hairpins.sort_by(|a, b| {
                a.x_start
                    .partial_cmp(&b.x_start)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            if !hairpins.is_empty() {
                let hp_y = row_max_y[r_idx] + 0.85;
                for i in 0..hairpins.len() {
                    let sp = hairpins[i];
                    let hp_end = hairpins
                        .get(i + 1)
                        .map_or(sp.x_end, |nxt| sp.x_end.min(nxt.x_start - 0.25))
                        .max(sp.x_start + 0.5);
                    let hh = 0.38f32;
                    let (lo, ro) = if sp.kind == SpannerKind::HairpinCrescendo {
                        (0.0, hh)
                    } else {
                        (hh, 0.0)
                    };
                    row_prims[r_idx].push(DrawPrimitive::FilledPath {
                        commands: vec![
                            PathCmdSp::MoveTo(PointSp::new(sp.x_start, hp_y - lo)),
                            PathCmdSp::LineTo(PointSp::new(hp_end, hp_y - ro)),
                            PathCmdSp::LineTo(PointSp::new(hp_end, hp_y - ro + 0.10)),
                            PathCmdSp::LineTo(PointSp::new(sp.x_start, hp_y - lo + 0.10)),
                            PathCmdSp::Close,
                        ],
                        role: ColorRole::Dynamic,
                        event_id: None,
                    });
                    row_prims[r_idx].push(DrawPrimitive::FilledPath {
                        commands: vec![
                            PathCmdSp::MoveTo(PointSp::new(sp.x_start, hp_y + lo - 0.10)),
                            PathCmdSp::LineTo(PointSp::new(hp_end, hp_y + ro - 0.10)),
                            PathCmdSp::LineTo(PointSp::new(hp_end, hp_y + ro)),
                            PathCmdSp::LineTo(PointSp::new(sp.x_start, hp_y + lo)),
                            PathCmdSp::Close,
                        ],
                        role: ColorRole::Dynamic,
                        event_id: None,
                    });
                }
                row_max_y[r_idx] = hp_y + 0.55;
            }

            let mut pedals: Vec<PendingSpannerBar> = spanners
                .iter()
                .copied()
                .filter(|s| s.kind == SpannerKind::Pedal)
                .collect();
            pedals.sort_by(|a, b| {
                a.x_start
                    .partial_cmp(&b.x_start)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            if !pedals.is_empty() {
                let ped_y = row_max_y[r_idx] + 1.35;
                let ped_adv = estimate_text_width_sp("Ped.", 1.1).max(2.25) + 0.20;
                for i in 0..pedals.len() {
                    let sp = pedals[i];
                    let clamped_end = pedals
                        .get(i + 1)
                        .map_or(sp.x_end, |nxt| sp.x_end.min(nxt.x_start - 0.35));
                    let line_start = if sp.show_start_label {
                        row_prims[r_idx].push(DrawPrimitive::TextLabel {
                            pos_sp: PointSp::new(sp.x_start, ped_y),
                            text: "Ped.".to_owned(),
                            size_sp: 1.1,
                            bold: true,
                            italic: true,
                            role: ColorRole::Ink,
                        });
                        sp.x_start + ped_adv
                    } else {
                        sp.x_start
                    };
                    let line_end = (clamped_end - 0.12).max(line_start);
                    if line_end > line_start + 0.10 {
                        row_prims[r_idx].push(DrawPrimitive::Rect {
                            rect_sp: RectSp::new(
                                line_start,
                                ped_y - 0.14,
                                line_end - line_start,
                                0.09,
                            ),
                            role: ColorRole::Ink,
                            pixel_snap_y: true,
                        });
                    }
                    if sp.show_end_hook && clamped_end > line_start + 0.05 {
                        row_prims[r_idx].push(DrawPrimitive::Rect {
                            rect_sp: RectSp::new(
                                (line_end - 0.09).max(line_start),
                                ped_y - 0.58,
                                0.09,
                                0.52,
                            ),
                            role: ColorRole::Ink,
                            pixel_snap_y: false,
                        });
                    }
                }
                row_max_y[r_idx] = ped_y + 0.45;
            }
        }

        // Above-row Chord symbols for voice 0 of each part (de-crowded horizontally).
        if rspec.v_idx == 0 {
            let mut chord_items: Vec<(f32, String, usize, usize)> = Vec::new();
            for (ml_idx, ml) in m_layouts.iter().enumerate() {
                let m_idx = ml.m_idx;
                let tp_x = &m_tp_x[ml_idx];
                let m_dur = doc.effective_measure_duration(m_idx);
                if let Some(m) = doc
                    .parts
                    .get(rspec.p_idx)
                    .and_then(|p| p.measures.get(m_idx))
                {
                    for (c_idx, c) in m.chords.iter().enumerate() {
                        let cx = resolve_measure_beat_x(
                            tp_x,
                            c.beat_offset,
                            m_dur,
                            ml.content_start_x,
                            ml.x_end - 0.6,
                        );
                        chord_items.push((cx, c.text.clone(), m_idx, c_idx));
                    }
                }
            }
            if !chord_items.is_empty() {
                chord_items
                    .sort_by(|a, b| a.0.partial_cmp(&b.0).unwrap_or(std::cmp::Ordering::Equal));
                let chord_y0 = row_min_y[r_idx] - 0.72;
                let mut lane_right: Vec<f32> = Vec::new();
                let mut min_cy = chord_y0;
                for (raw_x, text, m_idx, c_idx) in chord_items {
                    let cw = estimate_text_width_sp(&text, 1.22).max(0.35);
                    let cx = raw_x.min((sys_right_x - cw - 0.15).max(left_indent));
                    let sub_lane = match lane_right.iter().position(|&rx| cx >= rx) {
                        Some(li) => {
                            lane_right[li] = cx + cw + 0.25;
                            li
                        }
                        None => {
                            lane_right.push(cx + cw + 0.25);
                            lane_right.len() - 1
                        }
                    };
                    let cy = chord_y0 - (sub_lane as f32) * 1.48;
                    min_cy = min_cy.min(cy - 1.22 * 0.85);
                    row_prims[r_idx].push(DrawPrimitive::TextLabel {
                        pos_sp: PointSp::new(cx, cy),
                        text,
                        size_sp: 1.22,
                        bold: true,
                        italic: false,
                        role: ColorRole::ChordSymbol,
                    });
                    row_hits[r_idx].push((
                        RectSp::new(cx - 0.1, cy - 1.15, cw + 0.2, 1.4),
                        HitTarget::ChordSymbol {
                            part_idx: rspec.p_idx,
                            measure_idx: m_idx,
                            chord_idx: c_idx,
                        },
                    ));
                }
                row_min_y[r_idx] = min_cy - 0.30;
            }
        }
    }

    // Top-of-system lanes on Row 0: Tempo spanners (`rit.`/`accel.`), Volta brackets (`1.`/`2.`),
    // Navigation marks, Rehearsal marks (`[A]`), and Measure number.
    if row_count > 0 {
        let tempo_spanners: Vec<PendingSpannerBar> =
            collect_part_spanners(doc, 0, &m_layouts, &m_tp_x)
                .into_iter()
                .filter(|s| matches!(s.kind, SpannerKind::Ritardando | SpannerKind::Accelerando))
                .collect();
        if !tempo_spanners.is_empty() {
            let ty = row_min_y[0] - 0.65;
            let mut last_r = 0.0f32;
            for sp in &tempo_spanners {
                if sp.show_start_label {
                    let lbl = if sp.kind == SpannerKind::Ritardando {
                        "rit."
                    } else {
                        "accel."
                    };
                    let lx = sp.x_start.max(last_r + 0.25);
                    let lw = estimate_text_width_sp(lbl, 1.08);
                    row_prims[0].push(DrawPrimitive::TextLabel {
                        pos_sp: PointSp::new(lx, ty),
                        text: lbl.to_owned(),
                        size_sp: 1.08,
                        bold: true,
                        italic: true,
                        role: ColorRole::Ink,
                    });
                    last_r = lx + lw;
                }
            }
            row_min_y[0] = ty - 1.15;
        }

        let voltas: Vec<(f32, f32, u8)> = m_layouts
            .iter()
            .filter_map(|ml| ml.rep_volta.map(|v| (ml.x_start, ml.measure_w, v)))
            .collect();
        if !voltas.is_empty() {
            let vy = row_min_y[0] - 1.65;
            for &(vx, vw, vn) in &voltas {
                row_prims[0].push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(vx + 0.08, vy, (vw - 0.25).max(1.5), 0.10),
                    role: ColorRole::Ink,
                    pixel_snap_y: true,
                });
                row_prims[0].push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(vx + 0.08, vy, 0.10, 0.95),
                    role: ColorRole::Ink,
                    pixel_snap_y: false,
                });
                row_prims[0].push(DrawPrimitive::TextLabel {
                    pos_sp: PointSp::new(vx + 0.36, vy + 1.12),
                    text: format!("{vn}."),
                    size_sp: 1.02,
                    bold: true,
                    italic: false,
                    role: ColorRole::Ink,
                });
            }
            row_min_y[0] = vy - 0.35;
        }

        // Navigation marks (D.C., D.S., Fine, Segno, Coda).
        let mut navs: Vec<(f32, NavigationMark)> = Vec::new();
        for ml in &m_layouts {
            if let Some(m) = doc.parts[0].measures.get(ml.m_idx) {
                for &nv in &m.navigation {
                    let nx = match nv {
                        NavigationMark::Segno | NavigationMark::Coda => ml.x_start + 0.2,
                        _ => (ml.x_end - estimate_text_width_sp(nv.display_label(), 1.0) - 0.3)
                            .max(ml.x_start + 0.2),
                    };
                    navs.push((nx, nv));
                }
            }
        }
        if !navs.is_empty() {
            let ny = row_min_y[0] - 1.25;
            let mut last_r = 0.0f32;
            let mut nav_top = ny;
            for (raw_x, nv) in navs {
                let nx = raw_x.max(last_r + 0.25);
                let start_i = row_prims[0].len();
                match nv {
                    NavigationMark::Segno => {
                        row_prims[0].push(DrawPrimitive::SmuflGlyph {
                            pos_sp: PointSp::new(nx, ny + 0.25),
                            glyph: Glyph::Segno,
                            codepoint: Glyph::Segno.codepoint(),
                            scale: 0.85,
                            role: ColorRole::Ink,
                            event_id: None,
                        });
                        last_r = nx + 1.6;
                    }
                    NavigationMark::Coda => {
                        row_prims[0].push(DrawPrimitive::SmuflGlyph {
                            pos_sp: PointSp::new(nx, ny + 0.25),
                            glyph: Glyph::Coda,
                            codepoint: Glyph::Coda.codepoint(),
                            scale: 0.85,
                            role: ColorRole::Ink,
                            event_id: None,
                        });
                        last_r = nx + 1.6;
                    }
                    other => {
                        let lbl = other.display_label();
                        let lw = estimate_text_width_sp(lbl, 1.0);
                        let lx = nx.min((sys_right_x - lw - 0.15).max(left_indent));
                        row_prims[0].push(DrawPrimitive::TextLabel {
                            pos_sp: PointSp::new(lx, ny + 0.45),
                            text: lbl.to_owned(),
                            size_sp: 1.0,
                            bold: true,
                            italic: true,
                            role: ColorRole::Ink,
                        });
                        last_r = lx + lw;
                    }
                }
                for pr in &row_prims[0][start_i..] {
                    let (y0, _) = primitive_y_extents(font_theme, pr);
                    nav_top = nav_top.min(y0 - 0.30);
                }
            }
            row_min_y[0] = nav_top;
        }

        // Boxed Rehearsal Marks (`[A]`).
        let mut rehearsals: Vec<(f32, String)> = Vec::new();
        for ml in &m_layouts {
            if let Some(lbl) = doc.parts[0]
                .measures
                .get(ml.m_idx)
                .and_then(|m| m.rehearsal_mark.as_ref())
            {
                rehearsals.push((ml.x_start + 0.1, lbl.clone()));
            }
        }
        if !rehearsals.is_empty() {
            let box_h = 1.60;
            let box_top = row_min_y[0] - 2.05;
            for (bx, lbl) in rehearsals {
                let tw = estimate_text_width_sp(&lbl, 1.12);
                let bw = (tw + 0.85).max(1.60);
                let b = 0.12;
                row_prims[0].push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(bx, box_top, bw, b),
                    role: ColorRole::Ink,
                    pixel_snap_y: true,
                });
                row_prims[0].push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(bx, box_top + box_h - b, bw, b),
                    role: ColorRole::Ink,
                    pixel_snap_y: true,
                });
                row_prims[0].push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(bx, box_top, b, box_h),
                    role: ColorRole::Ink,
                    pixel_snap_y: false,
                });
                row_prims[0].push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(bx + bw - b, box_top, b, box_h),
                    role: ColorRole::Ink,
                    pixel_snap_y: false,
                });
                row_prims[0].push(DrawPrimitive::TextLabel {
                    pos_sp: PointSp::new(bx + (bw - tw) * 0.5, box_top + 1.22),
                    text: lbl,
                    size_sp: 1.12,
                    bold: true,
                    italic: false,
                    role: ColorRole::Ink,
                });
            }
            row_min_y[0] = box_top - 0.35;
        }

        // System-start Measure Number on systems > 0.
        let first_m_num = doc
            .parts
            .first()
            .and_then(|p| p.measures.get(measure_range.start))
            .map(|m| if m.is_pickup { 0 } else { m.number })
            .unwrap_or(0);
        if measure_range.start > 0 && first_m_num > 0 {
            let mnum_y = row_min_y[0] - 0.45;
            row_prims[0].push(DrawPrimitive::TextLabel {
                pos_sp: PointSp::new(left_indent, mnum_y),
                text: format!("{first_m_num}"),
                size_sp: 1.0,
                bold: false,
                italic: true,
                role: ColorRole::MeasureNumber,
            });
            row_min_y[0] = mnum_y - 1.05;
        }
    }

    // PASS 2: Compute global row baselines cleanly so zero rows overlap or clip.
    let mut row_baselines = vec![0.0f32; row_count];
    row_baselines[0] = (-row_min_y[0] + 0.75).max(2.6);
    for r in 1..row_count {
        let same_part = rows[r].p_idx == rows[r - 1].p_idx;
        let gap = if same_part { 0.95 } else { 2.05 };
        row_baselines[r] = row_baselines[r - 1] + row_max_y[r - 1] + (-row_min_y[r]) + gap;
    }
    let height_sp = row_baselines[row_count - 1] + row_max_y[row_count - 1] + 0.95;

    let top_bar_y = (row_baselines[0] - 1.25).max(0.5);
    let bot_bar_y = (row_baselines[row_count - 1] + 0.75).min(height_sp - 0.4);

    let mut primitives = Vec::new();
    let mut hit_regions = Vec::new();
    let mut measure_frames = Vec::new();
    let mut beat_anchors = Vec::new();

    // System preamble on Row 0: `1 = X` key + stacked `num / den` time signature.
    let pre_y = row_baselines[0];
    let key = doc.effective_key(0, measure_range.start);
    let key_lbl = format!("1 = {}", jianpu_key_display(key));
    let key_w = estimate_text_width_sp(&key_lbl, 1.30);
    primitives.push(DrawPrimitive::TextLabel {
        pos_sp: PointSp::new(left_indent + 0.25, pre_y),
        text: key_lbl,
        size_sp: 1.30,
        bold: true,
        italic: false,
        role: ColorRole::Ink,
    });
    hit_regions.push((
        RectSp::new(left_indent + 0.1, pre_y - 1.25, key_w + 0.4, 1.75),
        HitTarget::KeySignature {
            part_idx: 0,
            measure_idx: measure_range.start,
        },
    ));
    let show_time = measure_range.start == 0
        || doc
            .parts
            .first()
            .and_then(|p| p.measures.get(measure_range.start))
            .and_then(|m| m.attributes_change)
            .and_then(|a| a.time)
            .is_some();
    if show_time {
        let ts = doc.effective_time(0, measure_range.start);
        let ts_x = left_indent + 0.25 + key_w + 0.75;
        draw_jianpu_time_sig(&mut primitives, ts_x, pre_y, ts.num, ts.den, 0.96);
        hit_regions.push((
            RectSp::new(ts_x - 0.25, pre_y - 1.55, 1.5, 2.75),
            HitTarget::TimeSignature {
                part_idx: 0,
                measure_idx: measure_range.start,
            },
        ));
    }

    // For transposing ensembles in Written Pitch where a lower part uses a different key from Part 0,
    // display its explicit `1 = Y` key preamble on that part's first row.
    for p_idx in 1..part_count {
        let p_key = doc.effective_key(p_idx, measure_range.start);
        if p_key != key {
            let p_y = row_baselines[part_first_row[p_idx]];
            let p_lbl = format!("1 = {}", jianpu_key_display(p_key));
            let p_kw = estimate_text_width_sp(&p_lbl, 1.30);
            primitives.push(DrawPrimitive::TextLabel {
                pos_sp: PointSp::new(left_indent + 0.25, p_y),
                text: p_lbl,
                size_sp: 1.30,
                bold: true,
                italic: false,
                role: ColorRole::Ink,
            });
            hit_regions.push((
                RectSp::new(left_indent + 0.1, p_y - 1.25, p_kw + 0.4, 1.75),
                HitTarget::KeySignature {
                    part_idx: p_idx,
                    measure_idx: measure_range.start,
                },
            ));
        }
    }

    // Multi-part grouping brace (`{`) / bracket (`[`) and left spine barline.
    if row_count > 1 {
        primitives.push(DrawPrimitive::Rect {
            rect_sp: RectSp::new(
                left_indent + preamble_w,
                top_bar_y,
                0.12,
                (bot_bar_y - top_bar_y).max(1.5),
            ),
            role: ColorRole::Ink,
            pixel_snap_y: false,
        });
    }
    if part_count > 1 {
        let mut is_grand = vec![false; part_count];
        for p_idx in 0..part_count {
            if let Some(partner) = doc.piano_grand_staff_partner(p_idx) {
                if partner == p_idx + 1 {
                    let g_top = row_baselines[part_first_row[p_idx]] - 1.2;
                    let g_bot = row_baselines[part_last_row[partner]] + 0.75;
                    primitives.push(build_grand_staff_brace(left_indent - 0.25, g_top, g_bot));
                    is_grand[p_idx] = true;
                    is_grand[partner] = true;
                }
            }
        }
        let mut run_start: Option<usize> = None;
        for (p_idx, &grand) in is_grand.iter().enumerate() {
            if !grand {
                if run_start.is_none() {
                    run_start = Some(p_idx);
                }
            } else if let Some(st) = run_start.take() {
                if p_idx - st >= 2 {
                    primitives.push(build_ensemble_bracket(
                        left_indent - 0.25,
                        row_baselines[part_first_row[st]] - 1.2,
                        row_baselines[part_last_row[p_idx - 1]] + 0.75,
                    ));
                }
            }
        }
        if let Some(st) = run_start {
            if part_count - st >= 2 {
                primitives.push(build_ensemble_bracket(
                    left_indent - 0.25,
                    row_baselines[part_first_row[st]] - 1.2,
                    row_baselines[part_last_row[part_count - 1]] + 0.75,
                ));
            }
        }
    }

    // Shift and emit all row primitives and hit targets.
    for (r_idx, rspec) in rows.iter().enumerate() {
        let dy = row_baselines[r_idx];
        for mut pr in std::mem::take(&mut row_prims[r_idx]) {
            shift_primitive_y(&mut pr, dy);
            primitives.push(pr);
        }
        for (rect, mut target) in std::mem::take(&mut row_hits[r_idx]) {
            if let HitTarget::Note {
                ref mut staff_top_y_sp,
                ..
            } = target
            {
                *staff_top_y_sp = dy - 1.2;
            }
            hit_regions.push((shift_rect_y(rect, dy), target));
        }

        // Measure frames & measure hit targets on voice 0 of every part.
        if rspec.v_idx == 0 {
            let p_bot = row_baselines[part_last_row[rspec.p_idx]] + 0.9;
            let frame_top = dy - 1.45;
            let frame_h = (p_bot - frame_top).max(2.6);
            for ml in &m_layouts {
                if let Some(measure) = doc.parts[rspec.p_idx].measures.get(ml.m_idx) {
                    let frame_rect = RectSp::new(
                        ml.x_start + 0.08,
                        frame_top,
                        (ml.measure_w - 0.16).max(1.0),
                        frame_h,
                    );
                    measure_frames.push(MeasureFrameSp {
                        part_idx: rspec.p_idx,
                        measure_id: measure.id,
                        measure_idx: ml.m_idx,
                        bounds_sp: frame_rect,
                        staff_top_y_sp: dy - 1.2,
                        clef: doc.effective_clef(rspec.p_idx, ml.m_idx),
                    });
                    hit_regions.push((
                        frame_rect,
                        HitTarget::Measure {
                            part_idx: rspec.p_idx,
                            measure_id: measure.id,
                            measure_idx: ml.m_idx,
                        },
                    ));
                }
            }
        }
    }

    // Measure barlines, repeat barlines/dots, final double barline (per active row so inter-row
    // lyrics/dynamics/chords are never sliced by vertical ink lines), and beat anchors.
    let row_bar_h = 1.90f32;
    for (ml_idx, ml) in m_layouts.iter().enumerate() {
        let m_idx = ml.m_idx;
        let s = &sized[m_idx];
        let tp_x = &m_tp_x[ml_idx];
        let m_start_q = measure_starts[m_idx];
        let m_end_q = measure_starts[m_idx + 1];

        beat_anchors.push(BeatAnchorSp {
            global_quarter_beat: m_start_q,
            x_sp: ml.content_start_x,
            top_y_sp: top_bar_y,
            bottom_y_sp: bot_bar_y,
        });
        for &tp in &s.timepoints {
            let q = m_start_q + duration_to_quarters(tp);
            if q > m_start_q + 1e-6 && q < m_end_q - 1e-6 {
                if let Some(&x) = tp_x.get(&tp) {
                    beat_anchors.push(BeatAnchorSp {
                        global_quarter_beat: q,
                        x_sp: x,
                        top_y_sp: top_bar_y,
                        bottom_y_sp: bot_bar_y,
                    });
                }
            }
        }
        beat_anchors.push(BeatAnchorSp {
            global_quarter_beat: m_end_q,
            x_sp: ml.x_end,
            top_y_sp: top_bar_y,
            bottom_y_sp: bot_bar_y,
        });

        // Left measure barline (or start-repeat `|:`) per active row.
        if ml.rep_start {
            let rx = ml.x_start + ml.attr_w;
            for &ry in &row_baselines {
                let r_top = ry - 1.15;
                primitives.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(rx, r_top, 0.28, row_bar_h),
                    role: ColorRole::Ink,
                    pixel_snap_y: false,
                });
                primitives.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(rx + 0.44, r_top, 0.11, row_bar_h),
                    role: ColorRole::Ink,
                    pixel_snap_y: false,
                });
            }
            for p_idx in 0..part_count {
                let ry = row_baselines[part_first_row[p_idx]];
                primitives.push(build_filled_circle(
                    rx + 0.80,
                    ry - 0.52,
                    0.10,
                    ColorRole::Ink,
                ));
                primitives.push(build_filled_circle(
                    rx + 0.80,
                    ry - 0.08,
                    0.10,
                    ColorRole::Ink,
                ));
                hit_regions.push((
                    RectSp::new(rx - 0.15, ry - 1.25, 1.15, 2.0),
                    HitTarget::RepeatBarline {
                        part_idx: p_idx,
                        measure_idx: m_idx,
                    },
                ));
            }
        } else if ml_idx == 0 {
            for &ry in &row_baselines {
                primitives.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(ml.x_start, ry - 1.15, 0.11, row_bar_h),
                    role: ColorRole::StaffLine,
                    pixel_snap_y: false,
                });
            }
        }

        // Right measure barline (end-repeat `:|`, final double bar `||`, or standard barline `|`) per row.
        let is_final = m_idx + 1 == total_measures;
        if ml.rep_end {
            let thick_x = ml.x_end - 0.28;
            let thin_x = thick_x - 0.27;
            for p_idx in 0..part_count {
                let ry = row_baselines[part_first_row[p_idx]];
                primitives.push(build_filled_circle(
                    thin_x - 0.30,
                    ry - 0.52,
                    0.10,
                    ColorRole::Ink,
                ));
                primitives.push(build_filled_circle(
                    thin_x - 0.30,
                    ry - 0.08,
                    0.10,
                    ColorRole::Ink,
                ));
                hit_regions.push((
                    RectSp::new(thin_x - 0.55, ry - 1.25, 1.15, 2.0),
                    HitTarget::RepeatBarline {
                        part_idx: p_idx,
                        measure_idx: m_idx,
                    },
                ));
            }
            for &ry in &row_baselines {
                let r_top = ry - 1.15;
                primitives.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(thin_x, r_top, 0.11, row_bar_h),
                    role: ColorRole::Ink,
                    pixel_snap_y: false,
                });
                primitives.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(thick_x, r_top, 0.28, row_bar_h),
                    role: ColorRole::Ink,
                    pixel_snap_y: false,
                });
            }
        } else if is_final {
            let thick_x = ml.x_end - 0.28;
            let thin_x = thick_x - 0.26;
            for &ry in &row_baselines {
                let r_top = ry - 1.15;
                primitives.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(thin_x, r_top, 0.11, row_bar_h),
                    role: ColorRole::Ink,
                    pixel_snap_y: false,
                });
                primitives.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(thick_x, r_top, 0.28, row_bar_h),
                    role: ColorRole::Ink,
                    pixel_snap_y: false,
                });
            }
        } else {
            for &ry in &row_baselines {
                primitives.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(ml.x_end - 0.055, ry - 1.15, 0.11, row_bar_h),
                    role: ColorRole::StaffLine,
                    pixel_snap_y: false,
                });
            }
        }
    }

    EngravedSystem {
        system_idx,
        measure_range,
        width_sp: usable_w,
        height_sp,
        primitives,
        hit_regions,
        measure_frames,
        beat_anchors,
    }
}

/// Draws a stacked Jianpu fractional time signature (`4 / 4`) with horizontal fraction bar.
fn draw_jianpu_time_sig(
    primitives: &mut Vec<DrawPrimitive>,
    x: f32,
    baseline_y: f32,
    num: u8,
    den: u8,
    size_sp: f32,
) {
    let ns = num.to_string();
    let ds = den.to_string();
    let nw = estimate_text_width_sp(&ns, size_sp).max(0.35);
    let dw = estimate_text_width_sp(&ds, size_sp).max(0.35);
    let bw = nw.max(dw) + 0.22;
    let cx = x + bw * 0.5;

    primitives.push(DrawPrimitive::TextLabel {
        pos_sp: PointSp::new(cx - nw * 0.5, baseline_y - 0.56),
        text: ns,
        size_sp,
        bold: true,
        italic: false,
        role: ColorRole::Ink,
    });
    primitives.push(DrawPrimitive::Rect {
        rect_sp: RectSp::new(x, baseline_y - 0.20, bw, 0.09),
        role: ColorRole::Ink,
        pixel_snap_y: true,
    });
    primitives.push(DrawPrimitive::TextLabel {
        pos_sp: PointSp::new(cx - dw * 0.5, baseline_y + 0.82),
        text: ds,
        size_sp,
        bold: true,
        italic: false,
        role: ColorRole::Ink,
    });
}

fn collect_part_spanners(
    doc: &ScoreDocument,
    p_idx: usize,
    m_layouts: &[MeasureXLayout],
    m_tp_x: &[HashMap<MusicalDuration, f32>],
) -> Vec<PendingSpannerBar> {
    let mut out = Vec::new();
    let (Some(first_ml), Some(last_ml)) = (m_layouts.first(), m_layouts.last()) else {
        return out;
    };
    let sys_start = first_ml.m_idx;
    let sys_end = last_ml.m_idx;

    for sp in &doc.spanners {
        if sp.part_idx != p_idx {
            continue;
        }
        let (Some((_, sm)), Some((_, em))) = (
            doc.locate_measure(sp.start_measure),
            doc.locate_measure(sp.end_measure),
        ) else {
            continue;
        };
        if em < sys_start || sm > sys_end {
            continue;
        }
        let clamped_sm = sm.max(sys_start);
        let clamped_em = em.min(sys_end);
        let Some(s_ml_idx) = m_layouts.iter().position(|ml| ml.m_idx == clamped_sm) else {
            continue;
        };
        let Some(e_ml_idx) = m_layouts.iter().position(|ml| ml.m_idx == clamped_em) else {
            continue;
        };
        let s_ml = &m_layouts[s_ml_idx];
        let e_ml = &m_layouts[e_ml_idx];
        let x_start = if sm >= sys_start {
            resolve_measure_beat_x(
                &m_tp_x[s_ml_idx],
                sp.start_beat,
                doc.effective_measure_duration(clamped_sm),
                s_ml.content_start_x,
                s_ml.x_end - 0.5,
            )
        } else {
            s_ml.x_start + 0.35
        };
        let x_end = if em <= sys_end {
            resolve_measure_beat_x(
                &m_tp_x[e_ml_idx],
                sp.end_beat,
                doc.effective_measure_duration(clamped_em),
                e_ml.content_start_x,
                e_ml.x_end - 0.35,
            )
        } else {
            e_ml.x_end - 0.25
        };
        out.push(PendingSpannerBar {
            kind: sp.kind,
            x_start,
            x_end: x_end.max(x_start + 0.6),
            show_start_label: sm >= sys_start,
            show_end_hook: em <= sys_end,
        });
    }
    out
}
