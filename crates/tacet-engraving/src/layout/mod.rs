mod beaming;
mod glyphs;
mod multirest;
mod sizing;

use std::collections::{HashMap, HashSet};
use std::sync::Arc;

use num_rational::Ratio;
use smufl::Glyph;
use tacet_ir::{
    decompose_duration, decompose_tuplet, drum_notation_spec, duration_to_quarters,
    resolve_guitar_tab_frets_for_tuning, standard_guitar_chord_fretboard, ArticulationSet,
    ChordFretboard, Clef, DiatonicStep, DrumHeadStyle, DynamicMark, EventId, EventKind,
    GuitarSlideKind, MusicalDuration, NavigationMark, NoteData, OrnamentSet, Pitch, ScoreDocument,
    SlurRole, SpannerKind,
};

use crate::fonts::{smufl_glyph_bbox, EngravingMetrics};
use crate::types::{
    BeatAnchorSp, ColorRole, DrawPrimitive, EngravedScore, EngravedSystem, HitTarget,
    MeasureFrameSp, MusicFontTheme, PathCmdSp, PointSp, RectSp,
};

use self::beaming::{draw_stems_and_beams, draw_tuplet_markings, PlacedNoteInfo};
use self::glyphs::{
    accidental_glyph, build_slanted_ribbon, draw_articulations, draw_chord_fretboard_diagram,
    draw_clef_for_strings, draw_guitar_octave_treble_clef, draw_key_signature, draw_ledger_lines,
    draw_time_signature_for_clef, drum_notehead_glyph, drum_notehead_width, drum_stem_anchor_y,
    emit_ghost_parens, emit_tab_bend_arrow, emit_tab_brush_arrow, emit_tab_dead_note_glyph,
    emit_tab_fret_numeral, emit_tab_harmonic_chevrons, emit_vibrato_wave, format_capo_roman,
    rest_glyph_and_y,
};
pub(crate) use self::glyphs::{build_ensemble_bracket, build_grand_staff_brace, build_tapered_arc};
use self::multirest::collapse_mm_rests_in_system;
use self::sizing::{
    assign_accidental_columns, break_into_systems, effective_upper_clef, left_indent_for_parts,
    size_measure, staff_height_for_part_clef, staff_pos_to_y, system_preamble_width_sp,
    tab_staff_height_sp, tab_string_y_for_count, upper_staff_display_pitch, MeasureSizing,
    RIGHT_MARGIN_SP, STAFF_HEIGHT_SP, TAB_LINE_STEP_SP,
};
pub(crate) use self::sizing::{
    estimate_text_width_sp, primitive_y_extents, shift_primitive_y, shift_rect_y, MeasureXLayout,
};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum DualStripMode {
    None,
    Jianpu,
    Tab,
}

/// Emits `N` (`4..=8`) horizontal guitar/bass TAB string lines interrupted cleanly around fret
/// numerals, technique symbols, TAB clef emblems, and rests so string ink never strikes through ink.
fn emit_interrupted_tab_string_lines(
    primitives: &mut Vec<DrawPrimitive>,
    left_x: f32,
    right_x: f32,
    staff_top_y: f32,
    line_thickness: f32,
    cutouts: &[Vec<(f32, f32)>],
) {
    for (s_idx, raw_cuts) in cutouts.iter().enumerate() {
        let y = staff_top_y + (s_idx as f32) * TAB_LINE_STEP_SP - line_thickness * 0.5;
        let mut intervals: Vec<(f32, f32)> = raw_cuts
            .iter()
            .filter_map(|&(a, b)| {
                let lo = a.max(left_x);
                let hi = b.min(right_x);
                (hi > lo + 1e-3).then_some((lo, hi))
            })
            .collect();
        intervals.sort_by(|a, b| a.0.total_cmp(&b.0));

        let mut merged: Vec<(f32, f32)> = Vec::with_capacity(intervals.len());
        for (lo, hi) in intervals {
            if let Some(last) = merged.last_mut() {
                if lo <= last.1 + 0.04 {
                    last.1 = last.1.max(hi);
                    continue;
                }
            }
            merged.push((lo, hi));
        }

        let mut seg_x = left_x;
        for (cut_lo, cut_hi) in merged {
            if cut_lo - seg_x > 0.08 {
                primitives.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(seg_x, y, cut_lo - seg_x, line_thickness),
                    role: ColorRole::StaffLine,
                    pixel_snap_y: true,
                });
            }
            seg_x = seg_x.max(cut_hi);
        }
        if right_x - seg_x > 0.08 {
            primitives.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(seg_x, y, right_x - seg_x, line_thickness),
                role: ColorRole::StaffLine,
                pixel_snap_y: true,
            });
        }
    }
}

/// Records tight horizontal string cutouts for every SMuFL glyph in `slice` that intersects
/// any of the `N` TAB string lines (`tab_top_y + s * TAB_LINE_STEP_SP`).
fn add_glyph_tab_cutouts(
    slice: &[DrawPrimitive],
    font_theme: MusicFontTheme,
    tab_top_y: f32,
    pad_x: f32,
    cutouts: &mut [Vec<(f32, f32)>],
) {
    for pr in slice {
        if let DrawPrimitive::SmuflGlyph {
            pos_sp,
            codepoint,
            scale,
            ..
        } = *pr
        {
            if let Some(bb) = smufl_glyph_bbox(font_theme, codepoint, pos_sp, scale) {
                for (s, slot) in cutouts.iter_mut().enumerate() {
                    let sy = tab_top_y + (s as f32) * TAB_LINE_STEP_SP;
                    if sy >= bb.y - 0.18 && sy <= bb.y + bb.h + 0.18 {
                        slot.push((bb.x - pad_x, bb.x + bb.w + pad_x));
                    }
                }
            }
        }
    }
}

/// Records horizontal string cutouts for any TAB string line intersected by a text badge bbox.
fn add_text_tab_cutouts(
    x_left: f32,
    baseline_y: f32,
    width_sp: f32,
    size_sp: f32,
    tab_top_y: f32,
    pad_x: f32,
    cutouts: &mut [Vec<(f32, f32)>],
) {
    let y0 = baseline_y - size_sp * 0.92;
    let y1 = baseline_y + size_sp * 0.25;
    for (s, slot) in cutouts.iter_mut().enumerate() {
        let sy = tab_top_y + (s as f32) * TAB_LINE_STEP_SP;
        if sy >= y0 - 0.16 && sy <= y1 + 0.16 {
            slot.push((x_left - pad_x, x_left + width_sp + pad_x));
        }
    }
}

/// Emits a TAB slur arc (same-string corridor or above-String-1 arch) with optional `"H"`/`"P"`
/// hammer-on / pull-off badge, registering any needed string cutouts so the badge never collides.
#[allow(clippy::too_many_arguments)]
fn emit_tab_slur_with_hopo(
    primitives: &mut Vec<DrawPrimitive>,
    start_cx: f32,
    start_ink_r: f32,
    start_str: u8,
    start_seq: usize,
    start_hp: bool,
    start_fret: u8,
    cur_cx: f32,
    cur_min_fx: f32,
    cur_top_str: u8,
    cur_seq: usize,
    cur_top_fret: u8,
    tab_strings: usize,
    event_id: EventId,
    cutouts: &mut [Vec<(f32, f32)>],
) {
    let same_adjacent = start_str == cur_top_str && cur_seq == start_seq + 1;
    let (arc_x0, arc_x1, apex_y) = if same_adjacent {
        let sy = tab_string_y_for_count(0.0, cur_top_str, tab_strings);
        let x0 = start_ink_r + 0.10;
        let x1 = (cur_min_fx - 0.10).max(x0 + 0.35);
        primitives.push(build_tapered_arc(
            PointSp::new(x0, sy - 0.20),
            PointSp::new(x1, sy - 0.20),
            -0.30,
            Some(event_id),
        ));
        (x0, x1, sy - 0.62)
    } else {
        primitives.push(build_tapered_arc(
            PointSp::new(start_cx, -0.88),
            PointSp::new(cur_cx, -0.88),
            -0.72,
            Some(event_id),
        ));
        (start_cx, cur_cx, -1.68)
    };
    if start_hp {
        let lbl = if cur_top_fret >= start_fret { "H" } else { "P" };
        let sz = if same_adjacent && cur_top_str >= 2 {
            0.68
        } else {
            0.76
        };
        let lw = estimate_text_width_sp(lbl, sz);
        let bx = (arc_x0 + arc_x1) * 0.5 - lw * 0.5;
        let by = apex_y - 0.30;
        primitives.push(DrawPrimitive::TextLabel {
            pos_sp: PointSp::new(bx, by),
            text: lbl.to_owned(),
            size_sp: sz,
            bold: true,
            italic: false,
            role: ColorRole::Ink,
        });
        add_text_tab_cutouts(bx, by, lw, sz, 0.0, 0.16, cutouts);
    }
}

/// Computes symmetric repeat dot Y offsets for an `N`-string TAB staff.
fn tab_repeat_dot_ys(staff_y: f32, tab_strings: usize) -> [f32; 2] {
    let tab_h = tab_staff_height_sp(tab_strings);
    let mid = tab_h * 0.5;
    let sep = (tab_h * 0.20).clamp(0.68, 1.35);
    [staff_y + mid - sep, staff_y + mid + sep]
}

/// Inspects the last event of every voice in `first_m_idx - 1` for part `p_idx` to detect
/// per-string incoming ties across a system break.
fn collect_incoming_tab_ties(
    doc: &ScoreDocument,
    p_idx: usize,
    first_m_idx: usize,
    apply_part_transposition: bool,
) -> HashMap<(usize, u8), u8> {
    let mut incoming = HashMap::new();
    if first_m_idx == 0 {
        return incoming;
    }
    let prev_m_idx = first_m_idx - 1;
    let Some(prev_m) = doc
        .parts
        .get(p_idx)
        .and_then(|p| p.measures.get(prev_m_idx))
    else {
        return incoming;
    };
    let semi = if apply_part_transposition {
        doc.parts[p_idx].transposition_semitones
    } else {
        0
    };
    let key = doc.effective_key(p_idx, prev_m_idx);
    for (v_idx, voice) in prev_m.voices.iter().enumerate() {
        let Some(&last_ev_id) = voice.events.last() else {
            continue;
        };
        let Some(ev) = doc.events.get(last_ev_id) else {
            continue;
        };
        let raw_notes: Vec<NoteData> = match &ev.kind {
            EventKind::Rest => Vec::new(),
            EventKind::Note(n) => vec![*n],
            EventKind::Chord(notes) => notes.clone(),
        }
        .into_iter()
        .map(|mut n| {
            if semi != 0 {
                n.pitch = key.spell_transposed_pitch(n.pitch, semi);
            }
            n
        })
        .collect();
        if raw_notes.is_empty() {
            continue;
        }
        let part = &doc.parts[p_idx];
        let frets = resolve_guitar_tab_frets_for_tuning(
            &raw_notes,
            part.effective_string_tuning(),
            part.capo_fret,
        );
        for ((orig_idx, nd), fp) in raw_notes.iter().enumerate().zip(frets) {
            if ev.is_note_tied(orig_idx) {
                incoming.insert((v_idx, nd.pitch.to_midi()), fp.string);
            }
        }
    }
    incoming
}

