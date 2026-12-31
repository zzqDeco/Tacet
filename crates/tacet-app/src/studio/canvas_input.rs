use gpui::{Context, KeyDownEvent, Pixels, Point, Window};
use tacet_authoring_api::{KeystrokeInput, ModalInputController, ScoreSelection};
use tacet_engraving::{EngravedSystem, HitTarget, PointSp};
use tacet_i18n::bundle;
use tacet_ir::{
    duration_from_denom_and_dots, split_duration_into_standard_atoms, Clef, EditOrigin, EventId,
    EventKind, FretPosition, NoteData, Pitch, ScoreDocument, ScoreOp, ScoreTransaction,
    VoiceEventSpec,
};

use crate::score_canvas::GhostNotePreview;

use super::actions::*;
use super::TacetStudio;

pub(super) fn staff_pos_from_y_sp(staff_top_y_sp: f32, y_sp: f32) -> i32 {
    (8 - ((y_sp - staff_top_y_sp) * 2.0).round() as i32).clamp(-10, 18)
}

pub(super) fn y_sp_from_staff_pos(staff_top_y_sp: f32, staff_pos: i32) -> f32 {
    staff_top_y_sp + (8 - staff_pos) as f32 * 0.5
}

fn tab_string_from_y_sp(staff_top_y_sp: f32, y_sp: f32) -> u8 {
    (((y_sp - staff_top_y_sp) / 1.35).round() as i32).clamp(0, 5) as u8 + 1
}

fn staff_hit_max_y_sp(staff_top_y_sp: f32, clef: Clef) -> f32 {
    let staff_h = if clef.is_tab() { 6.75 } else { 4.0 };
    staff_top_y_sp + staff_h + 3.2
}

pub(super) fn format_pitch_badge(pitch: Pitch) -> String {
    let acc = match pitch.alter {
        -2 => "bb",
        -1 => "b",
        0 => "",
        1 => "#",
        2 => "##",
        _ => "",
    };
    format!("{}{}{}", pitch.step.as_upper_char(), acc, pitch.octave)
}

#[derive(Clone, Copy)]
struct RestSlotHit {
    part_idx: usize,
    measure_idx: usize,
    voice_idx: usize,
    event_idx: usize,
    staff_top_y_sp: f32,
    clef: Clef,
    note_x_sp: f32,
}

fn resolve_rest_target_in_system(
    sys: &EngravedSystem,
    doc: &ScoreDocument,
    pt_sp: PointSp,
) -> Option<RestSlotHit> {
    match sys.hit_test(pt_sp)? {
        HitTarget::Note {
            part_idx,
            measure_idx,
            voice_idx,
            event_idx,
            event_id,
            staff_top_y_sp,
            clef,
            ..
        } => {
            let ev = doc.events.get(event_id)?;
            if !matches!(ev.kind, EventKind::Rest) {
                return None;
            }
            let rect = sys.event_bounds(event_id)?;
            Some(RestSlotHit {
                part_idx,
                measure_idx,
                voice_idx,
                event_idx,
                staff_top_y_sp,
                clef,
                note_x_sp: rect.x + 0.15,
            })
        }
        HitTarget::Measure {
            part_idx,
            measure_idx,
            ..
        } => {
            let frame = sys.measure_frame(part_idx, measure_idx)?;
            if pt_sp.y < frame.staff_top_y_sp - 2.5
                || pt_sp.y > staff_hit_max_y_sp(frame.staff_top_y_sp, frame.clef)
            {
                return None;
            }
            let mut best: Option<(f32, usize, usize, EventId, f32)> = None;
            for (rect, target) in &sys.hit_regions {
                if let HitTarget::Note {
                    part_idx: tp,
                    measure_idx: tm,
                    voice_idx: tv,
                    event_idx,
                    event_id,
                    ..
                } = *target
                {
                    if tp == part_idx && tm == measure_idx && tv == 0 {
                        let cx = rect.x + rect.w * 0.5;
                        let dist = (pt_sp.x - cx).abs();
                        if best.map(|b| dist < b.0).unwrap_or(true) {
                            best = Some((dist, tv, event_idx, event_id, rect.x + 0.15));
                        }
                    }
                }
            }
            let (_, voice_idx, event_idx, event_id, note_x_sp) = best?;
            let ev = doc.events.get(event_id)?;
            if !matches!(ev.kind, EventKind::Rest) {
                return None;
            }
            Some(RestSlotHit {
                part_idx,
                measure_idx,
                voice_idx,
                event_idx,
                staff_top_y_sp: frame.staff_top_y_sp,
                clef: frame.clef,
                note_x_sp,
            })
        }
        _ => None,
    }
}

