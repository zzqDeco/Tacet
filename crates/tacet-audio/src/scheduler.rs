use std::collections::HashSet;

use num_rational::Ratio;
use tacet_ir::{
    duration_to_quarters, ArticulationSet, GuitarBrushDirection, NavigationMark, OrnamentSet,
    ScoreDocument, SlurRole, SpannerKind, TimeSignature,
};

/// Single compiled playback event on the score timeline (in playback quarter-note beats).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScheduledMidiEvent {
    pub start_beat: f64,
    pub duration_beats: f64,
    pub channel: u8,
    pub program: u8,
    pub midi: u8,
    pub velocity: u8,
    /// Optional real-time pitch bend / slide target in semitones (`0.0` = steady pitch).
    pub glide_semitones: f32,
    /// When `true`, pitch bends up to `glide_semitones` and returns to `0.0` (bend + release).
    pub glide_release: bool,
    /// Fraction of note duration before pitch glide starts (`0.06` for bends, `0.55` for slides).
    pub glide_delay_ratio: f32,
    /// True for palm-muted or dead-note damped string articulation.
    pub palm_muted: bool,
    /// True for crystalline natural/artificial guitar harmonic voicing.
    pub harmonic_pure: bool,
    /// True when subtle 5.6 Hz string vibrato LFO should modulate the sustained pitch.
    pub vibrato: bool,
}

impl ScheduledMidiEvent {
    pub const fn simple(
        start_beat: f64,
        duration_beats: f64,
        channel: u8,
        program: u8,
        midi: u8,
        velocity: u8,
    ) -> Self {
        Self {
            start_beat,
            duration_beats,
            channel,
            program,
            midi,
            velocity,
            glide_semitones: 0.0,
            glide_release: false,
            glide_delay_ratio: 0.0,
            palm_muted: false,
            harmonic_pure: false,
            vibrato: false,
        }
    }
}

/// Single compiled MIDI Control Change event (e.g. CC64 sustain pedal) on the playback timeline.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScheduledControlEvent {
    pub beat: f64,
    pub channel: u8,
    pub controller: u8,
    pub value: u8,
}

/// Maps a monotonic playback timeline segment back to its linear score measure beat position
/// and carries per-measure tempo (including smooth `rit.` / `accel.` ramps) and meter metadata.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimelineSegment {
    pub timeline_start_beat: f64,
    pub score_measure_start_beat: f64,
    pub duration_beats: f64,
    pub beats_per_bar: u8,
    pub bpm: f64,
    /// Target BPM at `ramp_end_offset` (equals `bpm` when no `rit.` / `accel.` is active).
    pub end_bpm: f64,
    /// Local beat offset within this segment where tempo ramping begins.
    pub ramp_start_offset: f64,
    /// Local beat offset within this segment where tempo ramping ends.
    pub ramp_end_offset: f64,
    pub time_sig: TimeSignature,
    /// Duration of one metronome click beat in quarter-note units
    /// (e.g. `1.5` for compound `6/8` dotted-quarter, `1.0` for `4/4`, `2.0` for `2/2`, `0.5` for `3/8`).
    pub beat_unit_quarters: f64,
    /// `true` for a leading 1-bar metronome count-in segment prior to musical entry.
    pub is_count_in: bool,
}

impl TimelineSegment {
    /// Returns the instantaneous BPM at `local_offset` beats from `self.timeline_start_beat`.
    pub fn bpm_at_offset(&self, local_offset: f64) -> f64 {
        if (self.end_bpm - self.bpm).abs() < 1e-6 {
            return self.bpm;
        }
        let span = self.ramp_end_offset - self.ramp_start_offset;
        if span <= 1e-6 {
            return if local_offset >= self.ramp_end_offset {
                self.end_bpm
            } else {
                self.bpm
            };
        }
        let t = ((local_offset - self.ramp_start_offset) / span).clamp(0.0, 1.0);
        self.bpm + (self.end_bpm - self.bpm) * t
    }
}

/// Returns the metronome click beat duration in quarter-note beats for simple and compound meters.
pub fn metronome_beat_unit_quarters(ts: TimeSignature) -> f64 {
    if ts.den == 8 && ts.num >= 6 && ts.num.is_multiple_of(3) {
        1.5 // Compound meter (6/8, 9/8, 12/8): dotted-quarter pulse
    } else if ts.den == 2 {
        2.0 // Cut time / half-note pulse
    } else if ts.den == 8 {
        0.5 // Simple eighth-note meter (e.g. 3/8, 5/8)
    } else {
        4.0 / (ts.den.max(1) as f64)
    }
}

/// Options controlling range clamping and count-in bar generation when compiling a timeline.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub struct PlaybackOptions {
    /// Zero-based starting measure index.
    pub start_measure_idx: usize,
    /// Optional inclusive zero-based end measure index (for A–B range loop or excerpt playback).
    pub end_measure_inclusive: Option<usize>,
    /// When `true`, prepends one full bar of metronome count-in clicks before music starts.
    pub count_in: bool,
}

/// Compiled timeline ready for sample-accurate scheduling in the audio thread.
#[derive(Debug, Clone)]
pub struct CompiledTimeline {
    pub events: Vec<ScheduledMidiEvent>,
    pub control_events: Vec<ScheduledControlEvent>,
    pub segments: Vec<TimelineSegment>,
    pub start_beat: f64,
    /// Timeline beat offset where musical playback begins (after any leading count-in bar)
    /// so seamless loop wrap-around skips repeating the count-in.
    pub loop_start_tl_beat: f64,
    pub total_beats: f64,
    pub bpm: f64,
    pub beats_per_bar: u8,
}

