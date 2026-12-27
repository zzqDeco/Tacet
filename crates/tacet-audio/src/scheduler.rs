use std::collections::HashSet;

use num_rational::Ratio;
use tacet_ir::{duration_to_quarters, ArticulationSet, ScoreDocument, SlurRole, TimeSignature};

/// Single compiled playback event on the score timeline (in playback quarter-note beats).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScheduledMidiEvent {
    pub start_beat: f64,
    pub duration_beats: f64,
    pub midi: u8,
    pub velocity: u8,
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

/// Expands measure playback order honoring `repeat.start`..`repeat.end` and 1st/2nd volta endings.
pub fn expand_playback_measure_order(doc: &ScoreDocument, start_measure_idx: usize) -> Vec<usize> {
    let measure_count = doc.measure_count();
    if measure_count == 0 {
        return Vec::new();
    }
    let clamped_start = start_measure_idx.min(measure_count.saturating_sub(1));
    let mut order = Vec::with_capacity(measure_count);
    let mut idx = clamped_start;
    let mut repeat_start = clamped_start;
    let mut pass_count = vec![0u8; measure_count];
    let mut guard = 0usize;
    let max_steps = measure_count.saturating_mul(4).max(8);

    while idx < measure_count && guard < max_steps {
        guard += 1;
        let rep = doc
            .parts
            .first()
            .and_then(|p| p.measures.get(idx))
            .map(|m| m.repeat)
            .unwrap_or_default();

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

        if rep.end && pass_count[idx] == 1 {
            idx = repeat_start;
            continue;
        }
        idx += 1;
    }

    order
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
        let dur_q = duration_to_quarters(ts.measure_duration());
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
    let mut tl_cursor = 0.0f64;
    let mut active_velocities = vec![88u8; doc.parts.len()];
    // Track tied MIDI pitches per (part, voice) as a set so multi-note chords never re-trigger.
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

        for (p_idx, part) in doc.parts.iter().enumerate() {
            let Some(measure) = part.measures.get(m_idx) else {
                continue;
            };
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
                    let ev_start = tl_cursor + duration_to_quarters(offset);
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
                    let ev_vel = (active_velocities[p_idx] as i16 + vel_boost).clamp(1, 127) as u8;

                    let pitches = ev.kind.pitches();
                    let mut next_tied = HashSet::new();
                    if pitches.is_empty() {
                        tied_midi_skips[p_idx][v_idx].clear();
                    } else {
                        for (k, pitch) in pitches.iter().enumerate() {
                            let midi = pitch.to_midi();
                            let was_tied = tied_midi_skips[p_idx][v_idx].contains(&midi);
                            if was_tied {
                                if let Some(prev) = events
                                    .iter_mut()
                                    .rev()
                                    .find(|e: &&mut ScheduledMidiEvent| e.midi == midi)
                                {
                                    prev.duration_beats += ev_dur;
                                }
                            } else {
                                events.push(ScheduledMidiEvent {
                                    start_beat: ev_start,
                                    duration_beats: (ev_dur * dur_factor).max(0.08),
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

    let initial_score_beat = measure_starts.get(clamped_start).copied().unwrap_or(0.0);

    CompiledTimeline {
        events,
        segments,
        start_beat: initial_score_beat,
        total_beats: tl_cursor,
        bpm: initial_bpm,
        beats_per_bar: initial_beats_per_bar,
    }
}
