use gpui::{Context, Window};
use tacet_authoring_api::ModalInputController;
use tacet_ir::{
    decompose_duration, duration_from_denom_and_dots, split_duration_into_standard_atoms,
    ArticulationSet, Clef, DynamicMark, EditOrigin, EventKind, KeySignature, LyricToken,
    ScoreMetadata, ScoreOp, ScoreTransaction, TimeSignature, TimedEvent, VoiceEventSpec,
};

use crate::inline_input::InlineInputEvent;

use super::actions::*;
use super::TacetStudio;

impl TacetStudio {
    // -------------------------------------------------------------------------
    // Direct Score Header Editing (Title, Composer, Tempo, Key, Meter)
    // -------------------------------------------------------------------------

    pub(crate) fn start_header_edit(
        &mut self,
        field: HeaderEditField,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let (title, composer, bpm) = {
            let meta = &self.active_tab().document.meta;
            (
                meta.title.clone(),
                meta.composer.clone(),
                meta.initial_tempo_bpm.to_string(),
            )
        };
        let already_open = self.header_edit.is_some();
        self.header_edit = Some(field);
        let theme = self.theme;
        if !already_open {
            self.title_input.update(cx, |inp, cx| {
                inp.theme = theme;
                let len = title.len();
                inp.set_text_and_cursor(title, len, window, cx);
            });
            self.composer_input.update(cx, |inp, cx| {
                inp.theme = theme;
                let len = composer.len();
                inp.set_text_and_cursor(composer, len, window, cx);
            });
            self.tempo_input.update(cx, |inp, cx| {
                inp.theme = theme;
                let len = bpm.len();
                inp.set_text_and_cursor(bpm, len, window, cx);
            });
        }
        let target_fh = match field {
            HeaderEditField::Title => self.title_input.read(cx).focus_handle.clone(),
            HeaderEditField::Composer => self.composer_input.read(cx).focus_handle.clone(),
            HeaderEditField::Tempo => self.tempo_input.read(cx).focus_handle.clone(),
        };
        window.focus(&target_fh, cx);
        cx.notify();
    }

    pub(crate) fn commit_header_edit(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.header_edit.is_none() {
            return;
        }
        let new_title = self.title_input.read(cx).content.to_string();
        let new_composer = self.composer_input.read(cx).content.to_string();
        let new_bpm_str = self.tempo_input.read(cx).content.to_string();

        let prev_meta = self.active_tab().document.meta.clone();
        let mut next_meta = prev_meta.clone();
        if !new_title.trim().is_empty() {
            next_meta.title = new_title.trim().to_owned();
        }
        next_meta.composer = new_composer.trim().to_owned();
        if let Ok(parsed_bpm) = new_bpm_str.trim().parse::<u16>() {
            next_meta.initial_tempo_bpm = parsed_bpm.clamp(30, 280);
        }
        self.header_edit = None;
        if next_meta != prev_meta {
            self.apply_metadata_update(next_meta, window, cx);
        }
        window.focus(&self.canvas_focus, cx);
        cx.notify();
    }

    fn apply_metadata_update(
        &mut self,
        new_meta: ScoreMetadata,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tx = ScoreTransaction::new(
            "Update metadata",
            EditOrigin::CanvasInteraction,
            vec![ScoreOp::SetMetadata(new_meta)],
        );
        let applied = {
            let tab = self.active_tab_mut();
            tab.history.apply(&mut tab.document, tx).is_ok()
        };
        if applied {
            self.bump_doc_revision(window);
            self.sync_inline_from_ir(window, cx);
            cx.notify();
        }
    }

    pub(super) fn step_key_fifths(
        &mut self,
        delta: i8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut next_meta = self.active_tab().document.meta.clone();
        let mut f = next_meta.initial_key.fifths + delta;
        if f > 7 {
            f = -7;
        } else if f < -7 {
            f = 7;
        }
        next_meta.initial_key = KeySignature::new(f);
        self.apply_metadata_update(next_meta, window, cx);
    }

    pub(super) fn cycle_time_signature(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut next_meta = self.active_tab().document.meta.clone();
        let cur = (next_meta.initial_time.num, next_meta.initial_time.den);
        let idx = COMMON_METERS.iter().position(|&m| m == cur).unwrap_or(0);
        let next_idx = if forward {
            (idx + 1) % COMMON_METERS.len()
        } else if idx == 0 {
            COMMON_METERS.len() - 1
        } else {
            idx - 1
        };
        let (num, den) = COMMON_METERS[next_idx];
        next_meta.initial_time = TimeSignature::new(num, den);
        self.apply_metadata_update(next_meta, window, cx);
    }

    pub(super) fn step_tempo(&mut self, delta: i16, window: &mut Window, cx: &mut Context<Self>) {
        let mut next_meta = self.active_tab().document.meta.clone();
        let next_bpm = (next_meta.initial_tempo_bpm as i16 + delta).clamp(30, 280) as u16;
        next_meta.initial_tempo_bpm = next_bpm;
        self.apply_metadata_update(next_meta, window, cx);
    }

