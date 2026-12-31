use tacet_authoring_api::{KeystrokeInput, ModalInputController, ModalOutcome, ScoreSelection};
use tacet_ir::{
    duration_from_denom_and_dots, Clef, DiatonicStep, EditOrigin, EventKind, Pitch, ScoreDocument,
    ScoreOp, ScoreTransaction, VoiceEventSpec,
};

/// Vim-inspired modal & step-time authoring controller (`vim-step`).
///
/// Keymap:
/// - `h` / `l`: previous / next event (wrapping smoothly across measures)
/// - `w` / `b`: next / previous measure
/// - `j` / `k`: transpose selected note diatonically down / up
/// - `J` / `K`: transpose selected note down / up one octave
/// - `1` / `2` / `4` / `8` / `6`: select active rhythmic duration (`1/1`, `1/2`, `1/4`, `1/8`, `1/16`)
/// - `.`: toggle augmentation dot on selected event
/// - `t`: toggle tie on selected event
/// - `a`..`g`: replace selected event pitch (nearest-4th relative) and advance cursor
/// - `0` / `r`: set selected event to rest
/// - Hardware MIDI `NoteOn`: enter note at current duration and advance cursor
#[derive(Debug, Clone)]
pub struct VimStepController {
    pub active_denom: u32,
}

impl Default for VimStepController {
    fn default() -> Self {
        Self { active_denom: 4 }
    }
}

impl VimStepController {
    /// Returns the currently selected rhythmic denominator (e.g. `4` for quarter note).
    pub fn active_denom(&self) -> u32 {
        self.active_denom
    }
}

impl ModalInputController for VimStepController {
    fn id(&self) -> &'static str {
        "vim-step"
    }

    fn display_name(&self) -> &'static str {
        "Vim / Step Mode (Modal & MIDI)"
    }

    fn status_badge(&self) -> String {
        format!("VIM STEP (1/{})", self.active_denom)
    }

    fn handle_key(
        &mut self,
        input: &KeystrokeInput,
        selection: &mut ScoreSelection,
        doc: &ScoreDocument,
    ) -> ModalOutcome {
        if input.cmd_or_ctrl || input.alt {
            return ModalOutcome::ignored();
        }
        let Some(part) = doc.parts.get(selection.part_idx) else {
            return ModalOutcome::ignored();
        };
        if part.measures.is_empty() {
            return ModalOutcome::ignored();
        }
        selection.measure_idx = selection.measure_idx.min(part.measures.len() - 1);

        match input.key.as_str() {
            "h" | "left" => {
                step_selection(selection, doc, -1);
                ModalOutcome::moved(Some("Moved left".to_owned()))
            }
            "l" | "right" => {
                step_selection(selection, doc, 1);
                ModalOutcome::moved(Some("Moved right".to_owned()))
            }
            "w" => {
                if selection.measure_idx + 1 < part.measures.len() {
                    selection.measure_idx += 1;
                    selection.event_idx = Some(0);
                }
                ModalOutcome::moved(Some(format!("Measure {}", selection.measure_idx + 1)))
            }
            "b" => {
                if selection.measure_idx > 0 {
                    selection.measure_idx -= 1;
                    selection.event_idx = Some(0);
                }
                ModalOutcome::moved(Some(format!("Measure {}", selection.measure_idx + 1)))
            }
            "j" | "k" => {
                let delta_steps = if input.key == "k" { 1 } else { -1 };
                let octave_jump = input.shift;
                transpose_selected(selection, doc, delta_steps, octave_jump)
            }
            "1" | "2" | "4" | "8" | "6" => {
                let denom = match input.key.as_str() {
                    "1" => 1,
                    "2" => 2,
                    "4" => 4,
                    "8" => 8,
                    _ => 16,
                };
                self.active_denom = denom;
                // Also apply to currently selected event if present.
                if let Some((m_id, ev_id)) = selected_event(selection, doc) {
                    let tx = ScoreTransaction::new(
                        format!("Set duration 1/{denom}"),
                        EditOrigin::ModalController,
                        vec![ScoreOp::MutateDuration {
                            measure: m_id,
                            event: ev_id,
                            new_duration: duration_from_denom_and_dots(denom, 0),
                            dots: 0,
                        }],
                    );
                    ModalOutcome::mutated(tx, None, Some(format!("Duration -> 1/{denom}")))
                } else {
                    ModalOutcome::moved(Some(format!("Active duration 1/{denom}")))
                }
            }
            "." => {
                if let Some((m_id, ev_id)) = selected_event(selection, doc) {
                    let tx = ScoreTransaction::new(
                        "Toggle dot",
                        EditOrigin::ModalController,
                        vec![ScoreOp::ToggleDot {
                            measure: m_id,
                            event: ev_id,
                        }],
                    );
                    ModalOutcome::mutated(tx, None, Some("Toggled dot".to_owned()))
                } else {
                    ModalOutcome::ignored()
                }
            }
            "t" => {
                if let Some((m_id, ev_id)) = selected_event(selection, doc) {
                    let tx = ScoreTransaction::new(
                        "Toggle tie",
                        EditOrigin::ModalController,
                        vec![ScoreOp::ToggleTie {
                            measure: m_id,
                            event: ev_id,
                        }],
                    );
                    ModalOutcome::mutated(tx, None, Some("Toggled tie".to_owned()))
                } else {
                    ModalOutcome::ignored()
                }
            }
            "#" | "+" | "-" | "_" | "=" => {
                let target_mode = input.key.as_str();
                alter_selected_accidental(selection, doc, target_mode)
            }
            "s" => cycle_selected_slur(selection, doc),
            "i" => insert_rest_relative(selection, doc, self.active_denom, false),
            "a" if input.shift => insert_rest_relative(selection, doc, self.active_denom, true),
            "0" | "r" => set_selected_rest(selection, doc, self.active_denom),
            k if k.len() == 1 && !input.shift => {
                if let Some(step) = k.chars().next().and_then(DiatonicStep::from_char) {
                    let key = doc.effective_key(selection.part_idx, selection.measure_idx);
                    let ref_pitch = reference_pitch_at(selection, doc);
                    let alter = key.default_alter_for_step(step);
                    let pitch = Pitch::resolve_relative(ref_pitch, step, alter, 0);
                    enter_pitch_at_selection(selection, doc, pitch, self.active_denom)
                } else {
                    ModalOutcome::ignored()
                }
            }
            _ => ModalOutcome::ignored(),
        }
    }

    fn handle_midi_note_on(
        &mut self,
        midi_pitch: u8,
        _velocity: u8,
        selection: &mut ScoreSelection,
        doc: &ScoreDocument,
    ) -> ModalOutcome {
        let key = doc.effective_key(selection.part_idx, selection.measure_idx);
        let pitch = Pitch::from_midi_with_key(midi_pitch, key);
        enter_pitch_at_selection(selection, doc, pitch, self.active_denom)
    }
}

