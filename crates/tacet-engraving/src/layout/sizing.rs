use std::collections::{BTreeMap, HashMap};

use num_rational::Ratio;
use tacet_ir::{
    resolve_guitar_tab_frets_for_tuning, split_duration_into_standard_atoms,
    standard_guitar_chord_fretboard, Clef, DiatonicStep, EventKind, MusicalDuration, NoteData,
    OrnamentSet, ScoreDocument,
};

use crate::fonts::{smufl_glyph_bbox, EngravingMetrics};
use crate::types::{DrawPrimitive, MusicFontTheme, PathCmdSp, RectSp};

pub(super) const STAFF_HEIGHT_SP: f32 = 4.0;
pub(crate) const TAB_LINE_STEP_SP: f32 = 1.35;
pub(crate) const TAB_STAFF_HEIGHT_SP: f32 = 5.0 * TAB_LINE_STEP_SP;
pub(crate) const TAB_FRET_GLYPH_SCALE: f32 = 1.02;
pub(super) const RIGHT_MARGIN_SP: f32 = 1.4;

pub(crate) fn tab_staff_height_sp(string_count: usize) -> f32 {
    (string_count.clamp(4, 8) - 1) as f32 * TAB_LINE_STEP_SP
}

pub(crate) fn staff_height_for_part_clef(clef: Clef, tab_strings: usize) -> f32 {
    if clef.is_tab() {
        tab_staff_height_sp(tab_strings)
    } else {
        STAFF_HEIGHT_SP
    }
}

pub(crate) fn tab_string_y_for_count(
    staff_top_y: f32,
    string_1_to_n: u8,
    string_count: usize,
) -> f32 {
    let max_s = string_count.clamp(4, 8) as u8;
    staff_top_y + (string_1_to_n.clamp(1, max_s) - 1) as f32 * TAB_LINE_STEP_SP
}

pub(super) fn effective_upper_clef(
    doc: &ScoreDocument,
    p_idx: usize,
    m_idx: usize,
    dual_tab: bool,
) -> Clef {
    let raw = doc.effective_clef(p_idx, m_idx);
    if dual_tab && raw.is_tab() {
        Clef::Treble
    } else {
        raw
    }
}

pub(super) fn upper_staff_display_pitch(
    doc: &ScoreDocument,
    p_idx: usize,
    raw_clef: Clef,
    dual_tab: bool,
    pitch: tacet_ir::Pitch,
) -> tacet_ir::Pitch {
    if dual_tab
        && raw_clef.is_tab()
        && doc
            .parts
            .get(p_idx)
            .is_some_and(|p| p.transposition_semitones == 0)
    {
        tacet_ir::Pitch::new(pitch.step, pitch.alter, (pitch.octave + 1).min(8))
    } else {
        pitch
    }
}

pub(crate) const fn staff_height_for_clef(clef: Clef) -> f32 {
    if clef.is_tab() {
        TAB_STAFF_HEIGHT_SP
    } else {
        STAFF_HEIGHT_SP
    }
}

#[derive(Debug, Clone)]
pub(super) struct MeasureSizing {
    /// Unified sorted beat offsets (in whole-note fractions) present across all parts/voices.
    pub(super) timepoints: Vec<MusicalDuration>,
    /// Minimum spring width between each timepoint and the next (or barline).
    pub(super) slot_widths_sp: Vec<f32>,
    /// Left clearance needed before slot 0 (accidentals / left-displaced chord noteheads).
    pub(super) first_slot_left_pad_sp: f32,
    /// Total minimum content width (excluding system-start preamble).
    pub(super) content_width_sp: f32,
    /// Mid-measure key/time/clef change width when not at system start.
    pub(super) inline_attr_width_sp: f32,
}

pub(super) fn left_indent_for_parts(part_count: usize) -> f32 {
    if part_count > 1 {
        2.25
    } else {
        1.6
    }
}

pub(super) fn spring_width_for_duration(dur: MusicalDuration) -> f32 {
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
    w.max(crate::fonts::measure_embedded_text_advance_sp(
        text, size_sp,
    ))
}