    pub(super) fn handle_header_input_event(
        &mut self,
        field: HeaderEditField,
        event: InlineInputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InlineInputEvent::RequestCommit => {
                self.commit_header_edit(window, cx);
            }
            InlineInputEvent::RequestDismiss => {
                self.header_edit = None;
                window.focus(&self.canvas_focus, cx);
                cx.notify();
            }
            InlineInputEvent::RequestNextMeasure => {
                let next = match field {
                    HeaderEditField::Title => HeaderEditField::Composer,
                    HeaderEditField::Composer => HeaderEditField::Tempo,
                    HeaderEditField::Tempo => HeaderEditField::Title,
                };
                self.start_header_edit(next, window, cx);
            }
            InlineInputEvent::RequestPrevMeasure => {
                let prev = match field {
                    HeaderEditField::Title => HeaderEditField::Tempo,
                    HeaderEditField::Composer => HeaderEditField::Title,
                    HeaderEditField::Tempo => HeaderEditField::Composer,
                };
                self.start_header_edit(prev, window, cx);
            }
            InlineInputEvent::TextEdited { .. } | InlineInputEvent::CursorMoved { .. } => {}
        }
    }

    // -------------------------------------------------------------------------
    // Inline Measure Editing & Note/Measure Transformations
    // -------------------------------------------------------------------------

    pub(super) fn handle_inline_event(
        &mut self,
        event: InlineInputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.lyrics_mode {
            match event {
                InlineInputEvent::TextEdited { text, .. } => {
                    self.apply_lyrics_edit(&text, window, cx);
                }
                InlineInputEvent::RequestNextMeasure | InlineInputEvent::RequestCommit => {
                    self.advance_to_next_measure(false, window, cx);
                }
                InlineInputEvent::RequestPrevMeasure => {
                    self.step_to_prev_measure(window, cx);
                }
                InlineInputEvent::RequestDismiss => {
                    self.lyrics_mode = false;
                    self.refresh_app_menus(cx);
                    self.reopen_inline_session(window, cx, true);
                    cx.notify();
                }
                InlineInputEvent::CursorMoved { .. } => {}
            }
            return;
        }
        match event {
            InlineInputEvent::TextEdited { text, cursor_byte } => {
                let Some(dialect) = self.active_text_dialect() else {
                    return;
                };
                let comp = self.downstream_compensation;
                let outcome = {
                    let tab = self.active_tab_mut();
                    if let Some(sess) = &mut tab.inline_session {
                        let (final_text, final_cursor, tx_opt, preview_midi) = sess
                            .apply_user_edit(
                                dialect.as_ref(),
                                &tab.document,
                                text.clone(),
                                cursor_byte,
                                comp,
                            );
                        tab.inline_cursor_byte = final_cursor;
                        if let Some(ev_idx) = sess.parsed.event_index_for_cursor(final_cursor) {
                            tab.selection.event_idx = Some(ev_idx);
                        }
                        let mut mutated = false;
                        if let Some(tx) = tx_opt {
                            if tab.history.apply(&mut tab.document, tx).is_ok() {
                                mutated = true;
                            }
                        }
                        Some((final_text, final_cursor, mutated, preview_midi))
                    } else {
                        None
                    }
                };

                if let Some((final_text, final_cursor, mutated, preview_midi)) = outcome {
                    if final_text != text {
                        self.inline_input.update(cx, |input, cx| {
                            input.set_text_and_cursor(final_text, final_cursor, window, cx);
                        });
                    }
                    if mutated {
                        self.bump_doc_revision(window);
                    }
                    if let Some(midi) = preview_midi {
                        self.preview_active_note(midi);
                    }
                }
                cx.notify();
            }
            InlineInputEvent::CursorMoved { cursor_byte } => {
                let tab = self.active_tab_mut();
                tab.inline_cursor_byte = cursor_byte;
                if let Some(sess) = &tab.inline_session {
                    if let Some(ev_idx) = sess.parsed.event_index_for_cursor(cursor_byte) {
                        tab.selection.event_idx = Some(ev_idx);
                    }
                }
                cx.notify();
            }
            InlineInputEvent::RequestNextMeasure | InlineInputEvent::RequestCommit => {
                self.advance_to_next_measure(true, window, cx);
            }
            InlineInputEvent::RequestPrevMeasure => {
                self.step_to_prev_measure(window, cx);
            }
            InlineInputEvent::RequestDismiss => {
                self.dismiss_top_overlay(window, cx);
            }
        }
    }

    pub(super) fn advance_to_next_measure(
        &mut self,
        auto_append: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Cross-measure auto-split & tie overflow when leaving a note-entry measure ribbon.
        let mut overflow_mutated = false;
        if !self.lyrics_mode && self.authoring_mode != AuthoringMode::VimStep {
            overflow_mutated = self.auto_split_overflowing_measure();
        }

        let mut appended = false;
        {
            let tab = self.active_tab_mut();
            let max_m = tab.document.measure_count().saturating_sub(1);
            if tab.selection.measure_idx < max_m {
                tab.selection.measure_idx += 1;
                tab.selection.event_idx = Some(0);
            } else if auto_append
                && tab
                    .history
                    .apply(
                        &mut tab.document,
                        ScoreTransaction::new(
                            "Append measure",
                            EditOrigin::DialectBuffer,
                            vec![ScoreOp::AppendEmptyMeasure],
                        ),
                    )
                    .is_ok()
            {
                appended = true;
                tab.selection.measure_idx = tab.document.measure_count().saturating_sub(1);
                tab.selection.event_idx = Some(0);
            }
        }
        if appended || overflow_mutated {
            self.bump_doc_revision(window);
        }
        let should_focus = self.ribbon_open
            && !self.source_view_mode
            && self.authoring_mode != AuthoringMode::VimStep;
        if self.lyrics_mode {
            self.open_lyrics_for_current_measure(window, cx, should_focus);
        } else {
            self.reopen_inline_session(window, cx, should_focus);
        }
        cx.notify();
    }

    /// Splits any duration overflowing the active measure's time signature across the barline,
    /// tying the carried-over remainder into the start of the next measure automatically.
    fn auto_split_overflowing_measure(&mut self) -> bool {
        let tab = self.active_tab_mut();
        let p_idx = tab.selection.part_idx;
        let m_idx = tab.selection.measure_idx;
        let v_idx = tab.selection.voice_idx;
        let time = tab.document.effective_time(p_idx, m_idx);
        let target_dur = time.measure_duration();
        let total = tab.document.measure_voice_duration(p_idx, m_idx, v_idx);
        if total <= target_dur {
            return false;
        }
        let Some(m_cur) = tab
            .document
            .parts
            .get(p_idx)
            .and_then(|p| p.measures.get(m_idx))
        else {
            return false;
        };
        let Some(voice) = m_cur.voices.get(v_idx) else {
            return false;
        };
        let m_cur_id = m_cur.id;
        let mut cursor = num_rational::Ratio::new(0, 1);
        let mut keep_specs = Vec::new();
        let mut carry_specs = Vec::new();

        for &ev_id in &voice.events {
            let Some(ev) = tab.document.events.get(ev_id).cloned() else {
                continue;
            };
            if cursor >= target_dur {
                carry_specs.push(VoiceEventSpec {
                    preserve_id: None,
                    duration: ev.duration,
                    dots: ev.dots,
                    kind: ev.kind,
                    tie_to_next: Some(ev.tie_to_next),
                    slur: Some(ev.slur),
                    articulations: Some(ev.articulations),
                    ornaments: Some(ev.ornaments),
                    grace_notes: Some(ev.grace_notes),
                    dynamic: Some(ev.dynamic),
                });
            } else if cursor + ev.duration <= target_dur {
                keep_specs.push(VoiceEventSpec {
                    preserve_id: Some(ev_id),
                    duration: ev.duration,
                    dots: ev.dots,
                    kind: ev.kind,
                    tie_to_next: Some(ev.tie_to_next),
                    slur: Some(ev.slur),
                    articulations: Some(ev.articulations),
                    ornaments: Some(ev.ornaments),
                    grace_notes: Some(ev.grace_notes),
                    dynamic: Some(ev.dynamic),
                });
            } else {
                // Split straddling note/rest right on the barline!
                let fit = target_dur - cursor;
                let spill = ev.duration - fit;
                let is_pitched = ev.kind.primary_pitch().is_some();
                let fit_atoms = split_duration_into_standard_atoms(fit);
                for (i, (atom, dots)) in fit_atoms.iter().enumerate() {
                    let is_last = i + 1 == fit_atoms.len();
                    keep_specs.push(VoiceEventSpec {
                        preserve_id: (i == 0).then_some(ev_id),
                        duration: *atom,
                        dots: *dots,
                        kind: ev.kind.clone(),
                        tie_to_next: Some(is_pitched && (!is_last || true)),
                        slur: Some(ev.slur),
                        articulations: Some(ev.articulations),
                        ornaments: Some(ev.ornaments),
                        grace_notes: Some(ev.grace_notes.clone()),
                        dynamic: Some(ev.dynamic),
                    });
                }
                let spill_atoms = split_duration_into_standard_atoms(spill);
                for (i, (atom, dots)) in spill_atoms.iter().enumerate() {
                    let is_last = i + 1 == spill_atoms.len();
                    carry_specs.push(VoiceEventSpec {
                        preserve_id: None,
                        duration: *atom,
                        dots: *dots,
                        kind: ev.kind.clone(),
                        tie_to_next: Some(if is_last { ev.tie_to_next } else { is_pitched }),
                        slur: Some(ev.slur),
                        articulations: None,
                        ornaments: None,
                        grace_notes: None,
                        dynamic: None,
                    });
                }
            }
            cursor += ev.duration;
        }

        if carry_specs.is_empty() {
            return false;
        }

        let mut ops = vec![ScoreOp::PatchMeasureVoice {
            measure: m_cur_id,
            voice_idx: v_idx,
            specs: keep_specs,
        }];
        if m_idx + 1 >= tab.document.measure_count() {
            let tx_append = ScoreTransaction::new(
                "Auto-append overflow measure",
                EditOrigin::DialectBuffer,
                vec![ScoreOp::AppendEmptyMeasure],
            );
            let _ = tab.history.apply(&mut tab.document, tx_append);
        }
        if let Some(m_next_id) = tab
            .document
            .parts
            .get(p_idx)
            .and_then(|p| p.measures.get(m_idx + 1))
            .map(|m| m.id)
        {
            ops.push(ScoreOp::PatchMeasureVoice {
                measure: m_next_id,
                voice_idx: v_idx,
                specs: carry_specs,
            });
        }
        tab.history
            .apply(
                &mut tab.document,
                ScoreTransaction::new(
                    "Auto-split & tie across barline",
                    EditOrigin::DialectBuffer,
                    ops,
                ),
            )
            .is_ok()
    }

    // -------------------------------------------------------------------------
    // Direction A Helpers: Lyrics, Articulations, Dynamics, Repeats, Clefs, Parts, Voices, Clipboard
    // -------------------------------------------------------------------------

    pub(super) fn open_lyrics_for_current_measure(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        focus_input: bool,
    ) {
        let active_v = self.active_lyric_verse.max(1);
        let text = {
            let tab = self.active_tab();
            let Some(measure) = tab
                .document
                .parts
                .get(tab.selection.part_idx)
                .and_then(|p| p.measures.get(tab.selection.measure_idx))
            else {
                return;
            };
            measure
                .lyrics
                .iter()
                .filter(|l| l.verse.max(1) == active_v)
                .map(|l| {
                    if l.hyphenated {
                        format!("{}-", l.text)
                    } else {
                        l.text.clone()
                    }
                })
                .collect::<Vec<_>>()
                .join(" ")
        };
        let end = text.len();
        let mut focus_target = None;
        self.inline_input.update(cx, |inp, cx| {
            inp.theme = self.theme;
            inp.monospace = false;
            inp.pipe_advances_measure = true;
            inp.set_text_and_cursor(text, end, window, cx);
            if focus_input {
                focus_target = Some(inp.focus_handle.clone());
            }
        });
        if let Some(fh) = focus_target {
            window.focus(&fh, cx);
        }
    }

    fn apply_lyrics_edit(&mut self, text: &str, window: &mut Window, cx: &mut Context<Self>) {
        let active_v = self.active_lyric_verse.max(1);
        let tokens: Vec<String> = if text.contains(char::is_whitespace) {
            text.split_whitespace().map(str::to_owned).collect()
        } else if text.chars().any(|c| (c as u32) >= 0x2E80) {
            // Auto-split contiguous CJK / Kana / Hangul characters one syllable per note.
            text.chars().map(|c| c.to_string()).collect()
        } else if text.trim().is_empty() {
            Vec::new()
        } else {
            vec![text.trim().to_owned()]
        };

        let applied = {
            let tab = self.active_tab_mut();
            let Some(measure) = tab
                .document
                .parts
                .get(tab.selection.part_idx)
                .and_then(|p| p.measures.get(tab.selection.measure_idx))
            else {
                return;
            };
            let measure_id = measure.id;
            let pitched_indices: Vec<usize> = measure
                .voices
                .first()
                .map(|v| {
                    v.events
                        .iter()
                        .enumerate()
                        .filter_map(|(i, id)| {
                            tab.document
                                .events
                                .get(*id)
                                .and_then(|e| e.kind.primary_pitch().map(|_| i))
                        })
                        .collect()
                })
                .unwrap_or_default();

            let mut lyrics = Vec::new();
            for (slot, tok) in tokens.into_iter().enumerate() {
                if tok == "_" {
                    continue;
                }
                if let Some(&event_index) = pitched_indices.get(slot) {
                    let hyphenated = tok.ends_with('-');
                    let clean = tok.trim_end_matches('-').to_owned();
                    if !clean.is_empty() {
                        lyrics.push(LyricToken::new(event_index, clean, hyphenated, active_v));
                    }
                }
            }
            tab.history
                .apply(
                    &mut tab.document,
                    ScoreTransaction::new(
                        format!("Edit lyrics (V{active_v})"),
                        EditOrigin::DialectBuffer,
                        vec![ScoreOp::SetVerseLyrics {
                            measure: measure_id,
                            verse: active_v,
                            lyrics,
                        }],
                    ),
                )
                .is_ok()
        };
        if applied {
            self.bump_doc_revision(window);
            cx.notify();
        }
    }

    pub(super) fn toggle_articulation_on_selected(
        &mut self,
        flag: ArticulationSet,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ev_id) = self.active_selected_event_id() else {
            return;
        };
        let applied = {
            let tab = self.active_tab_mut();
            let Some(m_id) = tab
                .document
                .parts
                .get(tab.selection.part_idx)
                .and_then(|p| p.measures.get(tab.selection.measure_idx))
                .map(|m| m.id)
            else {
                return;
            };
            tab.history
                .apply(
                    &mut tab.document,
                    ScoreTransaction::new(
                        "Toggle articulation",
                        EditOrigin::CanvasInteraction,
                        vec![ScoreOp::ToggleArticulation {
                            measure: m_id,
                            event: ev_id,
                            flag,
                        }],
                    ),
                )
                .is_ok()
        };
        if applied {
            self.bump_doc_revision(window);
            self.sync_active_ribbon_from_ir(window, cx);
            cx.notify();
        }
    }

    pub(super) fn cycle_dynamic_on_selected(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ev_id) = self.active_selected_event_id() else {
            return;
        };
        let cycle = [
            None,
            Some(DynamicMark::PP),
            Some(DynamicMark::P),
            Some(DynamicMark::MP),
            Some(DynamicMark::MF),
            Some(DynamicMark::F),
            Some(DynamicMark::FF),
        ];
        let applied = {
            let tab = self.active_tab_mut();
            let Some(m_id) = tab
                .document
                .parts
                .get(tab.selection.part_idx)
                .and_then(|p| p.measures.get(tab.selection.measure_idx))
                .map(|m| m.id)
            else {
                return;
            };
            let cur = tab.document.events.get(ev_id).and_then(|e| e.dynamic);
            let pos = cycle.iter().position(|&d| d == cur).unwrap_or(0);
            let next_dyn = cycle[(pos + 1) % cycle.len()];
            tab.history
                .apply(
                    &mut tab.document,
                    ScoreTransaction::new(
                        "Cycle dynamic",
                        EditOrigin::CanvasInteraction,
                        vec![ScoreOp::SetDynamic {
                            measure: m_id,
                            event: ev_id,
                            dynamic: next_dyn,
                        }],
                    ),
                )
                .is_ok()
        };
        if applied {
            self.bump_doc_revision(window);
            self.sync_active_ribbon_from_ir(window, cx);
            cx.notify();
        }
    }

    pub(super) fn cycle_repeat_on_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let applied = {
            let tab = self.active_tab_mut();
            let Some(m) = tab
                .document
                .parts
                .get(tab.selection.part_idx)
                .and_then(|p| p.measures.get(tab.selection.measure_idx))
            else {
                return;
            };
            let m_id = m.id;
            let mut next = m.repeat;
            match (next.start, next.end) {
                (false, false) => next.start = true,
                (true, false) => {
                    next.start = false;
                    next.end = true;
                }
                (false, true) => {
                    next.start = true;
                    next.end = true;
                }
                (true, true) => {
                    next.start = false;
                    next.end = false;
                }
            }
            tab.history
                .apply(
                    &mut tab.document,
                    ScoreTransaction::new(
                        "Cycle repeat",
                        EditOrigin::CanvasInteraction,
                        vec![ScoreOp::SetMeasureRepeat {
                            measure: m_id,
                            repeat: next,
                        }],
                    ),
                )
                .is_ok()
        };
        if applied {
            self.bump_doc_revision(window);
            self.sync_inline_from_ir(window, cx);
            cx.notify();
        }
    }

    pub(super) fn toggle_volta_on_selected(
        &mut self,
        volta: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let applied = {
            let tab = self.active_tab_mut();
            let Some(m) = tab
                .document
                .parts
                .get(tab.selection.part_idx)
                .and_then(|p| p.measures.get(tab.selection.measure_idx))
            else {
                return;
            };
            let m_id = m.id;
            let mut next = m.repeat;
            next.volta = if next.volta == Some(volta) {
                None
            } else {
                Some(volta)
            };
            tab.history
                .apply(
                    &mut tab.document,
                    ScoreTransaction::new(
                        format!("Toggle volta {volta}"),
                        EditOrigin::CanvasInteraction,
                        vec![ScoreOp::SetMeasureRepeat {
                            measure: m_id,
                            repeat: next,
                        }],
                    ),
                )
                .is_ok()
        };
        if applied {
            self.bump_doc_revision(window);
            self.sync_inline_from_ir(window, cx);
            cx.notify();
        }
    }

    pub(super) fn cycle_part_clef(
        &mut self,
        part_idx: usize,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let applied = {
            let tab = self.active_tab_mut();
            let Some(part) = tab.document.parts.get(part_idx) else {
                return;
            };
            let next_clef = if forward {
                part.initial_clef.next()
            } else {
                part.initial_clef.prev()
            };
            tab.history
                .apply(
                    &mut tab.document,
                    ScoreTransaction::new(
                        "Cycle clef",
                        EditOrigin::CanvasInteraction,
                        vec![ScoreOp::SetPartClef {
                            part_idx,
                            clef: next_clef,
                        }],
                    ),
                )
                .is_ok()
        };
        if applied {
            self.bump_doc_revision(window);
            self.sync_inline_from_ir(window, cx);
            cx.notify();
        }
    }

    pub(super) fn add_staff_part(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let applied = {
            let tab = self.active_tab_mut();
            let next_num = tab.document.parts.len() + 1;
            let clef = if next_num == 2 {
                Clef::Bass
            } else {
                Clef::Treble
            };
            let name = if next_num == 2 {
                "Left Hand".to_owned()
            } else {
                format!("Staff {next_num}")
            };
            tab.history
                .apply(
                    &mut tab.document,
                    ScoreTransaction::new(
                        "Add staff",
                        EditOrigin::CanvasInteraction,
                        vec![ScoreOp::AddPart {
                            id: format!("p{next_num}"),
                            name,
                            clef,
                        }],
                    ),
                )
                .is_ok()
        };
        if applied {
            self.bump_doc_revision(window);
            cx.notify();
        }
    }

    pub(super) fn remove_last_part(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_tab().document.parts.len() <= 1 {
            return;
        }
        let applied = {
            let tab = self.active_tab_mut();
            let last_idx = tab.document.parts.len() - 1;
            if tab
                .history
                .apply(
                    &mut tab.document,
                    ScoreTransaction::new(
                        "Remove staff",
                        EditOrigin::CanvasInteraction,
                        vec![ScoreOp::RemovePart { part_idx: last_idx }],
                    ),
                )
                .is_ok()
            {
                if tab.selection.part_idx >= tab.document.parts.len() {
                    tab.selection.part_idx = tab.document.parts.len() - 1;
                }
                true
            } else {
                false
            }
        };
        if applied {
            self.bump_doc_revision(window);
            self.refresh_inline_ribbon(window, cx, self.ribbon_open);
            cx.notify();
        }
    }

    pub(super) fn copy_selected_measures(
        &mut self,
        cut: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let copied = {
            let tab = self.active_tab();
            let p_idx = tab.selection.part_idx;
            let v_idx = tab.selection.voice_idx;
            let range = tab.selected_measure_range();
            let mut out = Vec::new();
            for m_idx in range {
                if let Some(m) = tab
                    .document
                    .parts
                    .get(p_idx)
                    .and_then(|p| p.measures.get(m_idx))
                {
                    let events: Vec<TimedEvent> = m
                        .voices
                        .get(v_idx)
                        .map(|v| {
                            v.events
                                .iter()
                                .filter_map(|id| tab.document.events.get(*id).cloned())
                                .collect()
                        })
                        .unwrap_or_default();
                    out.push(ClipboardMeasure {
                        events,
                        chords: m.chords.clone(),
                        lyrics: m.lyrics.clone(),
                        repeat: m.repeat,
                    });
                }
            }
            out
        };
        if copied.is_empty() {
            return;
        }
        self.clipboard_measures = copied;
        if cut {
            let range = self.active_tab().selected_measure_range();
            let tab = self.active_tab_mut();
            let p_idx = tab.selection.part_idx;
            let v_idx = tab.selection.voice_idx;
            let mut ops = Vec::new();
            for m_idx in range {
                if let Some(m) = tab
                    .document
                    .parts
                    .get(p_idx)
                    .and_then(|p| p.measures.get(m_idx))
                {
                    let time = tab.document.effective_time(p_idx, m_idx);
                    ops.push(ScoreOp::PatchMeasureVoice {
                        measure: m.id,
                        voice_idx: v_idx,
                        specs: vec![VoiceEventSpec::simple(
                            None,
                            time.measure_duration(),
                            0,
                            EventKind::Rest,
                        )],
                    });
                    ops.push(ScoreOp::SetChordSymbols {
                        measure: m.id,
                        chords: Vec::new(),
                    });
                    ops.push(ScoreOp::SetLyrics {
                        measure: m.id,
                        lyrics: Vec::new(),
                    });
                }
            }
            if !ops.is_empty()
                && tab
                    .history
                    .apply(
                        &mut tab.document,
                        ScoreTransaction::new("Cut measures", EditOrigin::CanvasInteraction, ops),
                    )
                    .is_ok()
            {
                self.bump_doc_revision(window);
                self.sync_inline_from_ir(window, cx);
            }
        }
        cx.notify();
    }

    pub(super) fn paste_measures(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.clipboard_measures.is_empty() {
            return;
        }
        let clip = self.clipboard_measures.clone();
        let tab = self.active_tab_mut();
        let p_idx = tab.selection.part_idx;
        let v_idx = tab.selection.voice_idx;
        let start_m = tab.selection.measure_idx;
        let mut ops = Vec::new();
        let needed = start_m + clip.len();
        while tab.document.measure_count() < needed {
            let _ = tab.history.apply(
                &mut tab.document,
                ScoreTransaction::new(
                    "Append measure for paste",
                    EditOrigin::CanvasInteraction,
                    vec![ScoreOp::AppendEmptyMeasure],
                ),
            );
        }
        for (i, cm) in clip.into_iter().enumerate() {
            let m_idx = start_m + i;
            if let Some(m_id) = tab
                .document
                .parts
                .get(p_idx)
                .and_then(|p| p.measures.get(m_idx))
                .map(|m| m.id)
            {
                let specs = cm
                    .events
                    .into_iter()
                    .map(|e| VoiceEventSpec {
                        preserve_id: None,
                        duration: e.duration,
                        dots: e.dots,
                        kind: e.kind,
                        tie_to_next: Some(e.tie_to_next),
                        slur: Some(e.slur),
                        articulations: Some(e.articulations),
                        ornaments: Some(e.ornaments),
                        grace_notes: Some(e.grace_notes),
                        dynamic: Some(e.dynamic),
                    })
                    .collect();
                ops.push(ScoreOp::PatchMeasureVoice {
                    measure: m_id,
                    voice_idx: v_idx,
                    specs,
                });
                ops.push(ScoreOp::SetChordSymbols {
                    measure: m_id,
                    chords: cm.chords,
                });
                ops.push(ScoreOp::SetLyrics {
                    measure: m_id,
                    lyrics: cm.lyrics,
                });
                ops.push(ScoreOp::SetMeasureRepeat {
                    measure: m_id,
                    repeat: cm.repeat,
                });
            }
        }
        if !ops.is_empty()
            && tab
                .history
                .apply(
                    &mut tab.document,
                    ScoreTransaction::new("Paste measures", EditOrigin::CanvasInteraction, ops),
                )
                .is_ok()
        {
            self.bump_doc_revision(window);
            self.sync_inline_from_ir(window, cx);
            cx.notify();
        }
    }

    pub(super) fn step_to_prev_measure(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let moved = {
            let tab = self.active_tab_mut();
            if tab.selection.measure_idx > 0 {
                tab.selection.measure_idx -= 1;
                tab.selection.event_idx = Some(0);
                true
            } else {
                false
            }
        };
        if moved {
            let should_focus = self.ribbon_open
                && !self.source_view_mode
                && self.authoring_mode != AuthoringMode::VimStep;
            self.refresh_inline_ribbon(window, cx, should_focus);
            cx.notify();
        }
    }

    pub(super) fn step_selected_note(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let changed = {
            let tab = self.active_tab_mut();
            let Some(part) = tab.document.parts.get(tab.selection.part_idx) else {
                return;
            };
            let m_idx = tab
                .selection
                .measure_idx
                .min(part.measures.len().saturating_sub(1));
            let Some(measure) = part.measures.get(m_idx) else {
                return;
            };
            let ev_len = measure
                .voices
                .get(tab.selection.voice_idx)
                .map(|v| v.events.len())
                .unwrap_or(0);
            let cur = tab.selection.event_idx.unwrap_or(0) as isize;
            let next = cur + delta;
            if next >= 0 && (next as usize) < ev_len {
                tab.selection.event_idx = Some(next as usize);
                true
            } else if delta > 0 && m_idx + 1 < part.measures.len() {
                tab.selection.measure_idx = m_idx + 1;
                tab.selection.event_idx = Some(0);
                true
            } else if delta < 0 && m_idx > 0 {
                let prev_len = part.measures[m_idx - 1]
                    .voices
                    .get(tab.selection.voice_idx)
                    .map(|v| v.events.len())
                    .unwrap_or(1);
                tab.selection.measure_idx = m_idx - 1;
                tab.selection.event_idx = Some(prev_len.saturating_sub(1));
                true
            } else {
                false
            }
        };
        if changed {
            if let Some(ev_id) = self.active_selected_event_id() {
                if let Some(pitch) = self
                    .active_tab()
                    .document
                    .events
                    .get(ev_id)
                    .and_then(|e| e.kind.primary_pitch())
                {
                    self.preview_active_note(pitch.to_midi());
                }
            }
            self.refresh_inline_ribbon(window, cx, false);
            cx.notify();
        }
    }

    pub(super) fn dismiss_top_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.about_manual_open {
            self.about_manual_open = false;
            window.focus(&self.canvas_focus, cx);
        } else if self.palette_open {
            self.palette_open = false;
            window.focus(&self.canvas_focus, cx);
        } else if self.header_edit.is_some() {
            self.header_edit = None;
            window.focus(&self.canvas_focus, cx);
        } else if self.page_view_mode {
            self.page_view_mode = false;
            self.refresh_app_menus(cx);
            if self.ribbon_open && self.authoring_mode != AuthoringMode::VimStep {
                self.refresh_inline_ribbon(window, cx, true);
            } else {
                window.focus(&self.canvas_focus, cx);
            }
        } else if self.source_view_mode {
            self.source_view_mode = false;
            self.refresh_app_menus(cx);
            if self.ribbon_open && self.authoring_mode != AuthoringMode::VimStep {
                self.refresh_inline_ribbon(window, cx, true);
            } else {
                window.focus(&self.canvas_focus, cx);
            }
        } else if self.lyrics_mode {
            self.lyrics_mode = false;
            self.refresh_app_menus(cx);
            if self.authoring_mode != AuthoringMode::VimStep {
                self.reopen_inline_session(window, cx, true);
            } else {
                self.ribbon_open = false;
                window.focus(&self.canvas_focus, cx);
            }
        } else if self.ribbon_open {
            self.ribbon_open = false;
            window.focus(&self.canvas_focus, cx);
        } else if self.active_tab().range_anchor.is_some() {
            self.active_tab_mut().range_anchor = None;
        } else if self.focus_mode {
            self.focus_mode = false;
            self.refresh_app_menus(cx);
        }
        cx.notify();
    }

    pub(crate) fn append_measure(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let applied = {
            let tab = self.active_tab_mut();
            tab.history
                .apply(
                    &mut tab.document,
                    ScoreTransaction::new(
                        "Append measure",
                        EditOrigin::CanvasInteraction,
                        vec![ScoreOp::AppendEmptyMeasure],
                    ),
                )
                .is_ok()
        };
        if applied {
            self.bump_doc_revision(window);
            cx.notify();
        }
    }

    pub(crate) fn delete_last_measure(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_tab().document.measure_count() <= 1 {
            return;
        }
        let applied = {
            let tab = self.active_tab_mut();
            if tab
                .history
                .apply(
                    &mut tab.document,
                    ScoreTransaction::new(
                        "Delete last measure",
                        EditOrigin::CanvasInteraction,
                        vec![ScoreOp::DeleteLastMeasure],
                    ),
                )
                .is_ok()
            {
                let max_idx = tab.document.measure_count().saturating_sub(1);
                if tab.selection.measure_idx > max_idx {
                    tab.selection.measure_idx = max_idx;
                    tab.selection.event_idx = Some(0);
                }
                true
            } else {
                false
            }
        };
        if applied {
            self.bump_doc_revision(window);
            if self.authoring_mode != AuthoringMode::VimStep {
                self.refresh_inline_ribbon(window, cx, self.ribbon_open && !self.source_view_mode);
            }
            cx.notify();
        }
    }

    pub(super) fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let undone = {
            let tab = self.active_tab_mut();
            tab.history.undo(&mut tab.document).is_some()
        };
        if undone {
            self.clamp_active_selection();
            self.bump_doc_revision(window);
            self.sync_active_ribbon_from_ir(window, cx);
            cx.notify();
        }
    }

    pub(super) fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let redone = {
            let tab = self.active_tab_mut();
            tab.history.redo(&mut tab.document).is_some()
        };
        if redone {
            self.clamp_active_selection();
            self.bump_doc_revision(window);
            self.sync_active_ribbon_from_ir(window, cx);
            cx.notify();
        }
    }

    pub(super) fn active_selected_event_id(&self) -> Option<tacet_ir::EventId> {
        let tab = self.active_tab();
        let m = tab
            .document
            .parts
            .get(tab.selection.part_idx)?
            .measures
            .get(tab.selection.measure_idx)?;
        let voice = m.voices.get(tab.selection.voice_idx)?;
        voice.events.get(tab.selection.event_idx?).copied()
    }

    pub(super) fn toggle_dot_on(
        &mut self,
        part_idx: usize,
        measure_idx: usize,
        event_id: tacet_ir::EventId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let applied_midi = {
            let tab = self.active_tab_mut();
            let Some(measure_id) = tab
                .document
                .parts
                .get(part_idx)
                .and_then(|p| p.measures.get(measure_idx))
                .map(|m| m.id)
            else {
                return;
            };
            let tx = ScoreTransaction::new(
                "Toggle dot",
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::ToggleDot {
                    measure: measure_id,
                    event: event_id,
                }],
            );
            if tab.history.apply(&mut tab.document, tx).is_ok() {
                Some(
                    tab.document
                        .events
                        .get(event_id)
                        .and_then(|e| e.kind.primary_pitch())
                        .map(|p| p.to_midi()),
                )
            } else {
                None
            }
        };
        if let Some(midi_opt) = applied_midi {
            self.bump_doc_revision(window);
            if let Some(m) = midi_opt {
                self.preview_active_note(m);
            }
            self.sync_inline_from_ir(window, cx);
            cx.notify();
        }
    }

    pub(super) fn toggle_tie_on(
        &mut self,
        part_idx: usize,
        measure_idx: usize,
        event_id: tacet_ir::EventId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let applied_midi = {
            let tab = self.active_tab_mut();
            let Some(measure_id) = tab
                .document
                .parts
                .get(part_idx)
                .and_then(|p| p.measures.get(measure_idx))
                .map(|m| m.id)
            else {
                return;
            };
            let tx = ScoreTransaction::new(
                "Toggle tie",
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::ToggleTie {
                    measure: measure_id,
                    event: event_id,
                }],
            );
            if tab.history.apply(&mut tab.document, tx).is_ok() {
                Some(
                    tab.document
                        .events
                        .get(event_id)
                        .and_then(|e| e.kind.primary_pitch())
                        .map(|p| p.to_midi()),
                )
            } else {
                None
            }
        };
        if let Some(midi_opt) = applied_midi {
            self.bump_doc_revision(window);
            if let Some(m) = midi_opt {
                self.preview_active_note(m);
            }
            self.sync_inline_from_ir(window, cx);
            cx.notify();
        }
    }

    pub(super) fn cycle_duration_on(
        &mut self,
        part_idx: usize,
        measure_idx: usize,
        event_id: tacet_ir::EventId,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let applied_midi = {
            let tab = self.active_tab_mut();
            let Some(measure_id) = tab
                .document
                .parts
                .get(part_idx)
                .and_then(|p| p.measures.get(measure_idx))
                .map(|m| m.id)
            else {
                return;
            };
            let Some(ev) = tab.document.events.get(event_id) else {
                return;
            };
            let (cur_denom, cur_dots) = decompose_duration(ev.duration).unwrap_or((4, ev.dots));
            let pos = DURATION_CYCLE_DENOMS
                .iter()
                .position(|&d| d == cur_denom)
                .unwrap_or(0);
            let next_denom = DURATION_CYCLE_DENOMS[(pos + 1) % DURATION_CYCLE_DENOMS.len()];
            let new_duration = duration_from_denom_and_dots(next_denom, cur_dots);
            let tx = ScoreTransaction::new(
                format!("Duration 1/{next_denom}"),
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::MutateDuration {
                    measure: measure_id,
                    event: event_id,
                    new_duration,
                    dots: cur_dots,
                }],
            );
            if tab.history.apply(&mut tab.document, tx).is_ok() {
                Some(
                    tab.document
                        .events
                        .get(event_id)
                        .and_then(|e| e.kind.primary_pitch())
                        .map(|p| p.to_midi()),
                )
            } else {
                None
            }
        };
        if let Some(midi_opt) = applied_midi {
            self.bump_doc_revision(window);
            if let Some(m) = midi_opt {
                self.preview_active_note(m);
            }
            self.sync_inline_from_ir(window, cx);
            cx.notify();
        }
    }

    pub(super) fn transpose_selection(
        &mut self,
        steps: i32,
        octaves: i8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let has_range = self.active_tab().range_anchor.is_some();
        let transposed = if has_range {
            let tab = self.active_tab_mut();
            let part_idx = tab.selection.part_idx;
            let voice_idx = tab.selection.voice_idx;
            let range = tab.selected_measure_range();
            let mut ops = Vec::new();
            let mut preview_pitch = None;
            for m_idx in range {
                let Some(measure) = tab
                    .document
                    .parts
                    .get(part_idx)
                    .and_then(|p| p.measures.get(m_idx))
                else {
                    continue;
                };
                let Some(voice) = measure.voices.get(voice_idx) else {
                    continue;
                };
                let measure_id = measure.id;
                let key = tab.document.effective_key(part_idx, m_idx);
                for &ev_id in &voice.events {
                    let Some(ev) = tab.document.events.get(ev_id) else {
                        continue;
                    };
                    match &ev.kind {
                        tacet_ir::EventKind::Note(note) => {
                            let new_pitch = if octaves != 0 {
                                note.pitch.transpose_octaves(octaves)
                            } else {
                                note.pitch.transpose_diatonic(steps, key)
                            };
                            if preview_pitch.is_none() {
                                preview_pitch = Some(new_pitch);
                            }
                            ops.push(ScoreOp::MutatePitch {
                                measure: measure_id,
                                event: ev_id,
                                note_idx: 0,
                                new_pitch,
                            });
                        }
                        tacet_ir::EventKind::Chord(notes) => {
                            for (note_idx, note) in notes.iter().enumerate() {
                                let new_pitch = if octaves != 0 {
                                    note.pitch.transpose_octaves(octaves)
                                } else {
                                    note.pitch.transpose_diatonic(steps, key)
                                };
                                if preview_pitch.is_none() {
                                    preview_pitch = Some(new_pitch);
                                }
                                ops.push(ScoreOp::MutatePitch {
                                    measure: measure_id,
                                    event: ev_id,
                                    note_idx,
                                    new_pitch,
                                });
                            }
                        }
                        tacet_ir::EventKind::Rest => {}
                    }
                }
            }
            if ops.is_empty() {
                None
            } else {
                let tx =
                    ScoreTransaction::new("Transpose range", EditOrigin::CanvasInteraction, ops);
                if tab.history.apply(&mut tab.document, tx).is_ok() {
                    preview_pitch
                } else {
                    None
                }
            }
        } else {
            let Some(ev_id) = self.active_selected_event_id() else {
                return;
            };
            let tab = self.active_tab_mut();
            let Some(measure) = tab
                .document
                .parts
                .get(tab.selection.part_idx)
                .and_then(|p| p.measures.get(tab.selection.measure_idx))
            else {
                return;
            };
            let measure_id = measure.id;
            let key = tab
                .document
                .effective_key(tab.selection.part_idx, tab.selection.measure_idx);
            let Some(ev) = tab.document.events.get(ev_id) else {
                return;
            };
            let mut ops = Vec::new();
            let mut preview_pitch = None;
            match &ev.kind {
                tacet_ir::EventKind::Note(note) => {
                    let new_pitch = if octaves != 0 {
                        note.pitch.transpose_octaves(octaves)
                    } else {
                        note.pitch.transpose_diatonic(steps, key)
                    };
                    preview_pitch = Some(new_pitch);
                    ops.push(ScoreOp::MutatePitch {
                        measure: measure_id,
                        event: ev_id,
                        note_idx: 0,
                        new_pitch,
                    });
                }
                tacet_ir::EventKind::Chord(notes) => {
                    for (note_idx, note) in notes.iter().enumerate() {
                        let new_pitch = if octaves != 0 {
                            note.pitch.transpose_octaves(octaves)
                        } else {
                            note.pitch.transpose_diatonic(steps, key)
                        };
                        if preview_pitch.is_none() {
                            preview_pitch = Some(new_pitch);
                        }
                        ops.push(ScoreOp::MutatePitch {
                            measure: measure_id,
                            event: ev_id,
                            note_idx,
                            new_pitch,
                        });
                    }
                }
                tacet_ir::EventKind::Rest => return,
            }
            let desc = preview_pitch
                .map(|p| format!("Transpose -> {p}"))
                .unwrap_or_else(|| "Transpose".to_owned());
            let tx = ScoreTransaction::new(desc, EditOrigin::CanvasInteraction, ops);
            if tab.history.apply(&mut tab.document, tx).is_ok() {
                preview_pitch
            } else {
                None
            }
        };
        if let Some(new_pitch) = transposed {
            self.bump_doc_revision(window);
            self.preview_active_note(new_pitch.to_midi());
            self.sync_inline_from_ir(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn toggle_playback(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.audio.playback_snapshot().is_playing {
            self.audio.stop();
        } else {
            let tab = self.active_tab();
            self.audio
                .play_score(&tab.document, tab.selection.measure_idx);
            // Trigger immediate repaint; `TacetStudio::render` schedules subsequent
            // animation frames legally during DrawPhase::Prepaint while playing.
            window.refresh();
        }
        cx.notify();
    }

    pub(super) fn play_from_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tab = self.active_tab();
        self.audio.play_score(&tab.document, 0);
        window.refresh();
        cx.notify();
    }

    pub(super) fn poll_hardware_midi(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.midi.poll_hotplug() {
            self.refresh_app_menus(cx);
        }
        // Periodic crash-recovery autosave every 20s for dirty tabs.
        if self.persist_prefs && self.last_autosave.elapsed() >= std::time::Duration::from_secs(20)
        {
            self.last_autosave = std::time::Instant::now();
            for tab in &self.tabs {
                if tab.is_dirty() {
                    let _ = self.autosave.save_snapshot(tab.id, &tab.document);
                } else {
                    self.autosave.remove_snapshot(tab.id);
                }
            }
        }
        let incoming = self.midi.poll_note_ons();
        if incoming.is_empty() {
            return;
        }
        if self.recorder.is_recording() {
            let beat = (self.audio.playback_snapshot().current_quarter_beat - self.rec_start_beat)
                .max(0.0);
            for (midi_pitch, _vel) in incoming {
                self.preview_active_note(midi_pitch);
                self.recorder.record_note_on(beat, midi_pitch);
                self.recorder.record_note_off(beat + 0.5, midi_pitch);
            }
            cx.notify();
            return;
        }
        let mut mutated = false;
        let idx = self.active_tab_idx.min(self.tabs.len().saturating_sub(1));
        for (midi_pitch, velocity) in incoming {
            self.preview_active_note(midi_pitch);
            let tab = &mut self.tabs[idx];
            let outcome = self.vim_controller.handle_midi_note_on(
                midi_pitch,
                velocity,
                &mut tab.selection,
                &tab.document,
            );
            if let Some(tx) = outcome.transaction {
                if tab.history.apply(&mut tab.document, tx).is_ok() {
                    mutated = true;
                }
            }
        }
        if mutated {
            self.bump_doc_revision(window);
            self.sync_inline_from_ir(window, cx);
        }
        cx.notify();
    }
}