impl CompiledTimeline {
    /// Finds `(segment_index, segment)` containing `timeline_beat`.
    pub fn segment_for_timeline_beat(
        &self,
        timeline_beat: f64,
    ) -> Option<(usize, &TimelineSegment)> {
        for (idx, seg) in self.segments.iter().enumerate() {
            if timeline_beat >= seg.timeline_start_beat
                && timeline_beat < seg.timeline_start_beat + seg.duration_beats
            {
                return Some((idx, seg));
            }
        }
        self.segments
            .len()
            .checked_sub(1)
            .map(|idx| (idx, &self.segments[idx]))
    }

    /// Returns the instantaneous BPM at monotonic `timeline_beat`, honoring `rit.` / `accel.` curves.
    pub fn bpm_at_timeline_beat(&self, timeline_beat: f64) -> f64 {
        if let Some((_, seg)) = self.segment_for_timeline_beat(timeline_beat) {
            seg.bpm_at_offset(timeline_beat - seg.timeline_start_beat)
        } else {
            self.bpm
        }
    }

    /// Maps a monotonic playback timeline beat into the score's linear quarter-beat coordinate.
    pub fn score_beat_for_timeline_beat(&self, timeline_beat: f64) -> f64 {
        for seg in &self.segments {
            if timeline_beat >= seg.timeline_start_beat
                && timeline_beat < seg.timeline_start_beat + seg.duration_beats
            {
                if seg.is_count_in {
                    return seg.score_measure_start_beat;
                }
                return seg.score_measure_start_beat + (timeline_beat - seg.timeline_start_beat);
            }
        }
        self.segments
            .last()
            .map(|s| s.score_measure_start_beat + s.duration_beats)
            .unwrap_or(timeline_beat)
    }
}

/// Expands measure playback order honoring repeats, 1st/2nd volta endings,
/// and roadmap jumps (`Segno`, `Coda`, `Fine`, `D.C. al Fine`, `D.C. al Coda`, `D.S. al Fine`, `D.S. al Coda`, `To Coda`).
pub fn expand_playback_measure_order(doc: &ScoreDocument, start_measure_idx: usize) -> Vec<usize> {
    let measure_count = doc.measure_count();
    if measure_count == 0 {
        return Vec::new();
    }
    let clamped_start = start_measure_idx.min(measure_count.saturating_sub(1));
    let first_part = doc.parts.first();

    let segno_idx = first_part.and_then(|p| {
        p.measures
            .iter()
            .position(|m| m.navigation.contains(&NavigationMark::Segno))
    });
    let coda_idx = first_part.and_then(|p| {
        p.measures
            .iter()
            .position(|m| m.navigation.contains(&NavigationMark::Coda))
    });

    let mut order = Vec::with_capacity(measure_count);
    let mut idx = clamped_start;
    let mut repeat_start = clamped_start;
    let mut pass_count = vec![0u8; measure_count];
    let mut jumped_back = false;
    let mut jump_target_fine = false;
    let mut jump_target_coda = false;
    let mut guard = 0usize;
    let max_steps = measure_count.saturating_mul(6).max(16);

    while idx < measure_count && guard < max_steps {
        guard += 1;
        let measure_opt = first_part.and_then(|p| p.measures.get(idx));
        let rep = measure_opt.map(|m| m.repeat).unwrap_or_default();
        let nav = measure_opt.map(|m| m.navigation.as_slice()).unwrap_or(&[]);

        if rep.start {
            repeat_start = idx;
        }
        // Skip entire 1st ending (`volta == Some(1)`, including multi-bar endings) on the repeated pass.
        if rep.volta == Some(1) && (pass_count[idx] >= 1 || pass_count[repeat_start] >= 2) {
            let mut skip = idx;
            while skip < measure_count {
                let s_rep = first_part
                    .and_then(|p| p.measures.get(skip))
                    .map(|m| m.repeat)
                    .unwrap_or_default();
                if s_rep.volta == Some(2) {
                    break;
                }
                skip += 1;
                if s_rep.end {
                    break;
                }
                let next_volta = first_part
                    .and_then(|p| p.measures.get(skip))
                    .and_then(|m| m.repeat.volta);
                if next_volta != Some(1) && s_rep.volta == Some(1) && !s_rep.end {
                    // Continue scanning only if a later bar still closes this 1st ending before volta 2.
                    let closes_later = (skip..measure_count.min(skip + 8)).any(|k| {
                        let kr = first_part
                            .and_then(|p| p.measures.get(k))
                            .map(|m| m.repeat)
                            .unwrap_or_default();
                        kr.volta == Some(1) || kr.end
                    });
                    if !closes_later {
                        break;
                    }
                }
            }
            idx = skip;
            continue;
        }

        order.push(idx);
        pass_count[idx] = pass_count[idx].saturating_add(1);

        if jumped_back && jump_target_fine && nav.contains(&NavigationMark::Fine) {
            break;
        }
        if jumped_back && jump_target_coda && nav.contains(&NavigationMark::ToCoda) {
            if let Some(c_idx) = coda_idx {
                jump_target_coda = false;
                idx = c_idx;
                continue;
            }
        }

        if rep.end {
            if pass_count[idx] == 1 {
                idx = repeat_start;
                continue;
            } else {
                // After completing a backward repeat's second pass, advance implicit repeat anchor
                // to the following measure so a subsequent section ending with `:|` without an
                // explicit `|:` repeats from this boundary rather than measure 0.
                repeat_start = idx + 1;
            }
        } else if rep.volta == Some(2) {
            let next_is_v2 = first_part
                .and_then(|p| p.measures.get(idx + 1))
                .is_some_and(|m| m.repeat.volta == Some(2));
            if !next_is_v2 {
                // Exiting a 2nd ending completes the repeated section; advance implicit repeat
                // anchor so a following repeated strain without explicit `|:` repeats cleanly.
                repeat_start = idx + 1;
            }
        }

        if !jumped_back {
            if nav.contains(&NavigationMark::DcAlFine) {
                jumped_back = true;
                jump_target_fine = true;
                idx = 0;
                continue;
            }
            if nav.contains(&NavigationMark::DcAlCoda) {
                jumped_back = true;
                jump_target_coda = true;
                idx = 0;
                continue;
            }
            if nav.contains(&NavigationMark::DsAlFine) {
                jumped_back = true;
                jump_target_fine = true;
                idx = segno_idx.unwrap_or(0);
                continue;
            }
            if nav.contains(&NavigationMark::DsAlCoda) {
                jumped_back = true;
                jump_target_coda = true;
                idx = segno_idx.unwrap_or(0);
                continue;
            }
        }

        idx += 1;
    }

    order
}

