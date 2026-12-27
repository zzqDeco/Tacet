//! Real-time hardware MIDI recording session with rhythmic quantization, chord grouping,
//! rest insertion, and cross-bar tie splitting into an undoable `ScoreTransaction`.

use std::collections::BTreeMap;

use num_rational::Ratio;
use tacet_ir::{
    split_duration_into_standard_atoms, EditOrigin, EventKind, NoteData, Pitch, ScoreDocument,
    ScoreOp, ScoreTransaction, VoiceEventSpec,
};

#[derive(Debug, Clone)]
struct RecordedNote {
    onset_q: f64,
    end_q: f64,
    midi: u8,
}

/// Captures live MIDI note-on/note-off events relative to the playback clock and quantizes
/// them into canonical measure voice patch operations on stop.
#[derive(Debug, Clone)]
pub struct MidiRecorder {
    active: bool,
    start_measure: usize,
    /// Quantization grid denominator in whole-note fractions (e.g. `16` = 16th note, `8` = 8th note, `12` = triplet 8th).
    grid_denom: u32,
    open_notes: BTreeMap<u8, f64>,
    completed: Vec<RecordedNote>,
}

impl Default for MidiRecorder {
    fn default() -> Self {
        Self {
            active: false,
            start_measure: 0,
            grid_denom: 16,
            open_notes: BTreeMap::new(),
            completed: Vec::new(),
        }
    }
}

impl MidiRecorder {
    pub fn is_recording(&self) -> bool {
        self.active
    }

    pub fn grid_denom(&self) -> u32 {
        self.grid_denom
    }

    pub fn set_grid_denom(&mut self, denom: u32) {
        self.grid_denom = match denom {
            4 | 8 | 12 | 16 | 32 => denom,
            _ => 16,
        };
    }

    /// Starts a fresh recording pass anchored at `start_measure`.
    pub fn start(&mut self, start_measure: usize, grid_denom: u32) {
        self.active = true;
        self.start_measure = start_measure;
        self.set_grid_denom(grid_denom);
        self.open_notes.clear();
        self.completed.clear();
    }

    /// Records a note onset at `beat_from_start` (quarter-note units from `start_measure`).
    pub fn record_note_on(&mut self, beat_from_start: f64, midi: u8) {
        if !self.active {
            return;
        }
        let onset = beat_from_start.max(0.0);
        // Close any previously stuck instance of the same pitch first.
        if let Some(prev) = self.open_notes.insert(midi, onset) {
            self.completed.push(RecordedNote {
                onset_q: prev,
                end_q: (onset).max(prev + 0.25),
                midi,
            });
        }
    }

    /// Records a note release at `beat_from_start`.
    pub fn record_note_off(&mut self, beat_from_start: f64, midi: u8) {
        if !self.active {
            return;
        }
        if let Some(onset) = self.open_notes.remove(&midi) {
            self.completed.push(RecordedNote {
                onset_q: onset,
                end_q: beat_from_start.max(onset + 0.2),
                midi,
            });
        }
    }

