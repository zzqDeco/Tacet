use std::collections::HashMap;
use std::fs;
use std::path::PathBuf;
use std::sync::{Arc, Mutex};

use gpui::{
    actions, div, point, prelude::*, px, App, Bounds, Context, Entity, FocusHandle, Focusable,
    KeyBinding, KeyDownEvent, MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels,
    Point, Render, Window,
};
use tacet_audio::{AudioEngine, MidiInputBridge};
use tacet_authoring_api::{
    DialectContext, InlineSessionState, KeystrokeInput, ModalInputController, ScoreSelection,
    TextDialect,
};
use tacet_dialects::{DialectRegistry, VimStepController};
use tacet_engraving::{engrave_score, render_to_svg, EngravedScore, HitTarget, PointSp};
use tacet_format::{export_abc, to_tacet_string};
use tacet_ir::{DocumentHistory, EditOrigin, ScoreDocument, ScoreOp, ScoreTransaction};

use crate::inline_input::{InlineInputEvent, InlineTextInput};
use crate::score_canvas::ScoreSystemElement;
use crate::theme::StudioTheme;

actions!(
    tacet_studio,
    [
        CycleAuthoringMode,
        ToggleSourceView,
        CycleTheme,
        UndoAction,
        RedoAction,
        TogglePlayback,
        SaveTacetAction,
        ExportSvgAction,
        ZoomInAction,
        ZoomOutAction,
        ZoomResetAction,
        TransposeStepUp,
        TransposeStepDown,
        TransposeOctaveUp,
        TransposeOctaveDown,
        OpenInlineRibbon,
        AppendMeasureAction,
        DeleteLastMeasureAction,
    ]
);

