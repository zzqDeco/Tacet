use gpui::{Context, Window};
use tacet_authoring_api::{
    build_measure_patch_transaction_with_time, build_overflow_split_transaction,
    split_unquoted_barlines, DialectContext, ModalInputController,
};
use tacet_ir::{
    decompose_duration, duration_from_denom_and_dots, ArticulationSet, Clef, DynamicMark,
    EditOrigin, EventKind, KeySignature, LyricToken, ScoreMetadata, ScoreOp, ScoreTransaction,
    TimeSignature, TimedEvent, VoiceEventSpec,
};

use crate::inline_input::InlineInputEvent;

use super::actions::*;
use super::TacetStudio;

fn step_drum_kit_pitch(pitch: tacet_ir::Pitch, delta: i32) -> tacet_ir::Pitch {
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
    let next_idx =
        (cur_idx as isize + delta as isize).clamp(0, (DRUM_RING.len() - 1) as isize) as usize;
    tacet_ir::Pitch::from_midi_with_key(DRUM_RING[next_idx], KeySignature::new(0))
}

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
        let applied = self.active_tab_mut().apply_transaction(tx);
        if applied {
            self.sync_after_mutation(window);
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
            InlineInputEvent::RequestCommit | InlineInputEvent::RequestShiftCommit => {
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
            InlineInputEvent::TextEdited { .. }
            | InlineInputEvent::CursorMoved { .. }
            | InlineInputEvent::RequestUp
            | InlineInputEvent::RequestDown
            | InlineInputEvent::RequestStepPrevMeasureTail
            | InlineInputEvent::RequestStepNextMeasureHead
            | InlineInputEvent::RequestTogglePlayback => {}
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
                    let segments = split_unquoted_barlines(&text);
                    if segments.len() > 1 {
                        self.apply_multi_measure_lyrics_paste(&segments, window, cx);
                    } else {
                        self.apply_lyrics_edit(&text, window, cx);
                    }
                }
                InlineInputEvent::RequestNextMeasure
                | InlineInputEvent::RequestCommit
                | InlineInputEvent::RequestShiftCommit => {
                    self.advance_to_next_measure(false, window, cx);
                }
                InlineInputEvent::RequestPrevMeasure => {
                    self.step_to_prev_measure(window, cx);
                }
                InlineInputEvent::RequestStepPrevMeasureTail => {
                    self.step_to_prev_measure_tail(window, cx);
                }
                InlineInputEvent::RequestStepNextMeasureHead => {
                    self.step_to_next_measure_head(window, cx);
                }
                InlineInputEvent::RequestTogglePlayback => {
                    self.toggle_playback(window, cx);
                }
                InlineInputEvent::RequestDismiss => {
                    self.lyrics_mode = false;
                    self.refresh_app_menus(cx);
                    self.reopen_inline_session(window, cx, true);
                    cx.notify();
                }
                InlineInputEvent::CursorMoved { .. }
                | InlineInputEvent::RequestUp
                | InlineInputEvent::RequestDown => {}
            }
            return;
        }
        match event {
            InlineInputEvent::TextEdited { text, cursor_byte } => {
                let segments = split_unquoted_barlines(&text);
                if segments.len() > 1 {
                    self.apply_multi_measure_dialect_paste(&segments, window, cx);
                    return;
                }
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
                            let coalesce_key = Some(
                                ((sess.part_idx as u64) << 32)
                                    | ((sess.measure_idx as u64) << 8)
                                    | (sess.voice_idx as u64),
                            );
                            if tab.apply_transaction_coalesced(tx, coalesce_key) {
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
                        self.sync_after_mutation(window);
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
            InlineInputEvent::RequestNextMeasure
            | InlineInputEvent::RequestCommit
            | InlineInputEvent::RequestShiftCommit => {
                self.advance_to_next_measure(true, window, cx);
            }
            InlineInputEvent::RequestPrevMeasure => {
                self.step_to_prev_measure(window, cx);
            }
            InlineInputEvent::RequestStepPrevMeasureTail => {
                self.step_to_prev_measure_tail(window, cx);
            }
            InlineInputEvent::RequestStepNextMeasureHead => {
                self.step_to_next_measure_head(window, cx);
            }
            InlineInputEvent::RequestTogglePlayback => {
                self.toggle_playback(window, cx);
            }
            InlineInputEvent::RequestDismiss => {
                self.dismiss_top_overlay(window, cx);
            }
            InlineInputEvent::RequestUp | InlineInputEvent::RequestDown => {}
        }
    }

    fn apply_multi_measure_dialect_paste(
        &mut self,
        segments: &[&str],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(dialect) = self.active_text_dialect() else {
            return;
        };
        let comp = self.downstream_compensation;
        let trailing_barline = segments
            .last()
            .map(|s| s.trim().is_empty())
            .unwrap_or(false);
        let active_segments: Vec<&str> = if trailing_barline {
            segments[..segments.len().saturating_sub(1)].to_vec()
        } else {
            segments.to_vec()
        };
        if active_segments.is_empty() {
            self.advance_to_next_measure(true, window, cx);
            return;
        }

        let coalesce_key = self.next_paste_coalesce_key();
        let mut mutated = false;
        let mut last_preview_midi = None;
        let final_m_idx = {
            let tab = self.active_tab_mut();
            tab.break_history_coalescing();
            let part_idx = tab.selection.part_idx;
            let voice_idx = tab.selection.voice_idx;
            let start_m = tab.selection.measure_idx;
            let needed = start_m + active_segments.len() + usize::from(trailing_barline);
            while tab.document.measure_count() < needed {
                if tab.apply_transaction_coalesced(
                    ScoreTransaction::new(
                        "Paste multi-measure dialect text",
                        EditOrigin::DialectBuffer,
                        vec![ScoreOp::AppendEmptyMeasure],
                    ),
                    Some(coalesce_key),
                ) {
                    mutated = true;
                } else {
                    break;
                }
            }
            for (i, seg) in active_segments.iter().enumerate() {
                let m_idx = start_m + i;
                let ctx =
                    DialectContext::from_document(&tab.document, part_idx, m_idx, voice_idx, comp);
                let parsed = dialect.parse_measure(&ctx, seg.trim());
                if let Some(midi) = parsed
                    .events
                    .iter()
                    .rev()
                    .find_map(|e| e.kind.primary_pitch().map(|p| p.to_midi()))
                {
                    last_preview_midi = Some(midi);
                }
                let tx_opt = tab
                    .document
                    .parts
                    .get(part_idx)
                    .and_then(|p| p.measures.get(m_idx))
                    .map(|m| {
                        build_measure_patch_transaction_with_time(
                            dialect.capabilities(),
                            m,
                            voice_idx,
                            &parsed,
                            ctx.active_time,
                        )
                    });
                if let Some(tx) = tx_opt {
                    if tab.apply_transaction_coalesced(tx, Some(coalesce_key)) {
                        mutated = true;
                    }
                }
            }
            tab.break_history_coalescing();
            let target = if trailing_barline {
                start_m + active_segments.len()
            } else {
                start_m + active_segments.len().saturating_sub(1)
            };
            let clamped = target.min(tab.document.measure_count().saturating_sub(1));
            tab.selection.measure_idx = clamped;
            tab.selection.event_idx = Some(0);
            clamped
        };
        let _ = final_m_idx;
        if mutated {
            self.sync_after_mutation(window);
        }
        if let Some(midi) = last_preview_midi {
            self.preview_active_note(midi);
        }
        self.pending_scroll_to_selection = true;
        self.reopen_inline_session_with_cursor(window, cx, true, Some(usize::MAX));
        cx.notify();
    }

    fn apply_multi_measure_lyrics_paste(
        &mut self,
        segments: &[&str],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let trailing_barline = segments
            .last()
            .map(|s| s.trim().is_empty())
            .unwrap_or(false);
        let active_segments: Vec<&str> = if trailing_barline {
            segments[..segments.len().saturating_sub(1)].to_vec()
        } else {
            segments.to_vec()
        };
        if active_segments.is_empty() {
            self.advance_to_next_measure(false, window, cx);
            return;
        }
        let active_v = self.active_lyric_verse.max(1);
        let coalesce_key = self.next_paste_coalesce_key();
        let mut mutated = false;
        {
            let tab = self.active_tab_mut();
            tab.break_history_coalescing();
            let part_idx = tab.selection.part_idx;
            let start_m = tab.selection.measure_idx;
            for (i, seg) in active_segments.iter().enumerate() {
                let m_idx = start_m + i;
                let Some(measure) = tab
                    .document
                    .parts
                    .get(part_idx)
                    .and_then(|p| p.measures.get(m_idx))
                else {
                    break;
                };
                let measure_id = measure.id;
                let tokens: Vec<String> = if seg.contains(char::is_whitespace) {
                    seg.split_whitespace().map(str::to_owned).collect()
                } else if seg.chars().any(|c| (c as u32) >= 0x2E80) {
                    seg.chars().map(|c| c.to_string()).collect()
                } else if seg.trim().is_empty() {
                    Vec::new()
                } else {
                    vec![seg.trim().to_owned()]
                };
                let pitched_indices: Vec<usize> = measure
                    .voices
                    .first()
                    .map(|v| {
                        v.events
                            .iter()
                            .enumerate()
                            .filter_map(|(ei, id)| {
                                tab.document
                                    .events
                                    .get(*id)
                                    .and_then(|e| e.kind.primary_pitch().map(|_| ei))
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
                if tab.apply_transaction_coalesced(
                    ScoreTransaction::new(
                        format!("Paste lyrics (V{active_v})"),
                        EditOrigin::DialectBuffer,
                        vec![ScoreOp::SetVerseLyrics {
                            measure: measure_id,
                            verse: active_v,
                            lyrics,
                        }],
                    ),
                    Some(coalesce_key),
                ) {
                    mutated = true;
                }
            }
            tab.break_history_coalescing();
            let target = if trailing_barline {
                start_m + active_segments.len()
            } else {
                start_m + active_segments.len().saturating_sub(1)
            };
            tab.selection.measure_idx = target.min(tab.document.measure_count().saturating_sub(1));
            tab.selection.event_idx = Some(0);
        }
        if mutated {
            self.sync_after_mutation(window);
        }
        self.pending_scroll_to_selection = true;
        self.open_lyrics_for_current_measure(window, cx, true);
        cx.notify();
    }

    pub(super) fn step_to_prev_measure_tail(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut overflow_mutated = false;
        if !self.lyrics_mode && self.authoring_mode != AuthoringMode::VimStep {
            overflow_mutated = self.auto_split_overflowing_measure();
        }
        let moved = {
            let tab = self.active_tab_mut();
            if tab.selection.measure_idx > 0 {
                tab.selection.measure_idx -= 1;
                let ev_len = tab
                    .document
                    .parts
                    .get(tab.selection.part_idx)
                    .and_then(|p| p.measures.get(tab.selection.measure_idx))
                    .and_then(|m| m.voices.get(tab.selection.voice_idx))
                    .map(|v| v.events.len())
                    .unwrap_or(1);
                tab.selection.event_idx = Some(ev_len.saturating_sub(1));
                true
            } else {
                false
            }
        };
        if overflow_mutated {
            self.sync_after_mutation(window);
        }
        if moved {
            self.pending_scroll_to_selection = true;
            if self.lyrics_mode {
                self.open_lyrics_for_current_measure(window, cx, true);
            } else {
                self.reopen_inline_session_with_cursor(window, cx, true, Some(usize::MAX));
            }
            cx.notify();
        }
    }

    pub(super) fn step_to_next_measure_head(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let mut overflow_mutated = false;
        if !self.lyrics_mode && self.authoring_mode != AuthoringMode::VimStep {
            overflow_mutated = self.auto_split_overflowing_measure();
        }
        let moved = {
            let tab = self.active_tab_mut();
            let max_m = tab.document.measure_count().saturating_sub(1);
            if tab.selection.measure_idx < max_m {
                tab.selection.measure_idx += 1;
                tab.selection.event_idx = Some(0);
                true
            } else {
                false
            }
        };
        if overflow_mutated {
            self.sync_after_mutation(window);
        }
        if moved {
            self.pending_scroll_to_selection = true;
            if self.lyrics_mode {
                self.open_lyrics_for_current_measure(window, cx, true);
            } else {
                self.reopen_inline_session_with_cursor(window, cx, true, Some(0));
            }
            cx.notify();
        }
    }

    pub(super) fn step_selected_part(
        &mut self,
        delta: isize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let inline_was_focused = self.inline_input.read(cx).focus_handle.is_focused(window);
        let moved = {
            let tab = self.active_tab_mut();
            let part_count = tab.document.parts.len();
            if part_count <= 1 {
                false
            } else {
                let next = (tab.selection.part_idx as isize + delta)
                    .clamp(0, (part_count - 1) as isize) as usize;
                if next != tab.selection.part_idx {
                    tab.selection.part_idx = next;
                    tab.selection.event_idx = Some(0);
                    true
                } else {
                    false
                }
            }
        };
        if moved {
            self.pending_scroll_to_selection = true;
            let should_focus = inline_was_focused
                || (self.source_view_mode && self.source_editing_active)
                || (self.ribbon_open
                    && !self.source_view_mode
                    && self.authoring_mode != AuthoringMode::VimStep
                    && !self.canvas_focus.is_focused(window));
            self.refresh_inline_ribbon(window, cx, should_focus);
            cx.notify();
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
                && tab.apply_transaction(ScoreTransaction::new(
                    "Append measure",
                    EditOrigin::DialectBuffer,
                    vec![ScoreOp::AppendEmptyMeasure],
                ))
            {
                appended = true;
                tab.selection.measure_idx = tab.document.measure_count().saturating_sub(1);
                tab.selection.event_idx = Some(0);
            }
        }
        if appended || overflow_mutated {
            self.sync_after_mutation(window);
        }
        self.pending_scroll_to_selection = true;
        let should_focus = (self.source_view_mode && self.source_editing_active)
            || (self.ribbon_open
                && !self.source_view_mode
                && self.authoring_mode != AuthoringMode::VimStep);
        if self.lyrics_mode {
            self.open_lyrics_for_current_measure(window, cx, should_focus);
        } else {
            self.reopen_inline_session(window, cx, should_focus);
        }
        cx.notify();
    }

    /// Splits any duration overflowing the active measure's time signature across the barline,
    /// tying the carried-over remainder into the start of the next measure atomically.
    fn auto_split_overflowing_measure(&mut self) -> bool {
        let tab = self.active_tab_mut();
        let Some(tx) = build_overflow_split_transaction(
            &tab.document,
            tab.selection.part_idx,
            tab.selection.measure_idx,
            tab.selection.voice_idx,
        ) else {
            return false;
        };
        tab.apply_transaction(tx)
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
        self.active_tab_mut().break_history_coalescing();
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
            let coalesce_key = Some(
                (1u64 << 63)
                    | ((tab.selection.part_idx as u64) << 32)
                    | ((tab.selection.measure_idx as u64) << 8)
                    | (active_v as u64),
            );
            tab.apply_transaction_coalesced(
                ScoreTransaction::new(
                    format!("Edit lyrics (V{active_v})"),
                    EditOrigin::DialectBuffer,
                    vec![ScoreOp::SetVerseLyrics {
                        measure: measure_id,
                        verse: active_v,
                        lyrics,
                    }],
                ),
                coalesce_key,
            )
        };
        if applied {
            self.sync_after_mutation(window);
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
            tab.apply_transaction(ScoreTransaction::new(
                "Toggle articulation",
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::ToggleArticulation {
                    measure: m_id,
                    event: ev_id,
                    flag,
                }],
            ))
        };
        if applied {
            self.sync_after_mutation(window);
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
            Some(DynamicMark::PPP),
            Some(DynamicMark::PP),
            Some(DynamicMark::P),
            Some(DynamicMark::MP),
            Some(DynamicMark::MF),
            Some(DynamicMark::F),
            Some(DynamicMark::FF),
            Some(DynamicMark::FFF),
            Some(DynamicMark::SFZ),
            Some(DynamicMark::FP),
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
            tab.apply_transaction(ScoreTransaction::new(
                "Cycle dynamic",
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::SetDynamic {
                    measure: m_id,
                    event: ev_id,
                    dynamic: next_dyn,
                }],
            ))
        };
        if applied {
            self.sync_after_mutation(window);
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
            tab.apply_transaction(ScoreTransaction::new(
                "Cycle repeat",
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::SetMeasureRepeat {
                    measure: m_id,
                    repeat: next,
                }],
            ))
        };
        if applied {
            self.sync_after_mutation(window);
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
            tab.apply_transaction(ScoreTransaction::new(
                format!("Toggle volta {volta}"),
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::SetMeasureRepeat {
                    measure: m_id,
                    repeat: next,
                }],
            ))
        };
        if applied {
            self.sync_after_mutation(window);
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
            tab.apply_transaction(ScoreTransaction::new(
                "Cycle clef",
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::SetPartClef {
                    part_idx,
                    clef: next_clef,
                }],
            ))
        };
        if applied {
            self.sync_after_mutation(window);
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
            tab.apply_transaction(ScoreTransaction::new(
                "Add staff",
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::AddPart {
                    id: format!("p{next_num}"),
                    name,
                    clef,
                }],
            ))
        };
        if applied {
            self.sync_after_mutation(window);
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
            if tab.apply_transaction(ScoreTransaction::new(
                "Remove staff",
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::RemovePart { part_idx: last_idx }],
            )) {
                if tab.selection.part_idx >= tab.document.parts.len() {
                    tab.selection.part_idx = tab.document.parts.len() - 1;
                }
                true
            } else {
                false
            }
        };
        if applied {
            self.sync_after_mutation(window);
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
                && tab.apply_transaction(ScoreTransaction::new(
                    "Cut measures",
                    EditOrigin::CanvasInteraction,
                    ops,
                ))
            {
                self.sync_after_mutation(window);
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
        let coalesce_key = self.next_paste_coalesce_key();
        let mut mutated = false;
        {
            let tab = self.active_tab_mut();
            tab.break_history_coalescing();
            let p_idx = tab.selection.part_idx;
            let v_idx = tab.selection.voice_idx;
            let start_m = tab.selection.measure_idx;
            let mut ops = Vec::new();
            let needed = start_m + clip.len();
            while tab.document.measure_count() < needed {
                if tab.apply_transaction_coalesced(
                    ScoreTransaction::new(
                        "Append measure for paste",
                        EditOrigin::CanvasInteraction,
                        vec![ScoreOp::AppendEmptyMeasure],
                    ),
                    Some(coalesce_key),
                ) {
                    mutated = true;
                } else {
                    break;
                }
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
                && tab.apply_transaction_coalesced(
                    ScoreTransaction::new("Paste measures", EditOrigin::CanvasInteraction, ops),
                    Some(coalesce_key),
                )
            {
                mutated = true;
            }
            tab.break_history_coalescing();
        }
        if mutated {
            self.sync_after_mutation(window);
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
            self.pending_scroll_to_selection = true;
            let should_focus = (self.source_view_mode && self.source_editing_active)
                || (self.ribbon_open
                    && !self.source_view_mode
                    && self.authoring_mode != AuthoringMode::VimStep);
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
            self.pending_scroll_to_selection = true;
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
            self.sync_ribbon_highlighting_selected_event(false, window, cx);
            cx.notify();
        }
    }

    pub(super) fn dismiss_top_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tab_context_menu.is_some() {
            self.tab_context_menu = None;
            window.focus(&self.canvas_focus, cx);
        } else if self.tab_overflow_open.is_some() {
            self.tab_overflow_open = None;
            window.focus(&self.canvas_focus, cx);
        } else if self.breadcrumb_popover.is_some() {
            self.breadcrumb_popover = None;
            window.focus(&self.canvas_focus, cx);
        } else if self.find_open {
            self.find_open = false;
            window.focus(&self.canvas_focus, cx);
        } else if self.about_manual_open {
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
            self.clear_system_origins();
            self.refresh_app_menus(cx);
            if self.ribbon_open && self.authoring_mode != AuthoringMode::VimStep {
                self.refresh_inline_ribbon(window, cx, true);
            } else {
                window.focus(&self.canvas_focus, cx);
            }
        } else if self.source_view_mode {
            if self.source_editing_active {
                self.source_editing_active = false;
                window.focus(&self.canvas_focus, cx);
            } else {
                self.source_view_mode = false;
                self.clear_system_origins();
                self.refresh_app_menus(cx);
                if self.ribbon_open && self.authoring_mode != AuthoringMode::VimStep {
                    self.refresh_inline_ribbon(window, cx, true);
                } else {
                    window.focus(&self.canvas_focus, cx);
                }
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
        let applied = self
            .active_tab_mut()
            .apply_transaction(ScoreTransaction::new(
                "Append measure",
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::AppendEmptyMeasure],
            ));
        if applied {
            self.sync_after_mutation(window);
            cx.notify();
        }
    }

    pub(crate) fn insert_measure_before(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let cur_m = self.active_tab().selection.measure_idx;
        let applied = {
            let tab = self.active_tab_mut();
            if tab.apply_transaction(ScoreTransaction::new(
                "Insert measure before",
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::InsertMeasureAt(cur_m)],
            )) {
                tab.range_anchor = None;
                tab.selection.measure_idx = cur_m;
                tab.selection.event_idx = Some(0);
                true
            } else {
                false
            }
        };
        if applied {
            self.sync_after_mutation(window);
            self.sync_active_ribbon_from_ir(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn insert_measure_after(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let total = self.active_tab().document.measure_count();
        let insert_at = (self.active_tab().selection.measure_idx + 1).min(total);
        let applied = {
            let tab = self.active_tab_mut();
            if tab.apply_transaction(ScoreTransaction::new(
                "Insert measure after",
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::InsertMeasureAt(insert_at)],
            )) {
                tab.range_anchor = None;
                tab.selection.measure_idx = insert_at;
                tab.selection.event_idx = Some(0);
                true
            } else {
                false
            }
        };
        if applied {
            self.sync_after_mutation(window);
            self.sync_active_ribbon_from_ir(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn delete_selected_measures(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let total = self.active_tab().document.measure_count();
        if total <= 1 {
            self.clear_selection_to_rest(window, cx);
            return;
        }
        let rng = self.active_tab().selected_measure_range();
        let (lo, hi) = (*rng.start(), *rng.end());
        let max_del = total.saturating_sub(1);
        let del_count = (hi - lo + 1).min(max_del);
        if del_count == 0 {
            return;
        }
        let eff_hi = lo + del_count - 1;
        let ops: Vec<ScoreOp> = (lo..=eff_hi).rev().map(ScoreOp::DeleteMeasureAt).collect();
        let applied = {
            let tab = self.active_tab_mut();
            if tab.apply_transaction(ScoreTransaction::new(
                "Delete selected measure(s)",
                EditOrigin::CanvasInteraction,
                ops,
            )) {
                tab.range_anchor = None;
                let max_idx = tab.document.measure_count().saturating_sub(1);
                tab.selection.measure_idx = lo.min(max_idx);
                tab.selection.event_idx = Some(0);
                true
            } else {
                false
            }
        };
        if applied {
            if let Some((l_lo, l_hi)) = self.loop_range {
                let max_idx = self.active_tab().document.measure_count().saturating_sub(1);
                if l_lo > max_idx {
                    self.loop_range = None;
                } else {
                    self.loop_range = Some((l_lo, l_hi.min(max_idx)));
                }
            }
            self.sync_after_mutation(window);
            self.sync_active_ribbon_from_ir(window, cx);
            cx.notify();
        }
    }

    pub(crate) fn delete_last_measure(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_tab().document.measure_count() <= 1 {
            return;
        }
        let applied = {
            let tab = self.active_tab_mut();
            if tab.apply_transaction(ScoreTransaction::new(
                "Delete last measure",
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::DeleteLastMeasure],
            )) {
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
            self.sync_after_mutation(window);
            if self.authoring_mode != AuthoringMode::VimStep {
                self.refresh_inline_ribbon(window, cx, self.ribbon_open && !self.source_view_mode);
            }
            cx.notify();
        }
    }

    pub(super) fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let undone = self.active_tab_mut().undo_transaction().is_some();
        if undone {
            self.clamp_active_selection();
            self.sync_after_mutation(window);
            self.sync_active_ribbon_from_ir(window, cx);
            cx.notify();
        }
    }

    pub(super) fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let redone = self.active_tab_mut().redo_transaction().is_some();
        if redone {
            self.clamp_active_selection();
            self.sync_after_mutation(window);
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
            if tab.apply_transaction(tx) {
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
            self.sync_after_mutation(window);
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
            if tab.apply_transaction(tx) {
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
            self.sync_after_mutation(window);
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
        forward: bool,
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
            let next_pos = if forward {
                (pos + 1) % DURATION_CYCLE_DENOMS.len()
            } else if pos == 0 {
                DURATION_CYCLE_DENOMS.len() - 1
            } else {
                pos - 1
            };
            let next_denom = DURATION_CYCLE_DENOMS[next_pos];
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
            if tab.apply_transaction(tx) {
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
            self.sync_after_mutation(window);
            if let Some(m) = midi_opt {
                self.preview_active_note(m);
            }
            if self.canvas_focus.is_focused(window) {
                self.sync_ribbon_highlighting_selected_event(false, window, cx);
            } else {
                self.sync_inline_from_ir(window, cx);
            }
            cx.notify();
        }
    }

    pub(super) fn transpose_selection_chromatic(
        &mut self,
        semitones: i32,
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
                let clef = tab.document.effective_clef(part_idx, m_idx);
                for &ev_id in &voice.events {
                    let Some(ev) = tab.document.events.get(ev_id) else {
                        continue;
                    };
                    match &ev.kind {
                        EventKind::Note(note) => {
                            let new_pitch = if clef == Clef::Percussion {
                                step_drum_kit_pitch(note.pitch, semitones)
                            } else {
                                note.pitch.transpose_chromatic(semitones, key)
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
                        EventKind::Chord(notes) => {
                            for (note_idx, note) in notes.iter().enumerate() {
                                let new_pitch = if clef == Clef::Percussion {
                                    step_drum_kit_pitch(note.pitch, semitones)
                                } else {
                                    note.pitch.transpose_chromatic(semitones, key)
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
                        EventKind::Rest => {}
                    }
                }
            }
            if ops.is_empty() {
                None
            } else {
                let tx = ScoreTransaction::new(
                    "Chromatic transpose range",
                    EditOrigin::CanvasInteraction,
                    ops,
                );
                if tab.apply_transaction(tx) {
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
            let clef = tab
                .document
                .effective_clef(tab.selection.part_idx, tab.selection.measure_idx);
            let Some(ev) = tab.document.events.get(ev_id) else {
                return;
            };
            let mut ops = Vec::new();
            let mut preview_pitch = None;
            match &ev.kind {
                EventKind::Note(note) => {
                    let new_pitch = if clef == Clef::Percussion {
                        step_drum_kit_pitch(note.pitch, semitones)
                    } else {
                        note.pitch.transpose_chromatic(semitones, key)
                    };
                    preview_pitch = Some(new_pitch);
                    ops.push(ScoreOp::MutatePitch {
                        measure: measure_id,
                        event: ev_id,
                        note_idx: 0,
                        new_pitch,
                    });
                }
                EventKind::Chord(notes) => {
                    for (note_idx, note) in notes.iter().enumerate() {
                        let new_pitch = if clef == Clef::Percussion {
                            step_drum_kit_pitch(note.pitch, semitones)
                        } else {
                            note.pitch.transpose_chromatic(semitones, key)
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
                EventKind::Rest => return,
            }
            let desc = preview_pitch
                .map(|p| format!("Chromatic transpose -> {p}"))
                .unwrap_or_else(|| "Chromatic transpose".to_owned());
            let tx = ScoreTransaction::new(desc, EditOrigin::CanvasInteraction, ops);
            if tab.apply_transaction(tx) {
                preview_pitch
            } else {
                None
            }
        };
        if let Some(new_pitch) = transposed {
            self.sync_after_mutation(window);
            self.preview_active_note(new_pitch.to_midi());
            if self.canvas_focus.is_focused(window) {
                self.sync_ribbon_highlighting_selected_event(false, window, cx);
            } else {
                self.sync_inline_from_ir(window, cx);
            }
            cx.notify();
        }
    }

    /// Converts the selected note (preserving its exact duration) or selected measure range
    /// into clean rests without altering measure rhythm or ribbon spacing.
    pub(super) fn clear_selection_to_rest(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let has_range = self.active_tab().range_anchor.is_some();
        let mutated = if has_range {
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
                }
            }
            if ops.is_empty() {
                false
            } else {
                tab.apply_transaction(ScoreTransaction::new(
                    "Clear measures to rests",
                    EditOrigin::CanvasInteraction,
                    ops,
                ))
            }
        } else {
            let tab = self.active_tab_mut();
            let p_idx = tab.selection.part_idx;
            let m_idx = tab.selection.measure_idx;
            let v_idx = tab.selection.voice_idx;
            let Some(target_idx) = tab.selection.event_idx else {
                return;
            };
            let Some(measure) = tab
                .document
                .parts
                .get(p_idx)
                .and_then(|p| p.measures.get(m_idx))
            else {
                return;
            };
            let measure_id = measure.id;
            let Some(voice) = measure.voices.get(v_idx) else {
                return;
            };
            if target_idx >= voice.events.len() {
                return;
            }
            let target_id = voice.events[target_idx];
            if matches!(
                tab.document.events.get(target_id).map(|e| &e.kind),
                Some(EventKind::Rest)
            ) {
                return;
            }
            let mut specs = Vec::with_capacity(voice.events.len());
            for (idx, &ev_id) in voice.events.iter().enumerate() {
                let Some(ev) = tab.document.events.get(ev_id) else {
                    continue;
                };
                if idx == target_idx {
                    let mut spec =
                        VoiceEventSpec::simple(Some(ev_id), ev.duration, ev.dots, EventKind::Rest);
                    spec.tie_to_next = Some(false);
                    spec.slur = Some(tacet_ir::SlurRole::None);
                    spec.articulations = Some(ArticulationSet::empty());
                    spec.ornaments = Some(tacet_ir::OrnamentSet::empty());
                    spec.grace_notes = Some(Vec::new());
                    spec.dynamic = Some(None);
                    specs.push(spec);
                } else {
                    specs.push(VoiceEventSpec {
                        preserve_id: Some(ev_id),
                        duration: ev.duration,
                        dots: ev.dots,
                        kind: ev.kind.clone(),
                        tie_to_next: Some(ev.tie_to_next),
                        slur: Some(ev.slur),
                        articulations: Some(ev.articulations),
                        ornaments: Some(ev.ornaments),
                        grace_notes: Some(ev.grace_notes.clone()),
                        dynamic: Some(ev.dynamic),
                    });
                }
            }
            tab.apply_transaction(ScoreTransaction::new(
                "Convert note to rest",
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::PatchMeasureVoice {
                    measure: measure_id,
                    voice_idx: v_idx,
                    specs,
                }],
            ))
        };
        if mutated {
            self.sync_after_mutation(window);
            self.sync_ribbon_highlighting_selected_event(false, window, cx);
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
                let clef = tab.document.effective_clef(part_idx, m_idx);
                for &ev_id in &voice.events {
                    let Some(ev) = tab.document.events.get(ev_id) else {
                        continue;
                    };
                    match &ev.kind {
                        tacet_ir::EventKind::Note(note) => {
                            let new_pitch = if clef == Clef::Percussion {
                                let delta = if octaves != 0 {
                                    octaves as i32 * 2
                                } else {
                                    steps
                                };
                                step_drum_kit_pitch(note.pitch, delta)
                            } else if octaves != 0 {
                                note.pitch.transpose_octaves(octaves)
                            } else if clef == Clef::Tab {
                                note.pitch.transpose_chromatic(steps, key)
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
                                let new_pitch = if clef == Clef::Percussion {
                                    let delta = if octaves != 0 {
                                        octaves as i32 * 2
                                    } else {
                                        steps
                                    };
                                    step_drum_kit_pitch(note.pitch, delta)
                                } else if octaves != 0 {
                                    note.pitch.transpose_octaves(octaves)
                                } else if clef == Clef::Tab {
                                    note.pitch.transpose_chromatic(steps, key)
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
                if tab.apply_transaction(tx) {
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
            let clef = tab
                .document
                .effective_clef(tab.selection.part_idx, tab.selection.measure_idx);
            let Some(ev) = tab.document.events.get(ev_id) else {
                return;
            };
            let mut ops = Vec::new();
            let mut preview_pitch = None;
            match &ev.kind {
                tacet_ir::EventKind::Note(note) => {
                    let new_pitch = if clef == Clef::Percussion {
                        let delta = if octaves != 0 {
                            octaves as i32 * 2
                        } else {
                            steps
                        };
                        step_drum_kit_pitch(note.pitch, delta)
                    } else if octaves != 0 {
                        note.pitch.transpose_octaves(octaves)
                    } else if clef == Clef::Tab {
                        note.pitch.transpose_chromatic(steps, key)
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
                        let new_pitch = if clef == Clef::Percussion {
                            let delta = if octaves != 0 {
                                octaves as i32 * 2
                            } else {
                                steps
                            };
                            step_drum_kit_pitch(note.pitch, delta)
                        } else if octaves != 0 {
                            note.pitch.transpose_octaves(octaves)
                        } else if clef == Clef::Tab {
                            note.pitch.transpose_chromatic(steps, key)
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
            if tab.apply_transaction(tx) {
                preview_pitch
            } else {
                None
            }
        };
        if let Some(new_pitch) = transposed {
            self.sync_after_mutation(window);
            self.preview_active_note(new_pitch.to_midi());
            if self.canvas_focus.is_focused(window) {
                self.sync_ribbon_highlighting_selected_event(false, window, cx);
            } else {
                self.sync_inline_from_ir(window, cx);
            }
            cx.notify();
        }
    }

    pub(crate) fn toggle_playback(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.audio.playback_snapshot().is_playing {
            self.audio.stop();
            self.reset_playback_scroll_state();
        } else {
            self.reset_playback_scroll_state();
            let opts = self.build_playback_options(self.active_tab().selection.measure_idx, true);
            self.audio
                .play_score_with_options(&self.active_tab().document, opts);
            // Trigger immediate repaint; `TacetStudio::render` schedules subsequent
            // animation frames legally during DrawPhase::Prepaint while playing.
            window.refresh();
        }
        cx.notify();
    }

    pub(super) fn play_from_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.reset_playback_scroll_state();
        let opts = tacet_audio::PlaybackOptions {
            start_measure_idx: 0,
            end_measure_inclusive: None,
            count_in: self.count_in_enabled,
        };
        self.audio
            .play_score_with_options(&self.active_tab().document, opts);
        window.refresh();
        cx.notify();
    }

    fn build_playback_options(
        &self,
        default_start_m: usize,
        allow_count_in: bool,
    ) -> tacet_audio::PlaybackOptions {
        let total = self.active_tab().document.measure_count().max(1);
        let max_m = total - 1;
        if self.audio.loop_enabled() {
            if let Some((lo, hi)) = self.loop_range {
                let c_lo = lo.min(max_m);
                let c_hi = hi.max(c_lo).min(max_m);
                return tacet_audio::PlaybackOptions {
                    start_measure_idx: c_lo,
                    end_measure_inclusive: Some(c_hi),
                    count_in: allow_count_in && self.count_in_enabled,
                };
            }
        }
        tacet_audio::PlaybackOptions {
            start_measure_idx: default_start_m.min(max_m),
            end_measure_inclusive: None,
            count_in: allow_count_in && self.count_in_enabled,
        }
    }

    /// Seamlessly seeks an active playback stream to `measure_idx` without stopping or injecting count-in.
    pub(crate) fn seek_live_playback(
        &mut self,
        measure_idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let total = self.active_tab().document.measure_count().max(1);
        let target_m = measure_idx.min(total - 1);
        self.active_tab_mut().range_anchor = None;
        let end_m = if self.audio.loop_enabled() {
            if let Some((lo, hi)) = self.loop_range {
                let c_lo = lo.min(total - 1);
                let c_hi = hi.max(c_lo).min(total - 1);
                if target_m >= c_lo && target_m <= c_hi {
                    Some(c_hi)
                } else {
                    self.loop_range = None;
                    None
                }
            } else {
                None
            }
        } else {
            None
        };
        self.reset_playback_scroll_state();
        self.audio.play_score_with_options(
            &self.active_tab().document,
            tacet_audio::PlaybackOptions {
                start_measure_idx: target_m,
                end_measure_inclusive: end_m,
                count_in: false,
            },
        );
        window.refresh();
        cx.notify();
    }

    pub(crate) fn toggle_loop_playback(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let selected_range = self.active_tab().range_anchor.map(|_| {
            let r = self.active_tab().selected_measure_range();
            (*r.start(), *r.end())
        });
        let was_looping = self.audio.loop_enabled();
        if !was_looping {
            self.loop_range = selected_range;
            self.audio.set_loop_enabled(true);
            if self.audio.playback_snapshot().is_playing && self.loop_range.is_some() {
                let opts =
                    self.build_playback_options(self.active_tab().selection.measure_idx, false);
                self.reset_playback_scroll_state();
                self.audio
                    .play_score_with_options(&self.active_tab().document, opts);
                window.refresh();
            }
        } else if let Some(new_rng) = selected_range {
            if self.loop_range != Some(new_rng) {
                self.loop_range = Some(new_rng);
                if self.audio.playback_snapshot().is_playing {
                    let opts =
                        self.build_playback_options(self.active_tab().selection.measure_idx, false);
                    self.reset_playback_scroll_state();
                    self.audio
                        .play_score_with_options(&self.active_tab().document, opts);
                    window.refresh();
                }
            } else {
                self.audio.set_loop_enabled(false);
                self.loop_range = None;
            }
        } else {
            self.audio.set_loop_enabled(false);
            self.loop_range = None;
        }
        self.session_dirty = true;
        self.refresh_app_menus(cx);
        cx.notify();
    }

    pub(crate) fn toggle_count_in(&mut self, cx: &mut Context<Self>) {
        self.count_in_enabled = !self.count_in_enabled;
        self.session_dirty = true;
        self.refresh_app_menus(cx);
        cx.notify();
    }

    pub(crate) fn step_playback_speed(&mut self, delta_steps: i32, cx: &mut Context<Self>) {
        const SPEEDS: &[f64] = &[0.50, 0.60, 0.75, 0.85, 1.00, 1.15, 1.25, 1.50];
        let cur_idx = SPEEDS
            .iter()
            .enumerate()
            .min_by(|(_, a), (_, b)| {
                (*a - self.playback_speed)
                    .abs()
                    .total_cmp(&(*b - self.playback_speed).abs())
            })
            .map(|(i, _)| i)
            .unwrap_or(4);
        let next_idx = (cur_idx as i32 + delta_steps).clamp(0, (SPEEDS.len() - 1) as i32) as usize;
        self.playback_speed = SPEEDS[next_idx];
        self.audio.set_playback_speed(self.playback_speed);
        self.session_dirty = true;
        self.refresh_app_menus(cx);
        cx.notify();
    }

    pub(crate) fn reset_playback_speed(&mut self, cx: &mut Context<Self>) {
        self.playback_speed = 1.0;
        self.audio.set_playback_speed(1.0);
        self.session_dirty = true;
        self.refresh_app_menus(cx);
        cx.notify();
    }

    // -------------------------------------------------------------------------
    // Live Multi-Track Mixer & Guitar/Bass Setup Helpers (v0.11.0)
    // -------------------------------------------------------------------------

    /// Lock-free mid-playback timeline hot-swap so Solo/Mute/Volume/Pan edits take
    /// effect immediately without interrupting transport or resetting playback position.
    pub(crate) fn hot_swap_active_playback(&self) {
        if !self.audio.playback_snapshot().is_playing {
            return;
        }
        let opts = self.build_playback_options(0, false);
        self.audio
            .hot_swap_timeline(&self.active_tab().document, opts);
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn set_part_mixer(
        &mut self,
        part_idx: usize,
        muted: bool,
        solo: bool,
        volume: u8,
        pan: u8,
        desc: &'static str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let applied = self
            .active_tab_mut()
            .apply_transaction(ScoreTransaction::new(
                desc,
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::SetPartMixer {
                    part_idx,
                    muted,
                    solo,
                    volume: volume.min(127),
                    pan: pan.min(127),
                }],
            ));
        if applied {
            self.sync_after_mutation(window);
            self.hot_swap_active_playback();
        }
        cx.notify();
    }

    pub(crate) fn toggle_active_part_mute(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let p_idx = self.active_tab().selection.part_idx;
        if let Some(p) = self.active_tab().document.parts.get(p_idx) {
            let (m, s, v, pan) = (!p.muted, p.solo, p.volume, p.pan);
            self.set_part_mixer(p_idx, m, s, v, pan, "Toggle mute", window, cx);
        }
    }

    pub(crate) fn toggle_active_part_solo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let p_idx = self.active_tab().selection.part_idx;
        if let Some(p) = self.active_tab().document.parts.get(p_idx) {
            let (m, s, v, pan) = (p.muted, !p.solo, p.volume, p.pan);
            self.set_part_mixer(p_idx, m, s, v, pan, "Toggle solo", window, cx);
        }
    }

    pub(crate) fn clear_all_parts_mute_solo(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let ops: Vec<ScoreOp> = self
            .active_tab()
            .document
            .parts
            .iter()
            .enumerate()
            .filter(|(_, p)| p.muted || p.solo)
            .map(|(idx, p)| ScoreOp::SetPartMixer {
                part_idx: idx,
                muted: false,
                solo: false,
                volume: p.volume,
                pan: p.pan,
            })
            .collect();
        if ops.is_empty() {
            return;
        }
        if self
            .active_tab_mut()
            .apply_transaction(ScoreTransaction::new(
                "Clear all mute/solo",
                EditOrigin::CanvasInteraction,
                ops,
            ))
        {
            self.sync_after_mutation(window);
            self.hot_swap_active_playback();
        }
        cx.notify();
    }

    pub(crate) fn step_active_part_volume(
        &mut self,
        delta: i16,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let p_idx = self.active_tab().selection.part_idx;
        if let Some(p) = self.active_tab().document.parts.get(p_idx) {
            let next_vol = (p.volume as i16 + delta).clamp(0, 127) as u8;
            let (m, s, pan) = (p.muted, p.solo, p.pan);
            self.set_part_mixer(p_idx, m, s, next_vol, pan, "Adjust part volume", window, cx);
        }
    }

    pub(crate) fn set_active_part_pan(
        &mut self,
        pan: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let p_idx = self.active_tab().selection.part_idx;
        if let Some(p) = self.active_tab().document.parts.get(p_idx) {
            let (m, s, v) = (p.muted, p.solo, p.volume);
            self.set_part_mixer(p_idx, m, s, v, pan.min(127), "Set part pan", window, cx);
        }
    }

    pub(crate) fn apply_guitar_tuning_preset(
        &mut self,
        tuning: Vec<u8>,
        is_bass: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let n_strings = tuning.len().clamp(4, 8) as u8;
        let applied = {
            let tab = self.active_tab_mut();
            let part_idx = tab.selection.part_idx;
            let Some(part) = tab.document.parts.get(part_idx) else {
                return;
            };
            let mut ops = Vec::new();
            if part.initial_clef != Clef::Tab {
                ops.push(ScoreOp::SetPartClef {
                    part_idx,
                    clef: Clef::Tab,
                });
            }
            if is_bass && part.gm_program.unwrap_or(0) < 32 {
                ops.push(ScoreOp::SetPartInstrument {
                    part_idx,
                    midi_channel: part.midi_channel,
                    gm_program: Some(33),
                });
            } else if !is_bass && part.gm_program.is_none() {
                ops.push(ScoreOp::SetPartInstrument {
                    part_idx,
                    midi_channel: part.midi_channel,
                    gm_program: Some(25),
                });
            }
            ops.push(ScoreOp::SetPartGuitarConfig {
                part_idx,
                string_tuning: Some(tuning),
                capo_fret: part.capo_fret,
                show_chord_diagrams: part.show_chord_diagrams,
            });
            tab.apply_transaction(ScoreTransaction::new(
                "Set guitar/bass tuning preset",
                EditOrigin::CanvasInteraction,
                ops,
            ))
        };
        if applied {
            self.active_tab_string = self.active_tab_string.clamp(1, n_strings);
            self.tab_digit_accumulator = None;
            if self.authoring_mode == AuthoringMode::LilyRelative
                && self.registry.get_text_dialect("guitar-tab-wasm").is_some()
            {
                self.authoring_mode = AuthoringMode::ExternalWasm("guitar-tab-wasm".to_owned());
                self.save_active_tab_view_state();
                self.refresh_app_menus(cx);
            }
            self.sync_after_mutation(window);
            self.sync_active_ribbon_from_ir(window, cx);
            self.hot_swap_active_playback();
        }
        cx.notify();
    }

    pub(crate) fn set_active_part_capo(
        &mut self,
        capo: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let applied = {
            let tab = self.active_tab_mut();
            let part_idx = tab.selection.part_idx;
            let Some(part) = tab.document.parts.get(part_idx) else {
                return;
            };
            let tuning = part.string_tuning.clone();
            let show = part.show_chord_diagrams;
            tab.apply_transaction(ScoreTransaction::new(
                "Set guitar capo",
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::SetPartGuitarConfig {
                    part_idx,
                    string_tuning: tuning,
                    capo_fret: capo.min(12),
                    show_chord_diagrams: show,
                }],
            ))
        };
        if applied {
            self.sync_after_mutation(window);
            self.sync_active_ribbon_from_ir(window, cx);
            self.hot_swap_active_playback();
        }
        cx.notify();
    }

    pub(crate) fn step_active_part_capo(
        &mut self,
        delta: i8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let cur = self
            .active_tab()
            .document
            .parts
            .get(self.active_tab().selection.part_idx)
            .map(|p| p.capo_fret)
            .unwrap_or(0);
        let next = (cur as i16 + delta as i16).clamp(0, 12) as u8;
        self.set_active_part_capo(next, window, cx);
    }

    pub(crate) fn toggle_active_part_chord_diagrams(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let applied = {
            let tab = self.active_tab_mut();
            let part_idx = tab.selection.part_idx;
            let Some(part) = tab.document.parts.get(part_idx) else {
                return;
            };
            let next_show = !part.show_chord_diagrams;
            let mut ops = vec![ScoreOp::SetPartGuitarConfig {
                part_idx,
                string_tuning: part.string_tuning.clone(),
                capo_fret: part.capo_fret,
                show_chord_diagrams: next_show,
            }];
            if next_show {
                for m in &part.measures {
                    let mut changed = false;
                    let mut next_chords = m.chords.clone();
                    for ch in &mut next_chords {
                        if ch.fretboard.is_none() {
                            if let Some(fb) = tacet_ir::standard_guitar_chord_fretboard(&ch.text) {
                                ch.fretboard = Some(fb);
                                changed = true;
                            }
                        }
                    }
                    if changed {
                        ops.push(ScoreOp::SetChordSymbols {
                            measure: m.id,
                            chords: next_chords,
                        });
                    }
                }
            }
            tab.apply_transaction(ScoreTransaction::new(
                "Toggle chord fretboard diagrams",
                EditOrigin::CanvasInteraction,
                ops,
            ))
        };
        if applied {
            self.sync_after_mutation(window);
        }
        cx.notify();
    }

    pub(super) fn poll_hardware_midi(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.midi.poll_hotplug() {
            self.refresh_app_menus(cx);
        }
        // Debounced crash-safe workspace & hot-exit session flush every 3s when state or scroll changed.
        if self.persist_prefs && self.last_autosave.elapsed() >= std::time::Duration::from_secs(3) {
            self.last_autosave = std::time::Instant::now();
            let cur_scroll_y = f32::from(self.score_scroll_handle.offset().y);
            if self.session_dirty || (cur_scroll_y - self.last_flushed_scroll_y).abs() > 1.0 {
                self.flush_workspace_session(Some(window));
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
                if tab.apply_transaction(tx) {
                    mutated = true;
                }
            }
        }
        if mutated {
            self.sync_after_mutation(window);
            self.sync_inline_from_ir(window, cx);
        }
        cx.notify();
    }
}
