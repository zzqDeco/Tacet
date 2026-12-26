use num_rational::Ratio;
use tacet_ir::{duration_to_quarters, ScoreDocument};

/// Single compiled playback event on the score timeline (in global quarter-note beats).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ScheduledMidiEvent {
    pub start_beat: f64,
    pub duration_beats: f64,
    pub midi: u8,
    pub velocity: u8,
}

/// Compiled timeline ready for sample-accurate scheduling in the audio thread.
#[derive(Debug, Clone)]
pub struct CompiledTimeline {
    pub events: Vec<ScheduledMidiEvent>,
    pub start_beat: f64,
    pub total_beats: f64,
    pub bpm: f64,
}

/// Compiles all parts and voices of `ScoreDocument` from `start_measure_idx` onward into a sorted playback timeline.
pub fn compile_score_timeline(doc: &ScoreDocument, start_measure_idx: usize) -> CompiledTimeline {
    let measure_count = doc.measure_count();
    let mut measure_starts = Vec::with_capacity(measure_count + 1);
    let mut acc_beats = 0.0f64;
    for m_idx in 0..measure_count {
        measure_starts.push(acc_beats);
        let ts = doc.effective_time(0, m_idx);
        acc_beats += duration_to_quarters(ts.measure_duration());
    }
    measure_starts.push(acc_beats);

    let clamped_start = start_measure_idx.min(measure_count.saturating_sub(1));
    let start_beat = measure_starts.get(clamped_start).copied().unwrap_or(0.0);
    let bpm = doc.effective_tempo(0, clamped_start).max(30) as f64;

    let mut events = Vec::new();
    for (p_idx, part) in doc.parts.iter().enumerate() {
        let mut active_velocity: u8 = 88;
        for (m_idx, measure) in part.measures.iter().enumerate() {
            let m_start = measure_starts.get(m_idx).copied().unwrap_or(0.0);
            for voice in &measure.voices {
                let mut offset = Ratio::new(0, 1);
                let mut tied_midi_skip: Option<u8> = None;

                for &ev_id in &voice.events {
                    let Some(ev) = doc.events.get(ev_id) else {
                        continue;
                    };
                    if let Some(d) = ev.dynamic {
                        active_velocity = d.default_velocity();
                    }
                    let ev_start = m_start + duration_to_quarters(offset);
                    let ev_dur = duration_to_quarters(ev.duration);

                    if m_idx >= clamped_start {
                        let pitches = ev.kind.pitches();
                        for pitch in pitches {
                            let midi = pitch.to_midi();
                            if tied_midi_skip == Some(midi) {
                                // Extend previous tied event instead of re-striking.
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
                                    duration_beats: (ev_dur * 0.94).max(0.08),
                                    midi,
                                    velocity: active_velocity,
                                });
                            }
                            if ev.tie_to_next {
                                tied_midi_skip = Some(midi);
                            } else {
                                tied_midi_skip = None;
                            }
                        }
                        if ev.kind.primary_pitch().is_none() {
                            tied_midi_skip = None;
                        }
                    }

                    offset += ev.duration;
                }
            }
            let _ = p_idx;
        }
    }

    events.sort_by(|a, b| {
        a.start_beat
            .partial_cmp(&b.start_beat)
            .unwrap_or(std::cmp::Ordering::Equal)
    });

    CompiledTimeline {
        events,
        start_beat,
        total_beats: acc_beats,
        bpm,
    }
}
