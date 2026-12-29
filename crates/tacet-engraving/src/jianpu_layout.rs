//! Headless resolution-independent Jianpu (numbered notation) engraving engine
//! and synchronized Five-Line Staff + Jianpu Dual View composition.

use std::sync::Arc;

use num_rational::Ratio;
use tacet_ir::{
    decompose_duration, decompose_tuplet, duration_to_quarters, EventKind, ScoreDocument,
};

use crate::layout::{engrave_score_with_mm_rests, estimate_text_width_sp};
use crate::types::{
    BeatAnchorSp, ColorRole, DrawPrimitive, EngraveOptions, EngravedScore, EngravedSystem,
    HitTarget, MeasureFrameSp, MusicFontTheme, NotationViewMode, PointSp, RectSp,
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

/// Standalone pure-Jianpu engraving in `StaffSpaces`.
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

    let max_bars_per_sys = ((usable_w - 6.0) / 14.0).floor().clamp(1.0, 4.0) as usize;
    let mut measure_starts = Vec::with_capacity(m_count + 1);
    let mut acc_q = 0.0f64;
    for m_idx in 0..m_count {
        measure_starts.push(acc_q);
        acc_q += duration_to_quarters(doc.effective_measure_duration(m_idx));
    }
    measure_starts.push(acc_q);

    let mut systems = Vec::new();
    let mut m_cursor = 0usize;
    let mut sys_idx = 0usize;
    while m_cursor < m_count {
        let header_w = if m_cursor == 0 { 7.6 } else { 4.8 };
        let avail_w = (usable_w - 1.6 - 1.4 - header_w).max(16.0);
        let mut take = 1usize;
        let mut req_w = jianpu_measure_min_width(doc, m_cursor);
        while take < max_bars_per_sys && m_cursor + take < m_count {
            let next_w = jianpu_measure_min_width(doc, m_cursor + take);
            if req_w + next_w > avail_w {
                break;
            }
            req_w += next_w;
            take += 1;
        }
        let end = (m_cursor + take).min(m_count);
        let range = m_cursor..end;
        let sys = build_jianpu_system(doc, sys_idx, range, &measure_starts, usable_w);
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

/// Synchronized Staff + Jianpu Dual View: every system displays the five-line staff above
/// with beat-aligned Jianpu directly underneath sharing unified `BeatAnchorSp` coordinates.
pub fn engrave_dual_score(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    viewport_width_sp: f32,
) -> EngravedScore {
    let mut score = engrave_score_with_mm_rests(doc, font_theme, viewport_width_sp, false);
    for sys_arc in &mut score.systems {
        let sys = Arc::make_mut(sys_arc);
        let max_chord_notes = max_jianpu_chord_notes(doc, sys.measure_range.clone());
        let extra_above = (max_chord_notes.saturating_sub(1) as f32) * 1.72;
        let y_base = sys.height_sp + 2.4 + extra_above;
        let j_height = append_jianpu_strip_for_system(doc, sys, y_base);
        sys.height_sp = y_base + j_height;
        // Extend playback cursor anchors downward across the paired Jianpu strip.
        for a in &mut sys.beat_anchors {
            a.bottom_y_sp = sys.height_sp - 0.9;
        }
    }
    score
}

fn jianpu_measure_min_width(doc: &ScoreDocument, m_idx: usize) -> f32 {
    let Some(measure) = doc.parts.first().and_then(|p| p.measures.get(m_idx)) else {
        return 12.0;
    };
    let key = doc.effective_key(0, m_idx);
    let mut sum_slot_w = 0.0f32;
    if let Some(v) = measure.voices.first() {
        for (e_idx, &eid) in v.events.iter().enumerate() {
            let mut slot_w = 1.65f32;
            if let Some(ev) = doc.events.get(eid) {
                for p in ev.kind.pitches() {
                    let (_, _, alter) = key.movable_do_from_pitch(p);
                    if alter != 0 {
                        slot_w = slot_w.max(2.15);
                    }
                }
            }
            for lyr in measure.lyrics.iter().filter(|l| l.event_index == e_idx) {
                let lw = estimate_text_width_sp(&lyr.text, 1.18)
                    + if lyr.hyphenated { 0.55 } else { 0.0 }
                    + 0.45;
                slot_w = slot_w.max(lw);
            }
            sum_slot_w += slot_w;
        }
    }
    let chord_w: f32 = measure
        .chords
        .iter()
        .map(|c| estimate_text_width_sp(&c.text, 1.25) + 1.0)
        .sum();
    (sum_slot_w + 1.8).max(chord_w + 1.4).max(10.0)
}

fn max_jianpu_chord_notes(doc: &ScoreDocument, range: std::ops::Range<usize>) -> usize {
    let Some(part) = doc.parts.first() else {
        return 1;
    };
    let mut max_n = 1usize;
    for m_idx in range {
        if let Some(m) = part.measures.get(m_idx) {
            if let Some(v) = m.voices.first() {
                for &eid in &v.events {
                    if let Some(ev) = doc.events.get(eid) {
                        max_n = max_n.max(ev.kind.pitches().len());
                    }
                }
            }
        }
    }
    max_n
}

fn max_jianpu_lyric_rows(doc: &ScoreDocument, range: std::ops::Range<usize>) -> usize {
    let Some(part) = doc.parts.first() else {
        return 0;
    };
    let mut max_rows = 0usize;
    for m_idx in range {
        if let Some(m) = part.measures.get(m_idx) {
            let mut per_ev: std::collections::HashMap<usize, usize> =
                std::collections::HashMap::new();
            for lyr in &m.lyrics {
                let c = per_ev.entry(lyr.event_index).or_insert(0);
                *c += 1;
                max_rows = max_rows.max(*c);
            }
        }
    }
    max_rows
}

fn build_jianpu_system(
    doc: &ScoreDocument,
    system_idx: usize,
    measure_range: std::ops::Range<usize>,
    measure_starts: &[f64],
    usable_w: f32,
) -> EngravedSystem {
    let part = &doc.parts[0];
    let left_pad = 1.6f32;
    let header_w = if measure_range.start == 0 { 7.6 } else { 4.8 };
    let num_bars = measure_range.len().max(1);
    let inner_w = (usable_w - left_pad - 1.4 - header_w).max(16.0);
    let bar_w = inner_w / (num_bars as f32);

    let has_chords = measure_range
        .clone()
        .any(|i| part.measures.get(i).is_some_and(|m| !m.chords.is_empty()));
    let max_lyric_rows = max_jianpu_lyric_rows(doc, measure_range.clone());
    let has_lyrics = max_lyric_rows > 0;
    let max_chord_notes = max_jianpu_chord_notes(doc, measure_range.clone());
    let extra_chord_above = (max_chord_notes.saturating_sub(1) as f32) * 1.72;

    let base_y = (if has_chords { 5.2 } else { 3.4 }) + extra_chord_above;
    let bottom_pad = if has_lyrics {
        2.5 + (max_lyric_rows as f32) * 1.55
    } else {
        3.2
    };
    let height_sp = base_y + bottom_pad;

    let mut primitives = Vec::new();
    let mut hit_regions = Vec::new();
    let mut measure_frames = Vec::new();
    let mut beat_anchors = Vec::new();

    // Key header (`1 = C`) and optional time signature on first system.
    let key = doc.effective_key(0, measure_range.start);
    let key_lbl = format!("1 = {}", key.display_name());
    primitives.push(DrawPrimitive::TextLabel {
        pos_sp: PointSp::new(left_pad, base_y),
        text: key_lbl,
        size_sp: 1.35,
        bold: true,
        italic: false,
        role: ColorRole::Ink,
    });
    hit_regions.push((
        RectSp::new(left_pad - 0.15, base_y - 1.3, 3.6, 1.8),
        HitTarget::KeySignature {
            part_idx: 0,
            measure_idx: measure_range.start,
        },
    ));
    if measure_range.start == 0 {
        let ts = doc.effective_time(0, 0);
        primitives.push(DrawPrimitive::TextLabel {
            pos_sp: PointSp::new(left_pad + 4.55, base_y - 0.55),
            text: format!("{}", ts.num),
            size_sp: 1.0,
            bold: true,
            italic: false,
            role: ColorRole::Ink,
        });
        primitives.push(DrawPrimitive::TextLabel {
            pos_sp: PointSp::new(left_pad + 4.55, base_y + 0.55),
            text: format!("{}", ts.den),
            size_sp: 1.0,
            bold: true,
            italic: false,
            role: ColorRole::Ink,
        });
        hit_regions.push((
            RectSp::new(left_pad + 4.25, base_y - 1.5, 1.5, 2.4),
            HitTarget::TimeSignature {
                part_idx: 0,
                measure_idx: 0,
            },
        ));
    }

    let mut cur_x = left_pad + header_w;
    for m_idx in measure_range.clone() {
        let Some(measure) = part.measures.get(m_idx) else {
            continue;
        };
        let x_start = cur_x;
        let x_end = cur_x + bar_w;
        // Left barline
        primitives.push(DrawPrimitive::Rect {
            rect_sp: RectSp::new(x_start, base_y - 1.15, 0.11, 1.65),
            role: ColorRole::StaffLine,
            pixel_snap_y: false,
        });

        measure_frames.push(MeasureFrameSp {
            part_idx: 0,
            measure_id: measure.id,
            measure_idx: m_idx,
            bounds_sp: RectSp::new(x_start, base_y - 1.6, bar_w, 3.0),
            staff_top_y_sp: base_y - 1.2,
            clef: doc.effective_clef(0, m_idx),
        });
        hit_regions.push((
            RectSp::new(x_start, base_y - 1.6, bar_w, 3.0),
            HitTarget::Measure {
                part_idx: 0,
                measure_id: measure.id,
                measure_idx: m_idx,
            },
        ));

        let m_start_q = measure_starts.get(m_idx).copied().unwrap_or(0.0);
        let m_dur_q = duration_to_quarters(doc.effective_measure_duration(m_idx)).max(0.25);
        draw_jianpu_measure_content(
            doc,
            0,
            m_idx,
            x_start + 0.5,
            (bar_w - 1.0).max(2.0),
            base_y,
            has_chords,
            has_lyrics,
            m_start_q,
            m_dur_q,
            &mut primitives,
            &mut hit_regions,
            &mut beat_anchors,
            1.1,
            height_sp - 0.8,
        );

        cur_x = x_end;
    }

    // Final closing barline
    primitives.push(DrawPrimitive::Rect {
        rect_sp: RectSp::new(cur_x, base_y - 1.15, 0.14, 1.65),
        role: ColorRole::Ink,
        pixel_snap_y: false,
    });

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

/// Renders a synchronized Jianpu strip aligned underneath an already-engraved five-line system.
fn append_jianpu_strip_for_system(
    doc: &ScoreDocument,
    sys: &mut EngravedSystem,
    y_base: f32,
) -> f32 {
    if doc.parts.is_empty() {
        return 0.0;
    }
    let key = doc.effective_key(0, sys.measure_range.start);
    sys.primitives.push(DrawPrimitive::TextLabel {
        pos_sp: PointSp::new(1.4, y_base + 0.4),
        text: format!("1={}", key.display_name()),
        size_sp: 1.02,
        bold: true,
        italic: false,
        role: ColorRole::MeasureNumber,
    });

    for m_idx in sys.measure_range.clone() {
        let Some(frame) = sys.measure_frame(0, m_idx) else {
            continue;
        };
        let x0 = frame.bounds_sp.x;
        let w = frame.bounds_sp.w;
        sys.primitives.push(DrawPrimitive::Rect {
            rect_sp: RectSp::new(x0, y_base - 0.85, 0.08, 1.5),
            role: ColorRole::Subtle,
            pixel_snap_y: false,
        });
        let mut dummy_anchors = Vec::new();
        draw_jianpu_measure_content(
            doc,
            0,
            m_idx,
            x0 + 0.45,
            (w - 0.9).max(1.5),
            y_base + 0.4,
            false,
            false,
            0.0,
            duration_to_quarters(doc.effective_measure_duration(m_idx)).max(0.25),
            &mut sys.primitives,
            &mut sys.hit_regions,
            &mut dummy_anchors,
            0.0,
            0.0,
        );
    }

    2.45
}

#[allow(clippy::too_many_arguments)]
fn draw_jianpu_measure_content(
    doc: &ScoreDocument,
    p_idx: usize,
    m_idx: usize,
    content_x: f32,
    content_w: f32,
    base_y: f32,
    draw_chords: bool,
    draw_lyrics: bool,
    m_start_q: f64,
    m_dur_q: f64,
    primitives: &mut Vec<DrawPrimitive>,
    hit_regions: &mut Vec<(RectSp, HitTarget)>,
    beat_anchors: &mut Vec<BeatAnchorSp>,
    anchor_top_y: f32,
    anchor_bot_y: f32,
) {
    let Some(measure) = doc.parts.get(p_idx).and_then(|p| p.measures.get(m_idx)) else {
        return;
    };
    let key = doc.effective_key(p_idx, m_idx);
    let clef = doc.effective_clef(p_idx, m_idx);

    if draw_chords {
        let max_notes = max_jianpu_chord_notes(doc, m_idx..(m_idx + 1));
        let chord_y = base_y - (max_notes.saturating_sub(1) as f32) * 1.72 - 2.4;
        for (c_idx, chord) in measure.chords.iter().enumerate() {
            let frac = (duration_to_quarters(chord.beat_offset) / m_dur_q).clamp(0.0, 0.92) as f32;
            let cx = content_x + frac * content_w;
            let cw = estimate_text_width_sp(&chord.text, 1.25).max(1.4);
            primitives.push(DrawPrimitive::TextLabel {
                pos_sp: PointSp::new(cx, chord_y),
                text: chord.text.clone(),
                size_sp: 1.25,
                bold: true,
                italic: false,
                role: ColorRole::ChordSymbol,
            });
            hit_regions.push((
                RectSp::new(cx - 0.1, chord_y - 1.3, cw + 0.2, 1.5),
                HitTarget::ChordSymbol {
                    part_idx: p_idx,
                    measure_idx: m_idx,
                    chord_idx: c_idx,
                },
            ));
        }
    }

    let Some(voice) = measure.voices.first() else {
        return;
    };

    // Precompute non-overlapping elastic X coordinates and adaptive font scale so dense bars
    // (16th/32nd/128th runs or long lyric syllables) never collide horizontally or overflow.
    struct JianpuSlot {
        e_idx: usize,
        ev_id: tacet_ir::EventId,
        off_q: f64,
        dur_q: f64,
        min_w: f32,
        x: f32,
        span: f32,
    }
    let mut slots: Vec<JianpuSlot> = Vec::with_capacity(voice.events.len());
    let mut offset = Ratio::new(0, 1);
    for (e_idx, &ev_id) in voice.events.iter().enumerate() {
        let Some(ev) = doc.events.get(ev_id) else {
            continue;
        };
        let off_q = duration_to_quarters(offset);
        let dur_q = duration_to_quarters(ev.duration);
        let mut min_w = 1.05f32;
        for pitch in ev.kind.pitches() {
            let (deg, _, alter) = key.movable_do_from_pitch(pitch);
            let mut lbl = String::new();
            if alter > 0 {
                lbl.push('#');
            } else if alter < 0 {
                lbl.push('b');
            }
            lbl.push_str(&deg.to_string());
            min_w = min_w.max(estimate_text_width_sp(&lbl, 1.4) + 0.35);
        }
        if draw_lyrics {
            for lyr in measure.lyrics.iter().filter(|l| l.event_index == e_idx) {
                let txt = if lyr.hyphenated {
                    format!("{}-", lyr.text)
                } else {
                    lyr.text.clone()
                };
                min_w = min_w.max(estimate_text_width_sp(&txt, 1.18) + 0.35);
            }
        }
        slots.push(JianpuSlot {
            e_idx,
            ev_id,
            off_q,
            dur_q,
            min_w,
            x: content_x,
            span: min_w,
        });
        offset += ev.duration;
    }

    let total_min_w: f32 = slots.iter().map(|s| s.min_w).sum();
    let text_scale = if total_min_w > content_w && total_min_w > 0.01 {
        (content_w / total_min_w).clamp(0.32, 1.0)
    } else {
        1.0
    };
    let num_size_sp = 1.4 * text_scale;
    let lyr_size_sp = 1.18 * text_scale;
    let chord_step_y = (1.72 * text_scale).max(num_size_sp * 1.16);

    // Distribute extra width proportionally to musical duration while guaranteeing >= min_w * text_scale.
    let base_total = total_min_w * text_scale;
    let extra_w = (content_w - base_total).max(0.0);
    let total_dur_q: f64 = slots.iter().map(|s| s.dur_q).sum::<f64>().max(0.01);
    let mut cur_slot_x = content_x;
    for sl in &mut slots {
        let w = sl.min_w * text_scale + extra_w * ((sl.dur_q / total_dur_q) as f32);
        sl.x = cur_slot_x;
        sl.span = w;
        cur_slot_x += w;
    }

    for sl in &slots {
        let e_idx = sl.e_idx;
        let ev_id = sl.ev_id;
        let Some(ev) = doc.events.get(ev_id) else {
            continue;
        };
        let off_q = sl.off_q;
        let x = sl.x;

        if anchor_bot_y > anchor_top_y {
            beat_anchors.push(BeatAnchorSp {
                global_quarter_beat: m_start_q + off_q,
                x_sp: x,
                top_y_sp: anchor_top_y,
                bottom_y_sp: anchor_bot_y,
            });
        }

        let (denom, dots) = decompose_duration(ev.duration)
            .or_else(|| decompose_tuplet(ev.duration).map(|(d, _, _)| (d, 0)))
            .unwrap_or((4, ev.dots));

        let pitches = ev.kind.pitches();
        let draw_lines = match denom {
            8 => 1,
            16 => 2,
            32 | 64 => 3,
            _ => 0,
        };

        if pitches.is_empty() {
            primitives.push(DrawPrimitive::TextLabel {
                pos_sp: PointSp::new(x, base_y),
                text: "0".to_owned(),
                size_sp: num_size_sp,
                bold: false,
                italic: false,
                role: ColorRole::Ink,
            });
        } else {
            for (k, pitch) in pitches.iter().enumerate() {
                let (deg, oct_off, alter) = key.movable_do_from_pitch(*pitch);
                let vy = base_y - (k as f32) * chord_step_y;
                let mut label = String::new();
                if alter > 0 {
                    label.push('#');
                } else if alter < 0 {
                    label.push('b');
                }
                label.push_str(&deg.to_string());
                primitives.push(DrawPrimitive::TextLabel {
                    pos_sp: PointSp::new(x, vy),
                    text: label,
                    size_sp: num_size_sp,
                    bold: false,
                    italic: false,
                    role: ColorRole::Ink,
                });
                // Octave dots above or below numeral.
                if oct_off > 0 {
                    for o in 0..(oct_off as usize).min(2) {
                        primitives.push(DrawPrimitive::Rect {
                            rect_sp: RectSp::new(
                                x + 0.32 * text_scale,
                                vy - 1.38 * text_scale - (o as f32) * 0.35 * text_scale,
                                0.22 * text_scale,
                                0.22 * text_scale,
                            ),
                            role: ColorRole::Ink,
                            pixel_snap_y: false,
                        });
                    }
                } else if oct_off < 0 {
                    let line_pad = (draw_lines as f32) * 0.26 * text_scale;
                    for o in 0..((-oct_off) as usize).min(2) {
                        primitives.push(DrawPrimitive::Rect {
                            rect_sp: RectSp::new(
                                x + 0.32 * text_scale,
                                vy + 0.28 * text_scale + line_pad + (o as f32) * 0.35 * text_scale,
                                0.22 * text_scale,
                                0.22 * text_scale,
                            ),
                            role: ColorRole::Ink,
                            pixel_snap_y: false,
                        });
                    }
                }
            }
        }

        // Duration underlines (`_`, `=`, `===`).
        for ul in 0..draw_lines {
            primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(
                    x - 0.05 * text_scale,
                    base_y + 0.18 + (ul as f32) * 0.24,
                    (0.98 * text_scale).min(sl.span * 0.85),
                    0.09,
                ),
                role: ColorRole::Ink,
                pixel_snap_y: true,
            });
        }

        // Augmentation dot (`.`).
        if dots > 0 && denom >= 4 {
            primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(
                    x + (1.05 * text_scale).min(sl.span * 0.8),
                    base_y - 0.42,
                    0.2 * text_scale,
                    0.2 * text_scale,
                ),
                role: ColorRole::Ink,
                pixel_snap_y: false,
            });
        }

        // Sustain dashes (`-`) for half / dotted-half / whole notes.
        let extra_dashes = if pitches.is_empty() {
            0
        } else {
            match (denom, dots) {
                (1, _) => 3,
                (2, 1) => 2,
                (2, 0) => 1,
                _ => 0,
            }
        };
        if extra_dashes > 0 {
            let slot_span = sl.span;
            for d in 1..=extra_dashes {
                let dx = x + slot_span * (d as f32 / (extra_dashes + 1) as f32);
                primitives.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(
                        dx - 0.25 * text_scale,
                        base_y - 0.45,
                        0.65 * text_scale,
                        0.11,
                    ),
                    role: ColorRole::Ink,
                    pixel_snap_y: true,
                });
            }
        }

        hit_regions.push((
            RectSp::new(x - 0.2, base_y - 1.35, 1.35 * text_scale, 1.9),
            HitTarget::Note {
                part_idx: p_idx,
                measure_id: measure.id,
                measure_idx: m_idx,
                voice_idx: 0,
                event_idx: e_idx,
                event_id: ev_id,
                staff_top_y_sp: base_y - 1.2,
                clef,
            },
        ));

        if draw_lyrics {
            let mut verse_lyrs: Vec<_> = measure
                .lyrics
                .iter()
                .filter(|l| l.event_index == e_idx)
                .collect();
            verse_lyrs.sort_by_key(|l| l.verse);
            for (row, lyr) in verse_lyrs.into_iter().enumerate() {
                let ly = base_y + 1.85 + (row as f32) * 1.45;
                primitives.push(DrawPrimitive::TextLabel {
                    pos_sp: PointSp::new(x, ly),
                    text: if lyr.hyphenated {
                        format!("{}-", lyr.text)
                    } else {
                        lyr.text.clone()
                    },
                    size_sp: lyr_size_sp,
                    bold: false,
                    italic: false,
                    role: ColorRole::Lyric,
                });
            }
        }
    }

    // Ignore empty `EventKind` warnings in future edits.
    let _ = EventKind::Rest;
}