/// Assigns non-overlapping accidental columns (right-to-left: col 0 closest to notehead)
/// for a sorted list of staff positions that need explicit accidentals.
pub(super) fn assign_accidental_columns(staff_positions: &[i32], min_step_gap: i32) -> Vec<usize> {
    let mut col_last_pos: Vec<Vec<i32>> = Vec::new();
    let mut cols = Vec::with_capacity(staff_positions.len());
    for &pos in staff_positions {
        let mut chosen = None;
        for (c_idx, occupied) in col_last_pos.iter_mut().enumerate() {
            if occupied.iter().all(|&p| (p - pos).abs() >= min_step_gap) {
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

pub(super) fn size_measure(
    doc: &ScoreDocument,
    metrics: &EngravingMetrics,
    m_idx: usize,
    dual_tab: bool,
) -> MeasureSizing {
    let mut slot_min_widths: BTreeMap<MusicalDuration, f32> = BTreeMap::new();
    let mut slot_left_pads: BTreeMap<MusicalDuration, f32> = BTreeMap::new();
    let mut any_events = false;
    let mut max_voice_end = Ratio::new(0, 1);

    for (p_idx, part) in doc.parts.iter().enumerate() {
        let Some(measure) = part.measures.get(m_idx) else {
            continue;
        };
        let raw_clef = doc.effective_clef(p_idx, m_idx);
        let clef = effective_upper_clef(doc, p_idx, m_idx, dual_tab);
        let key = doc.effective_key(p_idx, m_idx);
        let voice_count = measure.voices.len();

        // Chronological staff-wide accidental reservation matching `layout/mod.rs`.
        let mut shown_acc: HashMap<(usize, usize, usize), ()> = HashMap::new();
        if !clef.suppresses_key_and_accidentals() {
            let mut bar_notes: Vec<(MusicalDuration, usize, usize, usize, NoteData)> = Vec::new();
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
                            dn.pitch =
                                upper_staff_display_pitch(doc, p_idx, raw_clef, dual_tab, dn.pitch);
                            bar_notes.push((off, v_idx, e_idx, 0, dn));
                        }
                        EventKind::Chord(notes) => {
                            for (orig_idx, n) in notes.iter().copied().enumerate() {
                                let mut dn = n;
                                dn.pitch = upper_staff_display_pitch(
                                    doc, p_idx, raw_clef, dual_tab, dn.pitch,
                                );
                                bar_notes.push((off, v_idx, e_idx, orig_idx, dn));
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
            for (_off, v_idx, e_idx, orig_idx, note_data) in bar_notes {
                let p = note_data.pitch;
                if let Some(forced) = note_data.accidental_override {
                    active_acc.insert((p.step, p.octave), forced);
                    shown_acc.insert((v_idx, e_idx, orig_idx), ());
                } else {
                    let expected = active_acc
                        .get(&(p.step, p.octave))
                        .copied()
                        .unwrap_or_else(|| key.default_alter_for_step(p.step));
                    if p.alter != expected {
                        active_acc.insert((p.step, p.octave), p.alter);
                        shown_acc.insert((v_idx, e_idx, orig_idx), ());
                    }
                }
            }
        }

        for (v_idx, voice) in measure.voices.iter().enumerate() {
            let mut offset = Ratio::new(0, 1);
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

                let raw_sounding_notes: Vec<NoteData> = match &ev.kind {
                    EventKind::Rest => Vec::new(),
                    EventKind::Note(n) => vec![*n],
                    EventKind::Chord(notes) => notes.clone(),
                };
                let mut sorted_notes: Vec<(usize, NoteData)> = raw_sounding_notes
                    .iter()
                    .copied()
                    .enumerate()
                    .map(|(orig_idx, mut n)| {
                        n.pitch =
                            upper_staff_display_pitch(doc, p_idx, raw_clef, dual_tab, n.pitch);
                        (orig_idx, n)
                    })
                    .collect();
                if !sorted_notes.is_empty() {
                    if clef.is_tab() {
                        let frets = resolve_guitar_tab_frets_for_tuning(
                            &raw_sounding_notes,
                            part.effective_string_tuning(),
                            part.capo_fret,
                        );
                        if frets.iter().any(|fp| fp.fret >= 10) {
                            w = w.max(2.35);
                        }
                        if raw_sounding_notes
                            .iter()
                            .any(|n| n.technique.harmonic.is_some())
                        {
                            w = w.max(2.95);
                            left_pad = left_pad.max(0.42);
                        }
                        if raw_sounding_notes.iter().any(|n| n.technique.ghost_note) {
                            w = w.max(2.95);
                            left_pad = left_pad.max(0.42);
                        }
                        if raw_sounding_notes
                            .iter()
                            .any(|n| n.technique.brush.is_some())
                        {
                            left_pad += 0.78;
                        }
                        if raw_sounding_notes.iter().any(|n| n.technique.vibrato) {
                            w = w.max(2.50);
                        }
                        if raw_sounding_notes
                            .iter()
                            .any(|n| n.technique.slide.is_some())
                        {
                            w += 0.90;
                        }
                        if let Some(has_rel) = raw_sounding_notes
                            .iter()
                            .filter(|n| n.technique.bend_quarter_tones > 0)
                            .map(|n| n.technique.bend_release)
                            .reduce(|a, b| a || b)
                        {
                            w += if has_rel { 1.65 } else { 1.15 };
                        }
                    } else {
                        sorted_notes.sort_by_key(|(_, n)| n.pitch.staff_position(clef));
                        let (Some((_, first_n)), Some((_, last_n))) =
                            (sorted_notes.first(), sorted_notes.last())
                        else {
                            continue;
                        };
                        let min_pos = first_n.pitch.staff_position(clef);
                        let max_pos = last_n.pitch.staff_position(clef);
                        let avg_pos = (min_pos + max_pos) as f32 * 0.5;
                        let stem_up = if voice_count > 1 {
                            v_idx == 0
                        } else if clef.is_percussion() {
                            true
                        } else {
                            avg_pos < 4.0
                        };
                        let has_second = sorted_notes.windows(2).any(|win| {
                            (win[1].1.pitch.staff_position(clef)
                                - win[0].1.pitch.staff_position(clef))
                                == 1
                        });
                        if has_second {
                            if stem_up {
                                w += 1.05;
                            } else {
                                left_pad += 1.05;
                            }
                        }

                        let mut acc_positions = Vec::new();
                        for &(orig_idx, note_data) in &sorted_notes {
                            if shown_acc.contains_key(&(v_idx, e_idx, orig_idx)) {
                                acc_positions.push(note_data.pitch.staff_position(clef));
                            }
                        }
                        if !acc_positions.is_empty() {
                            let cols = assign_accidental_columns(
                                &acc_positions,
                                metrics.accidental_min_step_gap,
                            );
                            let num_cols = cols.into_iter().max().unwrap_or(0) + 1;
                            left_pad += (num_cols as f32) * metrics.accidental_col_width + 0.12;
                        }
                        if sorted_notes.iter().any(|(_, n)| n.technique.ghost_note) {
                            left_pad += 0.42;
                            w += 0.40;
                        }
                        if sorted_notes.iter().any(|(_, n)| n.technique.vibrato) {
                            w = w.max(2.50);
                        }

                        if dual_tab && !raw_clef.is_percussion() {
                            let semi = part.transposition_semitones;
                            let tab_notes: Vec<NoteData> = raw_sounding_notes
                                .iter()
                                .copied()
                                .map(|mut n| {
                                    if semi != 0 {
                                        n.pitch = key.spell_transposed_pitch(n.pitch, semi);
                                    }
                                    n
                                })
                                .collect();
                            let frets = resolve_guitar_tab_frets_for_tuning(
                                &tab_notes,
                                part.effective_string_tuning(),
                                part.capo_fret,
                            );
                            if frets.iter().any(|fp| fp.fret >= 10) {
                                w = w.max(2.35);
                            }
                            if tab_notes.iter().any(|n| n.technique.harmonic.is_some()) {
                                w = w.max(2.95);
                                left_pad = left_pad.max(0.42);
                            }
                            if tab_notes.iter().any(|n| n.technique.ghost_note) {
                                w = w.max(2.95);
                                left_pad = left_pad.max(0.42);
                            }
                            if tab_notes.iter().any(|n| n.technique.brush.is_some()) {
                                left_pad += 0.78;
                            }
                            if tab_notes.iter().any(|n| n.technique.vibrato) {
                                w = w.max(2.50);
                            }
                            if tab_notes.iter().any(|n| n.technique.slide.is_some()) {
                                w += 0.90;
                            }
                            if let Some(has_rel) = tab_notes
                                .iter()
                                .filter(|n| n.technique.bend_quarter_tones > 0)
                                .map(|n| n.technique.bend_release)
                                .reduce(|a, b| a || b)
                            {
                                w += if has_rel { 1.65 } else { 1.15 };
                            }
                        }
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
            if offset > max_voice_end {
                max_voice_end = offset;
            }
        }

        // Reserve horizontal space for chord symbols (and fretboard diagrams when shown) so
        // consecutive chords on close beats never collide.
        for chord in &measure.chords {
            let has_diag = chord.fretboard.is_some()
                || (part.show_chord_diagrams
                    && standard_guitar_chord_fretboard(&chord.text).is_some());
            let mut cw = estimate_text_width_sp(&chord.text, 1.4) + 0.75;
            if has_diag {
                let diag_w = chord
                    .fretboard
                    .as_ref()
                    .cloned()
                    .or_else(|| standard_guitar_chord_fretboard(&chord.text))
                    .map(|fb| {
                        let n_str = fb.string_frets.len().clamp(4, 6);
                        let gw = (n_str - 1) as f32 * 0.36 + 0.55;
                        if fb.first_fret > 1 {
                            gw + 1.05
                        } else {
                            gw
                        }
                    })
                    .unwrap_or(2.4);
                cw = cw.max(diag_w + 0.45);
            }
            if let Some(slot_w) = slot_min_widths.get_mut(&chord.beat_offset) {
                if cw > *slot_w {
                    *slot_w = cw;
                }
            }
        }
    }

    // Reserve phantom beat-grid widths for underfilled non-pickup bars so mid-typing notes
    // stay anchored to their musical beat positions without bouncing barlines left and right.
    let is_pickup = doc
        .parts
        .first()
        .and_then(|p| p.measures.get(m_idx))
        .is_some_and(|m| m.is_pickup);
    let eff_time = doc.effective_time(0, m_idx);
    let target_dur = eff_time.measure_duration();
    if any_events && !is_pickup && max_voice_end > Ratio::new(0, 1) && max_voice_end < target_dur {
        let beat_unit = Ratio::new(1, eff_time.den.max(1) as u32);
        let mut phantom_off = max_voice_end;
        let rem = target_dur - max_voice_end;
        for (atom, _dots) in split_duration_into_standard_atoms(rem) {
            if atom > beat_unit && (atom / beat_unit).denom() == &1 {
                let mut left = atom;
                while left >= beat_unit {
                    slot_min_widths
                        .entry(phantom_off)
                        .or_insert_with(|| spring_width_for_duration(beat_unit));
                    phantom_off += beat_unit;
                    left -= beat_unit;
                }
                if left > Ratio::new(0, 1) {
                    slot_min_widths
                        .entry(phantom_off)
                        .or_insert_with(|| spring_width_for_duration(left));
                    phantom_off += left;
                }
            } else {
                slot_min_widths
                    .entry(phantom_off)
                    .or_insert_with(|| spring_width_for_duration(atom));
                phantom_off += atom;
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
        for (p_idx, part) in doc.parts.iter().enumerate() {
            let attrs = part
                .measures
                .get(m_idx)
                .and_then(|m| m.attributes_change)
                .unwrap_or_default();
            let eff_clef = effective_upper_clef(doc, p_idx, m_idx, dual_tab);
            let mut extra = 0.0f32;
            if attrs.clef.is_some() {
                extra += 2.7;
            }
            if let Some(k) = attrs.key {
                if !eff_clef.suppresses_key_and_accidentals() {
                    extra += (k.fifths.unsigned_abs() as f32) * 0.95 + 0.9;
                }
            }
            if let Some(ts) = attrs.time {
                let two_digit = ts.num >= 10 || ts.den >= 10;
                extra += if two_digit { 3.9 } else { 2.7 };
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

pub(super) fn system_preamble_width_sp(
    doc: &ScoreDocument,
    first_m_idx: usize,
    dual_tab: bool,
) -> f32 {
    let clef_w = 3.2;
    let max_fifths = (0..doc.parts.len())
        .filter(|&p| {
            !effective_upper_clef(doc, p, first_m_idx, dual_tab).suppresses_key_and_accidentals()
        })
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
    let two_digit_time = show_time
        && (0..doc.parts.len()).any(|p| {
            let ts = doc.effective_time(p, first_m_idx);
            ts.num >= 10 || ts.den >= 10
        });
    let time_w = if !show_time {
        0.0
    } else if two_digit_time {
        4.1
    } else {
        2.9
    };
    0.7 + clef_w + key_w + time_w + 1.15
}

pub(super) fn break_into_systems(
    doc: &ScoreDocument,
    sized: &[MeasureSizing],
    usable_width_sp: f32,
    dual_tab: bool,
) -> Vec<std::ops::Range<usize>> {
    let left_indent = left_indent_for_parts(doc.parts.len());
    let avail = (usable_width_sp - left_indent - RIGHT_MARGIN_SP).max(20.0);
    let mut ranges = Vec::new();
    let mut start = 0usize;

    while start < sized.len() {
        let preamble = system_preamble_width_sp(doc, start, dual_tab);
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

pub(super) fn staff_pos_to_y(staff_top_y: f32, staff_pos: i32) -> f32 {
    staff_top_y + (8 - staff_pos) as f32 * 0.5
}

pub(crate) fn primitive_y_extents(theme: MusicFontTheme, prim: &DrawPrimitive) -> (f32, f32) {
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

pub(crate) fn shift_primitive_y(prim: &mut DrawPrimitive, dy: f32) {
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

pub(crate) fn shift_rect_y(r: RectSp, dy: f32) -> RectSp {
    RectSp::new(r.x, r.y + dy, r.w, r.h)
}

#[derive(Clone, Copy)]
pub(crate) struct MeasureXLayout {
    pub(crate) m_idx: usize,
    pub(crate) x_start: f32,
    pub(crate) x_end: f32,
    pub(crate) measure_w: f32,
    pub(crate) attr_w: f32,
    pub(crate) content_start_x: f32,
    pub(crate) rep_start: bool,
    pub(crate) rep_end: bool,
    pub(crate) rep_volta: Option<u8>,
}