pub fn bind_studio_keys(cx: &mut App) {
    cx.bind_keys([
        KeyBinding::new("cmd-d", CycleAuthoringMode, None),
        KeyBinding::new("cmd-/", ToggleSourceView, None),
        KeyBinding::new("cmd-t", CycleTheme, None),
        KeyBinding::new("cmd-z", UndoAction, None),
        KeyBinding::new("cmd-shift-z", RedoAction, None),
        KeyBinding::new("cmd-s", SaveTacetAction, None),
        KeyBinding::new("cmd-e", ExportSvgAction, None),
        KeyBinding::new("cmd-=", ZoomInAction, None),
        KeyBinding::new("cmd--", ZoomOutAction, None),
        KeyBinding::new("cmd-0", ZoomResetAction, None),
        KeyBinding::new("cmd-enter", TogglePlayback, None),
        KeyBinding::new("space", TogglePlayback, Some("TacetCanvas")),
        KeyBinding::new("enter", OpenInlineRibbon, Some("TacetCanvas")),
        KeyBinding::new("alt-up", TransposeStepUp, None),
        KeyBinding::new("alt-down", TransposeStepDown, None),
        KeyBinding::new("cmd-up", TransposeOctaveUp, None),
        KeyBinding::new("cmd-down", TransposeOctaveDown, None),
        KeyBinding::new("cmd-shift-m", AppendMeasureAction, None),
        KeyBinding::new("cmd-shift-backspace", DeleteLastMeasureAction, None),
    ]);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum AuthoringMode {
    LilyRelative,
    JianpuMovableDo,
    VimStep,
}

impl AuthoringMode {
    pub fn next(self) -> Self {
        match self {
            Self::LilyRelative => Self::JianpuMovableDo,
            Self::JianpuMovableDo => Self::VimStep,
            Self::VimStep => Self::LilyRelative,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Self::LilyRelative => "Lily-Relative",
            Self::JianpuMovableDo => "Jianpu 首调",
            Self::VimStep => "Vim / Step",
        }
    }

    pub fn dialect_id(self) -> Option<&'static str> {
        match self {
            Self::LilyRelative => Some("lily-relative"),
            Self::JianpuMovableDo => Some("jianpu-movable-do"),
            Self::VimStep => None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SamplePreset {
    BlankScore,
    AutumnLeaves,
    OdeToJoy,
    MinuetTwoPart,
}

struct ActiveNoteDrag {
    part_idx: usize,
    measure_idx: usize,
    event_id: tacet_ir::EventId,
    start_y_px: f32,
    initial_pitch: tacet_ir::Pitch,
    last_steps_delta: i32,
}

/// Top-level Tacet GPUI Studio View.
pub struct TacetStudio {
    pub(crate) canvas_focus: FocusHandle,
    pub(crate) document: ScoreDocument,
    doc_revision: u64,
    pub(crate) history: DocumentHistory,
    file_path: Option<PathBuf>,

    registry: DialectRegistry,
    pub(crate) authoring_mode: AuthoringMode,
    pub(crate) downstream_compensation: bool,
    vim_controller: VimStepController,
    pub(crate) selection: ScoreSelection,

    pub(crate) ribbon_open: bool,
    pub(crate) source_view_mode: bool,
    inline_session: Option<InlineSessionState>,
    pub(crate) inline_input: Entity<InlineTextInput>,
    inline_cursor_byte: usize,

    pub(crate) theme: StudioTheme,
    pub(crate) px_per_sp: f32,
    engraved_cache: Option<(u64, StudioTheme, i32, Arc<EngravedScore>)>,
    pub(crate) system_origins: Arc<Mutex<HashMap<usize, Bounds<Pixels>>>>,
    active_drag: Option<ActiveNoteDrag>,

    pub(crate) audio: AudioEngine,
    midi: MidiInputBridge,
    pub(crate) status_toast: String,
    pub(crate) active_preset: Option<SamplePreset>,
}

impl TacetStudio {
    pub fn new(
        initial_doc: ScoreDocument,
        file_path: Option<PathBuf>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        Self::new_with_options(initial_doc, file_path, false, window, cx)
    }

    pub fn new_with_options(
        initial_doc: ScoreDocument,
        file_path: Option<PathBuf>,
        headless_audio: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let theme = StudioTheme::ClassicEngraving;
        let inline_input = cx.new(|cx| InlineTextInput::new(cx, theme));
        cx.subscribe_in(
            &inline_input,
            window,
            |this, _entity, event: &InlineInputEvent, window, cx| {
                this.handle_inline_event(event.clone(), window, cx);
            },
        )
        .detach();

        let registry = DialectRegistry::with_builtins();
        let audio = if headless_audio {
            AudioEngine::new_headless()
        } else {
            AudioEngine::new()
        };
        let midi = MidiInputBridge::try_connect_first();
        let midi_status = midi
            .port_name
            .as_ref()
            .map(|n| format!("MIDI: {n}"))
            .unwrap_or_else(|| "MIDI: none".to_owned());

        let mut studio = Self {
            canvas_focus: cx.focus_handle(),
            document: initial_doc,
            doc_revision: 1,
            history: DocumentHistory::default(),
            file_path,
            registry,
            authoring_mode: AuthoringMode::LilyRelative,
            downstream_compensation: true,
            vim_controller: VimStepController::default(),
            selection: ScoreSelection::default(),
            ribbon_open: true,
            source_view_mode: false,
            inline_session: None,
            inline_input,
            inline_cursor_byte: 0,
            theme,
            px_per_sp: 11.5,
            engraved_cache: None,
            system_origins: Arc::new(Mutex::new(HashMap::new())),
            active_drag: None,
            audio,
            midi,
            status_toast: format!(
                "Ready · {midi_status} · Type notes live or press Cmd+Enter to play"
            ),
            active_preset: Some(SamplePreset::AutumnLeaves),
        };
        studio.reopen_inline_session(window, cx, true);
        studio
    }

    fn active_text_dialect(&self) -> Option<Arc<dyn TextDialect>> {
        self.authoring_mode
            .dialect_id()
            .and_then(|id| self.registry.get_text_dialect(id))
    }

    fn bump_doc_revision(&mut self) {
        self.doc_revision = self.doc_revision.wrapping_add(1);
    }

    pub(crate) fn ensure_engraved(&mut self, viewport_w_px: f32) -> Arc<EngravedScore> {
        let width_sp = ((viewport_w_px - 108.0).max(460.0)) / self.px_per_sp;
        let quantized = (width_sp * 2.0).round() as i32;
        if let Some((rev, th, q, ref cached)) = self.engraved_cache {
            if rev == self.doc_revision && th == self.theme && q == quantized {
                return cached.clone();
            }
        }
        let engraved = Arc::new(engrave_score(
            &self.document,
            self.theme.music_font_theme(),
            width_sp,
        ));
        self.engraved_cache = Some((self.doc_revision, self.theme, quantized, engraved.clone()));
        engraved
    }

    fn reopen_inline_session(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        focus_input: bool,
    ) {
        let Some(dialect) = self.active_text_dialect() else {
            self.inline_session = None;
            return;
        };
        let session = InlineSessionState::open(
            dialect.as_ref(),
            &self.document,
            self.selection.part_idx,
            self.selection.measure_idx,
            self.selection.voice_idx,
            self.downstream_compensation,
        );
        if let Some(sess) = session {
            let cursor_pos = self
                .selection
                .event_idx
                .and_then(|ei| sess.parsed.span_for_event_index(ei))
                .map(|r| r.start)
                .unwrap_or(sess.raw_buffer.len());
            let raw = sess.raw_buffer.clone();
            self.inline_cursor_byte = cursor_pos;
            self.inline_session = Some(sess);
            let mut focus_target = None;
            self.inline_input.update(cx, |input, cx| {
                input.theme = self.theme;
                input.set_text_and_cursor(raw, cursor_pos, window, cx);
                if focus_input {
                    focus_target = Some(input.focus_handle.clone());
                }
            });
            if let Some(fh) = focus_target {
                window.focus(&fh, cx);
            }
        }
    }

    fn sync_inline_from_ir(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialect) = self.active_text_dialect() else {
            return;
        };
        if let Some(sess) = &mut self.inline_session {
            sess.sync_from_external_ir(
                dialect.as_ref(),
                &self.document,
                self.downstream_compensation,
            );
            let raw = sess.raw_buffer.clone();
            let cursor = self
                .selection
                .event_idx
                .and_then(|ei| sess.parsed.span_for_event_index(ei))
                .map(|r| r.start)
                .unwrap_or(raw.len());
            self.inline_cursor_byte = cursor;
            self.inline_input.update(cx, |input, cx| {
                input.theme = self.theme;
                input.set_text_and_cursor(raw, cursor, window, cx);
            });
        }
    }

    fn handle_inline_event(
        &mut self,
        event: InlineInputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InlineInputEvent::TextEdited { text, cursor_byte } => {
                let Some(dialect) = self.active_text_dialect() else {
                    return;
                };
                if let Some(sess) = &mut self.inline_session {
                    let prev_comp = sess.compensation_applied_count;
                    let (final_text, final_cursor, tx_opt, preview_midi) = sess.apply_user_edit(
                        dialect.as_ref(),
                        &self.document,
                        text.clone(),
                        cursor_byte,
                        self.downstream_compensation,
                    );
                    let comp_triggered = sess.compensation_applied_count > prev_comp;
                    self.inline_cursor_byte = final_cursor;

                    // Sync selection event index to cursor token for live staff halo.
                    if let Some(ev_idx) = sess.parsed.event_index_for_cursor(final_cursor) {
                        self.selection.event_idx = Some(ev_idx);
                    }

                    // If downstream octave compensation rewrote a successor token, update the input text!
                    if final_text != text {
                        self.inline_input.update(cx, |input, cx| {
                            input.set_text_and_cursor(final_text, final_cursor, window, cx);
                        });
                    }
                    if comp_triggered {
                        self.status_toast =
                            "Downstream octave guard compensated successor token".to_owned();
                    }

                    if let Some(tx) = tx_opt {
                        if self.history.apply(&mut self.document, tx).is_ok() {
                            self.bump_doc_revision();
                        }
                    }
                    if let Some(midi) = preview_midi {
                        self.audio.preview_note(midi);
                    }
                }
                cx.notify();
            }
            InlineInputEvent::CursorMoved { cursor_byte } => {
                self.inline_cursor_byte = cursor_byte;
                if let Some(sess) = &self.inline_session {
                    if let Some(ev_idx) = sess.parsed.event_index_for_cursor(cursor_byte) {
                        self.selection.event_idx = Some(ev_idx);
                    }
                }
                cx.notify();
            }
            InlineInputEvent::RequestNextMeasure => {
                let max_m = self.document.measure_count().saturating_sub(1);
                if self.selection.measure_idx < max_m {
                    self.selection.measure_idx += 1;
                } else {
                    // Auto-append a new measure when hitting Tab/`|` on the final bar!
                    let _ = self.history.apply(
                        &mut self.document,
                        ScoreTransaction::new(
                            "Append measure",
                            EditOrigin::DialectBuffer,
                            vec![ScoreOp::AppendEmptyMeasure],
                        ),
                    );
                    self.bump_doc_revision();
                    self.selection.measure_idx = self.document.measure_count().saturating_sub(1);
                }
                self.selection.event_idx = Some(0);
                self.reopen_inline_session(window, cx, true);
                cx.notify();
            }
            InlineInputEvent::RequestPrevMeasure => {
                if self.selection.measure_idx > 0 {
                    self.selection.measure_idx -= 1;
                    self.selection.event_idx = Some(0);
                    self.reopen_inline_session(window, cx, true);
                    cx.notify();
                }
            }
            InlineInputEvent::RequestDismiss => {
                self.ribbon_open = false;
                window.focus(&self.canvas_focus, cx);
                cx.notify();
            }
        }
    }

    pub(crate) fn set_authoring_mode(
        &mut self,
        mode: AuthoringMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.authoring_mode = mode;
        if mode == AuthoringMode::VimStep {
            self.ribbon_open = false;
            window.focus(&self.canvas_focus, cx);
            self.status_toast =
                "Switched to Vim / Step mode (h/l move, j/k transpose, a-g enter notes, 1/2/4/8 duration)".to_owned();
        } else {
            self.ribbon_open = true;
            self.reopen_inline_session(window, cx, !self.source_view_mode);
            self.status_toast = format!("Switched authoring dialect -> {}", mode.label());
        }
        cx.notify();
    }

    pub(crate) fn load_preset(
        &mut self,
        preset: SamplePreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.audio.stop();
        self.document = match preset {
            SamplePreset::BlankScore => ScoreDocument::sample_blank_lead_sheet(),
            SamplePreset::AutumnLeaves => ScoreDocument::sample_autumn_leaves_etude(),
            SamplePreset::OdeToJoy => ScoreDocument::sample_ode_to_joy(),
            SamplePreset::MinuetTwoPart => ScoreDocument::sample_minuet_two_part(),
        };
        self.active_preset = Some(preset);
        self.file_path = None;
        self.history.clear();
        self.selection = ScoreSelection::default();
        self.bump_doc_revision();
        let should_focus = !self.source_view_mode && self.authoring_mode != AuthoringMode::VimStep;
        self.reopen_inline_session(window, cx, should_focus);
        self.status_toast = format!("Loaded \"{}\"", self.document.meta.title);
        cx.notify();
    }

    pub(crate) fn delete_last_measure(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.document.measure_count() <= 1 {
            self.status_toast = "Score must keep at least 1 measure".to_owned();
            cx.notify();
            return;
        }
        if self
            .history
            .apply(
                &mut self.document,
                ScoreTransaction::new(
                    "Delete last measure",
                    EditOrigin::CanvasInteraction,
                    vec![ScoreOp::DeleteLastMeasure],
                ),
            )
            .is_ok()
        {
            let max_idx = self.document.measure_count().saturating_sub(1);
            if self.selection.measure_idx > max_idx {
                self.selection.measure_idx = max_idx;
                self.selection.event_idx = Some(0);
            }
            self.bump_doc_revision();
            if self.authoring_mode != AuthoringMode::VimStep {
                self.reopen_inline_session(window, cx, self.ribbon_open && !self.source_view_mode);
            }
            self.status_toast = format!(
                "Removed last bar ({} measures remaining)",
                self.document.measure_count()
            );
            cx.notify();
        }
    }

    fn active_selected_event_id(&self) -> Option<tacet_ir::EventId> {
        let m = self
            .document
            .parts
            .get(self.selection.part_idx)?
            .measures
            .get(self.selection.measure_idx)?;
        let voice = m.voices.get(self.selection.voice_idx)?;
        voice.events.get(self.selection.event_idx?).copied()
    }

    fn transpose_selection(
        &mut self,
        steps: i32,
        octaves: i8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(measure) = self
            .document
            .parts
            .get(self.selection.part_idx)
            .and_then(|p| p.measures.get(self.selection.measure_idx))
        else {
            return;
        };
        let Some(ev_id) = self.active_selected_event_id() else {
            return;
        };
        let Some(pitch) = self
            .document
            .events
            .get(ev_id)
            .and_then(|e| e.kind.primary_pitch())
        else {
            return;
        };
        let key = self
            .document
            .effective_key(self.selection.part_idx, self.selection.measure_idx);
        let new_pitch = if octaves != 0 {
            pitch.transpose_octaves(octaves)
        } else {
            pitch.transpose_diatonic(steps, key)
        };
        let tx = ScoreTransaction::new(
            format!("Transpose -> {new_pitch}"),
            EditOrigin::CanvasInteraction,
            vec![ScoreOp::MutatePitch {
                measure: measure.id,
                event: ev_id,
                note_idx: 0,
                new_pitch,
            }],
        );
        if self.history.apply(&mut self.document, tx).is_ok() {
            self.bump_doc_revision();
            self.audio.preview_note(new_pitch.to_midi());
            self.sync_inline_from_ir(window, cx);
            self.status_toast = format!("Transposed note -> {new_pitch}");
            cx.notify();
        }
    }

    pub(crate) fn toggle_playback(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.audio.playback_snapshot().is_playing {
            self.audio.stop();
            self.status_toast = "Playback stopped".to_owned();
        } else {
            self.audio
                .play_score(&self.document, self.selection.measure_idx);
            self.status_toast = format!(
                "Playing from measure {} ({} BPM)",
                self.selection.measure_idx + 1,
                self.document.meta.initial_tempo_bpm
            );
            // Trigger immediate repaint; `TacetStudio::render` schedules subsequent
            // animation frames legally during DrawPhase::Prepaint while playing.
            window.refresh();
        }
        cx.notify();
    }

    fn default_export_dir() -> PathBuf {
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .map(|h| h.join("Downloads"))
            .filter(|d| d.is_dir())
            .unwrap_or_else(std::env::temp_dir)
    }

    fn save_tacet(&mut self, cx: &mut Context<Self>) {
        let dir = Self::default_export_dir();
        self.save_tacet_to_dir(&dir, cx);
    }

    pub(crate) fn save_tacet_to_dir(
        &mut self,
        dir: &std::path::Path,
        cx: &mut Context<Self>,
    ) -> Option<PathBuf> {
        let target = self.file_path.clone().unwrap_or_else(|| {
            let slug = self
                .document
                .meta
                .title
                .to_ascii_lowercase()
                .chars()
                .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
                .collect::<String>();
            dir.join(format!("{slug}.tacet"))
        });
        let result = match to_tacet_string(&self.document).and_then(|s| {
            fs::write(&target, s).map_err(|e| tacet_format::FormatError::Serialize(e.to_string()))
        }) {
            Ok(()) => {
                self.status_toast = format!("Saved .tacet -> {}", target.display());
                Some(target)
            }
            Err(err) => {
                self.status_toast = format!("Save failed: {err}");
                None
            }
        };
        cx.notify();
        result
    }

    fn export_svg(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let dir = Self::default_export_dir();
        self.export_svg_to_dir(&dir, window, cx);
    }

    pub(crate) fn export_svg_to_dir(
        &mut self,
        dir: &std::path::Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<PathBuf> {
        let vp_w: f32 = window.viewport_size().width.into();
        let engraved = self.ensure_engraved(vp_w);
        let svg = render_to_svg(&engraved, self.px_per_sp);
        let slug = self
            .document
            .meta
            .title
            .to_ascii_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect::<String>();
        let out_path = dir.join(format!("{slug}.svg"));
        let result = match fs::write(&out_path, svg) {
            Ok(()) => {
                self.status_toast = format!("Exported vector SVG -> {}", out_path.display());
                Some(out_path)
            }
            Err(err) => {
                self.status_toast = format!("SVG export failed: {err}");
                None
            }
        };
        cx.notify();
        result
    }

    fn export_abc_file(&mut self, cx: &mut Context<Self>) {
        let dir = Self::default_export_dir();
        self.export_abc_to_dir(&dir, cx);
    }

    pub(crate) fn export_abc_to_dir(
        &mut self,
        dir: &std::path::Path,
        cx: &mut Context<Self>,
    ) -> Option<PathBuf> {
        let abc = export_abc(&self.document);
        let slug = self
            .document
            .meta
            .title
            .to_ascii_lowercase()
            .chars()
            .map(|c| if c.is_ascii_alphanumeric() { c } else { '-' })
            .collect::<String>();
        let out_path = dir.join(format!("{slug}.abc"));
        let result = match fs::write(&out_path, abc) {
            Ok(()) => {
                self.status_toast = format!("Exported ABC -> {}", out_path.display());
                Some(out_path)
            }
            Err(err) => {
                self.status_toast = format!("ABC export failed: {err}");
                None
            }
        };
        cx.notify();
        result
    }

    fn handle_canvas_key_down(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.authoring_mode != AuthoringMode::VimStep {
            return;
        }
        let key_input = KeystrokeInput {
            key: ev.keystroke.key.clone(),
            shift: ev.keystroke.modifiers.shift,
            alt: ev.keystroke.modifiers.alt,
            cmd_or_ctrl: ev.keystroke.modifiers.platform || ev.keystroke.modifiers.control,
        };
        let outcome =
            self.vim_controller
                .handle_key(&key_input, &mut self.selection, &self.document);
        if outcome.handled {
            if let Some(tx) = outcome.transaction {
                if self.history.apply(&mut self.document, tx).is_ok() {
                    self.bump_doc_revision();
                }
            }
            if let Some(midi) = outcome.preview_midi {
                self.audio.preview_note(midi);
            }
            if let Some(hint) = outcome.status_hint {
                self.status_toast = hint;
            }
            cx.notify();
            let _ = window;
        }
    }

    fn handle_system_click(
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
        let Some(hit) = sys.hit_test(pt_sp) else {
            return;
        };

        match hit {
            HitTarget::Note {
                part_idx,
                measure_idx,
                voice_idx,
                event_idx,
                event_id,
                ..
            } => {
                self.selection = ScoreSelection {
                    part_idx,
                    measure_idx,
                    voice_idx,
                    event_idx: Some(event_idx),
                };
                if let Some(pitch) = self
                    .document
                    .events
                    .get(event_id)
                    .and_then(|e| e.kind.primary_pitch())
                {
                    self.audio.preview_note(pitch.to_midi());
                    self.active_drag = Some(ActiveNoteDrag {
                        part_idx,
                        measure_idx,
                        event_id,
                        start_y_px: f32::from(local_pos.y),
                        initial_pitch: pitch,
                        last_steps_delta: 0,
                    });
                    self.status_toast = format!(
                        "Selected M{} · {} (drag up/down or Alt+↑/↓ to transpose)",
                        measure_idx + 1,
                        pitch
                    );
                }
                if self.authoring_mode != AuthoringMode::VimStep {
                    self.ribbon_open = true;
                    self.reopen_inline_session(window, cx, true);
                } else {
                    window.focus(&self.canvas_focus, cx);
                }
            }
            HitTarget::Measure {
                part_idx,
                measure_idx,
                ..
            } => {
                self.selection = ScoreSelection {
                    part_idx,
                    measure_idx,
                    voice_idx: 0,
                    event_idx: Some(0),
                };
                if self.authoring_mode != AuthoringMode::VimStep {
                    self.ribbon_open = true;
                    self.reopen_inline_session(window, cx, true);
                } else {
                    window.focus(&self.canvas_focus, cx);
                }
            }
        }
        cx.notify();
    }

    fn handle_system_mouse_move(
        &mut self,
        local_pos: Point<Pixels>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(drag) = &mut self.active_drag else {
            return;
        };
        let dy_px = drag.start_y_px - f32::from(local_pos.y); // Upward drag = positive steps
        let steps_delta = (dy_px / (self.px_per_sp * 0.5)).round() as i32;
        if steps_delta == drag.last_steps_delta {
            return;
        }
        drag.last_steps_delta = steps_delta;
        let part_idx = drag.part_idx;
        let measure_idx = drag.measure_idx;
        let event_id = drag.event_id;
        let initial_pitch = drag.initial_pitch;

        let Some(measure) = self
            .document
            .parts
            .get(part_idx)
            .and_then(|p| p.measures.get(measure_idx))
        else {
            return;
        };
        let key = self.document.effective_key(part_idx, measure_idx);
        let new_pitch = initial_pitch.transpose_diatonic(steps_delta, key);
        let tx = ScoreTransaction::new(
            format!("Drag pitch -> {new_pitch}"),
            EditOrigin::CanvasInteraction,
            vec![ScoreOp::MutatePitch {
                measure: measure.id,
                event: event_id,
                note_idx: 0,
                new_pitch,
            }],
        );
        if self.history.apply(&mut self.document, tx).is_ok() {
            self.bump_doc_revision();
            self.audio.preview_note(new_pitch.to_midi());
            self.sync_inline_from_ir(window, cx);
            self.status_toast = format!("Dragged note -> {new_pitch}");
            cx.notify();
        }
    }

    fn poll_hardware_midi(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let incoming = self.midi.poll_note_ons();
        if incoming.is_empty() {
            return;
        }
        for (midi_pitch, velocity) in incoming {
            self.audio.preview_note(midi_pitch);
            let outcome = self.vim_controller.handle_midi_note_on(
                midi_pitch,
                velocity,
                &mut self.selection,
                &self.document,
            );
            if let Some(tx) = outcome.transaction {
                if self.history.apply(&mut self.document, tx).is_ok() {
                    self.bump_doc_revision();
                    self.sync_inline_from_ir(window, cx);
                    self.status_toast = format!("MIDI NoteIn ({midi_pitch}) entered");
                }
            }
        }
        cx.notify();
    }

    fn render_inline_ribbon(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.theme.palette();
        let dialect_badge = self
            .active_text_dialect()
            .map(|d| d.capabilities().short_badge)
            .unwrap_or("DIALECT");
        let supports_guard = self
            .active_text_dialect()
            .map(|d| d.capabilities().supports_downstream_compensation)
            .unwrap_or(false);

        let time = self
            .document
            .effective_time(self.selection.part_idx, self.selection.measure_idx);
        let key = self
            .document
            .effective_key(self.selection.part_idx, self.selection.measure_idx);

        let (beat_text, beat_color, diag_info) = if let Some(sess) = &self.inline_session {
            let (filled, expected, exact) = sess.beat_meter(time);
            let txt = if exact {
                format!("{filled:.1}/{expected:.0} ✓")
            } else {
                format!("{filled:.1}/{expected:.0}")
            };
            let color = if exact {
                palette.ok_fg
            } else {
                palette.warn_fg
            };
            let diag = sess.parsed.diagnostics.first().map(|d| {
                let is_err = d.severity == tacet_authoring_api::DiagnosticSeverity::Error;
                (d.message.clone(), is_err)
            });
            (txt, color, diag)
        } else {
            (String::new(), palette.text_muted, None)
        };

        let mut ribbon = div()
            .w_full()
            .mt_1()
            .mb_3()
            .px_3()
            .py_2()
            .rounded_lg()
            .bg(palette.chrome_bg)
            .border_1()
            .border_color(palette.ribbon_border.opacity(0.65))
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded_md()
                            .bg(palette.pill_active_bg)
                            .text_color(palette.pill_active_fg)
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(format!(
                                "{dialect_badge} · M{} ({} · 1={})",
                                self.selection.measure_idx + 1,
                                time,
                                key.display_name()
                            )),
                    )
                    .child(self.inline_input.clone())
                    .child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded_md()
                            .bg(palette.pill_bg)
                            .text_color(beat_color)
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(beat_text),
                    )
                    .when(supports_guard, |this| {
                        let guard_on = self.downstream_compensation;
                        this.child(
                            div()
                                .id("toggle-guard")
                                .px_2()
                                .py_0p5()
                                .rounded_md()
                                .cursor_pointer()
                                .bg(if guard_on {
                                    palette.accent_soft
                                } else {
                                    palette.pill_bg
                                })
                                .text_color(if guard_on {
                                    palette.accent
                                } else {
                                    palette.text_muted
                                })
                                .text_xs()
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        this.downstream_compensation =
                                            !this.downstream_compensation;
                                        this.status_toast = if this.downstream_compensation {
                                            "Downstream octave guard ENABLED".to_owned()
                                        } else {
                                            "Downstream octave guard DISABLED (pure relative)"
                                                .to_owned()
                                        };
                                        cx.notify();
                                    }),
                                )
                                .child(if guard_on {
                                    "Octave Guard ON"
                                } else {
                                    "Octave Guard OFF"
                                }),
                        )
                    })
                    .child(
                        div()
                            .id("ribbon-close")
                            .px_2()
                            .py_0p5()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(palette.pill_bg)
                            .text_color(palette.text_muted)
                            .text_xs()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    this.ribbon_open = false;
                                    window.focus(&this.canvas_focus, cx);
                                    cx.notify();
                                }),
                            )
                            .child("Esc"),
                    ),
            );

        if let Some((diag_text, is_err)) = diag_info {
            ribbon = ribbon.child(
                div()
                    .text_xs()
                    .text_color(if is_err {
                        palette.err_fg
                    } else {
                        palette.warn_fg
                    })
                    .px_1()
                    .child(diag_text),
            );
        } else {
            ribbon = ribbon.child(
                div()
                    .text_xs()
                    .text_color(palette.text_muted)
                    .px_1()
                    .child("Quick guide: type notes live (e.g. c4 d8 e f# g2) · | or Tab next bar · Shift+Tab prev · Cmd+Enter Play/Stop · Drag note or Alt+↑/↓ transpose"),
            );
        }
        ribbon
    }

    fn render_projected_source_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.theme.palette();
        let dialect = self
            .active_text_dialect()
            .unwrap_or_else(|| self.registry.get_text_dialect("lily-relative").unwrap());
        let caps = dialect.capabilities();

        let mut rows = Vec::new();
        for (p_idx, part) in self.document.parts.iter().enumerate() {
            rows.push(
                div()
                    .mt_3()
                    .mb_1()
                    .text_sm()
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(palette.accent)
                    .child(format!(
                        "Part {}: {} ({} clef)",
                        p_idx + 1,
                        part.name,
                        part.initial_clef.as_str()
                    ))
                    .into_any_element(),
            );
            for (m_idx, measure) in part.measures.iter().enumerate() {
                let ctx = DialectContext::from_document(
                    &self.document,
                    p_idx,
                    m_idx,
                    0,
                    self.downstream_compensation,
                );
                let projected = dialect.project_measure(&ctx, measure, &self.document, 0);
                let is_selected =
                    self.selection.part_idx == p_idx && self.selection.measure_idx == m_idx;

                rows.push(
                    div()
                        .id(("src-row", p_idx * 1000 + m_idx))
                        .px_3()
                        .py_1p5()
                        .rounded_md()
                        .cursor_pointer()
                        .bg(if is_selected {
                            palette.accent_soft
                        } else {
                            palette.ribbon_bg
                        })
                        .border_1()
                        .border_color(if is_selected {
                            palette.accent
                        } else {
                            palette.border
                        })
                        .flex()
                        .flex_row()
                        .gap_3()
                        .items_center()
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| {
                                this.selection.part_idx = p_idx;
                                this.selection.measure_idx = m_idx;
                                this.selection.event_idx = Some(0);
                                this.source_view_mode = false;
                                this.ribbon_open = true;
                                this.reopen_inline_session(window, cx, true);
                                cx.notify();
                            }),
                        )
                        .child(
                            div()
                                .w(px(44.0))
                                .text_xs()
                                .text_color(palette.text_muted)
                                .font_family("Menlo")
                                .child(format!("M{:02} |", measure.number)),
                        )
                        .child(
                            div()
                                .flex_1()
                                .text_sm()
                                .font_family("Menlo")
                                .text_color(palette.text_primary)
                                .child(projected.text),
                        )
                        .into_any_element(),
                );
            }
        }

        div()
            .w_full()
            .max_w(px(960.0))
            .mx_auto()
            .p_6()
            .rounded_xl()
            .bg(palette.page_bg)
            .border_1()
            .border_color(palette.border)
            .flex()
            .flex_col()
            .gap_1p5()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .justify_between()
                    .items_center()
                    .mb_2()
                    .child(
                        div()
                            .text_base()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(palette.text_primary)
                            .child(format!(
                                "Full Projected Source ({}) — Click any bar to jump to live engraving",
                                caps.display_name
                            )),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.text_muted)
                            .child("Cmd+D switch dialect · Cmd+/ back to WYSIWYM"),
                    ),
            )
            .children(rows)
    }
}