/// Appends a notehead-aligned stemless 6-string Guitar TAB strip directly underneath a pitched
/// 5-line part inside PASS 1 (part-local Y where the upper 5-line staff top is `0.0`).
#[allow(clippy::too_many_arguments)]
fn append_aligned_dual_tab_for_part(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    metrics: &EngravingMetrics,
    p_idx: usize,
    measure_layouts: &[MeasureXLayout],
    measure_tp_x: &[HashMap<MusicalDuration, f32>],
    left_indent: f32,
    actual_system_right: f32,
    total_measures: usize,
    current_part_max_y: f32,
    part_primitives: &mut Vec<DrawPrimitive>,
    part_hits: &mut Vec<(RectSp, HitTarget)>,
) -> f32 {
    if measure_layouts.is_empty() || p_idx >= doc.parts.len() {
        return current_part_max_y;
    }
    let tab_strings = doc.parts[p_idx].effective_string_count();
    let tab_h = tab_staff_height_sp(tab_strings);
    let mut local_prims: Vec<DrawPrimitive> = Vec::new();
    let mut local_hits: Vec<(RectSp, HitTarget)> = Vec::new();
    let mut cutouts: Vec<Vec<(f32, f32)>> = vec![Vec::new(); tab_strings];

    // TAB clef emblem at left preamble (in strip-local Y where String 1 is 0.0).
    let clef_x = left_indent + 0.7;
    let clef_start = local_prims.len();
    draw_clef_for_strings(&mut local_prims, Clef::Tab, tab_strings, clef_x, 0.0, 1.0);
    add_glyph_tab_cutouts(
        &local_prims[clef_start..],
        font_theme,
        0.0,
        0.18,
        &mut cutouts,
    );

    let mut incoming_ties = collect_incoming_tab_ties(doc, p_idx, measure_layouts[0].m_idx, true);
    let mut open_ties: HashMap<(usize, u8), (f32, u8)> = HashMap::new();
    let mut open_slur: HashMap<usize, (f32, f32, u8, usize, bool, u8)> = HashMap::new();
    let mut prev_slide: HashMap<(usize, u8), (f32, u8, GuitarSlideKind)> = HashMap::new();
    let mut voice_seq: HashMap<usize, usize> = HashMap::new();

    // Optically centered SMuFL lining-figure fret numbers + per-string ties & slurs synchronized
    // to the upper 5-line notehead X positions.
    for (ml_idx, ml) in measure_layouts.iter().enumerate() {
        let m_idx = ml.m_idx;
        let tp_x = &measure_tp_x[ml_idx];
        let Some(measure) = doc.parts[p_idx].measures.get(m_idx) else {
            continue;
        };
        for (v_idx, voice) in measure.voices.iter().enumerate() {
            let mut offset = Ratio::new(0, 1);
            for (e_idx, &ev_id) in voice.events.iter().enumerate() {
                let Some(ev) = doc.events.get(ev_id) else {
                    continue;
                };
                let seq = {
                    let entry = voice_seq.entry(v_idx).or_insert(0);
                    let cur = *entry;
                    *entry += 1;
                    cur
                };
                let x = tp_x.get(&offset).copied().unwrap_or(ml.content_start_x);
                let semi = doc.parts[p_idx].transposition_semitones;
                let raw_notes: Vec<NoteData> = match &ev.kind {
                    EventKind::Rest => Vec::new(),
                    EventKind::Note(n) => vec![*n],
                    EventKind::Chord(notes) => notes.clone(),
                }
                .into_iter()
                .map(|mut n| {
                    if semi != 0 {
                        let key = doc.effective_key(p_idx, m_idx);
                        n.pitch = key.spell_transposed_pitch(n.pitch, semi);
                    }
                    n
                })
                .collect();
                if !raw_notes.is_empty() {
                    let part_ref = &doc.parts[p_idx];
                    let frets = resolve_guitar_tab_frets_for_tuning(
                        &raw_notes,
                        part_ref.effective_string_tuning(),
                        part_ref.capo_fret,
                    );
                    let col_cx = x + 0.58;
                    let mut min_fx = col_cx - 0.45;
                    let mut max_fx = col_cx + 0.45;
                    let mut min_fy = f32::MAX;
                    let mut max_fy = f32::MIN;
                    let (top_string, top_fret) = frets
                        .iter()
                        .min_by_key(|fp| fp.string)
                        .map(|fp| (fp.string, fp.fret))
                        .unwrap_or((1, 0));
                    let has_hp_start = raw_notes.iter().any(|n| n.technique.hammer_pull);
                    let has_bend = raw_notes.iter().any(|n| n.technique.bend_quarter_tones > 0);
                    let has_tap = raw_notes.iter().any(|n| n.technique.tap);
                    let has_vibrato = raw_notes.iter().any(|n| n.technique.vibrato);
                    let beat_brush = raw_notes.iter().find_map(|n| n.technique.brush);
                    let mut min_note_sy = f32::MAX;
                    let mut max_note_sy = f32::MIN;

                    for ((orig_idx, nd), fp) in raw_notes.iter().enumerate().zip(&frets) {
                        let sy = tab_string_y_for_count(0.0, fp.string, tab_strings);
                        let (mut ink_l, mut ink_r) = if nd.technique.dead_note {
                            emit_tab_dead_note_glyph(
                                &mut local_prims,
                                font_theme,
                                col_cx,
                                sy,
                                ev_id,
                            )
                        } else {
                            let (dl, dr) = emit_tab_fret_numeral(
                                &mut local_prims,
                                font_theme,
                                fp.fret,
                                col_cx,
                                sy,
                                ev_id,
                            );
                            if nd.technique.harmonic.is_some() {
                                emit_tab_harmonic_chevrons(&mut local_prims, dl, dr, sy, ev_id)
                            } else {
                                (dl, dr)
                            }
                        };
                        if nd.technique.ghost_note {
                            let (gl, gr) = emit_ghost_parens(
                                &mut local_prims,
                                ink_l,
                                ink_r,
                                sy,
                                0.44,
                                0.14,
                                ev_id,
                            );
                            ink_l = gl;
                            ink_r = gr;
                        }
                        min_fx = min_fx.min(ink_l);
                        max_fx = max_fx.max(ink_r);
                        min_note_sy = min_note_sy.min(sy);
                        max_note_sy = max_note_sy.max(sy);
                        min_fy = min_fy.min(sy - 0.62);
                        max_fy = max_fy.max(sy + 0.62);
                        let s_idx = (fp.string.saturating_sub(1) as usize).min(tab_strings - 1);
                        cutouts[s_idx].push((ink_l - 0.18, ink_r + 0.18));

                        // Incoming slide ribbon `/` or `\` from the previous beat on this string.
                        if let Some((prev_r, prev_fret, sl_kind)) =
                            prev_slide.remove(&(v_idx, fp.string))
                        {
                            let sx0 = prev_r + 0.20;
                            let sx1 = ink_l - 0.20;
                            if sx1 - sx0 >= 0.24 {
                                let up = fp.fret > prev_fret
                                    || (fp.fret == prev_fret && sl_kind.is_up());
                                let (y0, y1) = if up {
                                    (sy + 0.28, sy - 0.28)
                                } else {
                                    (sy - 0.28, sy + 0.28)
                                };
                                local_prims.push(build_slanted_ribbon(
                                    sx0,
                                    y0,
                                    sx1,
                                    y1,
                                    0.10,
                                    Some(ev_id),
                                ));
                                cutouts[s_idx].push((sx0 - 0.16, sx1 + 0.16));
                            }
                        }
                        if let Some(sl_kind) = nd.technique.slide {
                            prev_slide.insert((v_idx, fp.string), (ink_r, fp.fret, sl_kind));
                        }

                        // Curved pitch-bend arrow (and optional release) above String 1.
                        if nd.technique.bend_quarter_tones > 0 {
                            emit_tab_bend_arrow(
                                &mut local_prims,
                                ink_r,
                                fp.string,
                                sy,
                                nd.technique.bend_quarter_tones,
                                nd.technique.bend_release,
                                ev_id,
                                &mut cutouts,
                            );
                        }

                        let midi = nd.pitch.to_midi();
                        if ml_idx == 0
                            && e_idx == 0
                            && incoming_ties.remove(&(v_idx, midi)).is_some()
                        {
                            let end_x = ink_l - 0.10;
                            let start_x = (end_x - 1.15).max(ml.x_start + 0.15);
                            if end_x - start_x >= 0.30 {
                                local_prims.push(build_tapered_arc(
                                    PointSp::new(start_x, sy - 0.22),
                                    PointSp::new(end_x, sy - 0.22),
                                    -0.34,
                                    Some(ev_id),
                                ));
                            }
                        }
                        if let Some((prev_ink_r, prev_str)) = open_ties.remove(&(v_idx, midi)) {
                            let y0 = tab_string_y_for_count(0.0, prev_str, tab_strings) - 0.22;
                            let y1 = sy - 0.22;
                            let x0 = prev_ink_r + 0.10;
                            let x1 = (ink_l - 0.10).max(x0 + 0.35);
                            local_prims.push(build_tapered_arc(
                                PointSp::new(x0, y0),
                                PointSp::new(x1, y1),
                                -0.34,
                                Some(ev_id),
                            ));
                        }
                        if ev.is_note_tied(orig_idx) {
                            open_ties.insert((v_idx, midi), (ink_r, fp.string));
                        }
                    }

                    if let Some(brush_dir) = beat_brush {
                        if min_note_sy <= max_note_sy {
                            emit_tab_brush_arrow(
                                &mut local_prims,
                                min_fx - 0.42,
                                min_note_sy,
                                max_note_sy,
                                brush_dir,
                                ev_id,
                                &mut cutouts,
                            );
                        }
                    }

                    if has_tap || has_vibrato {
                        let mut above_y = if has_bend { -1.96 } else { -0.84 };
                        if has_tap {
                            let sz = 0.86f32;
                            let lw = estimate_text_width_sp("T", sz);
                            let bx = col_cx - lw * 0.5;
                            local_prims.push(DrawPrimitive::TextLabel {
                                pos_sp: PointSp::new(bx, above_y),
                                text: "T".to_owned(),
                                size_sp: sz,
                                bold: true,
                                italic: true,
                                role: ColorRole::Ink,
                            });
                            add_text_tab_cutouts(bx, above_y, lw, sz, 0.0, 0.16, &mut cutouts);
                            above_y -= 1.02;
                        }
                        if has_vibrato {
                            emit_vibrato_wave(
                                &mut local_prims,
                                col_cx,
                                above_y - 0.18,
                                1.38,
                                ev_id,
                            );
                        }
                    }

                    if matches!(ev.slur, SlurRole::End | SlurRole::StartAndEnd) {
                        if let Some((s_cx, s_ink_r, s_str, s_seq, s_hp, s_fret)) =
                            open_slur.remove(&v_idx)
                        {
                            emit_tab_slur_with_hopo(
                                &mut local_prims,
                                s_cx,
                                s_ink_r,
                                s_str,
                                s_seq,
                                s_hp,
                                s_fret,
                                col_cx,
                                min_fx,
                                top_string,
                                seq,
                                top_fret,
                                tab_strings,
                                ev_id,
                                &mut cutouts,
                            );
                        }
                    }
                    if matches!(ev.slur, SlurRole::Start | SlurRole::StartAndEnd) {
                        open_slur.insert(
                            v_idx,
                            (col_cx, max_fx, top_string, seq, has_hp_start, top_fret),
                        );
                    }

                    local_hits.push((
                        RectSp::new(
                            min_fx - 0.25,
                            min_fy,
                            (max_fx - min_fx) + 0.5,
                            (max_fy - min_fy).max(1.2),
                        ),
                        HitTarget::Note {
                            part_idx: p_idx,
                            measure_id: measure.id,
                            measure_idx: m_idx,
                            voice_idx: v_idx,
                            event_idx: e_idx,
                            event_id: ev_id,
                            staff_top_y_sp: 0.0,
                            clef: Clef::Tab,
                        },
                    ));
                }
                if ml_idx == 0 && e_idx == 0 {
                    incoming_ties.retain(|&(v, _), _| v != v_idx);
                }
                offset += ev.duration;
            }
        }
    }

    // Complete any dangling per-string ties at the right end of the system with corridor half-ties.
    for (_, (prev_ink_r, prev_str)) in open_ties {
        let sy = tab_string_y_for_count(0.0, prev_str, tab_strings);
        let x0 = prev_ink_r + 0.10;
        let x1 = (x0 + 1.25).min(actual_system_right - 0.12);
        if x1 > x0 + 0.25 {
            local_prims.push(build_tapered_arc(
                PointSp::new(x0, sy - 0.22),
                PointSp::new(x1, sy - 0.22),
                -0.34,
                None,
            ));
        }
    }

    // Emit the `N` interrupted string lines + vertical barlines for this Dual TAB strip.
    emit_interrupted_tab_string_lines(
        &mut local_prims,
        left_indent,
        actual_system_right,
        0.0,
        metrics.staff_line_thickness,
        &cutouts,
    );
    local_prims.push(DrawPrimitive::Rect {
        rect_sp: RectSp::new(left_indent, 0.0, metrics.barline_thickness, tab_h),
        role: ColorRole::Ink,
        pixel_snap_y: false,
    });
    let dot_ys = tab_repeat_dot_ys(0.0, tab_strings);
    for ml in measure_layouts {
        let is_final = ml.m_idx + 1 == total_measures;
        if ml.rep_start {
            let rep_x = ml.x_start + ml.attr_w;
            local_prims.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(rep_x, 0.0, metrics.thick_barline_thickness, tab_h),
                role: ColorRole::Ink,
                pixel_snap_y: false,
            });
            let thin_x = rep_x + metrics.thick_barline_thickness + metrics.barline_separation;
            local_prims.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(thin_x, 0.0, metrics.barline_thickness, tab_h),
                role: ColorRole::Ink,
                pixel_snap_y: false,
            });
            let dot_x = thin_x + metrics.barline_thickness + 0.35;
            for dot_y in dot_ys {
                local_prims.push(DrawPrimitive::SmuflGlyph {
                    pos_sp: PointSp::new(dot_x, dot_y),
                    glyph: Glyph::RepeatDot,
                    codepoint: Glyph::RepeatDot.codepoint(),
                    scale: 1.0,
                    role: ColorRole::Ink,
                    event_id: None,
                });
            }
        }
        if ml.rep_end || is_final {
            let thin_x = ml.x_end
                - metrics.thick_barline_thickness
                - metrics.barline_separation
                - metrics.barline_thickness;
            if ml.rep_end {
                let dot_x = thin_x - 0.65;
                for dot_y in dot_ys {
                    local_prims.push(DrawPrimitive::SmuflGlyph {
                        pos_sp: PointSp::new(dot_x, dot_y),
                        glyph: Glyph::RepeatDot,
                        codepoint: Glyph::RepeatDot.codepoint(),
                        scale: 1.0,
                        role: ColorRole::Ink,
                        event_id: None,
                    });
                }
            }
            local_prims.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(thin_x, 0.0, metrics.barline_thickness, tab_h),
                role: ColorRole::Ink,
                pixel_snap_y: false,
            });
            local_prims.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(
                    ml.x_end - metrics.thick_barline_thickness,
                    0.0,
                    metrics.thick_barline_thickness,
                    tab_h,
                ),
                role: ColorRole::Ink,
                pixel_snap_y: false,
            });
        } else {
            local_prims.push(DrawPrimitive::Rect {
                rect_sp: RectSp::new(
                    ml.x_end - metrics.barline_thickness * 0.5,
                    0.0,
                    metrics.barline_thickness,
                    tab_h,
                ),
                role: ColorRole::Ink,
                pixel_snap_y: false,
            });
        }
    }

    // Place the Dual TAB strip cleanly below the upper staff's lowest ink/dynamics/lyrics,
    // honoring any bends, H/P badges, ties, or slurs floating above String 1.
    let local_min_y = local_prims
        .iter()
        .map(|p| primitive_y_extents(font_theme, p).0)
        .fold(-0.55f32, f32::min);
    let tab_top = current_part_max_y + 0.90 + (-local_min_y).max(0.55);

    // Couple the upper 5-line staff and lower N-string TAB strip with a continuous left barline.
    part_primitives.push(DrawPrimitive::Rect {
        rect_sp: RectSp::new(left_indent, 0.0, metrics.barline_thickness, tab_top + tab_h),
        role: ColorRole::Ink,
        pixel_snap_y: false,
    });
    for mut pr in local_prims {
        shift_primitive_y(&mut pr, tab_top);
        part_primitives.push(pr);
    }
    for (rect, mut target) in local_hits {
        if let HitTarget::Note {
            ref mut staff_top_y_sp,
            ..
        } = target
        {
            *staff_top_y_sp = tab_top;
        }
        part_hits.push((shift_rect_y(rect, tab_top), target));
    }

    tab_top + tab_h + 0.65
}