fn selected_event(
    selection: &ScoreSelection,
    doc: &ScoreDocument,
) -> Option<(tacet_ir::MeasureId, tacet_ir::EventId)> {
    let measure = doc
        .parts
        .get(selection.part_idx)?
        .measures
        .get(selection.measure_idx)?;
    let voice = measure.voices.get(selection.voice_idx)?;
    let ev_idx = selection.event_idx.unwrap_or(0);
    let ev_id = *voice.events.get(ev_idx)?;
    Some((measure.id, ev_id))
}

fn reference_pitch_at(selection: &ScoreSelection, doc: &ScoreDocument) -> Pitch {
    if let Some((_, ev_id)) = selected_event(selection, doc) {
        if let Some(p) = doc.events.get(ev_id).and_then(|e| e.kind.primary_pitch()) {
            return p;
        }
    }
    doc.previous_ending_pitch(
        selection.part_idx,
        selection.measure_idx,
        selection.voice_idx,
    )
    .unwrap_or_else(|| Pitch::new(DiatonicStep::C, 0, 4))
}

fn step_selection(selection: &mut ScoreSelection, doc: &ScoreDocument, delta: i32) {
    let Some(part) = doc.parts.get(selection.part_idx) else {
        return;
    };
    let cur_m = selection
        .measure_idx
        .min(part.measures.len().saturating_sub(1));
    let cur_len = part.measures[cur_m]
        .voices
        .get(selection.voice_idx)
        .map(|v| v.events.len())
        .unwrap_or(0);
    let cur_e = selection.event_idx.unwrap_or(0) as i32;
    let next = cur_e + delta;

    if next >= 0 && (next as usize) < cur_len {
        selection.event_idx = Some(next as usize);
    } else if delta > 0 && cur_m + 1 < part.measures.len() {
        selection.measure_idx = cur_m + 1;
        selection.event_idx = Some(0);
    } else if delta < 0 && cur_m > 0 {
        selection.measure_idx = cur_m - 1;
        let prev_len = part.measures[cur_m - 1]
            .voices
            .get(selection.voice_idx)
            .map(|v| v.events.len())
            .unwrap_or(1);
        selection.event_idx = Some(prev_len.saturating_sub(1));
    }
}

