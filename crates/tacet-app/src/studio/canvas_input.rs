use gpui::{Context, KeyDownEvent, Pixels, Point, Window};
use tacet_authoring_api::{KeystrokeInput, ModalInputController, ScoreSelection};
use tacet_engraving::{HitTarget, PointSp};
use tacet_i18n::bundle;
use tacet_ir::{EditOrigin, ScoreOp, ScoreTransaction};

use super::actions::*;
use super::TacetStudio;

impl TacetStudio {
    pub(super) fn handle_canvas_key_down(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.about_manual_open {
            let total = bundle(self.locale).manual.len();
            match ev.keystroke.key.as_str() {
                "up" | "k" => {
                    self.manual_chapter_idx = self.manual_chapter_idx.saturating_sub(1);
                    cx.notify();
                }
                "down" | "j" => {
                    if self.manual_chapter_idx + 1 < total {
                        self.manual_chapter_idx += 1;
                    }
                    cx.notify();
                }
                k if k.len() == 1 => {
                    if let Some(d) = k.chars().next().and_then(|c| c.to_digit(10)) {
                        let idx = (d as usize).saturating_sub(1);
                        if d >= 1 && idx < total {
                            self.manual_chapter_idx = idx;
                            cx.notify();
                        }
                    }
                }
                _ => {}
            }
            return;
        }
        if self.source_view_mode && !self.source_editing_active && self.header_edit.is_none() {
            match ev.keystroke.key.as_str() {
                "up" | "k" => {
                    let tab = self.active_tab_mut();
                    tab.selection.measure_idx = tab.selection.measure_idx.saturating_sub(1);
                    tab.selection.event_idx = Some(0);
                    cx.notify();
                }
                "down" | "j" => {
                    let tab = self.active_tab_mut();
                    let max_m = tab.document.measure_count().saturating_sub(1);
                    tab.selection.measure_idx = (tab.selection.measure_idx + 1).min(max_m);
                    tab.selection.event_idx = Some(0);
                    cx.notify();
                }
                _ => {}
            }
            return;
        }
        if self.authoring_mode != AuthoringMode::VimStep || self.header_edit.is_some() {
            return;
        }
        let key_input = KeystrokeInput {
            key: ev.keystroke.key.clone(),
            shift: ev.keystroke.modifiers.shift,
            alt: ev.keystroke.modifiers.alt,
            cmd_or_ctrl: ev.keystroke.modifiers.platform || ev.keystroke.modifiers.control,
        };
        let (handled, mutated, preview_midi) = {
            let idx = self.active_tab_idx.min(self.tabs.len().saturating_sub(1));
            let tab = &mut self.tabs[idx];
            let outcome =
                self.vim_controller
                    .handle_key(&key_input, &mut tab.selection, &tab.document);
            let mut mutated = false;
            if outcome.handled {
                if let Some(tx) = outcome.transaction {
                    if tab.apply_transaction(tx) {
                        mutated = true;
                    }
                }
            }
            (outcome.handled, mutated, outcome.preview_midi)
        };
        if handled {
            if mutated {
                self.sync_after_mutation(window);
            }
            if let Some(midi) = preview_midi {
                self.preview_active_note(midi);
            }
            cx.notify();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(super) fn handle_system_click(
        &mut self,
        system_idx: usize,
        local_pos: Point<Pixels>,
        click_count: usize,
        alt_held: bool,
        shift_held: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.header_edit.is_some() {
            self.commit_header_edit(window, cx);
        }
        let vp_w: f32 = window.viewport_size().width.into();
        let engraved = self.ensure_engraved(vp_w);
        let Some(sys) = engraved.systems.get(system_idx) else {
            return;
        };
        let pt_sp = PointSp::new(
            f32::from(local_pos.x) / self.px_per_sp,
            f32::from(local_pos.y) / self.px_per_sp,
        );
        let Some(hit) = sys.hit_test(pt_sp) else {
            return;
        };

        match hit {
            HitTarget::Clef { part_idx, .. } => {
                self.cycle_part_clef(part_idx, !shift_held, window, cx);
            }
            HitTarget::KeySignature { .. } => {
                self.step_key_fifths(if shift_held { -1 } else { 1 }, window, cx);
            }
            HitTarget::TimeSignature { .. } => {
                self.cycle_time_signature(!shift_held, window, cx);
            }
            HitTarget::ChordSymbol {
                part_idx,
                measure_idx,
                ..
            } => {
                let tab = self.active_tab_mut();
                tab.range_anchor = None;
                tab.selection = ScoreSelection {
                    part_idx,
                    measure_idx,
                    voice_idx: 0,
                    event_idx: Some(0),
                };
                self.ribbon_open = true;
                self.lyrics_mode = false;
                self.reopen_inline_session(window, cx, true);
                cx.notify();
            }
            HitTarget::Dynamic {
                part_idx,
                measure_idx,
                event_id,
            } => {
                let tab = self.active_tab_mut();
                tab.selection.part_idx = part_idx;
                tab.selection.measure_idx = measure_idx;
                if let Some(ev_idx) = tab
                    .document
                    .parts
                    .get(part_idx)
                    .and_then(|p| p.measures.get(measure_idx))
                    .and_then(|m| m.voices.first())
                    .and_then(|v| v.events.iter().position(|id| *id == event_id))
                {
                    tab.selection.event_idx = Some(ev_idx);
                }
                self.cycle_dynamic_on_selected(window, cx);
            }
            HitTarget::Lyric {
                part_idx,
                measure_idx,
                verse,
            } => {
                let tab = self.active_tab_mut();
                tab.selection.part_idx = part_idx;
                tab.selection.measure_idx = measure_idx;
                self.active_lyric_verse = verse.max(1);
                self.lyrics_mode = true;
                self.ribbon_open = true;
                self.open_lyrics_for_current_measure(window, cx, true);
                cx.notify();
            }
            HitTarget::RepeatBarline {
                part_idx,
                measure_idx,
            } => {
                let tab = self.active_tab_mut();
                tab.selection.part_idx = part_idx;
                tab.selection.measure_idx = measure_idx;
                self.cycle_repeat_on_selected(window, cx);
            }
            HitTarget::Note {
                part_idx,
                measure_idx,
                voice_idx,
                event_idx,
                event_id,
                ..
            } => {
                if shift_held {
                    let tab = self.active_tab_mut();
                    if tab.range_anchor.is_none() {
                        tab.range_anchor = Some(tab.selection.measure_idx);
                    }
                    tab.selection.measure_idx = measure_idx;
                    tab.selection.part_idx = part_idx;
                    window.focus(&self.canvas_focus, cx);
                    cx.notify();
                    return;
                }
                let pitch = {
                    let tab = self.active_tab_mut();
                    tab.range_anchor = None;
                    tab.selection = ScoreSelection {
                        part_idx,
                        measure_idx,
                        voice_idx,
                        event_idx: Some(event_idx),
                    };
                    tab.document
                        .events
                        .get(event_id)
                        .and_then(|e| e.kind.primary_pitch())
                };
                if alt_held {
                    self.toggle_tie_on(part_idx, measure_idx, event_id, window, cx);
                    return;
                }
                if click_count >= 2 {
                    self.toggle_dot_on(part_idx, measure_idx, event_id, window, cx);
                    return;
                }
                if let Some(pitch) = pitch {
                    self.preview_active_note(pitch.to_midi());
                    self.active_drag = Some(ActiveNoteDrag {
                        part_idx,
                        measure_idx,
                        event_id,
                        start_y_px: f32::from(local_pos.y),
                        initial_pitch: pitch,
                        last_steps_delta: 0,
                        engaged: false,
                        pushed_tx: false,
                    });
                }
                if self.authoring_mode != AuthoringMode::VimStep {
                    self.ribbon_open = true;
                    if self.lyrics_mode {
                        self.open_lyrics_for_current_measure(window, cx, true);
                    } else {
                        self.reopen_inline_session(window, cx, true);
                    }
                } else {
                    window.focus(&self.canvas_focus, cx);
                }
                cx.notify();
            }
            HitTarget::Measure {
                part_idx,
                measure_idx,
                ..
            } => {
                if shift_held {
                    let tab = self.active_tab_mut();
                    if tab.range_anchor.is_none() {
                        tab.range_anchor = Some(tab.selection.measure_idx);
                    }
                    tab.selection.measure_idx = measure_idx;
                    tab.selection.part_idx = part_idx;
                    window.focus(&self.canvas_focus, cx);
                    cx.notify();
                    return;
                }
                {
                    let tab = self.active_tab_mut();
                    tab.range_anchor = None;
                    tab.selection = ScoreSelection {
                        part_idx,
                        measure_idx,
                        voice_idx: 0,
                        event_idx: Some(0),
                    };
                }
                if self.authoring_mode != AuthoringMode::VimStep {
                    self.ribbon_open = true;
                    if self.lyrics_mode {
                        self.open_lyrics_for_current_measure(window, cx, true);
                    } else {
                        self.reopen_inline_session(window, cx, true);
                    }
                } else {
                    window.focus(&self.canvas_focus, cx);
                }
                cx.notify();
            }
        }
    }

    pub(super) fn handle_system_right_click(
        &mut self,
        system_idx: usize,
        local_pos: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let vp_w: f32 = window.viewport_size().width.into();
        let engraved = self.ensure_engraved(vp_w);
        let Some(sys) = engraved.systems.get(system_idx) else {
            return;
        };
        let pt_sp = PointSp::new(
            f32::from(local_pos.x) / self.px_per_sp,
            f32::from(local_pos.y) / self.px_per_sp,
        );
        match sys.hit_test(pt_sp) {
            Some(HitTarget::Clef { part_idx, .. }) => {
                self.cycle_part_clef(part_idx, false, window, cx);
            }
            Some(HitTarget::Note {
                part_idx,
                measure_idx,
                voice_idx,
                event_idx,
                event_id,
                ..
            }) => {
                self.active_tab_mut().selection = ScoreSelection {
                    part_idx,
                    measure_idx,
                    voice_idx,
                    event_idx: Some(event_idx),
                };
                self.cycle_duration_on(part_idx, measure_idx, event_id, window, cx);
            }
            _ => {}
        }
    }

    pub(super) fn handle_system_mouse_move(
        &mut self,
        local_pos: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let deadzone_px = (self.px_per_sp * 0.65).max(6.5);
        let step_px = self.px_per_sp * 0.5;
        let (part_idx, measure_idx, event_id, initial_pitch, steps_delta, prev_pushed) = {
            let Some(drag) = &mut self.active_drag else {
                return;
            };
            let dy_px = drag.start_y_px - f32::from(local_pos.y);
            if !drag.engaged {
                if dy_px.abs() < deadzone_px {
                    return;
                }
                drag.engaged = true;
            }
            let steps_delta = (dy_px / step_px).round() as i32;
            if steps_delta == drag.last_steps_delta {
                return;
            }
            drag.last_steps_delta = steps_delta;
            (
                drag.part_idx,
                drag.measure_idx,
                drag.event_id,
                drag.initial_pitch,
                steps_delta,
                drag.pushed_tx,
            )
        };

        let mut now_pushed = prev_pushed;
        let mut preview_midi = None;
        let mut mutated = false;
        {
            let tab = self.active_tab_mut();
            if prev_pushed {
                let _ = tab.undo_transaction();
                now_pushed = false;
                mutated = true;
            }
            if steps_delta != 0 {
                if let Some(measure_id) = tab
                    .document
                    .parts
                    .get(part_idx)
                    .and_then(|p| p.measures.get(measure_idx))
                    .map(|m| m.id)
                {
                    let key = tab.document.effective_key(part_idx, measure_idx);
                    let new_pitch = initial_pitch.transpose_diatonic(steps_delta, key);
                    let tx = ScoreTransaction::new(
                        format!("Drag pitch -> {new_pitch}"),
                        EditOrigin::CanvasInteraction,
                        vec![ScoreOp::MutatePitch {
                            measure: measure_id,
                            event: event_id,
                            note_idx: 0,
                            new_pitch,
                        }],
                    );
                    if tab.apply_transaction(tx) {
                        now_pushed = true;
                        mutated = true;
                        preview_midi = Some(new_pitch.to_midi());
                    }
                }
            } else {
                preview_midi = Some(initial_pitch.to_midi());
            }
        }
        if let Some(drag) = &mut self.active_drag {
            drag.pushed_tx = now_pushed;
        }
        if mutated {
            self.sync_after_mutation(window);
            if let Some(midi) = preview_midi {
                self.preview_active_note(midi);
            }
            self.sync_active_ribbon_from_ir(window, cx);
            cx.notify();
        }
    }
}