/// Resolves an arbitrary rhythmic beat offset within a measure to an exact horizontal X
/// coordinate (`StaffSpaces`), linearly interpolating between bracketing note timepoints when
/// `beat` does not coincide with a note onset (e.g. `5/16`, `7/16`, or mid-bar chord/pedal marks).
pub(crate) fn resolve_measure_beat_x(
    tp_x: &HashMap<MusicalDuration, f32>,
    beat: MusicalDuration,
    measure_dur: MusicalDuration,
    start_x: f32,
    end_x: f32,
) -> f32 {
    if let Some(&x) = tp_x.get(&beat) {
        return x;
    }
    let zero = Ratio::new(0, 1);
    if beat <= zero {
        return start_x;
    }
    if beat >= measure_dur {
        return end_x;
    }
    let mut lo = (zero, start_x);
    let mut hi = (measure_dur, end_x);
    for (&b, &x) in tp_x {
        if b < beat && b > lo.0 {
            lo = (b, x);
        }
        if b > beat && b < hi.0 {
            hi = (b, x);
        }
    }
    let span_q = duration_to_quarters(hi.0 - lo.0);
    if span_q <= 1e-6 {
        lo.1
    } else {
        let t = (duration_to_quarters(beat - lo.0) / span_q).clamp(0.0, 1.0) as f32;
        lo.1 + (hi.1 - lo.1) * t
    }
}

/// Runs the 5-stage pure-Rust SMuFL layout pipeline producing a resolution-independent `EngravedScore`.
pub fn engrave_score(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    viewport_width_sp: f32,
) -> EngravedScore {
    engrave_score_with_mm_rests(doc, font_theme, viewport_width_sp, false)
}

/// Checks whether measure `m_idx` across all parts is a pure-rest bar eligible for
/// multi-measure rest collapsing (no attrs change, repeats, volta, nav, rehearsal, chords, lyrics, or spanners).
pub(crate) fn is_collapsible_rest_measure(doc: &ScoreDocument, m_idx: usize) -> bool {
    if doc.parts.is_empty() {
        return false;
    }
    if doc.spanners.iter().any(|sp| {
        let sm = doc.locate_measure(sp.start_measure).map(|(_, i)| i);
        let em = doc.locate_measure(sp.end_measure).map(|(_, i)| i);
        matches!((sm, em), (Some(s), Some(e)) if m_idx >= s && m_idx <= e)
    }) {
        return false;
    }
    for part in &doc.parts {
        let Some(m) = part.measures.get(m_idx) else {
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
        if m.voices.is_empty() {
            return false;
        }
        for voice in &m.voices {
            if voice.events.is_empty() {
                return false;
            }
            let all_plain_rests = voice.events.iter().all(|&eid| {
                doc.events.get(eid).is_some_and(|e| {
                    matches!(e.kind, EventKind::Rest)
                        && e.dynamic.is_none()
                        && e.articulations.is_empty()
                        && e.ornaments.is_empty()
                })
            });
            if !all_plain_rests {
                return false;
            }
        }
    }
    true
}

/// Runs the staff layout pipeline with optional multi-measure rest collapsing for extracted parts.
pub fn engrave_score_with_mm_rests(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    viewport_width_sp: f32,
    collapse_multimeasure_rests: bool,
) -> EngravedScore {
    engrave_score_inner(
        doc,
        font_theme,
        viewport_width_sp,
        collapse_multimeasure_rests,
        DualStripMode::None,
    )
}

/// Runs the synchronized Staff + Jianpu Dual View layout pipeline where every part receives a
/// notehead-aligned Jianpu strip directly underneath its own five-line staff.
pub(crate) fn engrave_score_with_dual_jianpu(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    viewport_width_sp: f32,
) -> EngravedScore {
    engrave_score_inner(
        doc,
        font_theme,
        viewport_width_sp,
        false,
        DualStripMode::Jianpu,
    )
}

/// Runs the synchronized 5-Line Staff + 6-String Guitar TAB Dual View layout pipeline where every
/// pitched part receives a notehead-aligned 6-line TAB strip directly underneath its 5-line staff.
pub(crate) fn engrave_score_with_dual_tab(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    viewport_width_sp: f32,
) -> EngravedScore {
    engrave_score_inner(
        doc,
        font_theme,
        viewport_width_sp,
        false,
        DualStripMode::Tab,
    )
}

fn engrave_score_inner(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    viewport_width_sp: f32,
    collapse_multimeasure_rests: bool,
    dual_mode: DualStripMode,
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

    // Precompute global quarter-beat start offset for every measure (honoring pickup/incomplete bars).
    let mut measure_start_quarters = Vec::with_capacity(measure_count + 1);
    let mut running_quarters = 0.0f64;
    for m_idx in 0..measure_count {
        measure_start_quarters.push(running_quarters);
        running_quarters += duration_to_quarters(doc.effective_measure_duration(m_idx));
    }
    measure_start_quarters.push(running_quarters);

    // Stage 1: Measure intrinsic spring-rod sizing.
    let dual_tab = dual_mode == DualStripMode::Tab;
    let sized_measures: Vec<MeasureSizing> = (0..measure_count)
        .map(|m_idx| size_measure(doc, &metrics, m_idx, dual_tab))
        .collect();

    // Stage 2: Responsive system breaking.
    let system_ranges = break_into_systems(doc, &sized_measures, usable_width, dual_tab);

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
            dual_mode,
        );
        if collapse_multimeasure_rests && !doc.parts.is_empty() {
            collapse_mm_rests_in_system(doc, &mut sys);
        }
        systems.push(Arc::new(sys));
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
    structural_digest: u64,
    measure_digests: Vec<u64>,
    sized_measures: Vec<MeasureSizing>,
    measure_start_quarters: Vec<f64>,
    system_ranges: Vec<std::ops::Range<usize>>,
    systems: Vec<Arc<EngravedSystem>>,
}

impl IncrementalEngraveCache {
    /// Clears all cached systems so the next incremental engrave performs a fresh full build.
    pub fn invalidate(&mut self) {
        *self = Self::default();
    }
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
    let cur_structural = doc.structural_layout_digest();

    let can_reuse = cache.font_theme == Some(font_theme)
        && cache.quantized_width_sp == q_width
        && cache.collapse_mm_rests == collapse_multimeasure_rests
        && cache.measure_count == measure_count
        && cache.part_count == part_count
        && cache.structural_digest == cur_structural
        && cache.measure_digests.len() == measure_count
        && cache.sized_measures.len() == measure_count
        && cache.systems.len() == cache.system_ranges.len()
        && measure_count > 0
        && part_count > 0;

    let metrics = EngravingMetrics::from_theme(font_theme);

    if can_reuse {
        let new_digests: Vec<u64> = (0..measure_count)
            .map(|m_idx| doc.measure_content_digest(m_idx))
            .collect();
        let mut effective_dirty: HashSet<usize> = dirty_measures
            .iter()
            .copied()
            .filter(|&m| m < measure_count)
            .collect();
        for m_idx in 0..measure_count {
            if new_digests[m_idx] != cache.measure_digests[m_idx] {
                effective_dirty.insert(m_idx);
            }
        }

        if effective_dirty.is_empty() {
            return EngravedScore {
                title: doc.meta.title.clone(),
                composer: doc.meta.composer.clone(),
                font_theme,
                viewport_width_sp: usable_width,
                systems: cache.systems.clone(),
                total_quarter_beats: *cache.measure_start_quarters.last().unwrap_or(&0.0),
            };
        }

        for &m_idx in &effective_dirty {
            cache.sized_measures[m_idx] = size_measure(doc, &metrics, m_idx, false);
        }
        let new_ranges = break_into_systems(doc, &cache.sized_measures, usable_width, false);
        if new_ranges == cache.system_ranges {
            // Also mark immediate neighbor measures so cross-barline ties/slurs crossing a
            // system break update both systems deterministically.
            let mut sys_dirty = effective_dirty.clone();
            for &m_idx in &effective_dirty {
                if m_idx > 0 {
                    sys_dirty.insert(m_idx - 1);
                }
                if m_idx + 1 < measure_count {
                    sys_dirty.insert(m_idx + 1);
                }
            }
            for (sys_idx, range) in new_ranges.iter().enumerate() {
                let is_dirty = sys_dirty.iter().any(|m| range.contains(m));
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
                        DualStripMode::None,
                    );
                    if collapse_multimeasure_rests && part_count > 0 {
                        collapse_mm_rests_in_system(doc, &mut sys);
                    }
                    cache.systems[sys_idx] = Arc::new(sys);
                }
            }
            cache.measure_digests = new_digests;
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
        running_quarters += duration_to_quarters(doc.effective_measure_duration(m_idx));
    }
    measure_start_quarters.push(running_quarters);

    let sized_measures: Vec<MeasureSizing> = (0..measure_count)
        .map(|m_idx| size_measure(doc, &metrics, m_idx, false))
        .collect();
    let measure_digests: Vec<u64> = (0..measure_count)
        .map(|m_idx| doc.measure_content_digest(m_idx))
        .collect();
    let system_ranges = break_into_systems(doc, &sized_measures, usable_width, false);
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
            DualStripMode::None,
        );
        if collapse_multimeasure_rests && part_count > 0 {
            collapse_mm_rests_in_system(doc, &mut sys);
        }
        systems.push(Arc::new(sys));
    }

    cache.font_theme = Some(font_theme);
    cache.quantized_width_sp = q_width;
    cache.collapse_mm_rests = collapse_multimeasure_rests;
    cache.measure_count = measure_count;
    cache.part_count = part_count;
    cache.structural_digest = cur_structural;
    cache.measure_digests = measure_digests;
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