fn transpose_selected(
    selection: &ScoreSelection,
    doc: &ScoreDocument,
    delta_steps: i32,
    octave_jump: bool,
) -> ModalOutcome {
    let Some((m_id, ev_id)) = selected_event(selection, doc) else {
        return ModalOutcome::ignored();
    };
    let Some(ev) = doc.events.get(ev_id) else {
        return ModalOutcome::ignored();
    };
    let Some(pitch) = ev.kind.primary_pitch() else {
        return ModalOutcome::ignored();
    };
    let key = doc.effective_key(selection.part_idx, selection.measure_idx);
    let clef = doc.effective_clef(selection.part_idx, selection.measure_idx);
    let new_pitch = if clef == Clef::Percussion {
        const DRUM_RING: &[u8] = &[44, 36, 41, 38, 45, 48, 51, 42, 49];
        let midi = pitch.to_midi();
        let cur_idx = DRUM_RING
            .iter()
            .position(|&m| m == midi)
            .unwrap_or_else(|| {
                DRUM_RING
                    .iter()
                    .enumerate()
                    .min_by_key(|&(_, &m)| (m as i32 - midi as i32).abs())
                    .map(|(i, _)| i)
                    .unwrap_or(1)
            });
        let step = if octave_jump {
            delta_steps * 2
        } else {
            delta_steps
        };
        let next_idx =
            (cur_idx as isize + step as isize).clamp(0, (DRUM_RING.len() - 1) as isize) as usize;
        Pitch::from_midi_with_key(DRUM_RING[next_idx], tacet_ir::KeySignature::new(0))
    } else if octave_jump {
        pitch.transpose_octaves(delta_steps as i8)
    } else if clef == Clef::Tab {
        pitch.transpose_chromatic(delta_steps, key)
    } else {
        pitch.transpose_diatonic(delta_steps, key)
    };
    let tx = ScoreTransaction::new(
        format!("Transpose to {new_pitch}"),
        EditOrigin::ModalController,
        vec![ScoreOp::MutatePitch {
            measure: m_id,
            event: ev_id,
            note_idx: 0,
            new_pitch,
        }],
    );
    ModalOutcome::mutated(
        tx,
        Some(new_pitch.to_midi()),
        Some(format!("Pitch -> {new_pitch}")),
    )
}

fn enter_pitch_at_selection(
    selection: &mut ScoreSelection,
    doc: &ScoreDocument,
    pitch: Pitch,
    denom: u32,
) -> ModalOutcome {
    let Some((m_id, ev_id)) = selected_event(selection, doc) else {
        return ModalOutcome::ignored();
    };
    let tx = ScoreTransaction::new(
        format!("Step note {pitch}"),
        EditOrigin::ModalController,
        vec![
            ScoreOp::MutatePitch {
                measure: m_id,
                event: ev_id,
                note_idx: 0,
                new_pitch: pitch,
            },
            ScoreOp::MutateDuration {
                measure: m_id,
                event: ev_id,
                new_duration: duration_from_denom_and_dots(denom, 0),
                dots: 0,
            },
        ],
    );
    step_selection(selection, doc, 1);
    ModalOutcome::mutated(tx, Some(pitch.to_midi()), Some(format!("Entered {pitch}")))
}

fn set_selected_rest(
    selection: &mut ScoreSelection,
    doc: &ScoreDocument,
    denom: u32,
) -> ModalOutcome {
    let Some(measure) = doc
        .parts
        .get(selection.part_idx)
        .and_then(|p| p.measures.get(selection.measure_idx))
    else {
        return ModalOutcome::ignored();
    };
    let Some(voice) = measure.voices.get(selection.voice_idx) else {
        return ModalOutcome::ignored();
    };
    let target_idx = selection.event_idx.unwrap_or(0);
    if target_idx >= voice.events.len() {
        return ModalOutcome::ignored();
    }

    let mut specs = Vec::with_capacity(voice.events.len());
    for (idx, &ev_id) in voice.events.iter().enumerate() {
        let Some(ev) = doc.events.get(ev_id) else {
            continue;
        };
        if idx == target_idx {
            specs.push(VoiceEventSpec::simple(
                Some(ev_id),
                duration_from_denom_and_dots(denom, 0),
                0,
                EventKind::Rest,
            ));
        } else {
            specs.push(VoiceEventSpec::simple(
                Some(ev_id),
                ev.duration,
                ev.dots,
                ev.kind.clone(),
            ));
        }
    }
    let tx = ScoreTransaction::new(
        "Insert rest",
        EditOrigin::ModalController,
        vec![ScoreOp::PatchMeasureVoice {
            measure: measure.id,
            voice_idx: selection.voice_idx,
            specs,
        }],
    );
    step_selection(selection, doc, 1);
    ModalOutcome::mutated(tx, None, Some("Set rest".to_owned()))
}