/// Computes velocity delta from active hairpin spanners covering `(part_idx, cur_abs)`.
fn hairpin_velocity_delta_for_part(
    doc: &ScoreDocument,
    part_idx: usize,
    cur_abs: f64,
    measure_starts: &[f64],
) -> Option<i16> {
    let mut delta = 0i16;
    let mut matched = false;
    for sp in &doc.spanners {
        if sp.part_idx != part_idx
            || !matches!(
                sp.kind,
                SpannerKind::HairpinCrescendo | SpannerKind::HairpinDiminuendo
            )
        {
            continue;
        }
        let (Some((_, sm)), Some((_, em))) = (
            doc.locate_measure(sp.start_measure),
            doc.locate_measure(sp.end_measure),
        ) else {
            continue;
        };
        let s_abs =
            measure_starts.get(sm).copied().unwrap_or(0.0) + duration_to_quarters(sp.start_beat);
        let e_abs =
            measure_starts.get(em).copied().unwrap_or(0.0) + duration_to_quarters(sp.end_beat);
        let span = (e_abs - s_abs).max(0.25);
        if cur_abs >= s_abs && cur_abs <= e_abs {
            matched = true;
            let t = ((cur_abs - s_abs) / span).clamp(0.0, 1.0);
            let amt = (t * 28.0).round() as i16;
            match sp.kind {
                SpannerKind::HairpinCrescendo => delta += amt,
                SpannerKind::HairpinDiminuendo => delta -= amt,
                _ => {}
            }
        }
    }
    matched.then_some(delta)
}

/// Computes velocity delta from active hairpin spanners covering `(part_idx, measure_idx, beat)`,
/// falling back to a coupled Piano Grand Staff partner when the part has no independent hairpin.
fn hairpin_velocity_delta(
    doc: &ScoreDocument,
    part_idx: usize,
    measure_idx: usize,
    beat_offset_q: f64,
    measure_starts: &[f64],
) -> i16 {
    let cur_abs = measure_starts.get(measure_idx).copied().unwrap_or(0.0) + beat_offset_q;
    hairpin_velocity_delta_for_part(doc, part_idx, cur_abs, measure_starts)
        .or_else(|| {
            doc.piano_grand_staff_partner(part_idx).and_then(|partner| {
                hairpin_velocity_delta_for_part(doc, partner, cur_abs, measure_starts)
            })
        })
        .unwrap_or(0)
}

/// Computes `(start_bpm, end_bpm, ramp_start_offset, ramp_end_offset)` for `m_idx`,
/// interpolating continuously across any overlapping `Ritardando` or `Accelerando` spanner.
pub fn measure_tempo_profile(
    doc: &ScoreDocument,
    m_idx: usize,
    base_bpm: f64,
    m_dur: f64,
    measure_starts: &[f64],
) -> (f64, f64, f64, f64) {
    let m_start = measure_starts.get(m_idx).copied().unwrap_or(0.0);
    let m_end = m_start + m_dur;
    for sp in &doc.spanners {
        if !matches!(sp.kind, SpannerKind::Ritardando | SpannerKind::Accelerando) {
            continue;
        }
        let (Some((_, sm)), Some((_, em))) = (
            doc.locate_measure(sp.start_measure),
            doc.locate_measure(sp.end_measure),
        ) else {
            continue;
        };
        let s_abs =
            measure_starts.get(sm).copied().unwrap_or(0.0) + duration_to_quarters(sp.start_beat);
        let e_abs =
            measure_starts.get(em).copied().unwrap_or(0.0) + duration_to_quarters(sp.end_beat);
        if e_abs <= m_start + 1e-6 || s_abs >= m_end - 1e-6 {
            continue;
        }
        let span_start_bpm = doc.effective_tempo(0, sm).max(30) as f64;
        let next_explicit = doc
            .parts
            .first()
            .and_then(|p| p.measures.get(em + 1))
            .and_then(|m| m.attributes_change)
            .and_then(|a| a.tempo_bpm)
            .map(|b| b as f64);
        let span_target_bpm = match sp.kind {
            SpannerKind::Ritardando => match next_explicit {
                Some(nb) if nb < span_start_bpm => nb.max(30.0),
                _ => (span_start_bpm * 0.72).max(30.0),
            },
            SpannerKind::Accelerando => match next_explicit {
                Some(nb) if nb > span_start_bpm => nb.min(360.0),
                _ => (span_start_bpm * 1.25).min(360.0),
            },
            _ => span_start_bpm,
        };
        let total_span = (e_abs - s_abs).max(0.25);
        let cur_s = s_abs.max(m_start);
        let cur_e = e_abs.min(m_end);
        let t0 = ((cur_s - s_abs) / total_span).clamp(0.0, 1.0);
        let t1 = ((cur_e - s_abs) / total_span).clamp(0.0, 1.0);
        let bpm0 = span_start_bpm + (span_target_bpm - span_start_bpm) * t0;
        let bpm1 = span_start_bpm + (span_target_bpm - span_start_bpm) * t1;
        return (
            bpm0,
            bpm1,
            (cur_s - m_start).max(0.0),
            (cur_e - m_start).max(0.0),
        );
    }
    (base_bpm, base_bpm, 0.0, m_dur)
}