    /// Stops recording, closes any still-held notes at `end_beat_q`, and compiles an atomic
    /// undoable `ScoreTransaction` patching measures with chords, rests, and cross-bar ties.
    pub fn stop_and_build_transaction(
        &mut self,
        end_beat_q: f64,
        doc: &ScoreDocument,
        part_idx: usize,
        voice_idx: usize,
    ) -> Option<ScoreTransaction> {
        if !self.active {
            return None;
        }
        self.active = false;
        let close_q = end_beat_q.max(0.25);
        let still_open: Vec<(u8, f64)> = std::mem::take(&mut self.open_notes).into_iter().collect();
        for (midi, onset) in still_open {
            self.completed.push(RecordedNote {
                onset_q: onset,
                end_q: close_q.max(onset + 0.25),
                midi,
            });
        }
        if self.completed.is_empty() {
            return None;
        }
        let notes = std::mem::take(&mut self.completed);
        let part = doc.parts.get(part_idx)?;
        let grid_q = 4.0 / (self.grid_denom.max(4) as f64);

        // Quantize notes to grid slots (integer units of `1/grid_denom` whole note).
        let mut q_notes: Vec<(u64, u64, u8)> = notes
            .into_iter()
            .map(|n| {
                let s = (n.onset_q / grid_q).round().max(0.0) as u64;
                let e = (n.end_q / grid_q).round().max((s + 1) as f64) as u64;
                (s, e, n.midi)
            })
            .collect();
        q_notes.sort_by_key(|&(s, _, m)| (s, m));

        // Build per-measure boundaries starting from `self.start_measure`.
        let mut ops = Vec::new();
        let mut cursor_units = 0u64;
        let max_end_units = q_notes.iter().map(|&(_, e, _)| e).max().unwrap_or(0);
        let mut m_idx = self.start_measure;

        while m_idx < part.measures.len() && cursor_units < max_end_units {
            let m_id = part.measures[m_idx].id;
            let key = doc.effective_key(part_idx, m_idx);
            let ts = doc.effective_time(part_idx, m_idx);
            let m_units =
                (ts.measure_duration() * Ratio::from_integer(self.grid_denom)).to_integer() as u64;
            let m_start = cursor_units;
            let m_end = m_start + m_units.max(1);

            // Group active segments starting inside this measure by quantized onset.
            let mut buckets: BTreeMap<u64, (u64, Vec<u8>, bool)> = BTreeMap::new();
            for &(ns, ne, midi) in &q_notes {
                if ne <= m_start || ns >= m_end {
                    continue;
                }
                let local_s = ns.saturating_sub(m_start);
                let seg_e = ne.min(m_end);
                let local_d = (seg_e - m_start.max(ns)).max(1);
                let tied = ne > m_end;
                let entry = buckets
                    .entry(local_s)
                    .or_insert_with(|| (local_d, Vec::new(), tied));
                entry.1.push(midi);
                entry.2 |= tied;
            }

            let mut specs = Vec::new();
            let mut local_cursor = 0u64;
            for (local_s, (local_d, midis, tied)) in buckets {
                if local_s < local_cursor {
                    continue;
                }
                if local_s > local_cursor {
                    let gap = Ratio::new((local_s - local_cursor) as u32, self.grid_denom);
                    for (atom, dots) in split_duration_into_standard_atoms(gap) {
                        specs.push(VoiceEventSpec::simple(None, atom, dots, EventKind::Rest));
                    }
                }
                let avail = m_units.saturating_sub(local_s).max(1);
                let dur = Ratio::new(local_d.min(avail) as u32, self.grid_denom);
                let atoms = split_duration_into_standard_atoms(dur);
                let pitches: Vec<NoteData> = midis
                    .into_iter()
                    .map(|m| NoteData::new(Pitch::from_midi_with_key(m, key)))
                    .collect();
                for (ai, (atom, dots)) in atoms.iter().enumerate() {
                    let kind = if pitches.len() == 1 {
                        EventKind::Note(pitches[0])
                    } else {
                        EventKind::Chord(pitches.clone())
                    };
                    let mut spec = VoiceEventSpec::simple(None, *atom, *dots, kind);
                    spec.tie_to_next = Some(if ai + 1 == atoms.len() { tied } else { true });
                    specs.push(spec);
                }
                local_cursor = local_s + local_d.min(avail);
            }
            if local_cursor < m_units {
                let tail = Ratio::new((m_units - local_cursor) as u32, self.grid_denom);
                for (atom, dots) in split_duration_into_standard_atoms(tail) {
                    specs.push(VoiceEventSpec::simple(None, atom, dots, EventKind::Rest));
                }
            }
            if !specs.is_empty() {
                ops.push(ScoreOp::PatchMeasureVoice {
                    measure: m_id,
                    voice_idx,
                    specs,
                });
            }

            cursor_units = m_end;
            m_idx += 1;
        }

        if ops.is_empty() {
            None
        } else {
            Some(ScoreTransaction::new(
                "Record live MIDI",
                EditOrigin::MidiInput,
                ops,
            ))
        }
    }
}