impl Focusable for TacetStudio {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.canvas_focus.clone()
    }
}

impl Render for TacetStudio {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.poll_hardware_midi(window, cx);
        let playback = self.audio.playback_snapshot();
        if playback.is_playing {
            window.request_animation_frame();
        }

        let palette = self.theme.palette();
        let vp_w: f32 = window.viewport_size().width.into();
        let engraved = self.ensure_engraved(vp_w);
        let active_event_id = self.active_selected_event_id();
        let playback_cursor = if playback.is_playing {
            engraved.cursor_for_global_quarter_beat(playback.current_quarter_beat)
        } else {
            None
        };

        // Top Typora-minimalist chrome bar.
        let top_bar = div()
            .w_full()
            .px_4()
            .py_2()
            .bg(palette.chrome_bg)
            .border_b_1()
            .border_color(palette.border)
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_x_3()
            .gap_y_1p5()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .mr_1()
                            .text_base()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(palette.text_primary)
                            .child("Tacet"),
                    )
                    .child(self.render_preset_pill("New Blank", SamplePreset::BlankScore, cx))
                    .child(self.render_preset_pill("Autumn Leaves", SamplePreset::AutumnLeaves, cx))
                    .child(self.render_preset_pill("Ode to Joy", SamplePreset::OdeToJoy, cx))
                    .child(self.render_preset_pill(
                        "Minuet 2-Part",
                        SamplePreset::MinuetTwoPart,
                        cx,
                    )),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_1p5()
                    .child(self.render_mode_pill(AuthoringMode::LilyRelative, cx))
                    .child(self.render_mode_pill(AuthoringMode::JianpuMovableDo, cx))
                    .child(self.render_mode_pill(AuthoringMode::VimStep, cx))
                    .child(
                        div()
                            .id("btn-source-toggle")
                            .px_2p5()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(if self.source_view_mode {
                                palette.pill_active_bg
                            } else {
                                palette.pill_bg
                            })
                            .text_color(if self.source_view_mode {
                                palette.pill_active_fg
                            } else {
                                palette.text_primary
                            })
                            .text_xs()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    this.source_view_mode = !this.source_view_mode;
                                    if this.source_view_mode {
                                        window.focus(&this.canvas_focus, cx);
                                    } else if this.ribbon_open
                                        && this.authoring_mode != AuthoringMode::VimStep
                                    {
                                        this.reopen_inline_session(window, cx, true);
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(if self.source_view_mode {
                                "Score (⌘/)"
                            } else {
                                "Source (⌘/)"
                            }),
                    )
                    .child(
                        div()
                            .id("btn-theme")
                            .px_2p5()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(palette.pill_bg)
                            .text_color(palette.text_primary)
                            .text_xs()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    this.theme = this.theme.next();
                                    this.inline_input.update(cx, |inp, cx| {
                                        inp.theme = this.theme;
                                        cx.notify();
                                    });
                                    this.status_toast =
                                        format!("Theme -> {}", this.theme.display_name());
                                    let _ = window;
                                    cx.notify();
                                }),
                            )
                            .child(self.theme.display_name()),
                    )
                    .child(
                        div()
                            .id("btn-play")
                            .px_3()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(if playback.is_playing {
                                palette.playback_cursor
                            } else {
                                palette.accent
                            })
                            .text_color(gpui::white())
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    this.toggle_playback(window, cx);
                                }),
                            )
                            .child(if playback.is_playing {
                                "■ Stop (⌘↵)"
                            } else {
                                "▶ Play (⌘↵)"
                            }),
                    )
                    .child(
                        div()
                            .id("btn-add-bar")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(palette.pill_bg)
                            .text_color(palette.text_primary)
                            .text_xs()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    if this
                                        .history
                                        .apply(
                                            &mut this.document,
                                            ScoreTransaction::new(
                                                "Append measure",
                                                EditOrigin::CanvasInteraction,
                                                vec![ScoreOp::AppendEmptyMeasure],
                                            ),
                                        )
                                        .is_ok()
                                    {
                                        this.bump_doc_revision();
                                        this.status_toast = format!(
                                            "Added measure {}",
                                            this.document.measure_count()
                                        );
                                        cx.notify();
                                    }
                                }),
                            )
                            .child("+ Bar"),
                    )
                    .child(
                        div()
                            .id("btn-del-bar")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(palette.pill_bg)
                            .text_color(palette.text_primary)
                            .text_xs()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    this.delete_last_measure(window, cx);
                                }),
                            )
                            .child("- Bar"),
                    )
                    .child(
                        div()
                            .id("btn-save")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(palette.pill_bg)
                            .text_color(palette.text_primary)
                            .text_xs()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| this.save_tacet(cx)),
                            )
                            .child(".tacet"),
                    )
                    .child(
                        div()
                            .id("btn-svg")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(palette.pill_bg)
                            .text_color(palette.text_primary)
                            .text_xs()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| this.export_svg(window, cx)),
                            )
                            .child("SVG"),
                    )
                    .child(
                        div()
                            .id("btn-abc")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(palette.pill_bg)
                            .text_color(palette.text_primary)
                            .text_xs()
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| this.export_abc_file(cx)),
                            )
                            .child("ABC"),
                    ),
            );

        // Main center viewport: either WYSIWYM Engraved Score Paper or Full Projected Source View.
        let center_content = if self.source_view_mode {
            self.render_projected_source_view(cx).into_any_element()
        } else {
            let mut system_blocks = Vec::with_capacity(engraved.systems.len());
            for sys in &engraved.systems {
                let sys_idx = sys.system_idx;
                let sys_arc = Arc::new(sys.clone());
                let contains_selected = sys.measure_range.contains(&self.selection.measure_idx);
                let active_measure_frame = if contains_selected {
                    sys.measure_frame(self.selection.part_idx, self.selection.measure_idx)
                        .map(|f| f.bounds_sp)
                } else {
                    None
                };
                let sys_cursor = playback_cursor
                    .filter(|(idx, _)| *idx == sys_idx)
                    .map(|(_, rect)| rect);

                let sys_elem = ScoreSystemElement {
                    system: sys_arc,
                    font_theme: self.theme.music_font_theme(),
                    palette,
                    px_per_sp: self.px_per_sp,
                    active_measure_frame,
                    active_note_id: if contains_selected {
                        active_event_id
                    } else {
                        None
                    },
                    playback_cursor_sp: sys_cursor,
                    system_bounds_sink: self.system_origins.clone(),
                };

                let sys_w = px(sys.width_sp * self.px_per_sp);
                let sys_h = px(sys.height_sp * self.px_per_sp);

                // Wrap system in an interactive container capturing click & vertical pitch drag.
                let interactive_sys = div()
                    .id(("score-sys", sys_idx))
                    .relative()
                    .w(sys_w)
                    .h(sys_h)
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            let origin = this
                                .system_origins
                                .lock()
                                .ok()
                                .and_then(|m| m.get(&sys_idx).map(|b| b.origin))
                                .unwrap_or_else(|| point(px(0.0), px(0.0)));
                            let local = point(ev.position.x - origin.x, ev.position.y - origin.y);
                            this.handle_system_click(sys_idx, local, window, cx);
                        }),
                    )
                    .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, window, cx| {
                        if this.active_drag.is_some() {
                            let origin = this
                                .system_origins
                                .lock()
                                .ok()
                                .and_then(|m| m.get(&sys_idx).map(|b| b.origin))
                                .unwrap_or_else(|| point(px(0.0), px(0.0)));
                            let local = point(ev.position.x - origin.x, ev.position.y - origin.y);
                            this.handle_system_mouse_move(local, window, cx);
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseUpEvent, _, _| {
                            this.active_drag = None;
                        }),
                    )
                    .child(sys_elem);

                let mut block = div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(interactive_sys);

                // Zero-Layout-Shift Inline Measure Ribbon anchored directly beneath the active system!
                if contains_selected
                    && self.ribbon_open
                    && self.authoring_mode != AuthoringMode::VimStep
                {
                    block = block.child(self.render_inline_ribbon(cx));
                }

                system_blocks.push(block);
            }

            div()
                .w_full()
                .max_w(px(1160.0))
                .mx_auto()
                .px_6()
                .py_6()
                .rounded_xl()
                .bg(palette.page_bg)
                .border_1()
                .border_color(palette.border)
                .flex()
                .flex_col()
                .items_center()
                .child(
                    div()
                        .w_full()
                        .mb_4()
                        .flex()
                        .flex_col()
                        .items_center()
                        .child(
                            div()
                                .text_2xl()
                                .font_family("Georgia")
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(palette.text_primary)
                                .child(self.document.meta.title.clone()),
                        )
                        .child(
                            div()
                                .text_sm()
                                .font_family("Georgia")
                                .italic()
                                .text_color(palette.text_muted)
                                .child(format!(
                                    "{} · Key of {} · {} · ♩= {}",
                                    self.document.meta.composer,
                                    self.document.meta.initial_key.display_name(),
                                    self.document.meta.initial_time,
                                    self.document.meta.initial_tempo_bpm
                                )),
                        ),
                )
                .children(system_blocks)
                .into_any_element()
        };

        // Bottom Status Bar.
        let mode_badge = if self.authoring_mode == AuthoringMode::VimStep {
            self.vim_controller.status_badge()
        } else {
            self.authoring_mode.label().to_owned()
        };
        let status_bar = div()
            .w_full()
            .px_4()
            .py_1p5()
            .bg(palette.chrome_bg)
            .border_t_1()
            .border_color(palette.border)
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .text_xs()
            .text_color(palette.text_muted)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .gap_3()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(palette.accent)
                            .child(mode_badge),
                    )
                    .child(format!(
                        "M{}/{} · Undo({}) Redo({}) · {}%",
                        self.selection.measure_idx + 1,
                        self.document.measure_count(),
                        self.history.undo_len(),
                        self.history.redo_len(),
                        ((self.px_per_sp / 11.5) * 100.0).round() as i32
                    ))
                    .child(self.audio.backend_label.clone()),
            )
            .child(self.status_toast.clone());

        div()
            .size_full()
            .bg(palette.window_bg)
            .flex()
            .flex_col()
            .key_context("TacetCanvas")
            .track_focus(&self.canvas_focus)
            .on_key_down(cx.listener(Self::handle_canvas_key_down))
            .on_action(cx.listener(|this, _: &CycleAuthoringMode, window, cx| {
                this.set_authoring_mode(this.authoring_mode.next(), window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleSourceView, window, cx| {
                this.source_view_mode = !this.source_view_mode;
                if this.source_view_mode {
                    window.focus(&this.canvas_focus, cx);
                } else if this.ribbon_open && this.authoring_mode != AuthoringMode::VimStep {
                    this.reopen_inline_session(window, cx, true);
                }
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &CycleTheme, _, cx| {
                this.theme = this.theme.next();
                this.inline_input.update(cx, |inp, cx| {
                    inp.theme = this.theme;
                    cx.notify();
                });
                this.status_toast = format!("Theme -> {}", this.theme.display_name());
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &UndoAction, window, cx| {
                if let Some(summary) = this.history.undo(&mut this.document) {
                    this.bump_doc_revision();
                    this.sync_inline_from_ir(window, cx);
                    this.status_toast = summary.label;
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &RedoAction, window, cx| {
                if let Some(summary) = this.history.redo(&mut this.document) {
                    this.bump_doc_revision();
                    this.sync_inline_from_ir(window, cx);
                    this.status_toast = summary.label;
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &TogglePlayback, window, cx| {
                this.toggle_playback(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SaveTacetAction, _, cx| {
                this.save_tacet(cx);
            }))
            .on_action(cx.listener(|this, _: &ExportSvgAction, window, cx| {
                this.export_svg(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomInAction, _, cx| {
                this.px_per_sp = (this.px_per_sp + 1.5).min(22.0);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ZoomOutAction, _, cx| {
                this.px_per_sp = (this.px_per_sp - 1.5).max(7.0);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ZoomResetAction, _, cx| {
                this.px_per_sp = 11.5;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &TransposeStepUp, window, cx| {
                this.transpose_selection(1, 0, window, cx);
            }))
            .on_action(cx.listener(|this, _: &TransposeStepDown, window, cx| {
                this.transpose_selection(-1, 0, window, cx);
            }))
            .on_action(cx.listener(|this, _: &TransposeOctaveUp, window, cx| {
                this.transpose_selection(0, 1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &TransposeOctaveDown, window, cx| {
                this.transpose_selection(0, -1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenInlineRibbon, window, cx| {
                if this.authoring_mode == AuthoringMode::VimStep {
                    this.authoring_mode = AuthoringMode::LilyRelative;
                }
                this.ribbon_open = true;
                this.reopen_inline_session(window, cx, true);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &AppendMeasureAction, _, cx| {
                if this
                    .history
                    .apply(
                        &mut this.document,
                        ScoreTransaction::new(
                            "Append measure",
                            EditOrigin::CanvasInteraction,
                            vec![ScoreOp::AppendEmptyMeasure],
                        ),
                    )
                    .is_ok()
                {
                    this.bump_doc_revision();
                    cx.notify();
                }
            }))
            .on_action(
                cx.listener(|this, _: &DeleteLastMeasureAction, window, cx| {
                    this.delete_last_measure(window, cx);
                }),
            )
            .child(top_bar)
            .child(
                div()
                    .id("score-scroll")
                    .flex_1()
                    .w_full()
                    .overflow_scroll()
                    .p_6()
                    .child(center_content),
            )
            .child(status_bar)
    }
}

impl TacetStudio {
    fn render_preset_pill(
        &self,
        label: &'static str,
        preset: SamplePreset,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme.palette();
        let active = self.active_preset == Some(preset);
        div()
            .id(("preset", preset as usize))
            .px_2()
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .bg(if active {
                palette.pill_active_bg
            } else {
                palette.pill_bg
            })
            .text_color(if active {
                palette.pill_active_fg
            } else {
                palette.text_primary
            })
            .text_xs()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    this.load_preset(preset, window, cx);
                }),
            )
            .child(label)
    }

    fn render_mode_pill(&self, mode: AuthoringMode, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.theme.palette();
        let active = self.authoring_mode == mode;
        div()
            .id(("mode", mode as usize))
            .px_2p5()
            .py_1()
            .rounded_md()
            .cursor_pointer()
            .bg(if active {
                palette.accent
            } else {
                palette.pill_bg
            })
            .text_color(if active {
                gpui::white()
            } else {
                palette.text_primary
            })
            .text_xs()
            .font_weight(if active {
                gpui::FontWeight::SEMIBOLD
            } else {
                gpui::FontWeight::NORMAL
            })
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(move |this, _, window, cx| {
                    this.set_authoring_mode(mode, window, cx);
                }),
            )
            .child(mode.label())
    }
}
