use std::collections::HashSet;

use num_rational::Ratio;
use tacet_ir::{
    duration_to_quarters, ArticulationSet, NavigationMark, OrnamentSet, ScoreDocument, SlurRole,
    SpannerKind, TimeSignature,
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
/// and carries per-measure tempo and meter metadata for accurate playback and metronome clicks.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TimelineSegment {
    pub timeline_start_beat: f64,
    pub score_measure_start_beat: f64,
    pub duration_beats: f64,
    pub beats_per_bar: u8,
    pub bpm: f64,
    pub time_sig: TimeSignature,
    /// Duration of one metronome click beat in quarter-note units
    /// (e.g. `1.5` for compound `6/8` dotted-quarter, `1.0` for `4/4`, `2.0` for `2/2`, `0.5` for `3/8`).
    pub beat_unit_quarters: f64,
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

/// Compiled timeline ready for sample-accurate scheduling in the audio thread.
#[derive(Debug, Clone)]
pub struct CompiledTimeline {
    pub events: Vec<ScheduledMidiEvent>,
    pub control_events: Vec<ScheduledControlEvent>,
    pub segments: Vec<TimelineSegment>,
    pub start_beat: f64,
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

    /// Maps a monotonic playback timeline beat into the score's linear quarter-beat coordinate.
    pub fn score_beat_for_timeline_beat(&self, timeline_beat: f64) -> f64 {
        for seg in &self.segments {
            if timeline_beat >= seg.timeline_start_beat
                && timeline_beat < seg.timeline_start_beat + seg.duration_beats
            {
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
        // Skip 1st ending (`volta == Some(1)`) on the repeated pass.
        if rep.volta == Some(1) && pass_count[idx] >= 1 {
            idx += 1;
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

        if rep.end && pass_count[idx] == 1 {
            idx = repeat_start;
            continue;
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

/// Computes velocity delta from active hairpin spanners covering `(part_idx, measure_idx, beat)`.
fn hairpin_velocity_delta(
    doc: &ScoreDocument,
    part_idx: usize,
    measure_idx: usize,
    beat_offset_q: f64,
    measure_starts: &[f64],
) -> i16 {
    let cur_abs = measure_starts.get(measure_idx).copied().unwrap_or(0.0) + beat_offset_q;
    let mut delta = 0i16;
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
            let t = ((cur_abs - s_abs) / span).clamp(0.0, 1.0);
            let amt = (t * 28.0).round() as i16;
            match sp.kind {
                SpannerKind::HairpinCrescendo => delta += amt,
                SpannerKind::HairpinDiminuendo => delta -= amt,
                _ => {}
            }
        }
    }
    delta
}

/// Returns the end timeline beat of an enclosing `Pedal` spanner if active at `(part_idx, measure_idx, beat)`.
fn active_pedal_release_beat(
    doc: &ScoreDocument,
    part_idx: usize,
    measure_idx: usize,
    beat_offset_q: f64,
    measure_starts: &[f64],
    tl_measure_start: f64,
) -> Option<f64> {
    let cur_abs = measure_starts.get(measure_idx).copied().unwrap_or(0.0) + beat_offset_q;
    for sp in &doc.spanners {
        if sp.part_idx != part_idx || sp.kind != SpannerKind::Pedal {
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
        if cur_abs >= s_abs && cur_abs <= e_abs {
            let rel_from_m = e_abs - measure_starts.get(measure_idx).copied().unwrap_or(0.0);
            return Some(tl_measure_start + rel_from_m.max(0.0));
        }
    }
    None
}

/// Compiles all parts and voices of `ScoreDocument` from `start_measure_idx` onward into a sorted playback timeline.
pub fn compile_score_timeline(doc: &ScoreDocument, start_measure_idx: usize) -> CompiledTimeline {
    let measure_count = doc.measure_count();
    let mut measure_starts = Vec::with_capacity(measure_count + 1);
    let mut measure_durations = Vec::with_capacity(measure_count);
    let mut acc_beats = 0.0f64;
    for m_idx in 0..measure_count {
        measure_starts.push(acc_beats);
        let ts = doc.effective_time(0, m_idx);
        let is_pickup = doc
            .parts
            .first()
            .and_then(|p| p.measures.get(m_idx))
            .map(|m| m.is_pickup)
            .unwrap_or(false);
        let m_dur = if is_pickup {
            let actual = doc.measure_voice_duration(0, m_idx, 0);
            if actual > Ratio::new(0, 1) && actual < ts.measure_duration() {
                actual
            } else {
                ts.measure_duration()
            }
        } else {
            ts.measure_duration()
        };
        let dur_q = duration_to_quarters(m_dur);
        measure_durations.push(dur_q);
        acc_beats += dur_q;
    }
    measure_starts.push(acc_beats);

    let clamped_start = start_measure_idx.min(measure_count.saturating_sub(1));
    let initial_bpm = doc.effective_tempo(0, clamped_start).max(30) as f64;
    let initial_beats_per_bar = doc.effective_time(0, clamped_start).num.max(1);
    let play_order = expand_playback_measure_order(doc, clamped_start);

    let mut segments = Vec::with_capacity(play_order.len());
    let mut events = Vec::new();
    let mut control_events = Vec::new();
    let mut tl_cursor = 0.0f64;
    let mut active_velocities = vec![88u8; doc.parts.len()];
    let mut tied_midi_skips: Vec<Vec<HashSet<u8>>> = doc.parts.iter().map(|_| Vec::new()).collect();
    let mut in_slur: Vec<Vec<bool>> = doc.parts.iter().map(|_| Vec::new()).collect();

    for m_idx in play_order {
        let m_dur = measure_durations.get(m_idx).copied().unwrap_or(4.0);
        let m_score_start = measure_starts.get(m_idx).copied().unwrap_or(0.0);
        let m_ts = doc.effective_time(0, m_idx);
        let m_bpm = doc.effective_tempo(0, m_idx).max(30) as f64;
        segments.push(TimelineSegment {
            timeline_start_beat: tl_cursor,
            score_measure_start_beat: m_score_start,
            duration_beats: m_dur,
            beats_per_bar: m_ts.num.max(1),
            bpm: m_bpm,
            time_sig: m_ts,
            beat_unit_quarters: metronome_beat_unit_quarters(m_ts),
        });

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
            for sp in &doc.spanners {
                if sp.part_idx != p_idx || sp.kind != SpannerKind::Pedal {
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
                for &ev_id in &voice.events {
                    let Some(ev) = doc.events.get(ev_id) else {
                        continue;
                    };
                    if let Some(d) = ev.dynamic {
                        active_velocities[p_idx] = d.default_velocity();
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
                    let ev_vel = (active_velocities[p_idx] as i16 + vel_boost + hp_delta)
                        .clamp(16, 127) as u8;
                    let (_, ottava_semi) = doc.ottava_displacement_at(p_idx, m_idx, offset);
                    let pedal_end = active_pedal_release_beat(
                        doc,
                        p_idx,
                        m_idx,
                        offset_q,
                        &measure_starts,
                        tl_cursor,
                    );

                    // Emit grace notes cleanly just before (acciaccatura) or leaning into (appoggiatura) the beat.
                    if !ev.grace_notes.is_empty() {
                        let g_count = ev.grace_notes.len() as f64;
                        let step_d = (ev_dur * 0.2).clamp(0.08, 0.22) / g_count.max(1.0);
                        for (gi, gr) in ev.grace_notes.iter().enumerate() {
                            let g_midi = (gr.pitch.to_midi() as i32 + ottava_semi as i32)
                                .clamp(0, 127) as u8;
                            let g_start = if gr.slashed {
                                (ev_start - step_d * (g_count - gi as f64)).max(0.0)
                            } else {
                                ev_start + step_d * (gi as f64)
                            };
                            events.push(ScheduledMidiEvent {
                                start_beat: g_start,
                                duration_beats: step_d.max(0.06),
                                channel: part_ch,
                                program: part_prog,
                                midi: g_midi,
                                velocity: (ev_vel.saturating_sub(8)).max(24),
                            });
                        }
                    }

                    let pitches = ev.kind.pitches();
                    let mut next_tied = HashSet::new();
                    if pitches.is_empty() {
                        tied_midi_skips[p_idx][v_idx].clear();
                    } else {
                        let arp_step =
                            if ev.ornaments.contains(OrnamentSet::ARPEGGIO) && pitches.len() > 1 {
                                0.055
                            } else {
                                0.0
                            };
                        for (k, pitch) in pitches.iter().enumerate() {
                            let midi =
                                (pitch.to_midi() as i32 + ottava_semi as i32).clamp(0, 127) as u8;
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
                                    events.push(ScheduledMidiEvent {
                                        start_beat: ev_start + (s as f64) * sd,
                                        duration_beats: (sd * 0.92).max(0.05),
                                        channel: part_ch,
                                        program: part_prog,
                                        midi: if s % 2 == 0 { midi } else { upper },
                                        velocity: ev_vel,
                                    });
                                }
                            } else if ev.ornaments.contains(OrnamentSet::MORDENT) {
                                let lower = (midi as i32 - 2).clamp(0, 127) as u8;
                                let mord = (ev_dur * 0.16).clamp(0.06, 0.15);
                                events.push(ScheduledMidiEvent {
                                    start_beat: ev_start,
                                    duration_beats: mord,
                                    channel: part_ch,
                                    program: part_prog,
                                    midi,
                                    velocity: ev_vel,
                                });
                                events.push(ScheduledMidiEvent {
                                    start_beat: ev_start + mord,
                                    duration_beats: mord,
                                    channel: part_ch,
                                    program: part_prog,
                                    midi: lower,
                                    velocity: ev_vel.saturating_sub(6),
                                });
                                events.push(ScheduledMidiEvent {
                                    start_beat: ev_start + 2.0 * mord,
                                    duration_beats: (ev_dur - 2.0 * mord).max(0.08),
                                    channel: part_ch,
                                    program: part_prog,
                                    midi,
                                    velocity: ev_vel,
                                });
                            } else if ev.ornaments.contains(OrnamentSet::TURN) {
                                let up = (midi as i32 + 2).clamp(0, 127) as u8;
                                let lo = (midi as i32 - 2).clamp(0, 127) as u8;
                                let sd = (ev_dur / 4.0).max(0.06);
                                for (ti, tm) in [up, midi, lo, midi].iter().enumerate() {
                                    events.push(ScheduledMidiEvent {
                                        start_beat: ev_start + (ti as f64) * sd,
                                        duration_beats: (sd * 0.92).max(0.05),
                                        channel: part_ch,
                                        program: part_prog,
                                        midi: *tm,
                                        velocity: ev_vel,
                                    });
                                }
                            } else {
                                let note_start = ev_start + (k as f64) * arp_step;
                                let base_dur = (ev_dur * dur_factor).max(0.08);
                                let final_dur = match pedal_end {
                                    Some(p_end) if p_end > note_start + base_dur => {
                                        p_end - note_start
                                    }
                                    _ => base_dur,
                                };
                                events.push(ScheduledMidiEvent {
                                    start_beat: note_start,
                                    duration_beats: final_dur,
                                    channel: part_ch,
                                    program: part_prog,
                                    midi,
                                    velocity: ev_vel,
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
    control_events.sort_by(|a, b| {
        a.beat
            .partial_cmp(&b.beat)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    let initial_score_beat = measure_starts.get(clamped_start).copied().unwrap_or(0.0);

    CompiledTimeline {
        events,
        control_events,
        segments,
        start_beat: initial_score_beat,
        total_beats: tl_cursor,
        bpm: initial_bpm,
        beats_per_bar: initial_beats_per_bar,
    }
}
