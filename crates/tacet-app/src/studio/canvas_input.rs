use gpui::{Context, KeyDownEvent, Pixels, Point, Window};
use tacet_authoring_api::{KeystrokeInput, ModalInputController, ScoreSelection};
use tacet_engraving::{EngravedSystem, HitTarget, PointSp};
use tacet_i18n::bundle;
use tacet_ir::{
    duration_from_denom_and_dots, resolve_guitar_tab_frets_for_tuning,
    split_duration_into_standard_atoms, ArticulationSet, Clef, EditOrigin, EventId, EventKind,
    FretPosition, GuitarBrushDirection, GuitarHarmonicKind, GuitarSlideKind, GuitarTechnique,
    KeySignature, NoteData, Pitch, ScoreDocument, ScoreOp, ScoreTransaction, SlurRole,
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

fn tab_string_from_y_sp(staff_top_y_sp: f32, y_sp: f32, string_count: usize) -> u8 {
    let max_idx = string_count.clamp(4, 8).saturating_sub(1) as i32;
    (((y_sp - staff_top_y_sp) / 1.35).round() as i32).clamp(0, max_idx) as u8 + 1
}

fn staff_hit_max_y_sp(staff_top_y_sp: f32, clef: Clef, string_count: usize) -> f32 {
    let staff_h = if clef.is_tab() {
        (string_count.clamp(4, 8) - 1) as f32 * 1.35
    } else {
        4.0
    };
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
            let n_str = doc
                .parts
                .get(part_idx)
                .map(|p| p.effective_string_count())
                .unwrap_or(6);
            if pt_sp.y < frame.staff_top_y_sp - 2.5
                || pt_sp.y > staff_hit_max_y_sp(frame.staff_top_y_sp, frame.clef, n_str)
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

        // Direct single-key Guitar / Bass TAB canvas fret & technique entry on `Clef::Tab` parts.
        let is_tab_part = {
            let tab = self.active_tab();
            tab.document
                .effective_clef(tab.selection.part_idx, tab.selection.measure_idx)
                == Clef::Tab
        };
        if is_tab_part && !cmd_or_ctrl {
            let n_strings = {
                let tab = self.active_tab();
                tab.document
                    .parts
                    .get(tab.selection.part_idx)
                    .map(|p| p.effective_string_count())
                    .unwrap_or(6)
            };
            self.active_tab_string = self.active_tab_string.clamp(1, n_strings as u8);
            let k = ev.keystroke.key.as_str();
            if alt && !shift && matches!(k, "1" | "2" | "4" | "8" | "6") {
                // Alt+1/2/4/8/6 sets rhythmic duration without colliding with bare 0..9 fret digits.
                let dur_input = KeystrokeInput {
                    key: k.to_owned(),
                    shift: false,
                    alt: false,
                    cmd_or_ctrl: false,
                };
                let (handled, mutated, preview_midi) = {
                    let idx = self.active_tab_idx.min(self.tabs.len().saturating_sub(1));
                    let tab = &mut self.tabs[idx];
                    let outcome = self.vim_controller.handle_key(
                        &dur_input,
                        &mut tab.selection,
                        &tab.document,
                    );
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
                    if self.authoring_mode != AuthoringMode::VimStep {
                        self.sync_ribbon_highlighting_selected_event(false, window, cx);
                    }
                    cx.notify();
                }
                return;
            }
            if !alt {
                match k {
                    "up" => {
                        if shift {
                            self.shift_tab_fret_on_active_string(1, window, cx);
                        } else {
                            self.active_tab_string =
                                self.active_tab_string.saturating_sub(1).max(1);
                            self.tab_digit_accumulator = None;
                            cx.notify();
                        }
                        return;
                    }
                    "down" => {
                        if shift {
                            self.shift_tab_fret_on_active_string(-1, window, cx);
                        } else {
                            self.active_tab_string =
                                (self.active_tab_string + 1).min(n_strings as u8);
                            self.tab_digit_accumulator = None;
                            cx.notify();
                        }
                        return;
                    }
                    "backspace" | "delete" => {
                        self.tab_digit_accumulator = None;
                        self.delete_tab_note_on_active_string(window, cx);
                        return;
                    }
                    d if !shift && d.len() == 1 && d.as_bytes()[0].is_ascii_digit() => {
                        let digit = d.as_bytes()[0] - b'0';
                        self.enter_tab_fret_digit(digit, window, cx);
                        return;
                    }
                    "b" | "B" => {
                        self.tab_digit_accumulator = None;
                        self.toggle_tab_technique_key('b', shift, window, cx);
                        return;
                    }
                    "s" | "S" if !shift => {
                        self.tab_digit_accumulator = None;
                        self.toggle_tab_technique_key('s', false, window, cx);
                        return;
                    }
                    "x" | "X" if !shift => {
                        self.tab_digit_accumulator = None;
                        self.toggle_tab_technique_key('x', false, window, cx);
                        return;
                    }
                    "o" | "O" if !shift => {
                        self.tab_digit_accumulator = None;
                        self.toggle_tab_technique_key('o', false, window, cx);
                        return;
                    }
                    "h" | "H" if !shift => {
                        self.tab_digit_accumulator = None;
                        self.toggle_tab_technique_key('h', false, window, cx);
                        return;
                    }
                    "m" | "M" if !shift => {
                        self.tab_digit_accumulator = None;
                        self.toggle_tab_technique_key('m', false, window, cx);
                        return;
                    }
                    "v" | "V" if !shift => {
                        self.tab_digit_accumulator = None;
                        self.toggle_tab_technique_key('v', false, window, cx);
                        return;
                    }
                    "t" | "T" if !shift => {
                        self.tab_digit_accumulator = None;
                        self.toggle_tab_technique_key('t', false, window, cx);
                        return;
                    }
                    "l" | "L" if !shift => {
                        self.tab_digit_accumulator = None;
                        self.toggle_tab_technique_key('l', false, window, cx);
                        return;
                    }
                    "g" | "G" if !shift => {
                        self.tab_digit_accumulator = None;
                        self.toggle_tab_technique_key('g', false, window, cx);
                        return;
                    }
                    "d" | "D" if !shift => {
                        self.tab_digit_accumulator = None;
                        self.toggle_tab_technique_key('d', false, window, cx);
                        return;
                    }
                    "u" | "U" if !shift => {
                        self.tab_digit_accumulator = None;
                        self.toggle_tab_technique_key('u', false, window, cx);
                        return;
                    }
                    _ => {
                        self.tab_digit_accumulator = None;
                    }
                }
            }
        }

        // Direct single-key Drum Kit canvas entry on `Clef::Percussion` parts.
        let is_percussion_part = {
            let tab = self.active_tab();
            tab.document
                .effective_clef(tab.selection.part_idx, tab.selection.measure_idx)
                == Clef::Percussion
        };
        if is_percussion_part && !cmd_or_ctrl {
            let k = ev.keystroke.key.as_str();
            if alt && !shift && matches!(k, "1" | "2" | "4" | "8" | "6") {
                let dur_input = KeystrokeInput {
                    key: k.to_owned(),
                    shift: false,
                    alt: false,
                    cmd_or_ctrl: false,
                };
                let (handled, mutated, preview_midi) = {
                    let idx = self.active_tab_idx.min(self.tabs.len().saturating_sub(1));
                    let tab = &mut self.tabs[idx];
                    let outcome = self.vim_controller.handle_key(
                        &dur_input,
                        &mut tab.selection,
                        &tab.document,
                    );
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
                    if self.authoring_mode != AuthoringMode::VimStep {
                        self.sync_ribbon_highlighting_selected_event(false, window, cx);
                    }
                    cx.notify();
                }
                return;
            }
            if !alt && !shift {
                let drum_midi: Option<u8> = match k {
                    "k" | "K" | "b" | "B" => Some(36),
                    "s" | "S" => Some(38),
                    "x" | "X" => Some(37),
                    "h" | "H" => Some(42),
                    "o" | "O" => Some(46),
                    "p" | "P" => Some(44),
                    "c" | "C" => Some(49),
                    "r" | "R" => Some(51),
                    "1" => Some(48),
                    "2" => Some(45),
                    "3" => Some(41),
                    _ => None,
                };
                if let Some(midi) = drum_midi {
                    self.toggle_drum_voice_on_selected(midi, window, cx);
                    return;
                }
                match k {
                    "g" | "G" => {
                        self.toggle_drum_ghost_on_selected(window, cx);
                        return;
                    }
                    "a" | "A" => {
                        self.toggle_articulation_on_selected(ArticulationSet::ACCENT, window, cx);
                        return;
                    }
                    "backspace" | "delete" => {
                        self.clear_selection_to_rest(window, cx);
                        return;
                    }
                    _ => {}
                }
            }
        }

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

        let mut clicked_tab_string = None;
        let inserted = {
            let tab = self.active_tab_mut();
            let key = tab.document.effective_key(hit.part_idx, hit.measure_idx);
            let (clicked_note, clicked_pitch) = if hit.clef == Clef::Tab {
                let (n_str, tuning, capo) = tab
                    .document
                    .parts
                    .get(hit.part_idx)
                    .map(|p| {
                        (
                            p.effective_string_count(),
                            p.effective_string_tuning().to_vec(),
                            p.capo_fret,
                        )
                    })
                    .unwrap_or((6, tacet_ir::STANDARD_GUITAR_TUNING_MIDI.to_vec(), 0));
                let string = tab_string_from_y_sp(hit.staff_top_y_sp, pt_sp.y, n_str);
                clicked_tab_string = Some(string);
                let fp = FretPosition::new(string, 0);
                let pitch = fp.pitch_in_key_with_tuning(key, &tuning, capo);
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
            if let Some(s) = clicked_tab_string {
                self.active_tab_string = s;
                self.tab_digit_accumulator = None;
            }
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
                staff_top_y_sp,
                clef,
                ..
            } => {
                if clef == Clef::Tab {
                    let n_str = self
                        .active_tab()
                        .document
                        .parts
                        .get(part_idx)
                        .map(|p| p.effective_string_count())
                        .unwrap_or(6);
                    self.active_tab_string = tab_string_from_y_sp(staff_top_y_sp, pt_sp.y, n_str);
                    self.tab_digit_accumulator = None;
                }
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
                    let n_str = self
                        .active_tab()
                        .document
                        .parts
                        .get(part_idx)
                        .map(|p| p.effective_string_count())
                        .unwrap_or(6);
                    if f.clef == Clef::Tab {
                        self.active_tab_string =
                            tab_string_from_y_sp(f.staff_top_y_sp, pt_sp.y, n_str);
                        self.tab_digit_accumulator = None;
                    }
                    pt_sp.y >= f.staff_top_y_sp - 2.5
                        && pt_sp.y <= staff_hit_max_y_sp(f.staff_top_y_sp, f.clef, n_str)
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

    // -------------------------------------------------------------------------
    // Direct Canvas Guitar / Bass TAB Fret Entry & Single-Key Technique Toggles
    // -------------------------------------------------------------------------

    fn enter_tab_fret_digit(&mut self, digit: u8, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ev_id) = self.active_selected_event_id() else {
            return;
        };
        let active_str = self.active_tab_string;
        let now = std::time::Instant::now();
        let (fret, next_accum) = match self.tab_digit_accumulator {
            Some((t0, prev_ev, prev_str, d1))
                if prev_ev == ev_id
                    && prev_str == active_str
                    && now.duration_since(t0) <= std::time::Duration::from_millis(380)
                    && (1..=2).contains(&d1)
                    && d1 * 10 + digit <= 29 =>
            {
                (d1 * 10 + digit, None)
            }
            _ => {
                let acc = if (1..=2).contains(&digit) {
                    Some((now, ev_id, active_str, digit))
                } else {
                    None
                };
                (digit, acc)
            }
        };
        self.tab_digit_accumulator = next_accum;

        let active_denom = self.vim_controller.active_denom();
        let active_dur = duration_from_denom_and_dots(active_denom, 0);

        let mutated_midi = {
            let tab = self.active_tab_mut();
            let p_idx = tab.selection.part_idx;
            let m_idx = tab.selection.measure_idx;
            let v_idx = tab.selection.voice_idx;
            let Some(part) = tab.document.parts.get(p_idx) else {
                return;
            };
            let tuning = part.effective_string_tuning().to_vec();
            let capo = part.capo_fret;
            let key = tab.document.effective_key(p_idx, m_idx);
            let Some(measure) = part.measures.get(m_idx) else {
                return;
            };
            let measure_id = measure.id;
            let Some(ev) = tab.document.events.get(ev_id).cloned() else {
                return;
            };

            let pitch =
                FretPosition::new(active_str, fret).pitch_in_key_with_tuning(key, &tuning, capo);
            let mut new_note = NoteData::with_fret(pitch, active_str, fret, ev.tie_to_next);

            match &ev.kind {
                EventKind::Rest => {
                    let Some(voice) = measure.voices.get(v_idx) else {
                        return;
                    };
                    let Some(ev_pos) = voice.events.iter().position(|&id| id == ev_id) else {
                        return;
                    };
                    if ev.duration > active_dur {
                        let mut specs = Vec::with_capacity(voice.events.len() + 3);
                        for (idx, &eid) in voice.events.iter().enumerate() {
                            if idx == ev_pos {
                                specs.push(VoiceEventSpec::simple(
                                    Some(eid),
                                    active_dur,
                                    0,
                                    EventKind::Note(new_note),
                                ));
                                let rem = ev.duration - active_dur;
                                for (atom, dots) in split_duration_into_standard_atoms(rem) {
                                    specs.push(VoiceEventSpec::simple(
                                        None,
                                        atom,
                                        dots,
                                        EventKind::Rest,
                                    ));
                                }
                            } else if let Some(other) = tab.document.events.get(eid) {
                                specs.push(VoiceEventSpec {
                                    preserve_id: Some(eid),
                                    duration: other.duration,
                                    dots: other.dots,
                                    kind: other.kind.clone(),
                                    tie_to_next: Some(other.tie_to_next),
                                    slur: Some(other.slur),
                                    articulations: Some(other.articulations),
                                    ornaments: Some(other.ornaments),
                                    grace_notes: Some(other.grace_notes.clone()),
                                    dynamic: Some(other.dynamic),
                                });
                            }
                        }
                        let tx = ScoreTransaction::new(
                            format!("TAB {active_str}:{fret}"),
                            EditOrigin::CanvasInteraction,
                            vec![ScoreOp::PatchMeasureVoice {
                                measure: measure_id,
                                voice_idx: v_idx,
                                specs,
                            }],
                        );
                        tab.apply_transaction(tx).then_some(pitch.to_midi())
                    } else {
                        let tx = ScoreTransaction::new(
                            format!("TAB {active_str}:{fret}"),
                            EditOrigin::CanvasInteraction,
                            vec![ScoreOp::MutateEventKind {
                                measure: measure_id,
                                event: ev_id,
                                new_kind: EventKind::Note(new_note),
                            }],
                        );
                        tab.apply_transaction(tx).then_some(pitch.to_midi())
                    }
                }
                EventKind::Note(existing) => {
                    let resolved = resolve_guitar_tab_frets_for_tuning(&[*existing], &tuning, capo);
                    let existing_str = resolved.first().map(|fp| fp.string).unwrap_or(active_str);
                    let new_kind = if existing_str == active_str {
                        new_note.technique = existing.technique;
                        new_note.technique.dead_note = false;
                        new_note.tie_to_next = existing.tie_to_next;
                        EventKind::Note(new_note)
                    } else {
                        let mut ex = *existing;
                        if ex.fretted.is_none() {
                            if let Some(fp) = resolved.first().copied() {
                                ex.fretted = Some(fp);
                            }
                        }
                        let mut notes = vec![ex, new_note];
                        notes.sort_by_key(|n| {
                            std::cmp::Reverse(n.fretted.map(|f| f.string).unwrap_or(6))
                        });
                        EventKind::Chord(notes)
                    };
                    let tx = ScoreTransaction::new(
                        format!("TAB {active_str}:{fret}"),
                        EditOrigin::CanvasInteraction,
                        vec![ScoreOp::MutateEventKind {
                            measure: measure_id,
                            event: ev_id,
                            new_kind,
                        }],
                    );
                    tab.apply_transaction(tx).then_some(pitch.to_midi())
                }
                EventKind::Chord(existing_notes) => {
                    let resolved =
                        resolve_guitar_tab_frets_for_tuning(existing_notes, &tuning, capo);
                    let mut next_notes = Vec::with_capacity(existing_notes.len() + 1);
                    let mut replaced = false;
                    for (nd, fp) in existing_notes.iter().zip(resolved) {
                        if fp.string == active_str {
                            new_note.technique = nd.technique;
                            new_note.technique.dead_note = false;
                            new_note.tie_to_next = nd.tie_to_next;
                            next_notes.push(new_note);
                            replaced = true;
                        } else {
                            let mut kept = *nd;
                            if kept.fretted.is_none() {
                                kept.fretted = Some(fp);
                            }
                            next_notes.push(kept);
                        }
                    }
                    if !replaced {
                        next_notes.push(new_note);
                    }
                    next_notes.sort_by_key(|n| {
                        std::cmp::Reverse(n.fretted.map(|f| f.string).unwrap_or(6))
                    });
                    let tx = ScoreTransaction::new(
                        format!("TAB {active_str}:{fret}"),
                        EditOrigin::CanvasInteraction,
                        vec![ScoreOp::MutateEventKind {
                            measure: measure_id,
                            event: ev_id,
                            new_kind: EventKind::Chord(next_notes),
                        }],
                    );
                    tab.apply_transaction(tx).then_some(pitch.to_midi())
                }
            }
        };

        if let Some(midi) = mutated_midi {
            self.sync_after_mutation(window);
            self.preview_active_note(midi);
            if self.authoring_mode != AuthoringMode::VimStep {
                self.sync_ribbon_highlighting_selected_event(false, window, cx);
            }
            cx.notify();
        }
    }

    fn shift_tab_fret_on_active_string(
        &mut self,
        delta: i8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ev_id) = self.active_selected_event_id() else {
            return;
        };
        let active_str = self.active_tab_string;
        let preview_midi = {
            let tab = self.active_tab_mut();
            let p_idx = tab.selection.part_idx;
            let m_idx = tab.selection.measure_idx;
            let Some(part) = tab.document.parts.get(p_idx) else {
                return;
            };
            let tuning = part.effective_string_tuning().to_vec();
            let capo = part.capo_fret;
            let key = tab.document.effective_key(p_idx, m_idx);
            let Some(measure_id) = part.measures.get(m_idx).map(|m| m.id) else {
                return;
            };
            let Some(ev) = tab.document.events.get(ev_id).cloned() else {
                return;
            };
            let shift_one = |nd: NoteData, fp: FretPosition| -> NoteData {
                let next_fret = (fp.fret as i16 + delta as i16).clamp(0, 29) as u8;
                let mut out = nd;
                out.fretted = Some(FretPosition::new(fp.string, next_fret));
                out.pitch = FretPosition::new(fp.string, next_fret)
                    .pitch_in_key_with_tuning(key, &tuning, capo);
                out.accidental_override = None;
                out
            };
            let (new_kind, preview) = match &ev.kind {
                EventKind::Rest => return,
                EventKind::Note(nd) => {
                    let fp = resolve_guitar_tab_frets_for_tuning(&[*nd], &tuning, capo)[0];
                    let shifted = shift_one(*nd, fp);
                    (EventKind::Note(shifted), shifted.pitch.to_midi())
                }
                EventKind::Chord(notes) => {
                    let fps = resolve_guitar_tab_frets_for_tuning(notes, &tuning, capo);
                    let has_active = fps.iter().any(|fp| fp.string == active_str);
                    let mut out = Vec::with_capacity(notes.len());
                    let mut pv = notes[0].pitch.to_midi();
                    for (&nd, fp) in notes.iter().zip(fps) {
                        if !has_active || fp.string == active_str {
                            let s = shift_one(nd, fp);
                            pv = s.pitch.to_midi();
                            out.push(s);
                        } else {
                            out.push(nd);
                        }
                    }
                    (EventKind::Chord(out), pv)
                }
            };
            let tx = ScoreTransaction::new(
                "Shift TAB fret",
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::MutateEventKind {
                    measure: measure_id,
                    event: ev_id,
                    new_kind,
                }],
            );
            tab.apply_transaction(tx).then_some(preview)
        };
        if let Some(midi) = preview_midi {
            self.sync_after_mutation(window);
            self.preview_active_note(midi);
            if self.authoring_mode != AuthoringMode::VimStep {
                self.sync_ribbon_highlighting_selected_event(false, window, cx);
            }
            cx.notify();
        }
    }

    fn delete_tab_note_on_active_string(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ev_id) = self.active_selected_event_id() else {
            return;
        };
        let active_str = self.active_tab_string;
        let removed_one = {
            let tab = self.active_tab_mut();
            let p_idx = tab.selection.part_idx;
            let m_idx = tab.selection.measure_idx;
            let Some(part) = tab.document.parts.get(p_idx) else {
                return;
            };
            let tuning = part.effective_string_tuning().to_vec();
            let capo = part.capo_fret;
            let Some(measure_id) = part.measures.get(m_idx).map(|m| m.id) else {
                return;
            };
            let Some(ev) = tab.document.events.get(ev_id).cloned() else {
                return;
            };
            if let EventKind::Chord(notes) = &ev.kind {
                if notes.len() > 1 {
                    let fps = resolve_guitar_tab_frets_for_tuning(notes, &tuning, capo);
                    if fps.iter().any(|fp| fp.string == active_str) {
                        let remaining: Vec<NoteData> = notes
                            .iter()
                            .zip(fps)
                            .filter_map(|(&nd, fp)| (fp.string != active_str).then_some(nd))
                            .collect();
                        let new_kind = match remaining.len() {
                            0 => EventKind::Rest,
                            1 => EventKind::Note(remaining[0]),
                            _ => EventKind::Chord(remaining),
                        };
                        let tx = ScoreTransaction::new(
                            format!("Clear TAB string {active_str}"),
                            EditOrigin::CanvasInteraction,
                            vec![ScoreOp::MutateEventKind {
                                measure: measure_id,
                                event: ev_id,
                                new_kind,
                            }],
                        );
                        tab.apply_transaction(tx)
                    } else {
                        false
                    }
                } else {
                    false
                }
            } else {
                false
            }
        };
        if removed_one {
            self.sync_after_mutation(window);
            if self.authoring_mode != AuthoringMode::VimStep {
                self.sync_ribbon_highlighting_selected_event(false, window, cx);
            }
            cx.notify();
        } else {
            self.clear_selection_to_rest(window, cx);
        }
    }

    fn toggle_tab_technique_key(
        &mut self,
        key_ch: char,
        shift: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ev_id) = self.active_selected_event_id() else {
            return;
        };
        let active_str = self.active_tab_string;
        let mutated = {
            let tab = self.active_tab_mut();
            let p_idx = tab.selection.part_idx;
            let m_idx = tab.selection.measure_idx;
            let v_idx = tab.selection.voice_idx;
            let Some(part) = tab.document.parts.get(p_idx) else {
                return;
            };
            let tuning = part.effective_string_tuning().to_vec();
            let capo = part.capo_fret;
            let key = tab.document.effective_key(p_idx, m_idx);
            let Some(measure) = part.measures.get(m_idx) else {
                return;
            };
            let measure_id = measure.id;
            let Some(ev) = tab.document.events.get(ev_id).cloned() else {
                return;
            };

            let next_ev_id = measure.voices.get(v_idx).and_then(|v| {
                v.events
                    .iter()
                    .position(|&id| id == ev_id)
                    .and_then(|pos| v.events.get(pos + 1).copied())
            });

            if matches!(ev.kind, EventKind::Rest) {
                if key_ch == 'x' {
                    let pitch = FretPosition::new(active_str, 0)
                        .pitch_in_key_with_tuning(key, &tuning, capo);
                    let mut nd = NoteData::with_fret(pitch, active_str, 0, false);
                    nd.technique.dead_note = true;
                    let tx = ScoreTransaction::new(
                        "Insert TAB dead note",
                        EditOrigin::CanvasInteraction,
                        vec![ScoreOp::MutateEventKind {
                            measure: measure_id,
                            event: ev_id,
                            new_kind: EventKind::Note(nd),
                        }],
                    );
                    tab.apply_transaction(tx)
                } else {
                    false
                }
            } else {
                let (note_idx, mut tech) = match &ev.kind {
                    EventKind::Note(n) => (0usize, n.technique),
                    EventKind::Chord(ns) => {
                        let fps = resolve_guitar_tab_frets_for_tuning(ns, &tuning, capo);
                        let idx = fps
                            .iter()
                            .position(|fp| fp.string == active_str)
                            .unwrap_or(0);
                        (idx, ns[idx].technique)
                    }
                    EventKind::Rest => unreachable!(),
                };
                let mut ops = Vec::new();
                match key_ch {
                    'b' => {
                        if shift {
                            tech.bend_release = !tech.bend_release;
                            if tech.bend_release && tech.bend_quarter_tones == 0 {
                                tech.bend_quarter_tones = 4;
                            }
                        } else {
                            tech.bend_quarter_tones = match tech.bend_quarter_tones {
                                0 => 2,
                                1..=2 => 4,
                                3..=4 => 6,
                                _ => {
                                    tech.bend_release = false;
                                    0
                                }
                            };
                        }
                        ops.push(ScoreOp::SetNoteGuitarTechnique {
                            measure: measure_id,
                            event: ev_id,
                            note_idx,
                            technique: tech,
                        });
                    }
                    's' => {
                        tech.slide = match tech.slide {
                            None => Some(GuitarSlideKind::LegatoUp),
                            Some(GuitarSlideKind::LegatoUp | GuitarSlideKind::ShiftUp) => {
                                Some(GuitarSlideKind::LegatoDown)
                            }
                            Some(GuitarSlideKind::LegatoDown | GuitarSlideKind::ShiftDown) => None,
                        };
                        ops.push(ScoreOp::SetNoteGuitarTechnique {
                            measure: measure_id,
                            event: ev_id,
                            note_idx,
                            technique: tech,
                        });
                    }
                    'x' => {
                        tech.dead_note = !tech.dead_note;
                        ops.push(ScoreOp::SetNoteGuitarTechnique {
                            measure: measure_id,
                            event: ev_id,
                            note_idx,
                            technique: tech,
                        });
                    }
                    'o' => {
                        tech.harmonic = if tech.harmonic.is_some() {
                            None
                        } else {
                            Some(GuitarHarmonicKind::Natural)
                        };
                        ops.push(ScoreOp::SetNoteGuitarTechnique {
                            measure: measure_id,
                            event: ev_id,
                            note_idx,
                            technique: tech,
                        });
                    }
                    'h' => {
                        let enable = !tech.hammer_pull;
                        tech.hammer_pull = enable;
                        ops.push(ScoreOp::SetNoteGuitarTechnique {
                            measure: measure_id,
                            event: ev_id,
                            note_idx,
                            technique: tech,
                        });
                        let next_slur = if enable {
                            match ev.slur {
                                SlurRole::End | SlurRole::StartAndEnd => SlurRole::StartAndEnd,
                                _ => SlurRole::Start,
                            }
                        } else {
                            match ev.slur {
                                SlurRole::StartAndEnd => SlurRole::End,
                                SlurRole::Start => SlurRole::None,
                                other => other,
                            }
                        };
                        ops.push(ScoreOp::SetEventSlur {
                            measure: measure_id,
                            event: ev_id,
                            slur: next_slur,
                        });
                        if let Some(nid) = next_ev_id {
                            if let Some(nev) = tab.document.events.get(nid) {
                                let target_slur = if enable {
                                    match nev.slur {
                                        SlurRole::Start | SlurRole::StartAndEnd => {
                                            SlurRole::StartAndEnd
                                        }
                                        _ => SlurRole::End,
                                    }
                                } else {
                                    match nev.slur {
                                        SlurRole::StartAndEnd => SlurRole::Start,
                                        SlurRole::End => SlurRole::None,
                                        other => other,
                                    }
                                };
                                ops.push(ScoreOp::SetEventSlur {
                                    measure: measure_id,
                                    event: nid,
                                    slur: target_slur,
                                });
                            }
                        }
                    }
                    'm' => {
                        let enable = !tech.palm_mute;
                        let count = match &ev.kind {
                            EventKind::Note(_) => 1,
                            EventKind::Chord(ns) => ns.len(),
                            EventKind::Rest => 0,
                        };
                        for idx in 0..count {
                            let mut t: GuitarTechnique = match &ev.kind {
                                EventKind::Note(n) => n.technique,
                                EventKind::Chord(ns) => ns[idx].technique,
                                EventKind::Rest => GuitarTechnique::default(),
                            };
                            t.palm_mute = enable;
                            ops.push(ScoreOp::SetNoteGuitarTechnique {
                                measure: measure_id,
                                event: ev_id,
                                note_idx: idx,
                                technique: t,
                            });
                        }
                    }
                    'v' => {
                        tech.vibrato = !tech.vibrato;
                        ops.push(ScoreOp::SetNoteGuitarTechnique {
                            measure: measure_id,
                            event: ev_id,
                            note_idx,
                            technique: tech,
                        });
                    }
                    't' => {
                        tech.tap = !tech.tap;
                        ops.push(ScoreOp::SetNoteGuitarTechnique {
                            measure: measure_id,
                            event: ev_id,
                            note_idx,
                            technique: tech,
                        });
                    }
                    'g' => {
                        tech.ghost_note = !tech.ghost_note;
                        ops.push(ScoreOp::SetNoteGuitarTechnique {
                            measure: measure_id,
                            event: ev_id,
                            note_idx,
                            technique: tech,
                        });
                    }
                    'l' => {
                        let enable = !tech.let_ring;
                        let count = match &ev.kind {
                            EventKind::Note(_) => 1,
                            EventKind::Chord(ns) => ns.len(),
                            EventKind::Rest => 0,
                        };
                        for idx in 0..count {
                            let mut t: GuitarTechnique = match &ev.kind {
                                EventKind::Note(n) => n.technique,
                                EventKind::Chord(ns) => ns[idx].technique,
                                EventKind::Rest => GuitarTechnique::default(),
                            };
                            t.let_ring = enable;
                            ops.push(ScoreOp::SetNoteGuitarTechnique {
                                measure: measure_id,
                                event: ev_id,
                                note_idx: idx,
                                technique: t,
                            });
                        }
                    }
                    'd' | 'u' => {
                        let target_dir = if key_ch == 'd' {
                            GuitarBrushDirection::Down
                        } else {
                            GuitarBrushDirection::Up
                        };
                        let next_brush = if tech.brush == Some(target_dir) {
                            None
                        } else {
                            Some(target_dir)
                        };
                        let count = match &ev.kind {
                            EventKind::Note(_) => 1,
                            EventKind::Chord(ns) => ns.len(),
                            EventKind::Rest => 0,
                        };
                        for idx in 0..count {
                            let mut t: GuitarTechnique = match &ev.kind {
                                EventKind::Note(n) => n.technique,
                                EventKind::Chord(ns) => ns[idx].technique,
                                EventKind::Rest => GuitarTechnique::default(),
                            };
                            t.brush = next_brush;
                            ops.push(ScoreOp::SetNoteGuitarTechnique {
                                measure: measure_id,
                                event: ev_id,
                                note_idx: idx,
                                technique: t,
                            });
                        }
                    }
                    _ => {}
                }
                if ops.is_empty() {
                    false
                } else {
                    let tx = ScoreTransaction::new(
                        format!("Toggle TAB technique '{key_ch}'"),
                        EditOrigin::CanvasInteraction,
                        ops,
                    );
                    tab.apply_transaction(tx)
                }
            }
        };
        if mutated {
            self.sync_after_mutation(window);
            if self.authoring_mode != AuthoringMode::VimStep {
                self.sync_ribbon_highlighting_selected_event(false, window, cx);
            }
            cx.notify();
        }
    }

    // -------------------------------------------------------------------------
    // Direct Canvas Drum Kit Voice Entry & Ghost Notes (Clef::Percussion)
    // -------------------------------------------------------------------------

    fn toggle_drum_voice_on_selected(
        &mut self,
        drum_midi: u8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ev_id) = self.active_selected_event_id() else {
            return;
        };
        let active_denom = self.vim_controller.active_denom();
        let active_dur = duration_from_denom_and_dots(active_denom, 0);
        let drum_pitch = Pitch::from_midi_with_key(drum_midi, KeySignature::new(0));

        let (mutated, added) = {
            let tab = self.active_tab_mut();
            let p_idx = tab.selection.part_idx;
            let m_idx = tab.selection.measure_idx;
            let v_idx = tab.selection.voice_idx;
            let Some(measure) = tab
                .document
                .parts
                .get(p_idx)
                .and_then(|p| p.measures.get(m_idx))
            else {
                return;
            };
            let measure_id = measure.id;
            let Some(ev) = tab.document.events.get(ev_id).cloned() else {
                return;
            };

            match &ev.kind {
                EventKind::Rest => {
                    let Some(voice) = measure.voices.get(v_idx) else {
                        return;
                    };
                    let Some(ev_pos) = voice.events.iter().position(|&id| id == ev_id) else {
                        return;
                    };
                    let new_note = NoteData::new(drum_pitch);
                    let applied = if ev.duration > active_dur {
                        let mut specs = Vec::with_capacity(voice.events.len() + 3);
                        for (idx, &eid) in voice.events.iter().enumerate() {
                            if idx == ev_pos {
                                specs.push(VoiceEventSpec::simple(
                                    Some(eid),
                                    active_dur,
                                    0,
                                    EventKind::Note(new_note),
                                ));
                                let rem = ev.duration - active_dur;
                                for (atom, dots) in split_duration_into_standard_atoms(rem) {
                                    specs.push(VoiceEventSpec::simple(
                                        None,
                                        atom,
                                        dots,
                                        EventKind::Rest,
                                    ));
                                }
                            } else if let Some(other) = tab.document.events.get(eid) {
                                specs.push(VoiceEventSpec {
                                    preserve_id: Some(eid),
                                    duration: other.duration,
                                    dots: other.dots,
                                    kind: other.kind.clone(),
                                    tie_to_next: Some(other.tie_to_next),
                                    slur: Some(other.slur),
                                    articulations: Some(other.articulations),
                                    ornaments: Some(other.ornaments),
                                    grace_notes: Some(other.grace_notes.clone()),
                                    dynamic: Some(other.dynamic),
                                });
                            }
                        }
                        tab.apply_transaction(ScoreTransaction::new(
                            format!("Drum hit MIDI {drum_midi}"),
                            EditOrigin::CanvasInteraction,
                            vec![ScoreOp::PatchMeasureVoice {
                                measure: measure_id,
                                voice_idx: v_idx,
                                specs,
                            }],
                        ))
                    } else {
                        tab.apply_transaction(ScoreTransaction::new(
                            format!("Drum hit MIDI {drum_midi}"),
                            EditOrigin::CanvasInteraction,
                            vec![ScoreOp::MutateEventKind {
                                measure: measure_id,
                                event: ev_id,
                                new_kind: EventKind::Note(new_note),
                            }],
                        ))
                    };
                    (applied, true)
                }
                EventKind::Note(existing) => {
                    let (new_kind, was_added) = if existing.pitch.to_midi() == drum_midi {
                        (EventKind::Rest, false)
                    } else {
                        let mut notes = vec![*existing, NoteData::new(drum_pitch)];
                        notes.sort_by_key(|n| n.pitch.to_midi());
                        (EventKind::Chord(notes), true)
                    };
                    let applied = tab.apply_transaction(ScoreTransaction::new(
                        format!("Toggle drum MIDI {drum_midi}"),
                        EditOrigin::CanvasInteraction,
                        vec![ScoreOp::MutateEventKind {
                            measure: measure_id,
                            event: ev_id,
                            new_kind,
                        }],
                    ));
                    (applied, was_added)
                }
                EventKind::Chord(notes) => {
                    let has_voice = notes.iter().any(|n| n.pitch.to_midi() == drum_midi);
                    let (new_kind, was_added) = if has_voice {
                        let remaining: Vec<NoteData> = notes
                            .iter()
                            .copied()
                            .filter(|n| n.pitch.to_midi() != drum_midi)
                            .collect();
                        let kind = match remaining.len() {
                            0 => EventKind::Rest,
                            1 => EventKind::Note(remaining[0]),
                            _ => EventKind::Chord(remaining),
                        };
                        (kind, false)
                    } else {
                        let mut next = notes.clone();
                        next.push(NoteData::new(drum_pitch));
                        next.sort_by_key(|n| n.pitch.to_midi());
                        (EventKind::Chord(next), true)
                    };
                    let applied = tab.apply_transaction(ScoreTransaction::new(
                        format!("Toggle drum MIDI {drum_midi}"),
                        EditOrigin::CanvasInteraction,
                        vec![ScoreOp::MutateEventKind {
                            measure: measure_id,
                            event: ev_id,
                            new_kind,
                        }],
                    ));
                    (applied, was_added)
                }
            }
        };

        if mutated {
            self.sync_after_mutation(window);
            if added {
                self.audio.preview_note_on_channel(drum_midi, 9, 0);
            }
            if self.authoring_mode != AuthoringMode::VimStep {
                self.sync_ribbon_highlighting_selected_event(false, window, cx);
            }
            cx.notify();
        }
    }

    fn toggle_drum_ghost_on_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(ev_id) = self.active_selected_event_id() else {
            return;
        };
        let mutated = {
            let tab = self.active_tab_mut();
            let p_idx = tab.selection.part_idx;
            let m_idx = tab.selection.measure_idx;
            let Some(measure_id) = tab
                .document
                .parts
                .get(p_idx)
                .and_then(|p| p.measures.get(m_idx))
                .map(|m| m.id)
            else {
                return;
            };
            let Some(ev) = tab.document.events.get(ev_id).cloned() else {
                return;
            };
            let mut ops = Vec::new();
            match &ev.kind {
                EventKind::Rest => {}
                EventKind::Note(n) => {
                    let mut tech = n.technique;
                    tech.ghost_note = !tech.ghost_note;
                    ops.push(ScoreOp::SetNoteGuitarTechnique {
                        measure: measure_id,
                        event: ev_id,
                        note_idx: 0,
                        technique: tech,
                    });
                }
                EventKind::Chord(ns) => {
                    if let Some((sn_idx, sn)) =
                        ns.iter().enumerate().find(|(_, n)| n.pitch.to_midi() == 38)
                    {
                        let mut tech = sn.technique;
                        tech.ghost_note = !tech.ghost_note;
                        ops.push(ScoreOp::SetNoteGuitarTechnique {
                            measure: measure_id,
                            event: ev_id,
                            note_idx: sn_idx,
                            technique: tech,
                        });
                    } else {
                        let enable = !ns.iter().any(|n| n.technique.ghost_note);
                        for (idx, n) in ns.iter().enumerate() {
                            let mut tech = n.technique;
                            tech.ghost_note = enable;
                            ops.push(ScoreOp::SetNoteGuitarTechnique {
                                measure: measure_id,
                                event: ev_id,
                                note_idx: idx,
                                technique: tech,
                            });
                        }
                    }
                }
            }
            if ops.is_empty() {
                false
            } else {
                tab.apply_transaction(ScoreTransaction::new(
                    "Toggle drum ghost note",
                    EditOrigin::CanvasInteraction,
                    ops,
                ))
            }
        };
        if mutated {
            self.sync_after_mutation(window);
            if self.authoring_mode != AuthoringMode::VimStep {
                self.sync_ribbon_highlighting_selected_event(false, window, cx);
            }
            cx.notify();
        }
    }
}