impl TacetStudio {
    pub(crate) fn handle_canvas_key_down(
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
        if self.header_edit.is_some() || self.palette_open || self.source_view_mode {
            return;
        }

        let cmd_or_ctrl = ev.keystroke.modifiers.platform || ev.keystroke.modifiers.control;
        let alt = ev.keystroke.modifiers.alt;
        let shift = ev.keystroke.modifiers.shift;

        // Direct single-key score canvas shortcuts available across ALL authoring modes when
        // keyboard focus is on the score canvas (e.g. after clicking a note/rest on the staff).
        if !cmd_or_ctrl && !alt {
            match ev.keystroke.key.as_str() {
                "up" => {
                    if shift {
                        self.transpose_selection_chromatic(1, window, cx);
                    } else {
                        self.transpose_selection(1, 0, window, cx);
                    }
                    return;
                }
                "down" => {
                    if shift {
                        self.transpose_selection_chromatic(-1, window, cx);
                    } else {
                        self.transpose_selection(-1, 0, window, cx);
                    }
                    return;
                }
                "backspace" | "delete" => {
                    self.clear_selection_to_rest(window, cx);
                    return;
                }
                _ => {}
            }
        }

        let key_input = KeystrokeInput {
            key: ev.keystroke.key.clone(),
            shift,
            alt,
            cmd_or_ctrl,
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
            self.pending_scroll_to_selection = true;
            if self.authoring_mode != AuthoringMode::VimStep {
                self.sync_ribbon_highlighting_selected_event(false, window, cx);
            }
            cx.notify();
        }
    }

    pub(crate) fn handle_system_hover(
        &mut self,
        system_idx: usize,
        local_pos: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.active_drag.is_some()
            || self.source_view_mode
            || self.page_view_mode
            || self.notation_view == tacet_engraving::NotationViewMode::Jianpu
            || self.about_manual_open
            || self.palette_open
        {
            if self.hover_ghost.take().is_some() {
                cx.notify();
            }
            return;
        }
        let vp_w: f32 = window.viewport_size().width.into();
        let engraved = self.ensure_engraved(vp_w);
        let next_ghost = engraved.systems.get(system_idx).and_then(|sys| {
            let pt_sp = PointSp::new(
                f32::from(local_pos.x) / self.px_per_sp,
                f32::from(local_pos.y) / self.px_per_sp,
            );
            let hit = resolve_rest_target_in_system(sys, &self.active_tab().document, pt_sp)?;
            if hit.clef == Clef::Tab {
                return None;
            }
            let staff_pos = staff_pos_from_y_sp(hit.staff_top_y_sp, pt_sp.y);
            let y_sp = y_sp_from_staff_pos(hit.staff_top_y_sp, staff_pos);
            Some(GhostNotePreview {
                system_idx,
                x_sp: hit.note_x_sp,
                y_sp,
                staff_top_y_sp: hit.staff_top_y_sp,
                staff_pos,
                denom: self.vim_controller.active_denom(),
            })
        });
        if self.hover_ghost != next_ghost {
            self.hover_ghost = next_ghost;
            cx.notify();
        }
    }