/// Returns `true` when an enclosing `SpannerKind::PalmMute` covers `(part_idx, measure_idx, beat)`.
fn is_palm_muted_at(
    doc: &ScoreDocument,
    part_idx: usize,
    measure_idx: usize,
    beat_offset_q: f64,
    measure_starts: &[f64],
) -> bool {
    let cur_abs = measure_starts.get(measure_idx).copied().unwrap_or(0.0) + beat_offset_q;
    for sp in &doc.spanners {
        if sp.part_idx != part_idx || sp.kind != SpannerKind::PalmMute {
            continue;
        }
        let (Some((_, sm)), Some((_, em))) = (
            doc.locate_measure(sp.start_measure),
            doc.locate_measure(sp.end_measure),
        ) else {
            continue;
        };
        let s_abs =
            measure_starts.get(sm).copied().unwrap_or(0.0) + duration_to_quarters(sp.start_beat);
        let e_abs =
            measure_starts.get(em).copied().unwrap_or(0.0) + duration_to_quarters(sp.end_beat);
        if cur_abs >= s_abs - 1e-6 && cur_abs <= e_abs + 1e-6 {
            return true;
        }
    }
    false
}

/// Returns `true` when an enclosing `SpannerKind::LetRing` covers `(part_idx, measure_idx, beat)`.
fn is_let_ring_at(
    doc: &ScoreDocument,
    part_idx: usize,
    measure_idx: usize,
    beat_offset_q: f64,
    measure_starts: &[f64],
) -> bool {
    let cur_abs = measure_starts.get(measure_idx).copied().unwrap_or(0.0) + beat_offset_q;
    for sp in &doc.spanners {
        if sp.part_idx != part_idx || sp.kind != SpannerKind::LetRing {
            continue;
        }
        let (Some((_, sm)), Some((_, em))) = (
            doc.locate_measure(sp.start_measure),
            doc.locate_measure(sp.end_measure),
        ) else {
            continue;
        };
        let s_abs =
            measure_starts.get(sm).copied().unwrap_or(0.0) + duration_to_quarters(sp.start_beat);
        let e_abs =
            measure_starts.get(em).copied().unwrap_or(0.0) + duration_to_quarters(sp.end_beat);
        if cur_abs >= s_abs - 1e-6 && cur_abs <= e_abs + 1e-6 {
            return true;
        }
    }
    false
}

/// Natural guitar harmonic semitone offset above the fretted pitch for common nodal frets.
fn harmonic_partial_semitone_shift(fret_opt: Option<u8>) -> i32 {
    match fret_opt {
        Some(12) => 12,
        Some(7 | 19) => 19,
        Some(5 | 24) => 24,
        Some(4 | 9 | 16) => 28,
        _ => 12,
    }
}

/// Returns the furthest end timeline beat of any enclosing `Pedal` spanner active at
/// `(part_idx, measure_idx, beat)` (including coupled Piano Grand Staff partner staves).
fn active_pedal_release_beat(
    doc: &ScoreDocument,
    part_idx: usize,
    measure_idx: usize,
    beat_offset_q: f64,
    measure_starts: &[f64],
    tl_measure_start: f64,
) -> Option<f64> {
    let cur_abs = measure_starts.get(measure_idx).copied().unwrap_or(0.0) + beat_offset_q;
    let mut best_end: Option<f64> = None;
    for sp in &doc.spanners {
        if sp.kind != SpannerKind::Pedal || !doc.parts_share_piano_pedal(sp.part_idx, part_idx) {
            continue;
        }
        let (Some((_, sm)), Some((_, em))) = (
            doc.locate_measure(sp.start_measure),
            doc.locate_measure(sp.end_measure),
        ) else {
            continue;
        };
        let s_abs =
            measure_starts.get(sm).copied().unwrap_or(0.0) + duration_to_quarters(sp.start_beat);
        let e_abs =
            measure_starts.get(em).copied().unwrap_or(0.0) + duration_to_quarters(sp.end_beat);
        if cur_abs >= s_abs && cur_abs < e_abs - 1e-6 {
            let rel_from_m = e_abs - measure_starts.get(measure_idx).copied().unwrap_or(0.0);
            let cand = tl_measure_start + rel_from_m.max(0.0);
            best_end = Some(best_end.map_or(cand, |b| b.max(cand)));
        }
    }
    best_end
}

/// Compiles all parts and voices of `ScoreDocument` from `start_measure_idx` onward into a sorted playback timeline.
pub fn compile_score_timeline(doc: &ScoreDocument, start_measure_idx: usize) -> CompiledTimeline {
    compile_score_timeline_with_options(
        doc,
        PlaybackOptions {
            start_measure_idx,
            end_measure_inclusive: None,
            count_in: false,
        },
    )
}