#[derive(Clone)]
struct PendingChordLabel {
    x_sp: f32,
    text: String,
    fretboard: Option<ChordFretboard>,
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
    dual_mode: DualStripMode,
) -> EngravedSystem {
    let part_count = doc.parts.len();
    let left_indent = left_indent_for_parts(part_count);
    let dual_tab = dual_mode == DualStripMode::Tab;

    let preamble_w = system_preamble_width_sp(doc, measure_range.start, dual_tab);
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
    let stretch = if measure_range.len() == 1 && raw_stretch < 0.85 {
        // Compress oversized single-measure systems cleanly inside the viewport width.
        raw_stretch.max(0.28)
    } else if is_only_system {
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
        let pad_scale = stretch.min(1.0);
        let rep_left_pad = if rep.start { 1.55 * pad_scale } else { 0.0 };
        let content_start_x = x_start
            + attr_w * pad_scale
            + rep_left_pad
            + sizing.first_slot_left_pad_sp * pad_scale
            + 1.0 * stretch.min(1.1);
        let max_slot_x = (x_end - 1.55).max(content_start_x);
        let raw_slots_span: f32 = sizing.slot_widths_sp.iter().sum::<f32>() * stretch;
        let avail_slots_span = (max_slot_x - content_start_x).max(0.5);
        let slot_scale = if raw_slots_span > avail_slots_span && sizing.timepoints.len() > 1 {
            avail_slots_span / raw_slots_span
        } else {
            1.0
        };
        let mut tp_x = HashMap::new();
        let mut slot_x = content_start_x;
        for (tp, slot_w) in sizing.timepoints.iter().zip(&sizing.slot_widths_sp) {
            tp_x.insert(*tp, slot_x.min(max_slot_x));
            slot_x += slot_w * stretch * slot_scale;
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
    let raw_part_clefs: Vec<Clef> = (0..part_count)
        .map(|p| doc.effective_clef(p, measure_range.start))
        .collect();
    let part_clefs: Vec<Clef> = (0..part_count)
        .map(|p| effective_upper_clef(doc, p, measure_range.start, dual_tab))
        .collect();
    let part_tab_strings: Vec<usize> = (0..part_count)
        .map(|p| doc.parts[p].effective_string_count())
        .collect();
    let part_staff_h: Vec<f32> = part_clefs
        .iter()
        .enumerate()
        .map(|(p, &c)| staff_height_for_part_clef(c, part_tab_strings[p]))
        .collect();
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
    let mut part_max_y: Vec<f32> = part_staff_h.iter().map(|&h| h + 0.4).collect();
    let mut part_tab_cutouts: Vec<Vec<Vec<(f32, f32)>>> = (0..part_count)
        .map(|p| vec![Vec::new(); part_tab_strings[p]])
        .collect();
    let mut clef_top_y_part0 = -1.2f32;
    let mut pending_voltas: Vec<PendingVolta> = Vec::new();

    for (p_idx, p_prims) in part_primitives.iter_mut().enumerate() {
        // System preamble (clef, key signature, time signature) in local Y = 0.0.
        let mut cx = left_indent + 0.7;
        let raw_part_clef = raw_part_clefs[p_idx];
        let clef = part_clefs[p_idx];
        let tab_strings = part_tab_strings[p_idx];
        let staff_h = part_staff_h[p_idx];
        let clef_start_idx = p_prims.len();
        if dual_tab && raw_part_clef.is_tab() {
            draw_guitar_octave_treble_clef(p_prims, cx, 0.0, 1.0);
        } else {
            draw_clef_for_strings(p_prims, clef, tab_strings, cx, 0.0, 1.0);
        }
        if clef.is_tab() {
            add_glyph_tab_cutouts(
                &p_prims[clef_start_idx..],
                font_theme,
                0.0,
                0.18,
                &mut part_tab_cutouts[p_idx],
            );
        }
        if p_idx == 0 {
            for pr in &p_prims[clef_start_idx..] {
                let (ey0, _) = primitive_y_extents(font_theme, pr);
                clef_top_y_part0 = clef_top_y_part0.min(ey0);
            }
        }
        part_hits[p_idx].push((
            RectSp::new(cx - 0.3, -0.6, 2.6, staff_h + 1.2),
            HitTarget::Clef {
                part_idx: p_idx,
                clef: raw_part_clef,
            },
        ));
        cx += 2.75;

        let key = doc.effective_key(p_idx, measure_range.start);
        let key_start_x = cx;
        cx = draw_key_signature(p_prims, key, clef, cx, 0.0);
        if !clef.suppresses_key_and_accidentals() && (cx > key_start_x || key.fifths == 0) {
            let kw = (cx - key_start_x).max(1.2);
            part_hits[p_idx].push((
                RectSp::new(key_start_x - 0.15, -0.4, kw + 0.25, staff_h + 0.8),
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
            let ts_start_idx = p_prims.len();
            draw_time_signature_for_clef(p_prims, ts, clef, tab_strings, cx + 0.35, 0.0);
            if clef.is_tab() {
                add_glyph_tab_cutouts(
                    &p_prims[ts_start_idx..],
                    font_theme,
                    0.0,
                    0.18,
                    &mut part_tab_cutouts[p_idx],
                );
            }
            part_hits[p_idx].push((
                RectSp::new(cx + 0.15, -0.4, 2.2, staff_h + 0.8),
                HitTarget::TimeSignature {
                    part_idx: p_idx,
                    measure_idx: measure_range.start,
                },
            ));
        }

        // Track open tie & slur endpoints per voice/pitch within this system (local Y).
        let mut open_ties: HashMap<(usize, u8), (PointSp, bool)> = HashMap::new();
        let mut open_slur_from: HashMap<usize, (PointSp, bool)> = HashMap::new();
        let mut incoming_tab_ties = if clef.is_tab() {
            collect_incoming_tab_ties(doc, p_idx, measure_range.start, false)
        } else {
            HashMap::new()
        };
        let mut open_tab_ties: HashMap<(usize, u8), (f32, u8)> = HashMap::new();
        let mut open_tab_slur: HashMap<usize, (f32, f32, u8, usize, bool, u8)> = HashMap::new();
        let mut prev_tab_slide: HashMap<(usize, u8), (f32, u8, GuitarSlideKind)> = HashMap::new();
        let mut prev_staff_slide: HashMap<usize, (f32, f32)> = HashMap::new();
        let mut tab_voice_seq: HashMap<usize, usize> = HashMap::new();
        let mut active_pm_run: Option<(f32, f32)> = None;
        let mut synthesized_pm_slices: Vec<PendingSpannerSlice> = Vec::new();
        let mut active_lr_run: Option<(f32, f32)> = None;
        let mut synthesized_lr_slices: Vec<PendingSpannerSlice> = Vec::new();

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

            let raw_clef = doc.effective_clef(p_idx, m_idx);
            let clef = effective_upper_clef(doc, p_idx, m_idx, dual_tab);
            let key = doc.effective_key(p_idx, m_idx);
            let time = doc.effective_time(p_idx, m_idx);

            // Inline mid-system Clef / Key / Time signature changes!
            if m_idx > measure_range.start {
                if let Some(attrs) = measure.attributes_change {
                    let mut ax = ml.x_start + 0.45;
                    if let Some(new_clef) = attrs.clef {
                        let mid_clef_start = p_prims.len();
                        if dual_tab && new_clef.is_tab() {
                            draw_guitar_octave_treble_clef(p_prims, ax, 0.0, 0.80);
                        } else {
                            draw_clef_for_strings(p_prims, new_clef, tab_strings, ax, 0.0, 0.80);
                        }
                        if part_clefs[p_idx].is_tab() {
                            add_glyph_tab_cutouts(
                                &p_prims[mid_clef_start..],
                                font_theme,
                                0.0,
                                0.18,
                                &mut part_tab_cutouts[p_idx],
                            );
                        }
                        part_hits[p_idx].push((
                            RectSp::new(ax - 0.25, -0.5, 2.3, staff_h + 1.0),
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
                        let mid_ts_start = p_prims.len();
                        draw_time_signature_for_clef(
                            p_prims,
                            new_time,
                            clef,
                            tab_strings,
                            ax + 0.2,
                            0.0,
                        );
                        if part_clefs[p_idx].is_tab() {
                            add_glyph_tab_cutouts(
                                &p_prims[mid_ts_start..],
                                font_theme,
                                0.0,
                                0.18,
                                &mut part_tab_cutouts[p_idx],
                            );
                        }
                    }
                }
            }

            if ml.rep_start {
                part_hits[p_idx].push((
                    RectSp::new(ml.x_start - 0.35, -0.3, 1.35, staff_h + 0.6),
                    HitTarget::RepeatBarline {
                        part_idx: p_idx,
                        measure_idx: m_idx,
                    },
                ));
            }
            if ml.rep_end {
                part_hits[p_idx].push((
                    RectSp::new(ml.x_end - 1.0, -0.3, 1.35, staff_h + 0.6),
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
                staff_h + 1.9,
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
            let m_dur = doc.effective_time(p_idx, m_idx).measure_duration();
            for (chord_idx, chord) in measure.chords.iter().enumerate() {
                let ch_x = resolve_measure_beat_x(
                    tp_x,
                    chord.beat_offset,
                    m_dur,
                    ml.content_start_x,
                    ml.x_end - 0.35,
                );
                part_chords[p_idx].push(PendingChordLabel {
                    x_sp: ch_x,
                    text: chord.text.clone(),
                    fretboard: chord.fretboard.clone(),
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

            // Chronological staff-wide accidental visibility pre-pass across all voices in this
            // measure, honoring `accidental_override` and suppressing redundant accidentals on
            // mid-system cross-barline tied continuation noteheads (Gould / Verovio / music21).
            let mut shown_accidental: HashMap<(usize, usize, usize), i8> = HashMap::new();
            if !clef.suppresses_key_and_accidentals() {
                let mut bar_notes: Vec<(MusicalDuration, usize, usize, usize, NoteData, bool)> =
                    Vec::new();
                for (v_idx, voice) in measure.voices.iter().enumerate() {
                    let mut off = Ratio::new(0, 1);
                    for (e_idx, &ev_id) in voice.events.iter().enumerate() {
                        let Some(ev) = doc.events.get(ev_id) else {
                            continue;
                        };
                        match &ev.kind {
                            EventKind::Rest => {}
                            EventKind::Note(n) => {
                                let mut dn = *n;
                                dn.pitch = upper_staff_display_pitch(
                                    doc, p_idx, raw_clef, dual_tab, dn.pitch,
                                );
                                bar_notes.push((off, v_idx, e_idx, 0, dn, ev.is_note_tied(0)));
                            }
                            EventKind::Chord(notes) => {
                                for (orig_idx, n) in notes.iter().copied().enumerate() {
                                    let mut dn = n;
                                    dn.pitch = upper_staff_display_pitch(
                                        doc, p_idx, raw_clef, dual_tab, dn.pitch,
                                    );
                                    bar_notes.push((
                                        off,
                                        v_idx,
                                        e_idx,
                                        orig_idx,
                                        dn,
                                        ev.is_note_tied(orig_idx),
                                    ));
                                }
                            }
                        }
                        off += ev.duration;
                    }
                }
                bar_notes.sort_by(|a, b| {
                    a.0.cmp(&b.0)
                        .then_with(|| a.1.cmp(&b.1))
                        .then_with(|| a.2.cmp(&b.2))
                        .then_with(|| a.3.cmp(&b.3))
                });
                let mut active_acc: HashMap<(DiatonicStep, i8), i8> = HashMap::new();
                let mut active_ties: HashSet<(usize, u8)> = open_ties.keys().copied().collect();
                for (_off, v_idx, e_idx, orig_idx, note_data, tied_out) in bar_notes {
                    let pitch = note_data.pitch;
                    let midi = pitch.to_midi();
                    let was_tied_in = active_ties.remove(&(v_idx, midi));
                    if let Some(forced) = note_data.accidental_override {
                        active_acc.insert((pitch.step, pitch.octave), forced);
                        shown_accidental.insert((v_idx, e_idx, orig_idx), forced);
                    } else if !was_tied_in {
                        let expected = active_acc
                            .get(&(pitch.step, pitch.octave))
                            .copied()
                            .unwrap_or_else(|| key.default_alter_for_step(pitch.step));
                        if pitch.alter != expected {
                            active_acc.insert((pitch.step, pitch.octave), pitch.alter);
                            shown_accidental.insert((v_idx, e_idx, orig_idx), pitch.alter);
                        }
                    }
                    if tied_out {
                        active_ties.insert((v_idx, midi));
                    }
                }
            }

            for (v_idx, voice) in measure.voices.iter().enumerate() {
                let mut offset = Ratio::new(0, 1);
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

                    let ev_has_pm = match &ev.kind {
                        EventKind::Rest => false,
                        EventKind::Note(n) => n.technique.palm_mute,
                        EventKind::Chord(ns) => ns.iter().any(|n| n.technique.palm_mute),
                    };
                    let ev_has_lr = match &ev.kind {
                        EventKind::Rest => false,
                        EventKind::Note(n) => n.technique.let_ring,
                        EventKind::Chord(ns) => ns.iter().any(|n| n.technique.let_ring),
                    };
                    if v_idx == 0 {
                        if ev_has_pm {
                            let ev_right = (x + 1.45).min(ml.x_end - 0.15);
                            if let Some((_, ref mut end_x)) = active_pm_run {
                                *end_x = (*end_x).max(ev_right);
                            } else {
                                active_pm_run = Some((x, ev_right));
                            }
                        } else if let Some((pm_s, pm_e)) = active_pm_run.take() {
                            synthesized_pm_slices.push(PendingSpannerSlice {
                                kind: SpannerKind::PalmMute,
                                x_start: pm_s,
                                x_end: pm_e,
                                show_start_label: true,
                                show_end_hook: true,
                            });
                        }
                        if ev_has_lr {
                            let ev_right = (x + 1.65).min(ml.x_end - 0.15);
                            if let Some((_, ref mut end_x)) = active_lr_run {
                                *end_x = (*end_x).max(ev_right);
                            } else {
                                active_lr_run = Some((x, ev_right));
                            }
                        } else if let Some((lr_s, lr_e)) = active_lr_run.take() {
                            synthesized_lr_slices.push(PendingSpannerSlice {
                                kind: SpannerKind::LetRing,
                                x_start: lr_s,
                                x_end: lr_e,
                                show_start_label: true,
                                show_end_hook: true,
                            });
                        }
                    }

                    let is_tab_staff = part_clefs[p_idx].is_tab();
                    let tab_seq = if is_tab_staff {
                        let entry = tab_voice_seq.entry(v_idx).or_insert(0);
                        let cur = *entry;
                        *entry += 1;
                        cur
                    } else {
                        0
                    };
                    match &ev.kind {
                        EventKind::Rest => {
                            let tab_center_shift = if is_tab_staff {
                                (staff_h - STAFF_HEIGHT_SP) * 0.5
                            } else {
                                0.0
                            };
                            let rest_y_offset = tab_center_shift
                                + if voice_count > 1 {
                                    if v_idx == 0 {
                                        -1.0
                                    } else {
                                        1.0
                                    }
                                } else {
                                    0.0
                                };
                            let (glyph, y_sp) = rest_glyph_and_y(base_denom, rest_y_offset);
                            let rest_start = p_prims.len();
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
                            if is_tab_staff {
                                add_glyph_tab_cutouts(
                                    &p_prims[rest_start..],
                                    font_theme,
                                    0.0,
                                    0.18,
                                    &mut part_tab_cutouts[p_idx],
                                );
                            }
                            let hit_rect = RectSp::new(x - 0.25, 0.6 + tab_center_shift, 1.5, 2.8);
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
                        EventKind::Note(_) | EventKind::Chord(_) if is_tab_staff => {
                            let raw_notes: Vec<(usize, NoteData)> = match &ev.kind {
                                EventKind::Rest => Vec::new(),
                                EventKind::Note(n) => vec![(0, *n)],
                                EventKind::Chord(notes) => {
                                    notes.iter().copied().enumerate().collect()
                                }
                            };
                            let notes_slice: Vec<NoteData> =
                                raw_notes.iter().map(|(_, n)| *n).collect();
                            let part_ref = &doc.parts[p_idx];
                            let frets = resolve_guitar_tab_frets_for_tuning(
                                &notes_slice,
                                part_ref.effective_string_tuning(),
                                part_ref.capo_fret,
                            );
                            let col_cx = x + 0.58;
                            let mut min_fx = col_cx - 0.45;
                            let mut max_fx = col_cx + 0.45;
                            let mut min_sy = f32::MAX;
                            let mut max_sy = f32::MIN;
                            let (top_string, top_fret) = frets
                                .iter()
                                .min_by_key(|fp| fp.string)
                                .map(|fp| (fp.string, fp.fret))
                                .unwrap_or((1, 0));
                            let has_hp_start = notes_slice.iter().any(|n| n.technique.hammer_pull);
                            let has_bend = notes_slice
                                .iter()
                                .any(|n| n.technique.bend_quarter_tones > 0);
                            let has_tap = notes_slice.iter().any(|n| n.technique.tap);
                            let has_vibrato = notes_slice.iter().any(|n| n.technique.vibrato);
                            let beat_brush = notes_slice.iter().find_map(|n| n.technique.brush);

                            for (&(orig_idx, note_data), fp) in raw_notes.iter().zip(&frets) {
                                let sy = tab_string_y_for_count(0.0, fp.string, tab_strings);
                                let (mut ink_l, mut ink_r) = if note_data.technique.dead_note {
                                    emit_tab_dead_note_glyph(p_prims, font_theme, col_cx, sy, ev_id)
                                } else {
                                    let (dl, dr) = emit_tab_fret_numeral(
                                        p_prims, font_theme, fp.fret, col_cx, sy, ev_id,
                                    );
                                    if note_data.technique.harmonic.is_some() {
                                        emit_tab_harmonic_chevrons(p_prims, dl, dr, sy, ev_id)
                                    } else {
                                        (dl, dr)
                                    }
                                };
                                if note_data.technique.ghost_note {
                                    let (gl, gr) = emit_ghost_parens(
                                        p_prims, ink_l, ink_r, sy, 0.44, 0.14, ev_id,
                                    );
                                    ink_l = gl;
                                    ink_r = gr;
                                }
                                min_fx = min_fx.min(ink_l);
                                max_fx = max_fx.max(ink_r);
                                min_sy = min_sy.min(sy);
                                max_sy = max_sy.max(sy);
                                let s_idx =
                                    (fp.string.saturating_sub(1) as usize).min(tab_strings - 1);
                                part_tab_cutouts[p_idx][s_idx].push((ink_l - 0.18, ink_r + 0.18));

                                // Incoming slide `/` or `\` from the previous beat on this string.
                                if let Some((prev_r, prev_fret, sl_kind)) =
                                    prev_tab_slide.remove(&(v_idx, fp.string))
                                {
                                    let sx0 = prev_r + 0.20;
                                    let sx1 = ink_l - 0.20;
                                    if sx1 - sx0 >= 0.24 {
                                        let up = fp.fret > prev_fret
                                            || (fp.fret == prev_fret && sl_kind.is_up());
                                        let (y0, y1) = if up {
                                            (sy + 0.28, sy - 0.28)
                                        } else {
                                            (sy - 0.28, sy + 0.28)
                                        };
                                        p_prims.push(build_slanted_ribbon(
                                            sx0,
                                            y0,
                                            sx1,
                                            y1,
                                            0.10,
                                            Some(ev_id),
                                        ));
                                        part_tab_cutouts[p_idx][s_idx]
                                            .push((sx0 - 0.16, sx1 + 0.16));
                                    }
                                }
                                if let Some(sl_kind) = note_data.technique.slide {
                                    prev_tab_slide
                                        .insert((v_idx, fp.string), (ink_r, fp.fret, sl_kind));
                                }

                                // Curved pitch-bend arrow (and optional release) above String 1.
                                if note_data.technique.bend_quarter_tones > 0 {
                                    emit_tab_bend_arrow(
                                        p_prims,
                                        ink_r,
                                        fp.string,
                                        sy,
                                        note_data.technique.bend_quarter_tones,
                                        note_data.technique.bend_release,
                                        ev_id,
                                        &mut part_tab_cutouts[p_idx],
                                    );
                                }

                                // Per-string inter-string corridor ties (`sy - 0.22`, `arch = -0.34`),
                                // including incoming cross-system half-ties on M_start beat 1.
                                let midi = note_data.pitch.to_midi();
                                if ml_idx == 0
                                    && e_idx == 0
                                    && incoming_tab_ties.remove(&(v_idx, midi)).is_some()
                                {
                                    let end_x = ink_l - 0.10;
                                    let start_x = (end_x - 1.15).max(ml.x_start + 0.15);
                                    if end_x - start_x >= 0.30 {
                                        p_prims.push(build_tapered_arc(
                                            PointSp::new(start_x, sy - 0.22),
                                            PointSp::new(end_x, sy - 0.22),
                                            -0.34,
                                            Some(ev_id),
                                        ));
                                    }
                                }
                                if let Some((prev_ink_r, prev_str)) =
                                    open_tab_ties.remove(&(v_idx, midi))
                                {
                                    let y0 =
                                        tab_string_y_for_count(0.0, prev_str, tab_strings) - 0.22;
                                    let y1 = sy - 0.22;
                                    let x0 = prev_ink_r + 0.10;
                                    let x1 = (ink_l - 0.10).max(x0 + 0.35);
                                    p_prims.push(build_tapered_arc(
                                        PointSp::new(x0, y0),
                                        PointSp::new(x1, y1),
                                        -0.34,
                                        Some(ev_id),
                                    ));
                                }
                                if ev.is_note_tied(orig_idx) {
                                    open_tab_ties.insert((v_idx, midi), (ink_r, fp.string));
                                }
                            }

                            // Strum / brush arrow (`↓` downstroke / `↑` upstroke) left of TAB chord.
                            if let Some(brush_dir) = beat_brush {
                                if min_sy <= max_sy {
                                    emit_tab_brush_arrow(
                                        p_prims,
                                        min_fx - 0.42,
                                        min_sy,
                                        max_sy,
                                        brush_dir,
                                        ev_id,
                                        &mut part_tab_cutouts[p_idx],
                                    );
                                }
                            }

                            // Above-String-1 Tapping (`T`) badge and Vibrato (`~~~`) wave.
                            if has_tap || has_vibrato {
                                let mut above_y = if has_bend { -1.96 } else { -0.84 };
                                if has_tap {
                                    let sz = 0.86f32;
                                    let lw = estimate_text_width_sp("T", sz);
                                    let bx = col_cx - lw * 0.5;
                                    p_prims.push(DrawPrimitive::TextLabel {
                                        pos_sp: PointSp::new(bx, above_y),
                                        text: "T".to_owned(),
                                        size_sp: sz,
                                        bold: true,
                                        italic: true,
                                        role: ColorRole::Ink,
                                    });
                                    add_text_tab_cutouts(
                                        bx,
                                        above_y,
                                        lw,
                                        sz,
                                        0.0,
                                        0.16,
                                        &mut part_tab_cutouts[p_idx],
                                    );
                                    above_y -= 1.02;
                                }
                                if has_vibrato {
                                    emit_vibrato_wave(p_prims, col_cx, above_y - 0.18, 1.38, ev_id);
                                }
                            }

                            // Same-string adjacent slurs (hammer-on/pull-off) sit in that string's
                            // corridor; cross-string or multi-note slurs arch cleanly above String 1.
                            if matches!(ev.slur, SlurRole::End | SlurRole::StartAndEnd) {
                                if let Some((s_cx, s_ink_r, s_str, s_seq, s_hp, s_fret)) =
                                    open_tab_slur.remove(&v_idx)
                                {
                                    emit_tab_slur_with_hopo(
                                        p_prims,
                                        s_cx,
                                        s_ink_r,
                                        s_str,
                                        s_seq,
                                        s_hp,
                                        s_fret,
                                        col_cx,
                                        min_fx,
                                        top_string,
                                        tab_seq,
                                        top_fret,
                                        tab_strings,
                                        ev_id,
                                        &mut part_tab_cutouts[p_idx],
                                    );
                                }
                            }
                            if matches!(ev.slur, SlurRole::Start | SlurRole::StartAndEnd) {
                                open_tab_slur.insert(
                                    v_idx,
                                    (col_cx, max_fx, top_string, tab_seq, has_hp_start, top_fret),
                                );
                            }

                            // Articulations above String 1 (clear of String 1 corridor ties).
                            let non_fermata = ev.articulations - ArticulationSet::FERMATA;
                            draw_articulations(
                                p_prims,
                                non_fermata,
                                col_cx,
                                -0.25,
                                staff_h,
                                false,
                                false,
                                v_idx,
                            );

                            // Bottom-aligned below-staff TAB rhythm baseline (`staff_h + 2.80 sp`).
                            let rhythm_bot = staff_h + 2.80;
                            if dots > 0 {
                                let dot_base_x = col_cx + if base_denom >= 8 { 0.88 } else { 0.48 };
                                for d in 0..dots {
                                    p_prims.push(DrawPrimitive::SmuflGlyph {
                                        pos_sp: PointSp::new(
                                            dot_base_x + (d as f32) * 0.48,
                                            rhythm_bot - 0.35,
                                        ),
                                        glyph: Glyph::AugmentationDot,
                                        codepoint: Glyph::AugmentationDot.codepoint(),
                                        scale: 1.0,
                                        role: ColorRole::Ink,
                                        event_id: Some(ev_id),
                                    });
                                }
                            }

                            let hit_rect = RectSp::new(
                                min_fx - 0.28,
                                min_sy - 0.62,
                                (max_fx - min_fx) + 0.56,
                                (max_sy - min_sy) + 1.24,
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

                            let beat_unit = time.beam_group_unit();
                            let beat_bucket = (offset / beat_unit).to_integer();
                            let stem_len = if base_denom == 2 { 0.98 } else { 2.02 };
                            let stem_top = rhythm_bot - stem_len;
                            placed_events.push(PlacedNoteInfo {
                                event_id: ev_id,
                                x,
                                head_w: 1.16,
                                top_y: stem_top,
                                bot_y: stem_top,
                                avg_pos: 4.0,
                                base_denom,
                                beat_bucket,
                                stem_up: false,
                                force_stem_dir: Some(false),
                                custom_stem_len: Some(stem_len),
                                flag_scale: 0.72,
                                center_stem_x: true,
                                stem_up_se_y: 0.0,
                                stem_down_nw_y: 0.0,
                                staff_bottom_y: staff_h,
                                tuplet: tuplet_info,
                                has_fermata: ev.articulations.contains(ArticulationSet::FERMATA),
                                tremolo_strokes: 0,
                                has_glissando: false,
                                stem_tip_y: rhythm_bot,
                                is_beamed: false,
                            });
                        }
                        EventKind::Note(_) | EventKind::Chord(_) => {
                            let (ottava_vis_steps, _) = if clef.is_percussion() {
                                (0, 0)
                            } else {
                                doc.ottava_displacement_at(p_idx, m_idx, offset)
                            };
                            let vis_pos = |p: Pitch| p.staff_position(clef) + ottava_vis_steps;
                            let mut sorted_notes: Vec<(usize, NoteData)> = match &ev.kind {
                                EventKind::Rest => Vec::new(),
                                EventKind::Note(n) => {
                                    let mut dn = *n;
                                    dn.pitch = upper_staff_display_pitch(
                                        doc, p_idx, raw_clef, dual_tab, dn.pitch,
                                    );
                                    vec![(0, dn)]
                                }
                                EventKind::Chord(notes) => notes
                                    .iter()
                                    .copied()
                                    .enumerate()
                                    .map(|(orig_idx, mut dn)| {
                                        dn.pitch = upper_staff_display_pitch(
                                            doc, p_idx, raw_clef, dual_tab, dn.pitch,
                                        );
                                        (orig_idx, dn)
                                    })
                                    .collect(),
                            };
                            sorted_notes.sort_by_key(|(_, n)| (vis_pos(n.pitch), n.pitch.alter));
                            // Deduplicate exact-unison notes within a single 5-line chord (e.g.,
                            // guitar unison double-stops across two strings in StaffTab dual view)
                            // while preserving outgoing tie indices and keeping chromatic unisons
                            // (different `alter`) separate for side-by-side displacement.
                            let mut deduped_notes: Vec<(usize, NoteData)> =
                                Vec::with_capacity(sorted_notes.len());
                            for (orig_idx, nd) in sorted_notes {
                                let key = (
                                    vis_pos(nd.pitch),
                                    nd.pitch.alter,
                                    nd.technique.dead_note,
                                    nd.technique.harmonic.is_some(),
                                );
                                if let Some(prev) = deduped_notes.last_mut() {
                                    let prev_key = (
                                        vis_pos(prev.1.pitch),
                                        prev.1.pitch.alter,
                                        prev.1.technique.dead_note,
                                        prev.1.technique.harmonic.is_some(),
                                    );
                                    if prev_key == key {
                                        if ev.is_note_tied(orig_idx) {
                                            *prev = (orig_idx, nd);
                                        }
                                        continue;
                                    }
                                }
                                deduped_notes.push((orig_idx, nd));
                            }
                            let sorted_notes = deduped_notes;
                            let pitches: Vec<Pitch> =
                                sorted_notes.iter().map(|(_, n)| n.pitch).collect();

                            let note_glyphs: Vec<(Glyph, DrumHeadStyle, f32)> = sorted_notes
                                .iter()
                                .map(|&(_, note_data)| {
                                    let pitch = note_data.pitch;
                                    if clef.is_percussion() {
                                        let style = drum_notation_spec(pitch.to_midi()).head_style;
                                        let g = drum_notehead_glyph(style, base_denom);
                                        let w =
                                            drum_notehead_width(metrics, font_theme, g, base_denom);
                                        (g, style, w)
                                    } else if note_data.technique.dead_note {
                                        let style = DrumHeadStyle::Cross;
                                        let g = drum_notehead_glyph(style, base_denom);
                                        let w =
                                            drum_notehead_width(metrics, font_theme, g, base_denom);
                                        (g, style, w)
                                    } else if note_data.technique.harmonic.is_some() {
                                        let style = DrumHeadStyle::Diamond;
                                        let g = drum_notehead_glyph(style, base_denom);
                                        let w =
                                            drum_notehead_width(metrics, font_theme, g, base_denom);
                                        (g, style, w)
                                    } else {
                                        let g = match base_denom {
                                            1 => Glyph::NoteheadWhole,
                                            2 => Glyph::NoteheadHalf,
                                            _ => Glyph::NoteheadBlack,
                                        };
                                        let w = match base_denom {
                                            1 => metrics.notehead_whole_width,
                                            2 => metrics.notehead_half_width,
                                            _ => metrics.notehead_black_width,
                                        };
                                        (g, DrumHeadStyle::Normal, w)
                                    }
                                })
                                .collect();
                            let head_w = note_glyphs
                                .iter()
                                .map(|&(_, _, w)| w)
                                .fold(metrics.notehead_black_width, f32::max);

                            let (Some(&first_p), Some(&last_p)) = (pitches.first(), pitches.last())
                            else {
                                continue;
                            };
                            let min_pos = vis_pos(first_p);
                            let max_pos = vis_pos(last_p);
                            let avg_pos = (min_pos + max_pos) as f32 * 0.5;
                            let top_y = staff_pos_to_y(0.0, max_pos);
                            let bot_y = staff_pos_to_y(0.0, min_pos);
                            let stem_up = if voice_count > 1 {
                                v_idx == 0
                            } else if clef.is_percussion() {
                                true
                            } else {
                                avg_pos < 4.0
                            };
                            let bot_style = note_glyphs
                                .first()
                                .map(|&(_, s, _)| s)
                                .unwrap_or(DrumHeadStyle::Normal);
                            let top_style = note_glyphs
                                .last()
                                .map(|&(_, s, _)| s)
                                .unwrap_or(DrumHeadStyle::Normal);
                            let stem_up_se_y = drum_stem_anchor_y(bot_style, metrics, true);
                            let stem_down_nw_y = drum_stem_anchor_y(top_style, metrics, false);

                            // Adjacent 2nd-interval & chromatic-unison horizontal notehead displacement.
                            let mut displaced = vec![false; pitches.len()];
                            if pitches.len() >= 2 {
                                if stem_up {
                                    for k in 1..pitches.len() {
                                        if vis_pos(pitches[k]) - vis_pos(pitches[k - 1]) <= 1
                                            && !displaced[k - 1]
                                        {
                                            displaced[k] = true;
                                        }
                                    }
                                } else {
                                    for k in (0..pitches.len() - 1).rev() {
                                        if vis_pos(pitches[k + 1]) - vis_pos(pitches[k]) <= 1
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

                            // Collect & stagger all explicit accidentals in this chord (from the
                            // chronological staff-wide accidental pre-pass).
                            let mut needed_accs: Vec<(i32, i8)> = Vec::new();
                            for &(orig_idx, note_data) in &sorted_notes {
                                if let Some(&alter) =
                                    shown_accidental.get(&(v_idx, e_idx, orig_idx))
                                {
                                    let pos = vis_pos(note_data.pitch);
                                    needed_accs.push((pos, alter));
                                }
                            }
                            let mut leftmost_x = min_head_x;
                            if !needed_accs.is_empty() {
                                let acc_pos_list: Vec<i32> =
                                    needed_accs.iter().map(|(p, _)| *p).collect();
                                let cols = assign_accidental_columns(
                                    &acc_pos_list,
                                    metrics.accidental_min_step_gap,
                                );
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
                                    let gr_pitch = upper_staff_display_pitch(
                                        doc, p_idx, raw_clef, dual_tab, gr.pitch,
                                    );
                                    let gy = staff_pos_to_y(0.0, vis_pos(gr_pitch));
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

                            // Draw above-staff ornament glyphs (trill / mordent / turn / tap / vibrato).
                            let mut orn_y = top_y.min(0.0) - 0.95;
                            let mut drew_orn = false;
                            if ev.ornaments.contains(OrnamentSet::TRILL) {
                                p_prims.push(DrawPrimitive::SmuflGlyph {
                                    pos_sp: PointSp::new(x + 0.05, orn_y),
                                    glyph: Glyph::OrnamentTrill,
                                    codepoint: Glyph::OrnamentTrill.codepoint(),
                                    scale: 0.92,
                                    role: ColorRole::Ink,
                                    event_id: Some(ev_id),
                                });
                                drew_orn = true;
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
                                drew_orn = true;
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
                                drew_orn = true;
                            }
                            if drew_orn {
                                orn_y -= 1.05;
                            }
                            let staff_has_tap = sorted_notes.iter().any(|(_, n)| n.technique.tap);
                            let staff_has_vib =
                                sorted_notes.iter().any(|(_, n)| n.technique.vibrato);
                            if staff_has_tap {
                                let sz = 0.86f32;
                                let lw = estimate_text_width_sp("T", sz);
                                let cx = x + v_shift + head_w * 0.5;
                                p_prims.push(DrawPrimitive::TextLabel {
                                    pos_sp: PointSp::new(cx - lw * 0.5, orn_y),
                                    text: "T".to_owned(),
                                    size_sp: sz,
                                    bold: true,
                                    italic: true,
                                    role: ColorRole::Ink,
                                });
                                orn_y -= 0.98;
                            }
                            if staff_has_vib {
                                let cx = x + v_shift + head_w * 0.5;
                                emit_vibrato_wave(p_prims, cx, orn_y - 0.15, 1.38, ev_id);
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

                            // Draw noteheads, optional ghost parentheses `(●)`, & deduplicated augmentation dots.
                            let any_ghost_head =
                                sorted_notes.iter().any(|(_, n)| n.technique.ghost_note);
                            let mut dot_ys_drawn: Vec<i32> = Vec::new();
                            for (k, pitch) in pitches.iter().enumerate() {
                                let pos = vis_pos(*pitch);
                                let y = staff_pos_to_y(0.0, pos);
                                let hx = head_xs[k];
                                let (head_glyph, _, this_head_w) = note_glyphs[k];

                                p_prims.push(DrawPrimitive::SmuflGlyph {
                                    pos_sp: PointSp::new(hx, y),
                                    glyph: head_glyph,
                                    codepoint: head_glyph.codepoint(),
                                    scale: 1.0,
                                    role: ColorRole::Ink,
                                    event_id: Some(ev_id),
                                });
                                if sorted_notes[k].1.technique.ghost_note {
                                    let _ = emit_ghost_parens(
                                        p_prims,
                                        hx,
                                        hx + this_head_w,
                                        y,
                                        0.48,
                                        0.16,
                                        ev_id,
                                    );
                                }

                                if dots > 0 {
                                    let dot_pos =
                                        if pos.rem_euclid(2) == 0 { pos + 1 } else { pos };
                                    if !dot_ys_drawn.contains(&dot_pos) {
                                        dot_ys_drawn.push(dot_pos);
                                        let dot_y = staff_pos_to_y(0.0, dot_pos);
                                        let ghost_dot_pad = if any_ghost_head { 0.40 } else { 0.0 };
                                        for d in 0..dots {
                                            p_prims.push(DrawPrimitive::SmuflGlyph {
                                                pos_sp: PointSp::new(
                                                    max_head_right
                                                        + 0.34
                                                        + ghost_dot_pad
                                                        + (d as f32) * 0.52,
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

                            // Per-pitch tie handling (supports single notes & multi-note chords cleanly,
                            // indexing original chord note indices and honoring 8va/8vb staff shift).
                            let pitch_count = sorted_notes.len();
                            for (k, &(orig_idx, note_data)) in sorted_notes.iter().enumerate() {
                                let pitch = note_data.pitch;
                                let midi = pitch.to_midi();
                                let py = staff_pos_to_y(0.0, vis_pos(pitch));
                                let arch_down = if pitch_count > 1 {
                                    k < pitch_count / 2
                                } else if voice_count > 1 {
                                    v_idx > 0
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
                                if ev.is_note_tied(orig_idx) {
                                    let start_y = if arch_down { py + 0.45 } else { py - 0.45 };
                                    open_ties.insert(
                                        (v_idx, midi),
                                        (PointSp::new(max_head_right - 0.06, start_y), arch_down),
                                    );
                                }
                            }

                            // Incoming 5-line slide stroke from previous notehead in this voice.
                            let mid_note_y = (top_y + bot_y) * 0.5;
                            if let Some((prev_r, prev_y)) = prev_staff_slide.remove(&v_idx) {
                                let sx0 = prev_r + 0.20;
                                let sx1 = min_head_x - 0.20;
                                if sx1 - sx0 >= 0.22 {
                                    p_prims.push(build_slanted_ribbon(
                                        sx0,
                                        prev_y,
                                        sx1,
                                        mid_note_y,
                                        0.09,
                                        Some(ev_id),
                                    ));
                                }
                            }
                            if sorted_notes
                                .iter()
                                .any(|(_, n)| n.technique.slide.is_some())
                            {
                                prev_staff_slide.insert(v_idx, (max_head_right, mid_note_y));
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

                            let beat_unit = time.beam_group_unit();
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
                                force_stem_dir: if clef.is_percussion() && voice_count <= 1 {
                                    Some(true)
                                } else {
                                    None
                                },
                                custom_stem_len: None,
                                flag_scale: 1.0,
                                center_stem_x: false,
                                stem_up_se_y,
                                stem_down_nw_y,
                                staff_bottom_y: STAFF_HEIGHT_SP,
                                tuplet: tuplet_info,
                                has_fermata: ev.articulations.contains(ArticulationSet::FERMATA),
                                tremolo_strokes,
                                has_glissando,
                                stem_tip_y: if stem_up { top_y - 3.5 } else { bot_y + 3.5 },
                                is_beamed: false,
                            });
                        }
                    }

                    if is_tab_staff && ml_idx == 0 && e_idx == 0 {
                        incoming_tab_ties.retain(|&(v, _), _| v != v_idx);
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

            // Draw Fermatas strictly above the top staff line and above all stems/noteheads
            // across all voices near `f.center_x`.
            for f in pending_fermatas {
                let mut local_top_y = f.event_min_y.min(0.0);
                let fx_min = f.center_x - 1.45;
                let fx_max = f.center_x + 1.45;
                for pr in p_prims.iter() {
                    let (px0, px1, py0) = match pr {
                        DrawPrimitive::Rect { rect_sp, role, .. }
                            if *role == ColorRole::Ink && rect_sp.h <= 6.5 =>
                        {
                            (rect_sp.x, rect_sp.x + rect_sp.w, rect_sp.y)
                        }
                        DrawPrimitive::SmuflGlyph { pos_sp, .. } => {
                            (pos_sp.x - 0.6, pos_sp.x + 1.4, pos_sp.y - 0.6)
                        }
                        _ => continue,
                    };
                    if px1 >= fx_min && px0 <= fx_max {
                        local_top_y = local_top_y.min(py0);
                    }
                }
                let fermata_y = local_top_y - 0.9;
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
        for (_, (prev_ink_r, prev_str)) in open_tab_ties {
            let sy = tab_string_y_for_count(0.0, prev_str, tab_strings);
            let x0 = prev_ink_r + 0.10;
            let x1 = (x0 + 1.25).min(actual_system_right - 0.12);
            if x1 > x0 + 0.25 {
                p_prims.push(build_tapered_arc(
                    PointSp::new(x0, sy - 0.22),
                    PointSp::new(x1, sy - 0.22),
                    -0.34,
                    None,
                ));
            }
        }
        if let Some((pm_s, pm_e)) = active_pm_run.take() {
            synthesized_pm_slices.push(PendingSpannerSlice {
                kind: SpannerKind::PalmMute,
                x_start: pm_s,
                x_end: pm_e,
                show_start_label: true,
                show_end_hook: true,
            });
        }
        if let Some((lr_s, lr_e)) = active_lr_run.take() {
            synthesized_lr_slices.push(PendingSpannerSlice {
                kind: SpannerKind::LetRing,
                x_start: lr_s,
                x_end: lr_e,
                show_start_label: true,
                show_end_hook: true,
            });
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
                    let m_dur = doc.effective_time(p_idx, m_idx).measure_duration();
                    resolve_measure_beat_x(
                        &measure_tp_x[pos],
                        beat,
                        m_dur,
                        ml.content_start_x,
                        ml.x_end - 0.35,
                    )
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
            let min_span_w = if sp.kind == SpannerKind::Pedal {
                0.55
            } else {
                1.45
            };
            let x_end = x_for_anchor(em, sp.end_beat, true).max(x_start + min_span_w);
            part_spanners[p_idx].push(PendingSpannerSlice {
                kind: sp.kind,
                x_start,
                x_end,
                show_start_label: sm >= measure_range.start,
                show_end_hook: em < measure_range.end,
            });
        }

        if !doc
            .spanners
            .iter()
            .any(|s| s.part_idx == p_idx && s.kind == SpannerKind::PalmMute)
        {
            part_spanners[p_idx].extend(synthesized_pm_slices);
        }
        if !doc
            .spanners
            .iter()
            .any(|s| s.part_idx == p_idx && s.kind == SpannerKind::LetRing)
        {
            part_spanners[p_idx].extend(synthesized_lr_slices);
        }

        // Measure exact ink vertical extents of this part BEFORE allocating lanes!
        for pr in p_prims.iter() {
            let (y0, y1) = primitive_y_extents(font_theme, pr);
            part_min_y[p_idx] = part_min_y[p_idx].min(y0);
            part_max_y[p_idx] = part_max_y[p_idx].max(y1);
        }

        // 1. BELOW-staff Dynamics lane, deduplicated across simultaneous voices and nudged
        //    horizontally when consecutive markings crowd (e.g. `fp` followed quickly by `sfz`).
        if !part_dynamics[p_idx].is_empty() {
            let dyn_baseline_y = part_max_y[p_idx].max(staff_h + 0.7) + 1.55;
            part_dynamics[p_idx].sort_by(|a, b| {
                a.x_sp
                    .partial_cmp(&b.x_sp)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let mut lane_right_x: Vec<f32> = Vec::new();
            let mut drawn_dyns: Vec<(f32, DynamicMark)> = Vec::new();
            let mut bot_baseline_y = dyn_baseline_y;
            for d in &part_dynamics[p_idx] {
                if drawn_dyns
                    .iter()
                    .any(|(px, pm)| (px - d.x_sp).abs() < 0.45 && *pm == d.mark)
                {
                    continue;
                }
                drawn_dyns.push((d.x_sp, d.mark));
                let text_w = estimate_text_width_sp(d.mark.as_str(), 1.32).max(0.35);
                let hit_w = text_w.max(1.2);
                let lane_idx = match lane_right_x.iter().position(|&rx| d.x_sp >= rx) {
                    Some(idx) => {
                        lane_right_x[idx] = d.x_sp + text_w + 0.30;
                        idx
                    }
                    None => {
                        lane_right_x.push(d.x_sp + text_w + 0.30);
                        lane_right_x.len() - 1
                    }
                };
                let dy = dyn_baseline_y + (lane_idx as f32) * 1.60;
                bot_baseline_y = bot_baseline_y.max(dy);
                part_hits[p_idx].push((
                    RectSp::new(d.x_sp - 0.2, dy - 1.3, hit_w + 0.4, 1.7),
                    HitTarget::Dynamic {
                        part_idx: p_idx,
                        measure_idx: d.measure_idx,
                        event_id: d.event_id,
                    },
                ));
                p_prims.push(DrawPrimitive::TextLabel {
                    pos_sp: PointSp::new(d.x_sp, dy),
                    text: d.mark.as_str().to_owned(),
                    size_sp: 1.32,
                    bold: true,
                    italic: true,
                    role: ColorRole::Dynamic,
                });
            }
            part_max_y[p_idx] = bot_baseline_y + 0.55;
        }
        let mut hairpin_slices: Vec<_> = part_spanners[p_idx]
            .iter()
            .copied()
            .filter(|s| {
                matches!(
                    s.kind,
                    SpannerKind::HairpinCrescendo | SpannerKind::HairpinDiminuendo
                )
            })
            .collect();
        hairpin_slices.sort_by(|a, b| {
            a.x_start
                .partial_cmp(&b.x_start)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        if !hairpin_slices.is_empty() {
            let hp_mid_y = part_max_y[p_idx].max(staff_h + 0.9) + 1.0;
            for i in 0..hairpin_slices.len() {
                let sp = hairpin_slices[i];
                let hp_end = hairpin_slices
                    .get(i + 1)
                    .map_or(sp.x_end, |next| sp.x_end.min(next.x_start - 0.25))
                    .max(sp.x_start + 0.5);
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
                        PathCmdSp::LineTo(PointSp::new(hp_end, hp_mid_y - r_off)),
                        PathCmdSp::LineTo(PointSp::new(hp_end, hp_mid_y - r_off + 0.11)),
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
                        PathCmdSp::LineTo(PointSp::new(hp_end, hp_mid_y + r_off - 0.11)),
                        PathCmdSp::LineTo(PointSp::new(hp_end, hp_mid_y + r_off)),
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
                let lyr_baseline_y = part_max_y[p_idx].max(staff_h + 0.9) + 1.65;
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

        // 3. BELOW-staff Pedal lane (`Ped.` ... `*` bracket), clamped cleanly before adjacent `Ped.`.
        let mut pedal_slices: Vec<_> = part_spanners[p_idx]
            .iter()
            .copied()
            .filter(|s| s.kind == SpannerKind::Pedal)
            .collect();
        pedal_slices.sort_by(|a, b| {
            a.x_start
                .partial_cmp(&b.x_start)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        if !pedal_slices.is_empty() {
            let ped_y = part_max_y[p_idx].max(staff_h + 1.0) + 1.45;
            let ped_label_advance = estimate_text_width_sp("Ped.", 1.15).max(2.35) + 0.15;
            for i in 0..pedal_slices.len() {
                let sp = pedal_slices[i];
                let clamped_x_end = pedal_slices
                    .get(i + 1)
                    .map_or(sp.x_end, |next| sp.x_end.min(next.x_start - 0.35));
                let line_start = if sp.show_start_label {
                    p_prims.push(DrawPrimitive::TextLabel {
                        pos_sp: PointSp::new(sp.x_start, ped_y),
                        text: "Ped.".to_owned(),
                        size_sp: 1.15,
                        bold: true,
                        italic: true,
                        role: ColorRole::Ink,
                    });
                    sp.x_start + ped_label_advance
                } else {
                    sp.x_start
                };
                let line_end = (clamped_x_end - 0.12).max(line_start);
                if line_end > line_start + 0.10 {
                    p_prims.push(DrawPrimitive::Rect {
                        rect_sp: RectSp::new(line_start, ped_y - 0.15, line_end - line_start, 0.1),
                        role: ColorRole::Ink,
                        pixel_snap_y: true,
                    });
                }
                if sp.show_end_hook && clamped_x_end > line_start + 0.05 {
                    p_prims.push(DrawPrimitive::Rect {
                        rect_sp: RectSp::new(
                            (line_end - 0.1).max(line_start),
                            ped_y - 0.65,
                            0.1,
                            0.6,
                        ),
                        role: ColorRole::Ink,
                        pixel_snap_y: false,
                    });
                }
            }
            part_max_y[p_idx] = ped_y + 0.55;
        }

        // 3b. Synchronized Dual View: append notehead-aligned Jianpu or 6-Line TAB strip below this part.
        match dual_mode {
            DualStripMode::Jianpu => {
                part_max_y[p_idx] = crate::jianpu_layout::append_aligned_dual_jianpu_for_part(
                    doc,
                    font_theme,
                    p_idx,
                    &measure_layouts,
                    &measure_tp_x,
                    left_indent,
                    part_max_y[p_idx],
                    p_prims,
                    &mut part_hits[p_idx],
                );
            }
            DualStripMode::Tab if !raw_part_clefs[p_idx].is_percussion() => {
                part_max_y[p_idx] = append_aligned_dual_tab_for_part(
                    doc,
                    font_theme,
                    metrics,
                    p_idx,
                    &measure_layouts,
                    &measure_tp_x,
                    left_indent,
                    actual_system_right,
                    total_measures,
                    part_max_y[p_idx],
                    p_prims,
                    &mut part_hits[p_idx],
                );
            }
            _ => {}
        }

        // 3c. ABOVE-staff Palm Mute lane (`P.M. - - -` dashed bracket).
        let mut pm_slices: Vec<_> = part_spanners[p_idx]
            .iter()
            .copied()
            .filter(|s| s.kind == SpannerKind::PalmMute)
            .collect();
        pm_slices.sort_by(|a, b| {
            a.x_start
                .partial_cmp(&b.x_start)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        if !pm_slices.is_empty() {
            let pm_y = part_min_y[p_idx].min(-0.9) - 1.05;
            let pm_lbl_w = estimate_text_width_sp("P.M.", 0.96) + 0.35;
            for i in 0..pm_slices.len() {
                let sp = pm_slices[i];
                let pm_end = pm_slices
                    .get(i + 1)
                    .map_or(sp.x_end, |next| sp.x_end.min(next.x_start - 0.30));
                let mut dash_x = sp.x_start;
                if sp.show_start_label {
                    p_prims.push(DrawPrimitive::TextLabel {
                        pos_sp: PointSp::new(sp.x_start, pm_y + 0.32),
                        text: "P.M.".to_owned(),
                        size_sp: 0.96,
                        bold: true,
                        italic: true,
                        role: ColorRole::Ink,
                    });
                    dash_x += pm_lbl_w;
                }
                while dash_x + 0.32 < pm_end {
                    let dw = (0.42f32).min(pm_end - dash_x);
                    p_prims.push(DrawPrimitive::Rect {
                        rect_sp: RectSp::new(dash_x, pm_y, dw, 0.09),
                        role: ColorRole::Ink,
                        pixel_snap_y: true,
                    });
                    dash_x += 0.78;
                }
                if sp.show_end_hook && pm_end > sp.x_start + 0.25 {
                    p_prims.push(DrawPrimitive::Rect {
                        rect_sp: RectSp::new(pm_end - 0.09, pm_y, 0.09, 0.50),
                        role: ColorRole::Ink,
                        pixel_snap_y: false,
                    });
                }
            }
            part_min_y[p_idx] = pm_y - 0.85;
        }

        // 3d. ABOVE-staff Let Ring lane (`let ring - - - ┐` dashed bracket).
        let mut lr_slices: Vec<_> = part_spanners[p_idx]
            .iter()
            .copied()
            .filter(|s| s.kind == SpannerKind::LetRing)
            .collect();
        lr_slices.sort_by(|a, b| {
            a.x_start
                .partial_cmp(&b.x_start)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        if !lr_slices.is_empty() {
            let lr_y = part_min_y[p_idx].min(-0.9) - 1.05;
            let lr_lbl_w = estimate_text_width_sp("let ring", 0.94) + 0.35;
            for i in 0..lr_slices.len() {
                let sp = lr_slices[i];
                let lr_end = lr_slices
                    .get(i + 1)
                    .map_or(sp.x_end, |next| sp.x_end.min(next.x_start - 0.30));
                let mut dash_x = sp.x_start;
                if sp.show_start_label {
                    p_prims.push(DrawPrimitive::TextLabel {
                        pos_sp: PointSp::new(sp.x_start, lr_y + 0.32),
                        text: "let ring".to_owned(),
                        size_sp: 0.94,
                        bold: false,
                        italic: true,
                        role: ColorRole::Ink,
                    });
                    dash_x += lr_lbl_w;
                }
                while dash_x + 0.32 < lr_end {
                    let dw = (0.42f32).min(lr_end - dash_x);
                    p_prims.push(DrawPrimitive::Rect {
                        rect_sp: RectSp::new(dash_x, lr_y, dw, 0.085),
                        role: ColorRole::Ink,
                        pixel_snap_y: true,
                    });
                    dash_x += 0.78;
                }
                if sp.show_end_hook && lr_end > sp.x_start + 0.25 {
                    p_prims.push(DrawPrimitive::Rect {
                        rect_sp: RectSp::new(lr_end - 0.085, lr_y, 0.085, 0.48),
                        role: ColorRole::Ink,
                        pixel_snap_y: false,
                    });
                }
            }
            part_min_y[p_idx] = lr_y - 0.85;
        }

        // 4. ABOVE-staff Ottava lane (`8va` / `8vb` dashed line).
        let mut ottava_slices: Vec<_> = part_spanners[p_idx]
            .iter()
            .copied()
            .filter(|s| matches!(s.kind, SpannerKind::OttavaUp | SpannerKind::OttavaDown))
            .collect();
        ottava_slices.sort_by(|a, b| {
            a.x_start
                .partial_cmp(&b.x_start)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        if !ottava_slices.is_empty() {
            let ott_y = part_min_y[p_idx].min(-0.9) - 1.15;
            for i in 0..ottava_slices.len() {
                let sp = ottava_slices[i];
                let ott_end = ottava_slices
                    .get(i + 1)
                    .map_or(sp.x_end, |next| sp.x_end.min(next.x_start - 0.25));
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
                while dash_x + 0.35 < ott_end {
                    let dw = (0.48f32).min(ott_end - dash_x);
                    p_prims.push(DrawPrimitive::Rect {
                        rect_sp: RectSp::new(dash_x, ott_y, dw, 0.1),
                        role: ColorRole::Ink,
                        pixel_snap_y: true,
                    });
                    dash_x += 0.85;
                }
                if sp.show_end_hook && ott_end > sp.x_start + 0.25 {
                    p_prims.push(DrawPrimitive::Rect {
                        rect_sp: RectSp::new(ott_end - 0.1, ott_y, 0.1, 0.6),
                        role: ColorRole::Ink,
                        pixel_snap_y: false,
                    });
                }
            }
            part_min_y[p_idx] = ott_y - 0.9;
        }

        // 5. ABOVE-staff Chord Symbol (+ optional Guitar Fretboard Diagram) lane!
        if !part_chords[p_idx].is_empty() {
            let chord_baseline_y = part_min_y[p_idx].min(-0.85) - 0.85;
            part_chords[p_idx].sort_by(|a, b| {
                a.x_sp
                    .partial_cmp(&b.x_sp)
                    .unwrap_or(std::cmp::Ordering::Equal)
            });
            let mut lane_right_x: Vec<f32> = Vec::new();
            let mut drawn_chords: Vec<(f32, String)> = Vec::new();
            let mut top_ink_y = chord_baseline_y - 1.55;
            let show_auto_diag = doc.parts[p_idx].show_chord_diagrams;
            let any_diagram = part_chords[p_idx].iter().any(|ch| {
                ch.fretboard.is_some()
                    || (show_auto_diag && standard_guitar_chord_fretboard(&ch.text).is_some())
            });
            let lane_step_y = if any_diagram { 4.25 } else { 1.70 };
            for ch in &part_chords[p_idx] {
                if drawn_chords
                    .iter()
                    .any(|(px, pt)| (px - ch.x_sp).abs() < 0.35 && pt == &ch.text)
                {
                    continue;
                }
                drawn_chords.push((ch.x_sp, ch.text.clone()));
                let diag = ch.fretboard.as_ref().cloned().or_else(|| {
                    if show_auto_diag {
                        standard_guitar_chord_fretboard(&ch.text)
                    } else {
                        None
                    }
                });
                let text_w = estimate_text_width_sp(&ch.text, 1.4).max(0.35);
                let diag_w = diag.as_ref().map_or(0.0f32, |fb| {
                    let n_str = fb.string_frets.len().clamp(4, 6);
                    let gw = (n_str - 1) as f32 * 0.36 + 0.35;
                    if fb.first_fret > 1 {
                        gw + 1.15
                    } else {
                        gw
                    }
                });
                let slot_w = text_w.max(diag_w);
                let hit_w = slot_w.max(1.6);
                let lane_idx = match lane_right_x.iter().position(|&rx| ch.x_sp >= rx) {
                    Some(idx) => {
                        lane_right_x[idx] = ch.x_sp + slot_w + 0.35;
                        idx
                    }
                    None => {
                        lane_right_x.push(ch.x_sp + slot_w + 0.35);
                        lane_right_x.len() - 1
                    }
                };
                let y = chord_baseline_y - (lane_idx as f32) * lane_step_y;
                top_ink_y = top_ink_y.min(y - 1.55);
                part_hits[p_idx].push((
                    RectSp::new(ch.x_sp - 0.15, y - 1.4, hit_w + 0.3, 1.7),
                    HitTarget::ChordSymbol {
                        part_idx: p_idx,
                        measure_idx: ch.measure_idx,
                        chord_idx: ch.chord_idx,
                    },
                ));
                p_prims.push(DrawPrimitive::TextLabel {
                    pos_sp: PointSp::new(ch.x_sp, y),
                    text: ch.text.clone(),
                    size_sp: 1.4,
                    bold: true,
                    italic: false,
                    role: ColorRole::ChordSymbol,
                });
                if let Some(fb) = diag {
                    let diag_top = draw_chord_fretboard_diagram(p_prims, &fb, ch.x_sp, y - 1.52);
                    top_ink_y = top_ink_y.min(diag_top - 0.25);
                }
            }
            part_min_y[p_idx] = top_ink_y;
        }

        // 5a. System-0 Capo label (`Capo II`, etc.) cleanly placed above chord / P.M. lanes.
        if measure_range.start == 0 && doc.parts[p_idx].capo_fret > 0 {
            let capo_y = part_min_y[p_idx].min(-1.0) - 0.75;
            p_prims.push(DrawPrimitive::TextLabel {
                pos_sp: PointSp::new(left_indent + 0.35, capo_y),
                text: format!("Capo {}", format_capo_roman(doc.parts[p_idx].capo_fret)),
                size_sp: 1.05,
                bold: true,
                italic: true,
                role: ColorRole::Ink,
            });
            part_min_y[p_idx] = capo_y - 1.05;
        }

        // 5b. ABOVE-staff Tempo Spanner lane (`rit. - - -` / `accel. - - -`).
        let mut tempo_slices: Vec<_> = part_spanners[p_idx]
            .iter()
            .copied()
            .filter(|s| matches!(s.kind, SpannerKind::Ritardando | SpannerKind::Accelerando))
            .collect();
        tempo_slices.sort_by(|a, b| {
            a.x_start
                .partial_cmp(&b.x_start)
                .unwrap_or(std::cmp::Ordering::Equal)
        });
        if !tempo_slices.is_empty() {
            let tempo_y = part_min_y[p_idx].min(-0.9) - 1.05;
            for i in 0..tempo_slices.len() {
                let sp = tempo_slices[i];
                let end_x = tempo_slices
                    .get(i + 1)
                    .map_or(sp.x_end, |next| sp.x_end.min(next.x_start - 0.35));
                let mut dash_x = sp.x_start;
                if sp.show_start_label {
                    let lbl = if sp.kind == SpannerKind::Ritardando {
                        "rit."
                    } else {
                        "accel."
                    };
                    p_prims.push(DrawPrimitive::TextLabel {
                        pos_sp: PointSp::new(sp.x_start, tempo_y + 0.35),
                        text: lbl.to_owned(),
                        size_sp: 1.12,
                        bold: true,
                        italic: true,
                        role: ColorRole::Ink,
                    });
                    dash_x += estimate_text_width_sp(lbl, 1.12) + 0.45;
                }
                while dash_x + 0.35 < end_x {
                    let dw = (0.45f32).min(end_x - dash_x);
                    p_prims.push(DrawPrimitive::Rect {
                        rect_sp: RectSp::new(dash_x, tempo_y, dw, 0.09),
                        role: ColorRole::Ink,
                        pixel_snap_y: true,
                    });
                    dash_x += 0.85;
                }
            }
            part_min_y[p_idx] = tempo_y - 0.95;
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
    let bottom_staff_y = staff_tops[part_count - 1] + part_staff_h[part_count - 1];
    let height_sp = staff_tops[part_count - 1] + part_max_y[part_count - 1] + 0.95;
    let anchor_bottom_y = if dual_mode != DualStripMode::None {
        (height_sp - 0.85).max(bottom_staff_y)
    } else {
        bottom_staff_y
    };

    let mut primitives = Vec::new();
    let mut hit_regions = Vec::new();
    let mut measure_frames = Vec::new();
    let mut beat_anchors = Vec::new();

    // 1. Five-line staves, 1-line percussion staves, or N-string interrupted Guitar/Bass TAB staves.
    for (p_idx, &staff_y) in staff_tops.iter().enumerate() {
        if part_clefs[p_idx].is_tab() {
            emit_interrupted_tab_string_lines(
                &mut primitives,
                left_indent,
                actual_system_right,
                staff_y,
                metrics.staff_line_thickness,
                &part_tab_cutouts[p_idx],
            );
        } else if part_clefs[p_idx].is_percussion()
            && doc.parts[p_idx].staff_lines_override == Some(1)
        {
            let y = staff_y + 2.0 - metrics.staff_line_thickness * 0.5;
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
        } else {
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
    }

    // Left system barline spanning all parts + curly braces strictly on coupled Piano Grand Staff pairs.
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
        let mut is_grand_staff = vec![false; part_count];
        for p_idx in 0..part_count {
            if let Some(partner) = doc.piano_grand_staff_partner(p_idx) {
                if partner == p_idx + 1 {
                    primitives.push(build_grand_staff_brace(
                        left_indent - 0.35,
                        staff_tops[p_idx],
                        staff_tops[partner] + STAFF_HEIGHT_SP,
                    ));
                    is_grand_staff[p_idx] = true;
                    is_grand_staff[partner] = true;
                }
            }
        }
        // Group contiguous runs of >= 2 non-grand-staff ensemble staves (e.g. String Quartet,
        // SATB Choir, Violin+Cello in a Piano Trio, or non-keyboard Duet) with a square bracket `[`.
        let mut run_start: Option<usize> = None;
        for (p_idx, &grand) in is_grand_staff.iter().enumerate() {
            if !grand {
                if run_start.is_none() {
                    run_start = Some(p_idx);
                }
            } else if let Some(start) = run_start.take() {
                if p_idx - start >= 2 {
                    primitives.push(build_ensemble_bracket(
                        left_indent - 0.35,
                        staff_tops[start],
                        staff_tops[p_idx - 1] + part_staff_h[p_idx - 1],
                    ));
                }
            }
        }
        if let Some(start) = run_start {
            if part_count - start >= 2 {
                primitives.push(build_ensemble_bracket(
                    left_indent - 0.35,
                    staff_tops[start],
                    staff_tops[part_count - 1] + part_staff_h[part_count - 1],
                ));
            }
        }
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
                *staff_top_y_sp += dy;
            }
            hit_regions.push((shift_rect_y(rect, dy), target));
        }
        for mut frame in std::mem::take(&mut part_frames[p_idx]) {
            frame.bounds_sp = shift_rect_y(frame.bounds_sp, dy);
            frame.staff_top_y_sp = dy;
            measure_frames.push(frame);
        }
    }

    // 3. Emit measure barlines, repeat barlines/dots, and playback beat anchors.
    // In Dual modes with multiple parts, break barlines per part so vertical rules never slice
    // across intermediate Dual Jianpu / Dual TAB strips, lyrics, or dynamics.
    let bar_spans: Vec<(f32, f32)> = if dual_mode != DualStripMode::None && part_count > 1 {
        (0..part_count)
            .map(|p| (staff_tops[p], part_staff_h[p]))
            .collect()
    } else {
        vec![(top_staff_y, bottom_staff_y - top_staff_y)]
    };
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
            bottom_y_sp: anchor_bottom_y,
        });
        for tp in &sizing.timepoints {
            let q = m_start_q + duration_to_quarters(*tp);
            if q > m_start_q + 1e-6 && q < m_end_q - 1e-6 {
                if let Some(&x) = tp_x.get(tp) {
                    beat_anchors.push(BeatAnchorSp {
                        global_quarter_beat: q,
                        x_sp: x,
                        top_y_sp: top_staff_y,
                        bottom_y_sp: anchor_bottom_y,
                    });
                }
            }
        }
        beat_anchors.push(BeatAnchorSp {
            global_quarter_beat: m_end_q,
            x_sp: ml.x_end,
            top_y_sp: top_staff_y,
            bottom_y_sp: anchor_bottom_y,
        });

        // Start repeat barline + dots if marked.
        if ml.rep_start {
            let rep_x = ml.x_start + ml.attr_w;
            let thin_x = rep_x + metrics.thick_barline_thickness + metrics.barline_separation;
            for &(by, bh) in &bar_spans {
                primitives.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(rep_x, by, metrics.thick_barline_thickness, bh),
                    role: ColorRole::Ink,
                    pixel_snap_y: false,
                });
                primitives.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(thin_x, by, metrics.barline_thickness, bh),
                    role: ColorRole::Ink,
                    pixel_snap_y: false,
                });
            }
            for (p_idx, &sy) in staff_tops.iter().enumerate() {
                let dot_x = thin_x + metrics.barline_thickness + 0.35;
                let dot_ys = if part_clefs[p_idx].is_tab() {
                    tab_repeat_dot_ys(sy, part_tab_strings[p_idx])
                } else {
                    [sy + 1.5, sy + 2.5]
                };
                for dot_y in dot_ys {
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
            for (p_idx, &sy) in staff_tops.iter().enumerate() {
                let dot_x = thin_x - 0.65;
                let dot_ys = if part_clefs[p_idx].is_tab() {
                    tab_repeat_dot_ys(sy, part_tab_strings[p_idx])
                } else {
                    [sy + 1.5, sy + 2.5]
                };
                for dot_y in dot_ys {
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
            for &(by, bh) in &bar_spans {
                primitives.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(thin_x, by, metrics.barline_thickness, bh),
                    role: ColorRole::Ink,
                    pixel_snap_y: false,
                });
                primitives.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(
                        ml.x_end - metrics.thick_barline_thickness,
                        by,
                        metrics.thick_barline_thickness,
                        bh,
                    ),
                    role: ColorRole::Ink,
                    pixel_snap_y: false,
                });
            }
        } else if is_final {
            let thin_x = ml.x_end
                - metrics.thick_barline_thickness
                - metrics.barline_separation
                - metrics.barline_thickness;
            for &(by, bh) in &bar_spans {
                primitives.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(thin_x, by, metrics.barline_thickness, bh),
                    role: ColorRole::Ink,
                    pixel_snap_y: false,
                });
                primitives.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(
                        ml.x_end - metrics.thick_barline_thickness,
                        by,
                        metrics.thick_barline_thickness,
                        bh,
                    ),
                    role: ColorRole::Ink,
                    pixel_snap_y: false,
                });
            }
        } else {
            for &(by, bh) in &bar_spans {
                primitives.push(DrawPrimitive::Rect {
                    rect_sp: RectSp::new(
                        ml.x_end - metrics.barline_thickness * 0.5,
                        by,
                        metrics.barline_thickness,
                        bh,
                    ),
                    role: ColorRole::Ink,
                    pixel_snap_y: false,
                });
            }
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