    fn insert_pitched_note_on_rest(
        &mut self,
        hit: RestSlotHit,
        local_pos: Point<Pixels>,
        pt_sp: PointSp,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let staff_pos = staff_pos_from_y_sp(hit.staff_top_y_sp, pt_sp.y);
        let active_denom = self.vim_controller.active_denom();
        let active_dur = duration_from_denom_and_dots(active_denom, 0);

        let inserted = {
            let tab = self.active_tab_mut();
            let key = tab.document.effective_key(hit.part_idx, hit.measure_idx);
            let (clicked_note, clicked_pitch) = if hit.clef == Clef::Tab {
                let string = tab_string_from_y_sp(hit.staff_top_y_sp, pt_sp.y);
                let fp = FretPosition::new(string, 0);
                let pitch = fp.pitch_in_key(key);
                (NoteData::with_fret(pitch, string, 0, false), pitch)
            } else {
                let pitch = Pitch::from_staff_position(staff_pos, hit.clef, key);
                (NoteData::new(pitch), pitch)
            };
            let Some(measure) = tab
                .document
                .parts
                .get(hit.part_idx)
                .and_then(|p| p.measures.get(hit.measure_idx))
            else {
                return;
            };
            let measure_id = measure.id;
            let Some(voice) = measure.voices.get(hit.voice_idx) else {
                return;
            };
            let Some(&ev_id) = voice.events.get(hit.event_idx) else {
                return;
            };
            let Some(rest_ev) = tab.document.events.get(ev_id).cloned() else {
                return;
            };

            let mut specs = Vec::with_capacity(voice.events.len() + 3);
            for (idx, &eid) in voice.events.iter().enumerate() {
                if idx == hit.event_idx {
                    if rest_ev.duration > active_dur {
                        specs.push(VoiceEventSpec::simple(
                            Some(eid),
                            active_dur,
                            0,
                            EventKind::Note(clicked_note),
                        ));
                        let rem = rest_ev.duration - active_dur;
                        for (atom, dots) in split_duration_into_standard_atoms(rem) {
                            specs.push(VoiceEventSpec::simple(None, atom, dots, EventKind::Rest));
                        }
                    } else {
                        specs.push(VoiceEventSpec::simple(
                            Some(eid),
                            rest_ev.duration,
                            rest_ev.dots,
                            EventKind::Note(clicked_note),
                        ));
                    }
                } else if let Some(ev) = tab.document.events.get(eid) {
                    specs.push(VoiceEventSpec {
                        preserve_id: Some(eid),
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

            let tx = ScoreTransaction::new(
                format!("Insert {clicked_pitch}"),
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::PatchMeasureVoice {
                    measure: measure_id,
                    voice_idx: hit.voice_idx,
                    specs,
                }],
            );
            if tab.apply_transaction(tx) {
                tab.range_anchor = None;
                tab.selection = ScoreSelection {
                    part_idx: hit.part_idx,
                    measure_idx: hit.measure_idx,
                    voice_idx: hit.voice_idx,
                    event_idx: Some(hit.event_idx),
                };
                Some((ev_id, clicked_pitch))
            } else {
                None
            }
        };

        if let Some((ev_id, clicked_pitch)) = inserted {
            self.hover_ghost = None;
            self.sync_after_mutation(window);
            self.preview_active_note(clicked_pitch.to_midi());
            if hit.clef != Clef::Tab && hit.clef != Clef::Percussion {
                self.active_drag = Some(ActiveNoteDrag {
                    part_idx: hit.part_idx,
                    measure_idx: hit.measure_idx,
                    event_id: ev_id,
                    start_y_px: f32::from(local_pos.y),
                    initial_pitch: clicked_pitch,
                    current_pitch: clicked_pitch,
                    last_steps_delta: 0,
                    last_chromatic: false,
                    engaged: false,
                    pushed_tx: false,
                });
            }
            if self.authoring_mode != AuthoringMode::VimStep {
                self.ribbon_open = true;
            }
            self.sync_ribbon_highlighting_selected_event(false, window, cx);
            cx.notify();
        }
    }

    #[allow(clippy::too_many_arguments)]
    pub(crate) fn handle_system_click(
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

        let is_playing = self.audio.playback_snapshot().is_playing;

        // Direct pitched click-to-insert on rests or empty staff space over a rest slot
        // (disabled while live playback is running so clicking a rest bar seeks cleanly instead
        // of mutating the score, and disabled in pure Jianpu view where rows have no staff Y axis).
        if !is_playing
            && !shift_held
            && !alt_held
            && click_count == 1
            && self.notation_view != tacet_engraving::NotationViewMode::Jianpu
        {
            if let Some(rest_hit) =
                resolve_rest_target_in_system(sys, &self.active_tab().document, pt_sp)
            {
                self.insert_pitched_note_on_rest(rest_hit, local_pos, pt_sp, window, cx);
                return;
            }
        }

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
                clef,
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
                if is_playing {
                    self.hover_ghost = None;
                    self.seek_live_playback(measure_idx, window, cx);
                    return;
                }
                self.hover_ghost = None;
                if let Some(pitch) = pitch {
                    self.preview_active_note(pitch.to_midi());
                    if clef != Clef::Tab && clef != Clef::Percussion {
                        self.active_drag = Some(ActiveNoteDrag {
                            part_idx,
                            measure_idx,
                            event_id,
                            start_y_px: f32::from(local_pos.y),
                            initial_pitch: pitch,
                            current_pitch: pitch,
                            last_steps_delta: 0,
                            last_chromatic: false,
                            engaged: false,
                            pushed_tx: false,
                        });
                    }
                }
                if self.authoring_mode != AuthoringMode::VimStep {
                    self.ribbon_open = true;
                }
                self.sync_ribbon_highlighting_selected_event(false, window, cx);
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
                let nearest_ev_idx = sys
                    .hit_regions
                    .iter()
                    .filter_map(|(rect, target)| match *target {
                        HitTarget::Note {
                            part_idx: tp,
                            measure_idx: tm,
                            voice_idx: 0,
                            event_idx,
                            ..
                        } if tp == part_idx && tm == measure_idx => {
                            let dist = (pt_sp.x - (rect.x + rect.w * 0.5)).abs();
                            Some((dist, event_idx))
                        }
                        _ => None,
                    })
                    .min_by(|a, b| a.0.total_cmp(&b.0))
                    .map(|(_, idx)| idx)
                    .unwrap_or(0);
                {
                    let tab = self.active_tab_mut();
                    tab.range_anchor = None;
                    tab.selection = ScoreSelection {
                        part_idx,
                        measure_idx,
                        voice_idx: 0,
                        event_idx: Some(nearest_ev_idx),
                    };
                }
                if is_playing && click_count == 1 && !alt_held {
                    self.hover_ghost = None;
                    self.seek_live_playback(measure_idx, window, cx);
                    return;
                }
                let in_staff_band = sys.measure_frame(part_idx, measure_idx).is_some_and(|f| {
                    pt_sp.y >= f.staff_top_y_sp - 2.5
                        && pt_sp.y <= staff_hit_max_y_sp(f.staff_top_y_sp, f.clef)
                });
                if self.authoring_mode != AuthoringMode::VimStep {
                    self.ribbon_open = true;
                    if self.lyrics_mode {
                        self.open_lyrics_for_current_measure(window, cx, true);
                    } else if in_staff_band {
                        self.sync_ribbon_highlighting_selected_event(false, window, cx);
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

    pub(crate) fn handle_system_right_click(
        &mut self,
        system_idx: usize,
        local_pos: Point<Pixels>,
        shift_held: bool,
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
                self.cycle_duration_on(part_idx, measure_idx, event_id, !shift_held, window, cx);
            }
            _ => {}
        }
    }

    pub(crate) fn handle_system_mouse_move(
        &mut self,
        local_pos: Point<Pixels>,
        chromatic: bool,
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
            if steps_delta == drag.last_steps_delta && chromatic == drag.last_chromatic {
                return;
            }
            drag.last_steps_delta = steps_delta;
            drag.last_chromatic = chromatic;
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
        let mut latest_pitch = initial_pitch;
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
                    let new_pitch = if chromatic {
                        initial_pitch.transpose_chromatic(steps_delta, key)
                    } else {
                        initial_pitch.transpose_diatonic(steps_delta, key)
                    };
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
                        latest_pitch = new_pitch;
                        preview_midi = Some(new_pitch.to_midi());
                    }
                }
            } else {
                preview_midi = Some(initial_pitch.to_midi());
            }
        }
        if let Some(drag) = &mut self.active_drag {
            drag.pushed_tx = now_pushed;
            drag.current_pitch = latest_pitch;
        }
        if mutated {
            self.sync_after_mutation(window);
            if let Some(midi) = preview_midi {
                self.preview_active_note(midi);
            }
            self.sync_ribbon_highlighting_selected_event(false, window, cx);
            cx.notify();
        }
    }
}