/// Compiles `ScoreDocument` with optional A–B measure range bounds and 1-bar count-in preparation.
pub fn compile_score_timeline_with_options(
    doc: &ScoreDocument,
    opts: PlaybackOptions,
) -> CompiledTimeline {
    let measure_count = doc.measure_count();
    let mut measure_starts = Vec::with_capacity(measure_count + 1);
    let mut measure_durations = Vec::with_capacity(measure_count);
    let mut acc_beats = 0.0f64;
    for m_idx in 0..measure_count {
        measure_starts.push(acc_beats);
        let m_dur = doc.effective_measure_duration(m_idx);
        let dur_q = duration_to_quarters(m_dur);
        measure_durations.push(dur_q);
        acc_beats += dur_q;
    }
    measure_starts.push(acc_beats);

    let clamped_start = opts.start_measure_idx.min(measure_count.saturating_sub(1));
    let initial_bpm = doc.effective_tempo(0, clamped_start).max(30) as f64;
    let initial_ts = doc.effective_time(0, clamped_start);
    let initial_beats_per_bar = initial_ts.num.max(1);
    let initial_score_beat = measure_starts.get(clamped_start).copied().unwrap_or(0.0);

    let play_order: Vec<usize> = if measure_count == 0 {
        Vec::new()
    } else if let Some(end_m) = opts.end_measure_inclusive {
        let clamped_end = end_m
            .max(clamped_start)
            .min(measure_count.saturating_sub(1));
        (clamped_start..=clamped_end).collect()
    } else {
        expand_playback_measure_order(doc, clamped_start)
    };

    let mut segments = Vec::with_capacity(play_order.len() + usize::from(opts.count_in));
    let mut events = Vec::new();
    let mut control_events = Vec::new();
    let mut tl_cursor = 0.0f64;
    let mut loop_start_tl_beat = 0.0f64;

    if opts.count_in && !play_order.is_empty() {
        let count_in_beats = measure_durations
            .get(clamped_start)
            .copied()
            .unwrap_or(4.0)
            .max(0.5);
        segments.push(TimelineSegment {
            timeline_start_beat: 0.0,
            score_measure_start_beat: initial_score_beat,
            duration_beats: count_in_beats,
            beats_per_bar: initial_beats_per_bar,
            bpm: initial_bpm,
            end_bpm: initial_bpm,
            ramp_start_offset: 0.0,
            ramp_end_offset: 0.0,
            time_sig: initial_ts,
            beat_unit_quarters: metronome_beat_unit_quarters(initial_ts),
            is_count_in: true,
        });
        tl_cursor = count_in_beats;
        loop_start_tl_beat = count_in_beats;
    }

    let mut active_velocities = vec![88u8; doc.parts.len()];
    let mut tied_midi_skips: Vec<Vec<HashSet<u8>>> = doc.parts.iter().map(|_| Vec::new()).collect();
    let mut in_slur: Vec<Vec<bool>> = doc.parts.iter().map(|_| Vec::new()).collect();

    // Seed initial per-part mixer CC 7 (Volume) & CC 10 (Pan) at timeline beat 0.0 for every
    // audible part so built-in DSP, external TSP adapters, and MIDI output honor live mixer settings.
    if !play_order.is_empty() {
        let any_solo_init = doc.parts.iter().any(|p| p.solo);
        for (p_idx, part) in doc.parts.iter().enumerate() {
            let audible = if any_solo_init {
                part.solo
            } else {
                !part.muted
            };
            if !audible {
                continue;
            }
            let ch = part.effective_midi_channel(p_idx);
            control_events.push(ScheduledControlEvent {
                beat: 0.0,
                channel: ch,
                controller: 7,
                value: part.volume.min(127),
            });
            control_events.push(ScheduledControlEvent {
                beat: 0.0,
                channel: ch,
                controller: 10,
                value: part.pan.min(127),
            });
        }
    }

    for m_idx in play_order {
        let m_dur = measure_durations.get(m_idx).copied().unwrap_or(4.0);
        let m_score_start = measure_starts.get(m_idx).copied().unwrap_or(0.0);
        let m_ts = doc.effective_time(0, m_idx);
        let m_bpm = doc.effective_tempo(0, m_idx).max(30) as f64;
        let (seg_start_bpm, seg_end_bpm, ramp_start_offset, ramp_end_offset) =
            measure_tempo_profile(doc, m_idx, m_bpm, m_dur, &measure_starts);
        segments.push(TimelineSegment {
            timeline_start_beat: tl_cursor,
            score_measure_start_beat: m_score_start,
            duration_beats: m_dur,
            beats_per_bar: m_ts.num.max(1),
            bpm: seg_start_bpm,
            end_bpm: seg_end_bpm,
            ramp_start_offset,
            ramp_end_offset,
            time_sig: m_ts,
            beat_unit_quarters: metronome_beat_unit_quarters(m_ts),
            is_count_in: false,
        });

        // Pre-scan explicit per-part dynamic markings inside this measure so Piano Grand Staff
        // partner staves inherit shared dynamics (e.g. `@mp` on RH applies to LH too unless LH
        // sets its own explicit dynamic).
        let measure_part_dynamics: Vec<Vec<(Ratio<u32>, u8)>> = doc
            .parts
            .iter()
            .map(|part| {
                let mut dyns = Vec::new();
                if let Some(measure) = part.measures.get(m_idx) {
                    for voice in &measure.voices {
                        let mut off = Ratio::new(0, 1);
                        for &ev_id in &voice.events {
                            if let Some(ev) = doc.events.get(ev_id) {
                                if let Some(d) = ev.dynamic {
                                    dyns.push((off, d.default_velocity()));
                                }
                                off += ev.duration;
                            }
                        }
                    }
                }
                dyns.sort_by_key(|(b, _)| *b);
                dyns
            })
            .collect();

        let any_solo = doc.parts.iter().any(|p| p.solo);
        for (p_idx, part) in doc.parts.iter().enumerate() {
            let audible = if any_solo { part.solo } else { !part.muted };
            if !audible {
                continue;
            }
            let Some(measure) = part.measures.get(m_idx) else {
                continue;
            };
            let part_ch = part.effective_midi_channel(p_idx);
            let part_prog = part.effective_gm_program();
            let is_percussion = part_ch == 9 || part.initial_clef == tacet_ir::Clef::Percussion;
            let is_piano = !is_percussion && part_prog <= 7;
            let grand_partner = doc.piano_grand_staff_partner(p_idx);
            let is_lower_piano_hand = grand_partner.is_some_and(|partner| partner < p_idx);

            for sp in &doc.spanners {
                if sp.kind != SpannerKind::Pedal || !doc.parts_share_piano_pedal(sp.part_idx, p_idx)
                {
                    continue;
                }
                if doc.locate_measure(sp.start_measure).map(|(_, i)| i) == Some(m_idx) {
                    control_events.push(ScheduledControlEvent {
                        beat: tl_cursor + duration_to_quarters(sp.start_beat),
                        channel: part_ch,
                        controller: 64,
                        value: 127,
                    });
                }
                if doc.locate_measure(sp.end_measure).map(|(_, i)| i) == Some(m_idx) {
                    control_events.push(ScheduledControlEvent {
                        beat: tl_cursor + duration_to_quarters(sp.end_beat),
                        channel: part_ch,
                        controller: 64,
                        value: 0,
                    });
                }
            }
            while tied_midi_skips[p_idx].len() < measure.voices.len() {
                tied_midi_skips[p_idx].push(HashSet::new());
            }
            while in_slur[p_idx].len() < measure.voices.len() {
                in_slur[p_idx].push(false);
            }
            for (v_idx, voice) in measure.voices.iter().enumerate() {
                let mut offset = Ratio::new(0, 1);
                for (ev_pos, &ev_id) in voice.events.iter().enumerate() {
                    let Some(ev) = doc.events.get(ev_id) else {
                        continue;
                    };
                    let mut attack_base_vel = active_velocities[p_idx];
                    if let Some(d) = ev.dynamic {
                        if d.is_sforzando() {
                            attack_base_vel = (active_velocities[p_idx] as i16 + 26)
                                .clamp(d.default_velocity() as i16 - 4, 126)
                                as u8;
                        } else {
                            attack_base_vel = d.default_velocity();
                            if let Some(sustained) = d.sustained_velocity() {
                                active_velocities[p_idx] = sustained;
                            }
                        }
                    } else if let Some(partner) = grand_partner {
                        let own_has_dyn = measure_part_dynamics[p_idx]
                            .iter()
                            .any(|(b, _)| *b <= offset);
                        if !own_has_dyn {
                            if let Some(&(_, p_vel)) = measure_part_dynamics[partner]
                                .iter()
                                .rev()
                                .find(|(b, _)| *b <= offset)
                            {
                                active_velocities[p_idx] = p_vel;
                                attack_base_vel = p_vel;
                            }
                        }
                    }
                    let offset_q = duration_to_quarters(offset);
                    let ev_start = tl_cursor + offset_q;
                    let ev_dur = duration_to_quarters(ev.duration);

                    if matches!(ev.slur, SlurRole::Start | SlurRole::StartAndEnd) {
                        in_slur[p_idx][v_idx] = true;
                    }
                    let slur_legato = in_slur[p_idx][v_idx];
                    let dur_factor = if ev.articulations.contains(ArticulationSet::FERMATA) {
                        1.65
                    } else if ev.articulations.contains(ArticulationSet::STACCATO) {
                        0.48
                    } else if ev.articulations.contains(ArticulationSet::TENUTO) || slur_legato {
                        0.99
                    } else {
                        0.94
                    };
                    let vel_boost: i16 = if ev.articulations.contains(ArticulationSet::ACCENT) {
                        18
                    } else {
                        0
                    };
                    let hp_delta =
                        hairpin_velocity_delta(doc, p_idx, m_idx, offset_q, &measure_starts);
                    let ev_vel =
                        (attack_base_vel as i16 + vel_boost + hp_delta).clamp(16, 127) as u8;
                    let (_, ottava_semi) = doc.ottava_displacement_at(p_idx, m_idx, offset);
                    let pitch_shift = if is_percussion {
                        0
                    } else {
                        ottava_semi as i32 + part.transposition_semitones as i32
                    };
                    let pedal_end = active_pedal_release_beat(
                        doc,
                        p_idx,
                        m_idx,
                        offset_q,
                        &measure_starts,
                        tl_cursor,
                    );

                    // Musical voicing helper: balances Grand Staff hands, chord top melody vs inner
                    // harmony tones, secondary voices, and gentle metric pulse.
                    let voice_velocity = |midi: u8, chord_top_midi: Option<u8>| -> u8 {
                        let mut v = ev_vel as f32;
                        if is_lower_piano_hand {
                            v *= if midi < 48 { 0.88 } else { 0.80 };
                        }
                        if is_piano && v_idx > 0 {
                            v -= 9.0;
                        }
                        if let Some(top_m) = chord_top_midi {
                            if is_piano {
                                if !is_lower_piano_hand && midi == top_m {
                                    v += 3.0;
                                } else if midi < top_m {
                                    v -= if is_lower_piano_hand { 5.0 } else { 8.0 };
                                }
                            }
                        }
                        if is_piano && m_ts.num >= 2 {
                            if offset == Ratio::new(0, 1) {
                                v += 2.0;
                            } else if (offset_q * 2.0).fract().abs() > 0.1 {
                                v -= 2.0;
                            }
                        }
                        v.round().clamp(16.0, 127.0) as u8
                    };

                    // Emit grace notes cleanly just before (acciaccatura) or leaning into (appoggiatura) the beat.
                    if !ev.grace_notes.is_empty() {
                        let g_count = ev.grace_notes.len() as f64;
                        let step_d = (ev_dur * 0.2).clamp(0.08, 0.22) / g_count.max(1.0);
                        for (gi, gr) in ev.grace_notes.iter().enumerate() {
                            let g_midi =
                                (gr.pitch.to_midi() as i32 + pitch_shift).clamp(0, 127) as u8;
                            let g_start = if gr.slashed {
                                (ev_start - step_d * (g_count - gi as f64)).max(0.0)
                            } else {
                                ev_start + step_d * (gi as f64)
                            };
                            events.push(ScheduledMidiEvent::simple(
                                g_start,
                                step_d.max(0.06),
                                part_ch,
                                part_prog,
                                g_midi,
                                voice_velocity(g_midi, None).saturating_sub(8).max(20),
                            ));
                        }
                    }

                    let notes_data: Vec<tacet_ir::NoteData> = match &ev.kind {
                        tacet_ir::EventKind::Rest => Vec::new(),
                        tacet_ir::EventKind::Note(n) => vec![*n],
                        tacet_ir::EventKind::Chord(ns) => ns.clone(),
                    };
                    let in_pm_span = is_palm_muted_at(doc, p_idx, m_idx, offset_q, &measure_starts);
                    let in_lr_span = is_let_ring_at(doc, p_idx, m_idx, offset_q, &measure_starts);
                    let next_voice_midi: Option<u8> = voice
                        .events
                        .get(ev_pos + 1)
                        .and_then(|&nid| doc.events.get(nid))
                        .and_then(|nev| nev.kind.primary_pitch())
                        .map(|p| (p.to_midi() as i32 + pitch_shift).clamp(0, 127) as u8);
                    let chord_top_midi = if notes_data.len() > 1 {
                        notes_data
                            .iter()
                            .map(|n| (n.pitch.to_midi() as i32 + pitch_shift).clamp(0, 127) as u8)
                            .max()
                    } else {
                        None
                    };
                    let mut next_tied = HashSet::new();
                    if notes_data.is_empty() {
                        tied_midi_skips[p_idx][v_idx].clear();
                    } else {
                        let event_brush = notes_data.iter().find_map(|n| n.technique.brush);
                        let arp_step = if ev.ornaments.contains(OrnamentSet::ARPEGGIO)
                            && notes_data.len() > 1
                        {
                            0.055
                        } else {
                            0.0
                        };
                        let brush_offsets: Vec<f64> = if let Some(dir) = event_brush {
                            if notes_data.len() > 1 {
                                let mut order: Vec<usize> = (0..notes_data.len()).collect();
                                order.sort_by_key(|&i| notes_data[i].pitch.to_midi());
                                if dir == GuitarBrushDirection::Up {
                                    order.reverse();
                                }
                                let mut offs = vec![0.0f64; notes_data.len()];
                                for (rank, &idx) in order.iter().enumerate() {
                                    offs[idx] = (rank as f64) * 0.035;
                                }
                                offs
                            } else {
                                vec![0.0; notes_data.len()]
                            }
                        } else {
                            (0..notes_data.len())
                                .map(|idx| (idx as f64) * arp_step)
                                .collect()
                        };
                        for (k, nd) in notes_data.iter().enumerate() {
                            let tech = nd.technique;
                            let harmonic_shift = if !is_percussion && tech.harmonic.is_some() {
                                harmonic_partial_semitone_shift(nd.fretted.map(|f| f.fret))
                            } else {
                                0
                            };
                            let raw_midi =
                                (nd.pitch.to_midi() as i32 + pitch_shift).clamp(0, 127) as u8;
                            let midi = (raw_midi as i32 + harmonic_shift).clamp(0, 108) as u8;
                            let mut note_vel = voice_velocity(raw_midi, chord_top_midi);
                            if tech.dead_note {
                                note_vel =
                                    ((note_vel as f32) * 0.76).round().clamp(16.0, 127.0) as u8;
                            }
                            if tech.ghost_note {
                                note_vel =
                                    ((note_vel as f32) * 0.48).round().clamp(14.0, 127.0) as u8;
                            }
                            let was_tied = tied_midi_skips[p_idx][v_idx].contains(&midi);
                            if was_tied {
                                if let Some(prev) =
                                    events.iter_mut().rev().find(|e: &&mut ScheduledMidiEvent| {
                                        e.channel == part_ch && e.midi == midi
                                    })
                                {
                                    prev.duration_beats += ev_dur;
                                }
                            } else if ev.ornaments.contains(OrnamentSet::TRILL) {
                                let upper = (midi as i32 + 2).clamp(0, 127) as u8;
                                let slices = ((ev_dur / 0.16).round() as usize).clamp(2, 16);
                                let sd = ev_dur / (slices as f64);
                                for s in 0..slices {
                                    events.push(ScheduledMidiEvent::simple(
                                        ev_start + (s as f64) * sd,
                                        (sd * 0.92).max(0.05),
                                        part_ch,
                                        part_prog,
                                        if s % 2 == 0 { midi } else { upper },
                                        note_vel,
                                    ));
                                }
                            } else if ev.ornaments.contains(OrnamentSet::MORDENT) {
                                let lower = (midi as i32 - 2).clamp(0, 127) as u8;
                                let mord = (ev_dur * 0.16).clamp(0.06, 0.15);
                                events.push(ScheduledMidiEvent::simple(
                                    ev_start, mord, part_ch, part_prog, midi, note_vel,
                                ));
                                events.push(ScheduledMidiEvent::simple(
                                    ev_start + mord,
                                    mord,
                                    part_ch,
                                    part_prog,
                                    lower,
                                    note_vel.saturating_sub(6),
                                ));
                                events.push(ScheduledMidiEvent::simple(
                                    ev_start + 2.0 * mord,
                                    (ev_dur - 2.0 * mord).max(0.08),
                                    part_ch,
                                    part_prog,
                                    midi,
                                    note_vel,
                                ));
                            } else if ev.ornaments.contains(OrnamentSet::TURN) {
                                let up = (midi as i32 + 2).clamp(0, 127) as u8;
                                let lo = (midi as i32 - 2).clamp(0, 127) as u8;
                                let sd = (ev_dur / 4.0).max(0.06);
                                for (ti, tm) in [up, midi, lo, midi].iter().enumerate() {
                                    events.push(ScheduledMidiEvent::simple(
                                        ev_start + (ti as f64) * sd,
                                        (sd * 0.92).max(0.05),
                                        part_ch,
                                        part_prog,
                                        *tm,
                                        note_vel,
                                    ));
                                }
                            } else {
                                let note_start =
                                    ev_start + brush_offsets.get(k).copied().unwrap_or(0.0);
                                let note_palm_muted =
                                    tech.palm_mute || in_pm_span || tech.dead_note;
                                let note_let_ring =
                                    !note_palm_muted && (tech.let_ring || in_lr_span);
                                let mut base_dur = if tech.dead_note {
                                    0.06
                                } else if note_palm_muted {
                                    (ev_dur * dur_factor * 0.42).max(0.06)
                                } else {
                                    (ev_dur * dur_factor).max(0.08)
                                };
                                if note_let_ring {
                                    base_dur = (base_dur * 1.75).min(4.0);
                                }
                                let final_dur = match pedal_end {
                                    Some(p_end)
                                        if !note_palm_muted && p_end > note_start + base_dur =>
                                    {
                                        p_end - note_start
                                    }
                                    _ => base_dur,
                                };
                                let (glide_semitones, glide_release, glide_delay_ratio) =
                                    if tech.bend_quarter_tones > 0 {
                                        (
                                            (tech.bend_quarter_tones as f32) * 0.5,
                                            tech.bend_release,
                                            0.06,
                                        )
                                    } else if let Some(sl) = tech.slide {
                                        let delta = next_voice_midi
                                            .map(|nm| {
                                                (nm as i32 - raw_midi as i32).clamp(-12, 12) as f32
                                            })
                                            .filter(|d| d.abs() >= 0.5)
                                            .unwrap_or(if sl.is_up() { 2.0 } else { -2.0 });
                                        (delta, false, 0.55)
                                    } else {
                                        (0.0, false, 0.0)
                                    };
                                events.push(ScheduledMidiEvent {
                                    start_beat: note_start,
                                    duration_beats: final_dur,
                                    channel: part_ch,
                                    program: part_prog,
                                    midi,
                                    velocity: note_vel,
                                    glide_semitones,
                                    glide_release,
                                    glide_delay_ratio,
                                    palm_muted: note_palm_muted,
                                    harmonic_pure: tech.harmonic.is_some(),
                                    vibrato: tech.vibrato,
                                });
                            }
                            if ev.is_note_tied(k) {
                                next_tied.insert(midi);
                            }
                        }
                        tied_midi_skips[p_idx][v_idx] = next_tied;
                    }

                    if matches!(ev.slur, SlurRole::End | SlurRole::StartAndEnd) {
                        in_slur[p_idx][v_idx] = false;
                    }
                    offset += ev.duration;
                }
            }
        }
        tl_cursor += m_dur;
    }

    events.sort_by(|a, b| {
        a.start_beat
            .partial_cmp(&b.start_beat)
            .unwrap_or(std::cmp::Ordering::Equal)
    });
    // Prevent overlapping intervals on the same `(channel, midi)` key (e.g. when a sustain pedal
    // stretches an earlier strike past a later re-strike of the same pitch). Without this clamp,
    // the earlier strike's delayed NoteOff would fire mid-note and chop the newly struck note.
    let mut last_idx_by_key: [[Option<usize>; 128]; 16] = [[None; 128]; 16];
    for i in 0..events.len() {
        let ch = (events[i].channel & 0x0F) as usize;
        let midi = (events[i].midi & 0x7F) as usize;
        if let Some(prev_i) = last_idx_by_key[ch][midi] {
            let gap = events[i].start_beat - events[prev_i].start_beat;
            if gap > 1e-6
                && events[prev_i].start_beat + events[prev_i].duration_beats
                    > events[i].start_beat - 0.005
            {
                events[prev_i].duration_beats = (gap - 0.005).max(gap * 0.85).max(1e-4);
            }
        }
        last_idx_by_key[ch][midi] = Some(i);
    }
    // Sort CC events by beat, ordering CC64=0 (pedal lift) strictly before CC64=127 (re-pedal)
    // at identical timestamps, then deduplicate identical entries across shared staves.
    control_events.sort_by(|a, b| {
        a.beat
            .partial_cmp(&b.beat)
            .unwrap_or(std::cmp::Ordering::Equal)
            .then_with(|| a.channel.cmp(&b.channel))
            .then_with(|| a.controller.cmp(&b.controller))
            .then_with(|| a.value.cmp(&b.value))
    });
    control_events.dedup_by(|a, b| {
        (a.beat * 10_000.0).round() as i64 == (b.beat * 10_000.0).round() as i64
            && a.channel == b.channel
            && a.controller == b.controller
            && a.value == b.value
    });

    CompiledTimeline {
        events,
        control_events,
        segments,
        start_beat: initial_score_beat,
        loop_start_tl_beat,
        total_beats: tl_cursor,
        bpm: initial_bpm,
        beats_per_bar: initial_beats_per_bar,
    }
}