fn alter_selected_accidental(
    selection: &ScoreSelection,
    doc: &ScoreDocument,
    mode: &str,
) -> ModalOutcome {
    let Some((m_id, ev_id)) = selected_event(selection, doc) else {
        return ModalOutcome::ignored();
    };
    let Some(ev) = doc.events.get(ev_id) else {
        return ModalOutcome::ignored();
    };
    let Some(pitch) = ev.kind.primary_pitch() else {
        return ModalOutcome::ignored();
    };
    let new_alter = match mode {
        "#" | "+" => (pitch.alter + 1).clamp(-2, 2),
        "-" | "_" => (pitch.alter - 1).clamp(-2, 2),
        _ => 0,
    };
    let new_pitch = Pitch::new(pitch.step, new_alter, pitch.octave);
    let tx = ScoreTransaction::new(
        format!("Accidental -> {new_pitch}"),
        EditOrigin::ModalController,
        vec![ScoreOp::MutatePitch {
            measure: m_id,
            event: ev_id,
            note_idx: 0,
            new_pitch,
        }],
    );
    ModalOutcome::mutated(
        tx,
        Some(new_pitch.to_midi()),
        Some(format!("Pitch -> {new_pitch}")),
    )
}

fn cycle_selected_slur(selection: &ScoreSelection, doc: &ScoreDocument) -> ModalOutcome {
    let Some(measure) = doc
        .parts
        .get(selection.part_idx)
        .and_then(|p| p.measures.get(selection.measure_idx))
    else {
        return ModalOutcome::ignored();
    };
    let Some(voice) = measure.voices.get(selection.voice_idx) else {
        return ModalOutcome::ignored();
    };
    let target_idx = selection.event_idx.unwrap_or(0);
    if target_idx >= voice.events.len() {
        return ModalOutcome::ignored();
    }
    let mut specs = Vec::with_capacity(voice.events.len());
    for (idx, &ev_id) in voice.events.iter().enumerate() {
        let Some(ev) = doc.events.get(ev_id) else {
            continue;
        };
        let mut spec = VoiceEventSpec::simple(Some(ev_id), ev.duration, ev.dots, ev.kind.clone());
        if idx == target_idx {
            use tacet_ir::SlurRole;
            spec.slur = Some(match ev.slur {
                SlurRole::None => SlurRole::Start,
                SlurRole::Start => SlurRole::End,
                SlurRole::End => SlurRole::StartAndEnd,
                SlurRole::StartAndEnd => SlurRole::None,
            });
        }
        specs.push(spec);
    }
    let tx = ScoreTransaction::new(
        "Cycle slur",
        EditOrigin::ModalController,
        vec![ScoreOp::PatchMeasureVoice {
            measure: measure.id,
            voice_idx: selection.voice_idx,
            specs,
        }],
    );
    ModalOutcome::mutated(tx, None, Some("Cycled slur".to_owned()))
}

fn insert_rest_relative(
    selection: &mut ScoreSelection,
    doc: &ScoreDocument,
    denom: u32,
    after: bool,
) -> ModalOutcome {
    let Some(measure) = doc
        .parts
        .get(selection.part_idx)
        .and_then(|p| p.measures.get(selection.measure_idx))
    else {
        return ModalOutcome::ignored();
    };
    let Some(voice) = measure.voices.get(selection.voice_idx) else {
        return ModalOutcome::ignored();
    };
    let cur = selection.event_idx.unwrap_or(0).min(voice.events.len());
    let insert_at = if after {
        (cur + 1).min(voice.events.len())
    } else {
        cur
    };
    let mut specs = Vec::with_capacity(voice.events.len() + 1);
    for (idx, &ev_id) in voice.events.iter().enumerate() {
        if idx == insert_at {
            specs.push(VoiceEventSpec::simple(
                None,
                duration_from_denom_and_dots(denom, 0),
                0,
                EventKind::Rest,
            ));
        }
        if let Some(ev) = doc.events.get(ev_id) {
            specs.push(VoiceEventSpec::simple(
                Some(ev_id),
                ev.duration,
                ev.dots,
                ev.kind.clone(),
            ));
        }
    }
    if insert_at >= voice.events.len() {
        specs.push(VoiceEventSpec::simple(
            None,
            duration_from_denom_and_dots(denom, 0),
            0,
            EventKind::Rest,
        ));
    }
    selection.event_idx = Some(insert_at);
    let tx = ScoreTransaction::new(
        "Insert event",
        EditOrigin::ModalController,
        vec![ScoreOp::PatchMeasureVoice {
            measure: measure.id,
            voice_idx: selection.voice_idx,
            specs,
        }],
    );
    ModalOutcome::mutated(tx, None, Some("Inserted rest".to_owned()))
}
