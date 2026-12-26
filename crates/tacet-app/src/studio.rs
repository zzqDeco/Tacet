use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use gpui::{
    actions, div, point, prelude::*, px, App, Bounds, Context, Entity, FocusHandle, Focusable,
    KeyBinding, KeyDownEvent, Menu, MenuItem, MouseButton, MouseDownEvent, MouseMoveEvent,
    MouseUpEvent, OsAction, PathPromptOptions, Pixels, Point, PromptLevel, Render, Window,
};
use tacet_audio::{AudioEngine, MidiInputBridge};
use tacet_authoring_api::{
    DialectContext, InlineSessionState, KeystrokeInput, ModalInputController, ScoreSelection,
    TextDialect,
};
use tacet_dialects::{DialectRegistry, VimStepController};
use tacet_engraving::{engrave_score, render_to_svg, EngravedScore, HitTarget, PointSp};
use tacet_format::{export_abc, to_tacet_string};
use tacet_ir::{EditOrigin, KeySignature, ScoreDocument, ScoreOp, ScoreTransaction, TimeSignature};

use crate::cli::load_score_from_path;
use crate::i18n::{tr, Locale};
use crate::inline_input::{Copy, Cut, InlineInputEvent, InlineTextInput, Paste, SelectAll};
use crate::prefs::UserPreferences;
use crate::score_canvas::ScoreSystemElement;
use crate::tab::EditorTab;
use crate::theme::StudioTheme;

actions!(
    tacet_studio,
    [
        QuitApp,
        ToggleShortcutsHelp,
        ToggleLocaleAction,
        DismissModalOrRibbon,
        NewTabAction,
        OpenFileAction,
        SaveTacetAction,
        SaveAsAction,
        ExportSvgAction,
        ExportAbcAction,
        CloseTabAction,
        NextTabAction,
        PrevTabAction,
        SelectTab1,
        SelectTab2,
        SelectTab3,
        SelectTab4,
        SelectTab5,
        SelectTab6,
        SelectTab7,
        SelectTab8,
        SelectTab9,
        RevealInFinderAction,
        UndoAction,
        RedoAction,
        EditMetadataAction,
        AppendMeasureAction,
        DeleteLastMeasureAction,
        ToggleOctaveGuardAction,
        CycleAuthoringMode,
        SetModeLilyAction,
        SetModeJianpuAction,
        SetModeVimAction,
        OpenInlineRibbon,
        SelectPrevMeasureAction,
        SelectNextMeasureAction,
        SelectPrevNoteAction,
        SelectNextNoteAction,
        TransposeStepUp,
        TransposeStepDown,
        TransposeOctaveUp,
        TransposeOctaveDown,
        TogglePlayback,
        PlayFromStartAction,
        ToggleSidebarAction,
        ToggleFocusModeAction,
        ToggleSourceView,
        CycleTheme,
        ZoomInAction,
        ZoomOutAction,
        ZoomResetAction,
    ]
);

/// Registers all editor keyboard shortcuts across global and canvas contexts.
pub fn bind_studio_keys(cx: &mut App) {
    cx.bind_keys([
        // System & Help
        KeyBinding::new("cmd-q", QuitApp, None),
        KeyBinding::new("cmd-shift-/", ToggleShortcutsHelp, None),
        KeyBinding::new("f1", ToggleShortcutsHelp, None),
        KeyBinding::new("cmd-shift-l", ToggleLocaleAction, None),
        // File & Tabs
        KeyBinding::new("cmd-n", NewTabAction, None),
        KeyBinding::new("cmd-t", NewTabAction, None),
        KeyBinding::new("cmd-o", OpenFileAction, None),
        KeyBinding::new("cmd-s", SaveTacetAction, None),
        KeyBinding::new("cmd-shift-s", SaveAsAction, None),
        KeyBinding::new("cmd-e", ExportSvgAction, None),
        KeyBinding::new("cmd-shift-e", ExportAbcAction, None),
        KeyBinding::new("cmd-w", CloseTabAction, None),
        KeyBinding::new("ctrl-tab", NextTabAction, None),
        KeyBinding::new("cmd-shift-]", NextTabAction, None),
        KeyBinding::new("cmd-alt-right", NextTabAction, None),
        KeyBinding::new("ctrl-shift-tab", PrevTabAction, None),
        KeyBinding::new("cmd-shift-[", PrevTabAction, None),
        KeyBinding::new("cmd-alt-left", PrevTabAction, None),
        KeyBinding::new("cmd-1", SelectTab1, None),
        KeyBinding::new("cmd-2", SelectTab2, None),
        KeyBinding::new("cmd-3", SelectTab3, None),
        KeyBinding::new("cmd-4", SelectTab4, None),
        KeyBinding::new("cmd-5", SelectTab5, None),
        KeyBinding::new("cmd-6", SelectTab6, None),
        KeyBinding::new("cmd-7", SelectTab7, None),
        KeyBinding::new("cmd-8", SelectTab8, None),
        KeyBinding::new("cmd-9", SelectTab9, None),
        // Editing & Score Structure
        KeyBinding::new("cmd-z", UndoAction, None),
        KeyBinding::new("cmd-shift-z", RedoAction, None),
        KeyBinding::new("cmd-y", RedoAction, None),
        KeyBinding::new("cmd-i", EditMetadataAction, None),
        KeyBinding::new("cmd-shift-m", AppendMeasureAction, None),
        KeyBinding::new("cmd-shift-backspace", DeleteLastMeasureAction, None),
        KeyBinding::new("cmd-shift-g", ToggleOctaveGuardAction, None),
        // Authoring Modes & Pitch
        KeyBinding::new("cmd-d", CycleAuthoringMode, None),
        KeyBinding::new("ctrl-1", SetModeLilyAction, None),
        KeyBinding::new("ctrl-2", SetModeJianpuAction, None),
        KeyBinding::new("ctrl-3", SetModeVimAction, None),
        KeyBinding::new("alt-up", TransposeStepUp, None),
        KeyBinding::new("alt-down", TransposeStepDown, None),
        KeyBinding::new("cmd-up", TransposeOctaveUp, None),
        KeyBinding::new("cmd-down", TransposeOctaveDown, None),
        // Canvas-Scoped Navigation & Modal Dismissal
        KeyBinding::new("enter", OpenInlineRibbon, Some("TacetCanvas")),
        KeyBinding::new("escape", DismissModalOrRibbon, Some("TacetCanvas")),
        KeyBinding::new("space", TogglePlayback, Some("TacetCanvas")),
        KeyBinding::new("alt-left", SelectPrevMeasureAction, Some("TacetCanvas")),
        KeyBinding::new("alt-right", SelectNextMeasureAction, Some("TacetCanvas")),
        KeyBinding::new("[", SelectPrevMeasureAction, Some("TacetCanvas")),
        KeyBinding::new("]", SelectNextMeasureAction, Some("TacetCanvas")),
        KeyBinding::new("left", SelectPrevNoteAction, Some("TacetCanvas")),
        KeyBinding::new("right", SelectNextNoteAction, Some("TacetCanvas")),
        // View & Playback
        KeyBinding::new("cmd-enter", TogglePlayback, None),
        KeyBinding::new("cmd-shift-enter", PlayFromStartAction, None),
        KeyBinding::new("cmd-b", ToggleSidebarAction, None),
        KeyBinding::new("cmd-shift-f", ToggleFocusModeAction, None),
        KeyBinding::new("cmd-/", ToggleSourceView, None),
        KeyBinding::new("cmd-alt-t", CycleTheme, None),
        KeyBinding::new("cmd-=", ZoomInAction, None),
        KeyBinding::new("cmd--", ZoomOutAction, None),
        KeyBinding::new("cmd-0", ZoomResetAction, None),
    ]);
}

/// Installs/updates the localized native macOS application menu bar.
pub fn install_app_menus(cx: &mut App, locale: Locale) {
    let s = tr(locale);
    cx.set_menus([
        Menu::new("Tacet").items([
            MenuItem::action(s.keyboard_shortcuts, ToggleShortcutsHelp),
            MenuItem::action(s.switch_language, ToggleLocaleAction),
            MenuItem::separator(),
            MenuItem::action(s.quit, QuitApp),
        ]),
        Menu::new(s.menu_file).items([
            MenuItem::action(s.new_tab, NewTabAction),
            MenuItem::action(s.open_file, OpenFileAction),
            MenuItem::separator(),
            MenuItem::action(s.save, SaveTacetAction),
            MenuItem::action(s.save_as, SaveAsAction),
            MenuItem::separator(),
            MenuItem::action(s.export_svg, ExportSvgAction),
            MenuItem::action(s.export_abc, ExportAbcAction),
            MenuItem::separator(),
            MenuItem::action(s.reveal_in_finder, RevealInFinderAction),
            MenuItem::action(s.close_tab, CloseTabAction),
        ]),
        Menu::new(s.menu_edit).items([
            MenuItem::os_action(s.undo, UndoAction, OsAction::Undo),
            MenuItem::os_action(s.redo, RedoAction, OsAction::Redo),
            MenuItem::separator(),
            MenuItem::os_action(s.cut, Cut, OsAction::Cut),
            MenuItem::os_action(s.copy, Copy, OsAction::Copy),
            MenuItem::os_action(s.paste, Paste, OsAction::Paste),
            MenuItem::os_action(s.select_all, SelectAll, OsAction::SelectAll),
            MenuItem::separator(),
            MenuItem::action(s.edit_metadata, EditMetadataAction),
            MenuItem::action(s.append_measure, AppendMeasureAction),
            MenuItem::action(s.delete_last_measure, DeleteLastMeasureAction),
        ]),
        Menu::new(s.menu_authoring).items([
            MenuItem::action(s.cycle_dialect, CycleAuthoringMode),
            MenuItem::action(s.mode_lily, SetModeLilyAction),
            MenuItem::action(s.mode_jianpu, SetModeJianpuAction),
            MenuItem::action(s.mode_vim, SetModeVimAction),
            MenuItem::separator(),
            MenuItem::action(s.transpose_step_up, TransposeStepUp),
            MenuItem::action(s.transpose_step_down, TransposeStepDown),
            MenuItem::action(s.transpose_octave_up, TransposeOctaveUp),
            MenuItem::action(s.transpose_octave_down, TransposeOctaveDown),
            MenuItem::separator(),
            MenuItem::action(s.toggle_octave_guard, ToggleOctaveGuardAction),
        ]),
        Menu::new(s.menu_view).items([
            MenuItem::action(s.toggle_sidebar, ToggleSidebarAction),
            MenuItem::action(s.toggle_focus_mode, ToggleFocusModeAction),
            MenuItem::action(s.toggle_source_view, ToggleSourceView),
            MenuItem::action(s.cycle_theme, CycleTheme),
            MenuItem::separator(),
            MenuItem::action(s.zoom_in, ZoomInAction),
            MenuItem::action(s.zoom_out, ZoomOutAction),
            MenuItem::action(s.zoom_reset, ZoomResetAction),
            MenuItem::separator(),
            MenuItem::action(s.switch_language, ToggleLocaleAction),
        ]),
        Menu::new(s.menu_playback).items([
            MenuItem::action(s.play_stop, TogglePlayback),
            MenuItem::action(s.play_from_start, PlayFromStartAction),
        ]),
        Menu::new(s.menu_help).items([MenuItem::action(s.keyboard_shortcuts, ToggleShortcutsHelp)]),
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

    pub fn pref_key(self) -> &'static str {
        match self {
            Self::LilyRelative => "lily",
            Self::JianpuMovableDo => "jianpu",
            Self::VimStep => "vim",
        }
    }

    pub fn from_pref_key(key: &str) -> Self {
        match key {
            "jianpu" => Self::JianpuMovableDo,
            "vim" => Self::VimStep,
            _ => Self::LilyRelative,
        }
    }

    pub fn localized_label(self, locale: Locale) -> &'static str {
        let s = tr(locale);
        match self {
            Self::LilyRelative => s.mode_lily,
            Self::JianpuMovableDo => s.mode_jianpu,
            Self::VimStep => s.mode_vim,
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

/// Launch options passed from `main.rs` into `TacetStudio`.
#[derive(Debug, Clone, Copy, Default)]
pub struct StudioLaunchOptions {
    pub headless_audio: bool,
    pub persist_prefs: bool,
    pub locale_override: Option<Locale>,
}

struct ActiveNoteDrag {
    part_idx: usize,
    measure_idx: usize,
    event_id: tacet_ir::EventId,
    start_y_px: f32,
    initial_pitch: tacet_ir::Pitch,
    last_steps_delta: i32,
}

/// Top-level multi-tab Tacet GPUI Studio Editor View.
pub struct TacetStudio {
    pub(crate) canvas_focus: FocusHandle,
    pub(crate) tabs: Vec<EditorTab>,
    pub(crate) active_tab_idx: usize,
    next_tab_id: u64,
    next_untitled_num: u32,

    registry: DialectRegistry,
    pub(crate) authoring_mode: AuthoringMode,
    pub(crate) downstream_compensation: bool,
    vim_controller: VimStepController,

    pub(crate) ribbon_open: bool,
    pub(crate) source_view_mode: bool,
    pub(crate) sidebar_open: bool,
    pub(crate) focus_mode: bool,
    pub(crate) shortcuts_help_open: bool,
    pub(crate) editing_metadata: bool,

    pub(crate) inline_input: Entity<InlineTextInput>,
    pub(crate) title_input: Entity<InlineTextInput>,
    pub(crate) composer_input: Entity<InlineTextInput>,

    pub(crate) locale: Locale,
    pub(crate) prefs: UserPreferences,
    persist_prefs: bool,

    pub(crate) theme: StudioTheme,
    pub(crate) px_per_sp: f32,
    pub(crate) system_origins: Arc<Mutex<HashMap<usize, Bounds<Pixels>>>>,
    active_drag: Option<ActiveNoteDrag>,

    pub(crate) audio: AudioEngine,
    midi: MidiInputBridge,
    pub(crate) status_toast: String,
}

impl TacetStudio {
    pub fn new_with_options(
        initial_doc: ScoreDocument,
        file_path: Option<PathBuf>,
        launch: StudioLaunchOptions,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Self {
        let mut prefs = if launch.persist_prefs {
            UserPreferences::load()
        } else {
            UserPreferences::default()
        };

        let locale = launch
            .locale_override
            .or_else(|| {
                std::env::var("TACET_LANG")
                    .ok()
                    .and_then(|v| Locale::from_tag(&v))
            })
            .or(prefs.locale)
            .unwrap_or_else(Locale::detect_system);

        let theme = StudioTheme::from_pref_key(&prefs.theme);
        let authoring_mode = AuthoringMode::from_pref_key(&prefs.authoring_mode);
        let downstream_compensation = prefs.downstream_compensation;
        let sidebar_open = prefs.sidebar_open;

        if let Some(p) = &file_path {
            prefs.record_recent_file(p.clone());
            if launch.persist_prefs {
                prefs.save();
            }
        }

        let s = tr(locale);
        let inline_input = cx.new(|cx| {
            let mut inp = InlineTextInput::new(cx, theme);
            inp.placeholder = s.inline_placeholder_lily.into();
            inp
        });
        let title_input =
            cx.new(|cx| InlineTextInput::new_plain(cx, theme, s.meta_title_placeholder));
        let composer_input =
            cx.new(|cx| InlineTextInput::new_plain(cx, theme, s.meta_composer_placeholder));

        cx.subscribe_in(
            &inline_input,
            window,
            |this, _entity, event: &InlineInputEvent, window, cx| {
                this.handle_inline_event(event.clone(), window, cx);
            },
        )
        .detach();
        cx.subscribe_in(
            &title_input,
            window,
            |this, _entity, event: &InlineInputEvent, window, cx| {
                this.handle_metadata_input_event(true, event.clone(), window, cx);
            },
        )
        .detach();
        cx.subscribe_in(
            &composer_input,
            window,
            |this, _entity, event: &InlineInputEvent, window, cx| {
                this.handle_metadata_input_event(false, event.clone(), window, cx);
            },
        )
        .detach();

        let registry = DialectRegistry::with_builtins();
        let audio = if launch.headless_audio {
            AudioEngine::new_headless()
        } else {
            AudioEngine::new()
        };
        let midi = MidiInputBridge::try_connect_first();
        let midi_port = midi.port_name.clone();

        let initial_preset = if file_path.is_none() {
            Some(SamplePreset::AutumnLeaves)
        } else {
            None
        };
        let initial_tab = EditorTab::from_document(1, initial_doc, file_path, initial_preset);

        install_app_menus(cx, locale);

        let mut studio = Self {
            canvas_focus: cx.focus_handle(),
            tabs: vec![initial_tab],
            active_tab_idx: 0,
            next_tab_id: 2,
            next_untitled_num: 1,
            registry,
            authoring_mode,
            downstream_compensation,
            vim_controller: VimStepController::default(),
            ribbon_open: authoring_mode != AuthoringMode::VimStep,
            source_view_mode: false,
            sidebar_open,
            focus_mode: false,
            shortcuts_help_open: false,
            editing_metadata: false,
            inline_input,
            title_input,
            composer_input,
            locale,
            prefs,
            persist_prefs: launch.persist_prefs,
            theme,
            px_per_sp: 11.5,
            system_origins: Arc::new(Mutex::new(HashMap::new())),
            active_drag: None,
            audio,
            midi,
            status_toast: locale.toast_ready(midi_port.as_deref()),
        };
        studio.sync_input_placeholders(cx);
        studio.reopen_inline_session(window, cx, authoring_mode != AuthoringMode::VimStep);
        studio.sync_window_title(window);
        studio
    }

    pub(crate) fn active_tab(&self) -> &EditorTab {
        &self.tabs[self.active_tab_idx.min(self.tabs.len().saturating_sub(1))]
    }

    pub(crate) fn active_tab_mut(&mut self) -> &mut EditorTab {
        let idx = self.active_tab_idx.min(self.tabs.len().saturating_sub(1));
        self.active_tab_idx = idx;
        &mut self.tabs[idx]
    }

    fn save_prefs(&mut self) {
        self.prefs.locale = Some(self.locale);
        self.prefs.theme = self.theme.pref_key().to_owned();
        self.prefs.authoring_mode = self.authoring_mode.pref_key().to_owned();
        self.prefs.downstream_compensation = self.downstream_compensation;
        self.prefs.sidebar_open = self.sidebar_open;
        if self.persist_prefs {
            self.prefs.save();
        }
    }

    fn sync_window_title(&self, window: &mut Window) {
        let tab = self.active_tab();
        let dirty = if tab.is_dirty() { "● " } else { "" };
        window.set_window_title(&format!("{dirty}{} — Tacet", tab.tab_title(self.locale)));
    }

    fn sync_input_placeholders(&self, cx: &mut Context<Self>) {
        let s = tr(self.locale);
        let inline_ph = match self.authoring_mode {
            AuthoringMode::JianpuMovableDo => s.inline_placeholder_jianpu,
            _ => s.inline_placeholder_lily,
        };
        let theme = self.theme;
        self.inline_input.update(cx, |inp, cx| {
            inp.theme = theme;
            inp.set_placeholder(inline_ph, cx);
        });
        self.title_input.update(cx, |inp, cx| {
            inp.theme = theme;
            inp.set_placeholder(s.meta_title_placeholder, cx);
        });
        self.composer_input.update(cx, |inp, cx| {
            inp.theme = theme;
            inp.set_placeholder(s.meta_composer_placeholder, cx);
        });
    }

    fn active_text_dialect(&self) -> Option<Arc<dyn TextDialect>> {
        self.authoring_mode
            .dialect_id()
            .and_then(|id| self.registry.get_text_dialect(id))
    }

    fn bump_doc_revision(&mut self, window: &mut Window) {
        self.active_tab_mut().bump_revision();
        self.sync_window_title(window);
    }

    pub(crate) fn ensure_engraved(&mut self, viewport_w_px: f32) -> Arc<EngravedScore> {
        let sidebar_px = if self.sidebar_open && !self.focus_mode {
            232.0
        } else {
            0.0
        };
        let avail_px = (viewport_w_px - sidebar_px - 108.0).max(460.0);
        let width_sp = avail_px / self.px_per_sp;
        let quantized = (width_sp * 2.0).round() as i32;
        let theme = self.theme;

        let tab = self.active_tab_mut();
        if let Some((rev, th, q, ref cached)) = tab.engraved_cache {
            if rev == tab.doc_revision && th == theme && q == quantized {
                return cached.clone();
            }
        }
        let engraved = Arc::new(engrave_score(
            &tab.document,
            theme.music_font_theme(),
            width_sp,
        ));
        tab.engraved_cache = Some((tab.doc_revision, theme, quantized, engraved.clone()));
        engraved
    }

    fn reopen_inline_session(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        focus_input: bool,
    ) {
        let Some(dialect) = self.active_text_dialect() else {
            self.active_tab_mut().inline_session = None;
            return;
        };
        let comp = self.downstream_compensation;
        let theme = self.theme;

        let (raw, cursor_pos) = {
            let tab = self.active_tab_mut();
            let session = InlineSessionState::open(
                dialect.as_ref(),
                &tab.document,
                tab.selection.part_idx,
                tab.selection.measure_idx,
                tab.selection.voice_idx,
                comp,
            );
            let Some(sess) = session else {
                tab.inline_session = None;
                return;
            };
            let cursor_pos = tab
                .selection
                .event_idx
                .and_then(|ei| sess.parsed.span_for_event_index(ei))
                .map(|r| r.start)
                .unwrap_or(sess.raw_buffer.len());
            let raw = sess.raw_buffer.clone();
            tab.inline_cursor_byte = cursor_pos;
            tab.inline_session = Some(sess);
            (raw, cursor_pos)
        };

        let mut focus_target = None;
        self.inline_input.update(cx, |input, cx| {
            input.theme = theme;
            input.set_text_and_cursor(raw, cursor_pos, window, cx);
            if focus_input {
                focus_target = Some(input.focus_handle.clone());
            }
        });
        if let Some(fh) = focus_target {
            window.focus(&fh, cx);
        }
    }

    fn sync_inline_from_ir(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let Some(dialect) = self.active_text_dialect() else {
            return;
        };
        let comp = self.downstream_compensation;
        let theme = self.theme;

        let update_data = {
            let tab = self.active_tab_mut();
            if let Some(sess) = &mut tab.inline_session {
                sess.sync_from_external_ir(dialect.as_ref(), &tab.document, comp);
                let raw = sess.raw_buffer.clone();
                let cursor = tab
                    .selection
                    .event_idx
                    .and_then(|ei| sess.parsed.span_for_event_index(ei))
                    .map(|r| r.start)
                    .unwrap_or(raw.len());
                tab.inline_cursor_byte = cursor;
                Some((raw, cursor))
            } else {
                None
            }
        };

        if let Some((raw, cursor)) = update_data {
            self.inline_input.update(cx, |input, cx| {
                input.theme = theme;
                input.set_text_and_cursor(raw, cursor, window, cx);
            });
        }
    }

    // -------------------------------------------------------------------------
    // Multi-Tab Lifecycle & Native File Dialogs
    // -------------------------------------------------------------------------

    pub(crate) fn new_blank_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.audio.stop();
        self.editing_metadata = false;
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let num = self.next_untitled_num;
        self.next_untitled_num += 1;
        let tab = EditorTab::new_blank(id, num, self.locale);
        let title = tab.tab_title(self.locale);
        self.tabs.push(tab);
        self.active_tab_idx = self.tabs.len() - 1;
        self.status_toast = self.locale.toast_new_tab(&title);
        let should_focus = !self.source_view_mode && self.authoring_mode != AuthoringMode::VimStep;
        if should_focus {
            self.ribbon_open = true;
        }
        self.reopen_inline_session(window, cx, should_focus);
        self.sync_window_title(window);
        cx.notify();
    }

    pub(crate) fn open_template_tab(
        &mut self,
        preset: SamplePreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if preset == SamplePreset::BlankScore {
            self.new_blank_tab(window, cx);
            return;
        }
        self.audio.stop();
        self.editing_metadata = false;
        let doc = match preset {
            SamplePreset::BlankScore => ScoreDocument::sample_blank_lead_sheet(),
            SamplePreset::AutumnLeaves => ScoreDocument::sample_autumn_leaves_etude(),
            SamplePreset::OdeToJoy => ScoreDocument::sample_ode_to_joy(),
            SamplePreset::MinuetTwoPart => ScoreDocument::sample_minuet_two_part(),
        };
        let title = doc.meta.title.clone();
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs
            .push(EditorTab::from_document(id, doc, None, Some(preset)));
        self.active_tab_idx = self.tabs.len() - 1;
        self.status_toast = self.locale.toast_loaded_template(&title);
        let should_focus = !self.source_view_mode && self.authoring_mode != AuthoringMode::VimStep;
        self.reopen_inline_session(window, cx, should_focus);
        self.sync_window_title(window);
        cx.notify();
    }

    /// Replaces the active tab with `preset` (kept for direct preset testing compatibility).
    pub(crate) fn load_preset(
        &mut self,
        preset: SamplePreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.audio.stop();
        self.editing_metadata = false;
        let doc = match preset {
            SamplePreset::BlankScore => ScoreDocument::sample_blank_lead_sheet(),
            SamplePreset::AutumnLeaves => ScoreDocument::sample_autumn_leaves_etude(),
            SamplePreset::OdeToJoy => ScoreDocument::sample_ode_to_joy(),
            SamplePreset::MinuetTwoPart => ScoreDocument::sample_minuet_two_part(),
        };
        let title = doc.meta.title.clone();
        let tab_id = self.active_tab().id;
        self.tabs[self.active_tab_idx] = EditorTab::from_document(tab_id, doc, None, Some(preset));
        let should_focus = !self.source_view_mode && self.authoring_mode != AuthoringMode::VimStep;
        self.reopen_inline_session(window, cx, should_focus);
        self.sync_window_title(window);
        self.status_toast = self.locale.toast_loaded_template(&title);
        cx.notify();
    }

    pub(crate) fn switch_to_tab(
        &mut self,
        idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if idx >= self.tabs.len() || idx == self.active_tab_idx {
            return;
        }
        self.audio.stop();
        self.editing_metadata = false;
        self.active_drag = None;
        self.active_tab_idx = idx;
        let should_focus = !self.source_view_mode
            && self.ribbon_open
            && self.authoring_mode != AuthoringMode::VimStep;
        self.reopen_inline_session(window, cx, should_focus);
        self.sync_window_title(window);
        cx.notify();
    }

    pub(crate) fn next_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.len() <= 1 {
            return;
        }
        let next = (self.active_tab_idx + 1) % self.tabs.len();
        self.switch_to_tab(next, window, cx);
    }

    pub(crate) fn prev_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.tabs.len() <= 1 {
            return;
        }
        let prev = if self.active_tab_idx == 0 {
            self.tabs.len() - 1
        } else {
            self.active_tab_idx - 1
        };
        self.switch_to_tab(prev, window, cx);
    }

    pub(crate) fn select_tab_number(
        &mut self,
        one_based: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.tabs.is_empty() {
            return;
        }
        let target = if one_based >= 9 {
            self.tabs.len() - 1
        } else {
            one_based.saturating_sub(1).min(self.tabs.len() - 1)
        };
        self.switch_to_tab(target, window, cx);
    }

    /// Opens `path` in a tab (deduplicating if the file is already open).
    pub(crate) fn open_path_in_tab(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<usize> {
        let canonical = fs::canonicalize(&path).unwrap_or_else(|_| path.clone());
        if let Some(existing_idx) = self.tabs.iter().position(|t| {
            t.file_path
                .as_ref()
                .map(|p| fs::canonicalize(p).unwrap_or_else(|_| p.clone()) == canonical)
                .unwrap_or(false)
        }) {
            self.switch_to_tab(existing_idx, window, cx);
            return Ok(existing_idx);
        }

        let doc = load_score_from_path(&canonical)?;
        self.audio.stop();
        self.editing_metadata = false;
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs.push(EditorTab::from_document(
            id,
            doc,
            Some(canonical.clone()),
            None,
        ));
        let idx = self.tabs.len() - 1;
        self.active_tab_idx = idx;
        self.prefs.record_recent_file(canonical.clone());
        self.save_prefs();

        let should_focus = !self.source_view_mode && self.authoring_mode != AuthoringMode::VimStep;
        self.reopen_inline_session(window, cx, should_focus);
        self.sync_window_title(window);
        self.status_toast = self.locale.toast_opened(&canonical.display().to_string());
        cx.notify();
        Ok(idx)
    }

    fn open_file_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = tr(self.locale).open_dialog_prompt;
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: true,
            prompt: Some(prompt.into()),
        });
        let studio = cx.weak_entity();
        window
            .spawn(cx, async move |cx| {
                if let Ok(Ok(Some(paths))) = rx.await {
                    let _ = cx.update(|window, cx| {
                        let _ = studio.update(cx, |this, cx| {
                            for path in paths {
                                if let Err(err) = this.open_path_in_tab(path, window, cx) {
                                    this.status_toast = this
                                        .locale
                                        .toast_error(tr(this.locale).open_file, &err.to_string());
                                    cx.notify();
                                }
                            }
                        });
                    });
                }
            })
            .detach();
    }

    fn write_document_to_path(doc: &ScoreDocument, target: &Path) -> anyhow::Result<()> {
        let ext = target
            .extension()
            .and_then(|s| s.to_str())
            .unwrap_or("")
            .to_ascii_lowercase();
        if ext == "abc" {
            let abc = export_abc(doc);
            fs::write(target, abc)?;
        } else {
            let text = to_tacet_string(doc)?;
            fs::write(target, text)?;
        }
        Ok(())
    }

    /// Deterministically saves the active tab to `target`, marking it clean and recording it in recents.
    pub(crate) fn save_active_tab_to_path(
        &mut self,
        target: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<PathBuf> {
        let tab_id = self.active_tab().id;
        self.save_tab_by_id_to_path(tab_id, target, window, cx)
    }

    fn save_tab_by_id_to_path(
        &mut self,
        tab_id: u64,
        mut target: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<PathBuf> {
        if target.extension().is_none() {
            target.set_extension("tacet");
        }
        let Some(idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            anyhow::bail!("tab no longer exists");
        };
        Self::write_document_to_path(&self.tabs[idx].document, &target)?;
        self.tabs[idx].mark_saved(Some(target.clone()));
        self.prefs.record_recent_file(target.clone());
        self.save_prefs();
        self.sync_window_title(window);
        self.status_toast = self.locale.toast_saved(&target.display().to_string());
        cx.notify();
        Ok(target)
    }

    fn default_save_dir(&self) -> PathBuf {
        if let Some(parent) = self
            .active_tab()
            .file_path
            .as_ref()
            .and_then(|p| p.parent())
            .filter(|d| d.is_dir())
        {
            return parent.to_path_buf();
        }
        std::env::var_os("HOME")
            .map(PathBuf::from)
            .map(|h| {
                let docs = h.join("Documents");
                if docs.is_dir() {
                    docs
                } else {
                    h.join("Downloads")
                }
            })
            .filter(|d| d.is_dir())
            .unwrap_or_else(std::env::temp_dir)
    }

    fn save_active_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(existing) = self.active_tab().file_path.clone() {
            let tab_id = self.active_tab().id;
            if let Err(err) = self.save_tab_by_id_to_path(tab_id, existing, window, cx) {
                self.status_toast = self
                    .locale
                    .toast_error(tr(self.locale).save, &err.to_string());
                cx.notify();
            }
        } else {
            self.save_active_tab_as(window, cx, false);
        }
    }

    fn save_active_tab_as(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        close_after: bool,
    ) {
        let tab_id = self.active_tab().id;
        let dir = self.default_save_dir();
        let suggested = self.active_tab().suggested_filename("tacet");
        let rx = cx.prompt_for_new_path(&dir, Some(&suggested));
        let studio = cx.weak_entity();
        window
            .spawn(cx, async move |cx| {
                if let Ok(Ok(Some(chosen))) = rx.await {
                    let _ = cx.update(|window, cx| {
                        let _ = studio.update(cx, |this, cx| {
                            match this.save_tab_by_id_to_path(tab_id, chosen, window, cx) {
                                Ok(_) => {
                                    if close_after {
                                        if let Some(idx) =
                                            this.tabs.iter().position(|t| t.id == tab_id)
                                        {
                                            this.close_tab_force(idx, window, cx);
                                        }
                                    }
                                }
                                Err(err) => {
                                    this.status_toast = this
                                        .locale
                                        .toast_error(tr(this.locale).save, &err.to_string());
                                    cx.notify();
                                }
                            }
                        });
                    });
                }
            })
            .detach();
    }

    fn export_svg_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tab_id = self.active_tab().id;
        let dir = self.default_save_dir();
        let suggested = self.active_tab().suggested_filename("svg");
        let rx = cx.prompt_for_new_path(&dir, Some(&suggested));
        let studio = cx.weak_entity();
        window
            .spawn(cx, async move |cx| {
                if let Ok(Ok(Some(mut chosen))) = rx.await {
                    if chosen.extension().is_none() {
                        chosen.set_extension("svg");
                    }
                    let _ = cx.update(|window, cx| {
                        let _ = studio.update(cx, |this, cx| {
                            let Some(idx) = this.tabs.iter().position(|t| t.id == tab_id) else {
                                return;
                            };
                            let doc = this.tabs[idx].document.clone();
                            let width_sp = ((f32::from(window.viewport_size().width) - 108.0)
                                .max(460.0))
                                / this.px_per_sp;
                            let engraved =
                                engrave_score(&doc, this.theme.music_font_theme(), width_sp);
                            let svg = render_to_svg(&engraved, this.px_per_sp);
                            match fs::write(&chosen, svg) {
                                Ok(()) => {
                                    this.status_toast = this
                                        .locale
                                        .toast_exported("SVG", &chosen.display().to_string());
                                }
                                Err(err) => {
                                    this.status_toast =
                                        this.locale.toast_error("SVG", &err.to_string());
                                }
                            }
                            cx.notify();
                        });
                    });
                }
            })
            .detach();
    }

    fn export_abc_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tab_id = self.active_tab().id;
        let dir = self.default_save_dir();
        let suggested = self.active_tab().suggested_filename("abc");
        let rx = cx.prompt_for_new_path(&dir, Some(&suggested));
        let studio = cx.weak_entity();
        window
            .spawn(cx, async move |cx| {
                if let Ok(Ok(Some(mut chosen))) = rx.await {
                    if chosen.extension().is_none() {
                        chosen.set_extension("abc");
                    }
                    let _ = cx.update(|_, cx| {
                        let _ = studio.update(cx, |this, cx| {
                            let Some(idx) = this.tabs.iter().position(|t| t.id == tab_id) else {
                                return;
                            };
                            let abc = export_abc(&this.tabs[idx].document);
                            match fs::write(&chosen, abc) {
                                Ok(()) => {
                                    this.status_toast = this
                                        .locale
                                        .toast_exported("ABC", &chosen.display().to_string());
                                }
                                Err(err) => {
                                    this.status_toast =
                                        this.locale.toast_error("ABC", &err.to_string());
                                }
                            }
                            cx.notify();
                        });
                    });
                }
            })
            .detach();
    }

    pub(crate) fn request_close_tab(
        &mut self,
        idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if idx >= self.tabs.len() {
            return;
        }
        if !self.tabs[idx].is_dirty() {
            self.close_tab_force(idx, window, cx);
            return;
        }

        let tab_id = self.tabs[idx].id;
        let title = self.tabs[idx].tab_title(self.locale);
        let msg = self.locale.unsaved_prompt_title(&title);
        let s = tr(self.locale);
        let rx = window.prompt(
            PromptLevel::Warning,
            &msg,
            Some(s.unsaved_prompt_detail),
            &[s.save, s.btn_dont_save, s.btn_cancel],
            cx,
        );
        let studio = cx.weak_entity();
        window
            .spawn(cx, async move |cx| {
                if let Ok(answer) = rx.await {
                    let _ = cx.update(|window, cx| {
                        let _ = studio.update(cx, |this, cx| {
                            let Some(cur_idx) = this.tabs.iter().position(|t| t.id == tab_id)
                            else {
                                return;
                            };
                            match answer {
                                0 => {
                                    // Save then close
                                    if let Some(path) = this.tabs[cur_idx].file_path.clone() {
                                        if this
                                            .save_tab_by_id_to_path(tab_id, path, window, cx)
                                            .is_ok()
                                        {
                                            if let Some(i) =
                                                this.tabs.iter().position(|t| t.id == tab_id)
                                            {
                                                this.close_tab_force(i, window, cx);
                                            }
                                        }
                                    } else {
                                        this.switch_to_tab(cur_idx, window, cx);
                                        this.save_active_tab_as(window, cx, true);
                                    }
                                }
                                1 => {
                                    // Don't Save -> force close
                                    this.close_tab_force(cur_idx, window, cx);
                                }
                                _ => {}
                            }
                        });
                    });
                }
            })
            .detach();
    }

    pub(crate) fn close_tab_force(
        &mut self,
        idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if idx >= self.tabs.len() {
            return;
        }
        if idx == self.active_tab_idx {
            self.audio.stop();
            self.editing_metadata = false;
        }
        if self.tabs.len() == 1 {
            let id = self.next_tab_id;
            self.next_tab_id += 1;
            let num = self.next_untitled_num;
            self.next_untitled_num += 1;
            self.tabs[0] = EditorTab::new_blank(id, num, self.locale);
            self.active_tab_idx = 0;
        } else {
            self.tabs.remove(idx);
            if self.active_tab_idx >= self.tabs.len() {
                self.active_tab_idx = self.tabs.len() - 1;
            } else if idx < self.active_tab_idx {
                self.active_tab_idx -= 1;
            }
        }
        let should_focus = !self.source_view_mode
            && self.ribbon_open
            && self.authoring_mode != AuthoringMode::VimStep;
        self.reopen_inline_session(window, cx, should_focus);
        self.sync_window_title(window);
        cx.notify();
    }

    // Deterministic export helpers used by `--ui-self-test` without triggering OS modal panels.
    pub(crate) fn save_tacet_to_dir(
        &mut self,
        dir: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<PathBuf> {
        let filename = self.active_tab().suggested_filename("tacet");
        let target = self
            .active_tab()
            .file_path
            .clone()
            .unwrap_or_else(|| dir.join(filename));
        self.save_active_tab_to_path(target, window, cx).ok()
    }

    pub(crate) fn export_svg_to_dir(
        &mut self,
        dir: &Path,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> Option<PathBuf> {
        let vp_w: f32 = window.viewport_size().width.into();
        let engraved = self.ensure_engraved(vp_w);
        let svg = render_to_svg(&engraved, self.px_per_sp);
        let out_path = dir.join(self.active_tab().suggested_filename("svg"));
        match fs::write(&out_path, svg) {
            Ok(()) => {
                self.status_toast = self
                    .locale
                    .toast_exported("SVG", &out_path.display().to_string());
                cx.notify();
                Some(out_path)
            }
            Err(err) => {
                self.status_toast = self.locale.toast_error("SVG", &err.to_string());
                cx.notify();
                None
            }
        }
    }

    pub(crate) fn export_abc_to_dir(
        &mut self,
        dir: &Path,
        cx: &mut Context<Self>,
    ) -> Option<PathBuf> {
        let abc = export_abc(&self.active_tab().document);
        let out_path = dir.join(self.active_tab().suggested_filename("abc"));
        match fs::write(&out_path, abc) {
            Ok(()) => {
                self.status_toast = self
                    .locale
                    .toast_exported("ABC", &out_path.display().to_string());
                cx.notify();
                Some(out_path)
            }
            Err(err) => {
                self.status_toast = self.locale.toast_error("ABC", &err.to_string());
                cx.notify();
                None
            }
        }
    }

    // -------------------------------------------------------------------------
    // Inline Measure & Metadata Input Handling
    // -------------------------------------------------------------------------

    pub(crate) fn open_metadata_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let (title, composer) = {
            let meta = &self.active_tab().document.meta;
            (meta.title.clone(), meta.composer.clone())
        };
        self.editing_metadata = true;
        let theme = self.theme;
        let mut focus_target = None;
        self.title_input.update(cx, |inp, cx| {
            inp.theme = theme;
            let len = title.len();
            inp.set_text_and_cursor(title, len, window, cx);
            focus_target = Some(inp.focus_handle.clone());
        });
        self.composer_input.update(cx, |inp, cx| {
            inp.theme = theme;
            let len = composer.len();
            inp.set_text_and_cursor(composer, len, window, cx);
        });
        if let Some(fh) = focus_target {
            window.focus(&fh, cx);
        }
        cx.notify();
    }

    pub(crate) fn commit_metadata_editor(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if !self.editing_metadata {
            return;
        }
        let new_title = self.title_input.read(cx).content.to_string();
        let new_composer = self.composer_input.read(cx).content.to_string();
        let mut meta = self.active_tab().document.meta.clone();
        if !new_title.trim().is_empty() {
            meta.title = new_title.trim().to_owned();
        }
        meta.composer = new_composer.trim().to_owned();
        self.apply_metadata_update(meta, window, cx);
        self.editing_metadata = false;
        window.focus(&self.canvas_focus, cx);
        cx.notify();
    }

    fn apply_metadata_update(
        &mut self,
        new_meta: tacet_ir::ScoreMetadata,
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
            self.status_toast = self.locale.toast_metadata_updated();
            cx.notify();
        }
    }

    fn handle_metadata_input_event(
        &mut self,
        is_title: bool,
        event: InlineInputEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        match event {
            InlineInputEvent::RequestCommit => {
                self.commit_metadata_editor(window, cx);
            }
            InlineInputEvent::RequestDismiss => {
                self.editing_metadata = false;
                window.focus(&self.canvas_focus, cx);
                cx.notify();
            }
            InlineInputEvent::RequestNextMeasure | InlineInputEvent::RequestPrevMeasure => {
                let target_fh = if is_title {
                    self.composer_input.read(cx).focus_handle.clone()
                } else {
                    self.title_input.read(cx).focus_handle.clone()
                };
                window.focus(&target_fh, cx);
                cx.notify();
            }
            InlineInputEvent::TextEdited { .. } | InlineInputEvent::CursorMoved { .. } => {}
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
                let comp = self.downstream_compensation;
                let outcome = {
                    let tab = self.active_tab_mut();
                    if let Some(sess) = &mut tab.inline_session {
                        let prev_comp = sess.compensation_applied_count;
                        let (final_text, final_cursor, tx_opt, preview_midi) = sess
                            .apply_user_edit(
                                dialect.as_ref(),
                                &tab.document,
                                text.clone(),
                                cursor_byte,
                                comp,
                            );
                        let comp_triggered = sess.compensation_applied_count > prev_comp;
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
                        Some((
                            final_text,
                            final_cursor,
                            comp_triggered,
                            mutated,
                            preview_midi,
                        ))
                    } else {
                        None
                    }
                };

                if let Some((final_text, final_cursor, comp_triggered, mutated, preview_midi)) =
                    outcome
                {
                    if final_text != text {
                        self.inline_input.update(cx, |input, cx| {
                            input.set_text_and_cursor(final_text, final_cursor, window, cx);
                        });
                    }
                    if comp_triggered {
                        self.status_toast = self.locale.toast_octave_comp();
                    }
                    if mutated {
                        self.bump_doc_revision(window);
                    }
                    if let Some(midi) = preview_midi {
                        self.audio.preview_note(midi);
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

    fn advance_to_next_measure(
        &mut self,
        auto_append: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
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
        if appended {
            self.bump_doc_revision(window);
        }
        let should_focus = self.ribbon_open
            && !self.source_view_mode
            && self.authoring_mode != AuthoringMode::VimStep;
        self.reopen_inline_session(window, cx, should_focus);
        cx.notify();
    }

    fn step_to_prev_measure(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
            self.reopen_inline_session(window, cx, should_focus);
            cx.notify();
        }
    }

    fn step_selected_note(&mut self, delta: isize, window: &mut Window, cx: &mut Context<Self>) {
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
                    self.audio.preview_note(pitch.to_midi());
                }
            }
            self.reopen_inline_session(window, cx, false);
            cx.notify();
        }
    }

    fn dismiss_top_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.shortcuts_help_open {
            self.shortcuts_help_open = false;
            window.focus(&self.canvas_focus, cx);
        } else if self.editing_metadata {
            self.editing_metadata = false;
            window.focus(&self.canvas_focus, cx);
        } else if self.source_view_mode {
            self.source_view_mode = false;
            if self.ribbon_open && self.authoring_mode != AuthoringMode::VimStep {
                self.reopen_inline_session(window, cx, true);
            } else {
                window.focus(&self.canvas_focus, cx);
            }
        } else if self.ribbon_open {
            self.ribbon_open = false;
            window.focus(&self.canvas_focus, cx);
        } else if self.focus_mode {
            self.focus_mode = false;
        }
        cx.notify();
    }

    // -------------------------------------------------------------------------
    // Authoring Modes, Language, Theme, Playback & Pitch Manipulation
    // -------------------------------------------------------------------------

    pub(crate) fn set_authoring_mode(
        &mut self,
        mode: AuthoringMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.authoring_mode = mode;
        self.sync_input_placeholders(cx);
        if mode == AuthoringMode::VimStep {
            self.ribbon_open = false;
            window.focus(&self.canvas_focus, cx);
            self.status_toast = self
                .locale
                .toast_mode_switched(mode.localized_label(self.locale), true);
        } else {
            self.ribbon_open = true;
            self.reopen_inline_session(window, cx, !self.source_view_mode);
            self.status_toast = self
                .locale
                .toast_mode_switched(mode.localized_label(self.locale), false);
        }
        self.save_prefs();
        cx.notify();
    }

    pub(crate) fn toggle_locale(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.locale = self.locale.next();
        install_app_menus(cx, self.locale);
        self.sync_input_placeholders(cx);
        self.sync_window_title(window);
        self.status_toast = self.locale.toast_lang_switched();
        self.save_prefs();
        cx.notify();
    }

    pub(crate) fn cycle_theme(&mut self, cx: &mut Context<Self>) {
        self.theme = self.theme.next();
        self.sync_input_placeholders(cx);
        self.status_toast = self
            .locale
            .toast_theme_switched(self.theme.localized_name(self.locale));
        self.save_prefs();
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
            let total = self.active_tab().document.measure_count();
            self.status_toast = self.locale.toast_bar_added(total);
            cx.notify();
        }
    }

    pub(crate) fn delete_last_measure(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.active_tab().document.measure_count() <= 1 {
            self.status_toast = self.locale.toast_min_one_bar();
            cx.notify();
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
                self.reopen_inline_session(window, cx, self.ribbon_open && !self.source_view_mode);
            }
            let rem = self.active_tab().document.measure_count();
            self.status_toast = self.locale.toast_bar_removed(rem);
            cx.notify();
        }
    }

    fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let label = {
            let tab = self.active_tab_mut();
            tab.history.undo(&mut tab.document).map(|s| s.label)
        };
        if let Some(lbl) = label {
            self.bump_doc_revision(window);
            self.sync_inline_from_ir(window, cx);
            self.status_toast = format!("{}: {lbl}", tr(self.locale).undo);
            cx.notify();
        }
    }

    fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let label = {
            let tab = self.active_tab_mut();
            tab.history.redo(&mut tab.document).map(|s| s.label)
        };
        if let Some(lbl) = label {
            self.bump_doc_revision(window);
            self.sync_inline_from_ir(window, cx);
            self.status_toast = format!("{}: {lbl}", tr(self.locale).redo);
            cx.notify();
        }
    }

    fn active_selected_event_id(&self) -> Option<tacet_ir::EventId> {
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

    fn transpose_selection(
        &mut self,
        steps: i32,
        octaves: i8,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(ev_id) = self.active_selected_event_id() else {
            return;
        };
        let transposed = {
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
            let Some(pitch) = tab
                .document
                .events
                .get(ev_id)
                .and_then(|e| e.kind.primary_pitch())
            else {
                return;
            };
            let key = tab
                .document
                .effective_key(tab.selection.part_idx, tab.selection.measure_idx);
            let new_pitch = if octaves != 0 {
                pitch.transpose_octaves(octaves)
            } else {
                pitch.transpose_diatonic(steps, key)
            };
            let tx = ScoreTransaction::new(
                format!("Transpose -> {new_pitch}"),
                EditOrigin::CanvasInteraction,
                vec![ScoreOp::MutatePitch {
                    measure: measure_id,
                    event: ev_id,
                    note_idx: 0,
                    new_pitch,
                }],
            );
            if tab.history.apply(&mut tab.document, tx).is_ok() {
                Some(new_pitch)
            } else {
                None
            }
        };
        if let Some(new_pitch) = transposed {
            self.bump_doc_revision(window);
            self.audio.preview_note(new_pitch.to_midi());
            self.sync_inline_from_ir(window, cx);
            self.status_toast = self.locale.toast_transposed(&new_pitch.to_string());
            cx.notify();
        }
    }

    pub(crate) fn toggle_playback(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.audio.playback_snapshot().is_playing {
            self.audio.stop();
            self.status_toast = self.locale.toast_stopped();
        } else {
            let tab = self.active_tab();
            let bar = tab.selection.measure_idx;
            let bpm = tab.document.meta.initial_tempo_bpm;
            self.audio.play_score(&tab.document, bar);
            self.status_toast = self.locale.toast_playing(bar + 1, bpm);
            // Trigger immediate repaint; `TacetStudio::render` schedules subsequent
            // animation frames legally during DrawPhase::Prepaint while playing.
            window.refresh();
        }
        cx.notify();
    }

    fn play_from_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tab = self.active_tab();
        let bpm = tab.document.meta.initial_tempo_bpm;
        self.audio.play_score(&tab.document, 0);
        self.status_toast = self.locale.toast_playing(1, bpm);
        window.refresh();
        cx.notify();
    }

    fn handle_canvas_key_down(
        &mut self,
        ev: &KeyDownEvent,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.authoring_mode != AuthoringMode::VimStep
            || self.shortcuts_help_open
            || self.editing_metadata
        {
            return;
        }
        let key_input = KeystrokeInput {
            key: ev.keystroke.key.clone(),
            shift: ev.keystroke.modifiers.shift,
            alt: ev.keystroke.modifiers.alt,
            cmd_or_ctrl: ev.keystroke.modifiers.platform || ev.keystroke.modifiers.control,
        };
        let (handled, mutated, preview_midi, status_hint) = {
            let idx = self.active_tab_idx.min(self.tabs.len().saturating_sub(1));
            let tab = &mut self.tabs[idx];
            let outcome =
                self.vim_controller
                    .handle_key(&key_input, &mut tab.selection, &tab.document);
            let mut mutated = false;
            if outcome.handled {
                if let Some(tx) = outcome.transaction {
                    if tab.history.apply(&mut tab.document, tx).is_ok() {
                        mutated = true;
                    }
                }
            }
            (
                outcome.handled,
                mutated,
                outcome.preview_midi,
                outcome.status_hint,
            )
        };
        if handled {
            if mutated {
                self.bump_doc_revision(window);
            }
            if let Some(midi) = preview_midi {
                self.audio.preview_note(midi);
            }
            if let Some(hint) = status_hint {
                self.status_toast = hint;
            }
            cx.notify();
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
                let pitch = {
                    let tab = self.active_tab_mut();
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
                if let Some(pitch) = pitch {
                    self.audio.preview_note(pitch.to_midi());
                    self.active_drag = Some(ActiveNoteDrag {
                        part_idx,
                        measure_idx,
                        event_id,
                        start_y_px: f32::from(local_pos.y),
                        initial_pitch: pitch,
                        last_steps_delta: 0,
                    });
                    self.status_toast = self
                        .locale
                        .toast_selected_note(measure_idx + 1, &pitch.to_string());
                }
                if self.authoring_mode != AuthoringMode::VimStep {
                    self.ribbon_open = true;
                    self.reopen_inline_session(window, cx, true);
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
                {
                    let tab = self.active_tab_mut();
                    tab.selection = ScoreSelection {
                        part_idx,
                        measure_idx,
                        voice_idx: 0,
                        event_idx: Some(0),
                    };
                }
                self.status_toast = self.locale.toast_selected_bar(measure_idx + 1);
                if self.authoring_mode != AuthoringMode::VimStep {
                    self.ribbon_open = true;
                    self.reopen_inline_session(window, cx, true);
                } else {
                    window.focus(&self.canvas_focus, cx);
                }
                cx.notify();
            }
        }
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
        let dy_px = drag.start_y_px - f32::from(local_pos.y);
        let step_px = self.px_per_sp * 0.5;
        let steps_delta = (dy_px / step_px).round() as i32;
        if steps_delta == drag.last_steps_delta {
            return;
        }
        drag.last_steps_delta = steps_delta;
        let part_idx = drag.part_idx;
        let measure_idx = drag.measure_idx;
        let event_id = drag.event_id;
        let initial_pitch = drag.initial_pitch;

        let new_pitch_opt = {
            let tab = self.active_tab_mut();
            let Some(measure) = tab
                .document
                .parts
                .get(part_idx)
                .and_then(|p| p.measures.get(measure_idx))
            else {
                return;
            };
            let measure_id = measure.id;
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
            if tab.history.apply(&mut tab.document, tx).is_ok() {
                Some(new_pitch)
            } else {
                None
            }
        };
        if let Some(new_pitch) = new_pitch_opt {
            self.bump_doc_revision(window);
            self.audio.preview_note(new_pitch.to_midi());
            self.sync_inline_from_ir(window, cx);
            self.status_toast = self.locale.toast_transposed(&new_pitch.to_string());
            cx.notify();
        }
    }

    fn poll_hardware_midi(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let incoming = self.midi.poll_note_ons();
        if incoming.is_empty() {
            return;
        }
        let mut mutated = false;
        let idx = self.active_tab_idx.min(self.tabs.len().saturating_sub(1));
        for (midi_pitch, velocity) in incoming {
            self.audio.preview_note(midi_pitch);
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
            self.status_toast = format!("MIDI NoteIn ({midi_pitch})");
        }
        if mutated {
            self.bump_doc_revision(window);
            self.sync_inline_from_ir(window, cx);
        }
        cx.notify();
    }

    // -------------------------------------------------------------------------
    // UI Sub-Renderers (Tab Bar, Segmented Toolbar, Sidebar, Ribbon, Source, Modal)
    // -------------------------------------------------------------------------

    fn render_tab_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.theme.palette();
        let s = tr(self.locale);
        let sidebar_active = self.sidebar_open && !self.focus_mode;

        let mut tab_items = Vec::with_capacity(self.tabs.len());
        for (idx, tab) in self.tabs.iter().enumerate() {
            let active = idx == self.active_tab_idx;
            let dirty = tab.is_dirty();
            let tab_id = tab.id;
            let title = tab.tab_title(self.locale);

            tab_items.push(
                div()
                    .id(("tab", tab_id))
                    .relative()
                    .h(px(30.0))
                    .max_w(px(210.0))
                    .px_2p5()
                    .rounded_t_md()
                    .cursor_pointer()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .border_t_1()
                    .border_l_1()
                    .border_r_1()
                    .border_color(if active {
                        palette.border
                    } else {
                        gpui::transparent_black()
                    })
                    .bg(if active {
                        palette.page_bg
                    } else {
                        palette.tab_bar_bg
                    })
                    .when(!active, |el| el.hover(|st| st.bg(palette.hover_bg)))
                    .when(active, |el| {
                        el.child(
                            div()
                                .absolute()
                                .top_0()
                                .left_0()
                                .right_0()
                                .h(px(2.0))
                                .bg(palette.accent),
                        )
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            this.switch_to_tab(idx, window, cx);
                        }),
                    )
                    .when(dirty, |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(palette.accent)
                                .font_weight(gpui::FontWeight::BOLD)
                                .child("●"),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .whitespace_nowrap()
                            .text_xs()
                            .font_weight(if active {
                                gpui::FontWeight::SEMIBOLD
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .text_color(if active {
                                palette.text_primary
                            } else {
                                palette.text_muted
                            })
                            .child(title),
                    )
                    .child(
                        div()
                            .id(("tab-close", tab_id))
                            .w(px(16.0))
                            .h(px(16.0))
                            .rounded_sm()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .text_color(palette.text_muted)
                            .hover(|st| st.bg(palette.active_bg).text_color(palette.text_primary))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.request_close_tab(idx, window, cx);
                                }),
                            )
                            .child("×"),
                    ),
            );
        }

        div()
            .w_full()
            .h(px(38.0))
            .px_2p5()
            .pt_1p5()
            .bg(palette.tab_bar_bg)
            .border_b_1()
            .border_color(palette.border)
            .flex()
            .flex_row()
            .items_end()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex_1()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_end()
                    .gap_1()
                    .child(
                        div()
                            .id("btn-sidebar")
                            .mb_1()
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .text_xs()
                            .bg(if sidebar_active {
                                palette.pill_active_bg
                            } else {
                                gpui::transparent_black()
                            })
                            .text_color(if sidebar_active {
                                palette.pill_active_fg
                            } else {
                                palette.text_muted
                            })
                            .when(!sidebar_active, |el| el.hover(|st| st.bg(palette.hover_bg)))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.focus_mode = false;
                                    this.sidebar_open = !this.sidebar_open;
                                    this.save_prefs();
                                    cx.notify();
                                }),
                            )
                            .child("☰"),
                    )
                    .child(
                        div()
                            .id("tab-strip")
                            .flex_1()
                            .min_w_0()
                            .overflow_x_scroll()
                            .flex()
                            .flex_row()
                            .items_end()
                            .gap_1()
                            .children(tab_items)
                            .child(
                                div()
                                    .id("btn-new-tab")
                                    .mb_1()
                                    .w(px(26.0))
                                    .h(px(26.0))
                                    .rounded_md()
                                    .cursor_pointer()
                                    .flex()
                                    .items_center()
                                    .justify_center()
                                    .text_sm()
                                    .text_color(palette.text_muted)
                                    .hover(|st| {
                                        st.bg(palette.hover_bg).text_color(palette.text_primary)
                                    })
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, window, cx| {
                                            this.new_blank_tab(window, cx);
                                        }),
                                    )
                                    .child("+"),
                            ),
                    ),
            )
            .child(
                div()
                    .mb_1()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .id("btn-focus-mode")
                            .px_2()
                            .py_0p5()
                            .rounded_md()
                            .cursor_pointer()
                            .text_xs()
                            .bg(if self.focus_mode {
                                palette.accent_soft
                            } else {
                                gpui::transparent_black()
                            })
                            .text_color(if self.focus_mode {
                                palette.accent
                            } else {
                                palette.text_muted
                            })
                            .hover(|st| st.bg(palette.hover_bg))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.focus_mode = !this.focus_mode;
                                    cx.notify();
                                }),
                            )
                            .child(s.btn_zen),
                    )
                    .child(
                        div()
                            .id("btn-locale")
                            .px_2()
                            .py_0p5()
                            .rounded_md()
                            .cursor_pointer()
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .bg(palette.pill_bg)
                            .text_color(palette.text_primary)
                            .hover(|st| st.bg(palette.hover_bg))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    this.toggle_locale(window, cx);
                                }),
                            )
                            .child(self.locale.badge()),
                    )
                    .child(
                        div()
                            .id("btn-theme")
                            .px_2()
                            .py_0p5()
                            .rounded_md()
                            .cursor_pointer()
                            .text_xs()
                            .bg(palette.pill_bg)
                            .text_color(palette.text_primary)
                            .hover(|st| st.bg(palette.hover_bg))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.cycle_theme(cx);
                                }),
                            )
                            .child(self.theme.localized_name(self.locale)),
                    )
                    .child(
                        div()
                            .id("btn-help")
                            .w(px(24.0))
                            .h(px(22.0))
                            .rounded_md()
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_xs()
                            .font_weight(gpui::FontWeight::BOLD)
                            .bg(if self.shortcuts_help_open {
                                palette.accent
                            } else {
                                palette.pill_bg
                            })
                            .text_color(if self.shortcuts_help_open {
                                gpui::white()
                            } else {
                                palette.text_primary
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.shortcuts_help_open = !this.shortcuts_help_open;
                                    cx.notify();
                                }),
                            )
                            .child("?"),
                    ),
            )
    }

    fn render_toolbar(&self, is_playing: bool, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.theme.palette();
        let s = tr(self.locale);
        let tab = self.active_tab();
        let dirty = tab.is_dirty();
        let can_undo = tab.history.undo_len() > 0;
        let can_redo = tab.history.redo_len() > 0;
        let zoom_pct = ((self.px_per_sp / 11.5) * 100.0).round() as i32;

        let divider = || div().w(px(1.0)).h(px(18.0)).mx_1().bg(palette.border);

        div()
            .w_full()
            .px_3()
            .py_1p5()
            .bg(palette.chrome_bg)
            .border_b_1()
            .border_color(palette.border)
            .flex()
            .flex_row()
            .flex_wrap()
            .items_center()
            .justify_between()
            .gap_2()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .flex_wrap()
                    .items_center()
                    .gap_1()
                    // File actions
                    .child(
                        div()
                            .id("btn-open")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .text_xs()
                            .bg(palette.pill_bg)
                            .text_color(palette.text_primary)
                            .hover(|st| st.bg(palette.hover_bg))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    this.open_file_dialog(window, cx);
                                }),
                            )
                            .child(s.btn_open),
                    )
                    .child(
                        div()
                            .id("btn-save")
                            .px_2p5()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .text_xs()
                            .font_weight(if dirty {
                                gpui::FontWeight::SEMIBOLD
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .bg(if dirty {
                                palette.accent_soft
                            } else {
                                palette.pill_bg
                            })
                            .text_color(if dirty {
                                palette.accent
                            } else {
                                palette.text_primary
                            })
                            .hover(|st| st.bg(palette.hover_bg))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    this.save_active_tab(window, cx);
                                }),
                            )
                            .child(if dirty {
                                format!("● {}", s.btn_save)
                            } else {
                                s.btn_save.to_owned()
                            }),
                    )
                    .child(
                        div()
                            .id("btn-svg")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .text_xs()
                            .bg(palette.pill_bg)
                            .text_color(palette.text_primary)
                            .hover(|st| st.bg(palette.hover_bg))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    this.export_svg_dialog(window, cx);
                                }),
                            )
                            .child(s.btn_svg),
                    )
                    .child(
                        div()
                            .id("btn-abc")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .text_xs()
                            .bg(palette.pill_bg)
                            .text_color(palette.text_primary)
                            .hover(|st| st.bg(palette.hover_bg))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    this.export_abc_dialog(window, cx);
                                }),
                            )
                            .child(s.btn_abc),
                    )
                    .child(divider())
                    // Segmented Authoring Dialect capsule
                    .child(
                        div()
                            .p_0p5()
                            .rounded_lg()
                            .bg(palette.pill_bg)
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_0p5()
                            .child(self.render_mode_pill(AuthoringMode::LilyRelative, cx))
                            .child(self.render_mode_pill(AuthoringMode::JianpuMovableDo, cx))
                            .child(self.render_mode_pill(AuthoringMode::VimStep, cx)),
                    )
                    .child(
                        div()
                            .id("btn-source-toggle")
                            .px_2p5()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .text_xs()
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
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    this.toggle_source_view(window, cx);
                                }),
                            )
                            .child(if self.source_view_mode {
                                s.btn_score
                            } else {
                                s.btn_source
                            }),
                    )
                    .child(divider())
                    // Undo/Redo + Bars + Zoom
                    .child(
                        div()
                            .id("btn-undo")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .text_xs()
                            .bg(palette.pill_bg)
                            .text_color(if can_undo {
                                palette.text_primary
                            } else {
                                palette.text_muted.opacity(0.45)
                            })
                            .hover(|st| st.bg(palette.hover_bg))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| this.undo(window, cx)),
                            )
                            .child("↶"),
                    )
                    .child(
                        div()
                            .id("btn-redo")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .text_xs()
                            .bg(palette.pill_bg)
                            .text_color(if can_redo {
                                palette.text_primary
                            } else {
                                palette.text_muted.opacity(0.45)
                            })
                            .hover(|st| st.bg(palette.hover_bg))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| this.redo(window, cx)),
                            )
                            .child("↷"),
                    )
                    .child(
                        div()
                            .id("btn-add-bar")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .text_xs()
                            .bg(palette.pill_bg)
                            .text_color(palette.text_primary)
                            .hover(|st| st.bg(palette.hover_bg))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    this.append_measure(window, cx);
                                }),
                            )
                            .child(s.btn_add_bar),
                    )
                    .child(
                        div()
                            .id("btn-del-bar")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .text_xs()
                            .bg(palette.pill_bg)
                            .text_color(palette.text_primary)
                            .hover(|st| st.bg(palette.hover_bg))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    this.delete_last_measure(window, cx);
                                }),
                            )
                            .child(s.btn_del_bar),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .rounded_md()
                            .bg(palette.pill_bg)
                            .child(
                                div()
                                    .id("btn-zoom-out")
                                    .px_1p5()
                                    .py_1()
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .hover(|st| st.bg(palette.hover_bg))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.px_per_sp = (this.px_per_sp - 1.5).max(7.0);
                                            cx.notify();
                                        }),
                                    )
                                    .child("−"),
                            )
                            .child(
                                div()
                                    .id("btn-zoom-reset")
                                    .px_1p5()
                                    .py_1()
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_muted)
                                    .hover(|st| st.bg(palette.hover_bg))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.px_per_sp = 11.5;
                                            cx.notify();
                                        }),
                                    )
                                    .child(format!("{zoom_pct}%")),
                            )
                            .child(
                                div()
                                    .id("btn-zoom-in")
                                    .px_1p5()
                                    .py_1()
                                    .cursor_pointer()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .hover(|st| st.bg(palette.hover_bg))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, _, cx| {
                                            this.px_per_sp = (this.px_per_sp + 1.5).min(22.0);
                                            cx.notify();
                                        }),
                                    )
                                    .child("+"),
                            ),
                    ),
            )
            // Primary Transport CTA
            .child(
                div()
                    .id("btn-play")
                    .px_3()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .shadow_xs()
                    .bg(if is_playing {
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
                    .child(if is_playing {
                        format!("{} (⌘↵)", s.btn_stop)
                    } else {
                        format!("{} (⌘↵)", s.btn_play)
                    }),
            )
    }

    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.theme.palette();
        let s = tr(self.locale);
        let active_tab = self.active_tab();
        let meta = &active_tab.document.meta;
        let current_key = meta.initial_key;
        let current_time = meta.initial_time;
        let current_bpm = meta.initial_tempo_bpm;
        let has_path = active_tab.file_path.is_some();

        let section_hdr = |label: &'static str| {
            div()
                .mt_3()
                .mb_1()
                .px_1()
                .text_xs()
                .font_weight(gpui::FontWeight::SEMIBOLD)
                .text_color(palette.text_muted)
                .child(label)
        };

        let mut open_tab_rows = Vec::with_capacity(self.tabs.len());
        for (idx, tab) in self.tabs.iter().enumerate() {
            let is_cur = idx == self.active_tab_idx;
            let title = tab.tab_title(self.locale);
            let dirty = tab.is_dirty();
            open_tab_rows.push(
                div()
                    .id(("side-tab", tab.id))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .bg(if is_cur {
                        palette.accent_soft
                    } else {
                        gpui::transparent_black()
                    })
                    .hover(|st| st.bg(palette.hover_bg))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            this.switch_to_tab(idx, window, cx);
                        }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_xs()
                            .text_color(if is_cur {
                                palette.accent
                            } else {
                                palette.text_primary
                            })
                            .font_weight(if is_cur {
                                gpui::FontWeight::SEMIBOLD
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .child(title),
                    )
                    .when(dirty, |el| {
                        el.child(div().text_xs().text_color(palette.accent).child("●"))
                    }),
            );
        }

        let mut recent_rows = Vec::new();
        for (i, path) in self.prefs.recent_files.iter().enumerate() {
            let name = path
                .file_name()
                .and_then(|n| n.to_str())
                .unwrap_or("score.tacet")
                .to_owned();
            let p_clone = path.clone();
            recent_rows.push(
                div()
                    .id(("recent-file", i))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .text_xs()
                    .text_color(palette.text_primary)
                    .truncate()
                    .hover(|st| st.bg(palette.hover_bg))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            if let Err(err) = this.open_path_in_tab(p_clone.clone(), window, cx) {
                                this.status_toast = this
                                    .locale
                                    .toast_error(tr(this.locale).open_file, &err.to_string());
                                cx.notify();
                            }
                        }),
                    )
                    .child(name),
            );
        }

        let templates = [
            (s.template_autumn, SamplePreset::AutumnLeaves),
            (s.template_ode, SamplePreset::OdeToJoy),
            (s.template_minuet, SamplePreset::MinuetTwoPart),
        ];
        let template_rows: Vec<_> = templates
            .into_iter()
            .enumerate()
            .map(|(i, (label, preset))| {
                div()
                    .id(("side-tpl", i))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .cursor_pointer()
                    .text_xs()
                    .text_color(palette.text_primary)
                    .hover(|st| st.bg(palette.hover_bg))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            this.open_template_tab(preset, window, cx);
                        }),
                    )
                    .child(label)
            })
            .collect();

        let meter_choices = [
            TimeSignature::new(4, 4),
            TimeSignature::new(3, 4),
            TimeSignature::new(2, 4),
            TimeSignature::new(6, 8),
        ];
        let meter_pills: Vec<_> = meter_choices
            .into_iter()
            .enumerate()
            .map(|(i, ts)| {
                let selected = current_time == ts;
                div()
                    .id(("insp-ts", i))
                    .flex_1()
                    .py_0p5()
                    .rounded_sm()
                    .cursor_pointer()
                    .flex()
                    .justify_center()
                    .text_xs()
                    .bg(if selected {
                        palette.pill_active_bg
                    } else {
                        palette.pill_bg
                    })
                    .text_color(if selected {
                        palette.pill_active_fg
                    } else {
                        palette.text_primary
                    })
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            let mut next_meta = this.active_tab().document.meta.clone();
                            next_meta.initial_time = ts;
                            this.apply_metadata_update(next_meta, window, cx);
                        }),
                    )
                    .child(ts.to_string())
            })
            .collect();

        div()
            .id("editor-sidebar")
            .w(px(232.0))
            .h_full()
            .px_2p5()
            .pb_4()
            .bg(palette.sidebar_bg)
            .border_r_1()
            .border_color(palette.border)
            .overflow_y_scroll()
            .flex()
            .flex_col()
            // Section 1: Open Tabs
            .child(section_hdr(s.sidebar_open_tabs))
            .child(div().flex().flex_col().gap_0p5().children(open_tab_rows))
            // Section 2: Recent Files
            .child(section_hdr(s.sidebar_recent_files))
            .child(if recent_rows.is_empty() {
                div()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .text_color(palette.text_muted)
                    .child(s.sidebar_no_recent)
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .children(recent_rows)
                    .into_any_element()
            })
            .when(has_path, |el| {
                el.child(
                    div()
                        .id("btn-reveal-finder")
                        .mt_1()
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .cursor_pointer()
                        .text_xs()
                        .text_color(palette.accent)
                        .hover(|st| st.bg(palette.hover_bg))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, _, cx| {
                                if let Some(path) = this.active_tab().file_path.clone() {
                                    cx.reveal_path(&path);
                                }
                            }),
                        )
                        .child(s.reveal_in_finder),
                )
            })
            // Section 3: Starter Templates
            .child(section_hdr(s.sidebar_templates))
            .child(div().flex().flex_col().gap_0p5().children(template_rows))
            // Section 4: Score Inspector
            .child(section_hdr(s.sidebar_inspector))
            .child(
                div()
                    .p_2()
                    .rounded_lg()
                    .bg(palette.page_bg)
                    .border_1()
                    .border_color(palette.border)
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .id("btn-sidebar-edit-meta")
                            .px_2()
                            .py_1()
                            .rounded_md()
                            .cursor_pointer()
                            .text_xs()
                            .bg(palette.pill_bg)
                            .text_color(palette.text_primary)
                            .hover(|st| st.bg(palette.hover_bg))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    this.open_metadata_editor(window, cx);
                                }),
                            )
                            .child(s.btn_edit_title),
                    )
                    // Key Signature Stepper
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .text_xs()
                            .child(div().text_color(palette.text_muted).child(s.label_key))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .id("insp-key-flat")
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded_sm()
                                            .cursor_pointer()
                                            .bg(palette.pill_bg)
                                            .text_color(palette.text_primary)
                                            .hover(|st| st.bg(palette.hover_bg))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, window, cx| {
                                                    let mut next_meta =
                                                        this.active_tab().document.meta.clone();
                                                    let f = (next_meta.initial_key.fifths - 1)
                                                        .clamp(-7, 7);
                                                    next_meta.initial_key = KeySignature::new(f);
                                                    this.apply_metadata_update(
                                                        next_meta, window, cx,
                                                    );
                                                }),
                                            )
                                            .child("♭"),
                                    )
                                    .child(
                                        div()
                                            .min_w(px(52.0))
                                            .flex()
                                            .justify_center()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(palette.text_primary)
                                            .child(current_key.display_name()),
                                    )
                                    .child(
                                        div()
                                            .id("insp-key-sharp")
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded_sm()
                                            .cursor_pointer()
                                            .bg(palette.pill_bg)
                                            .text_color(palette.text_primary)
                                            .hover(|st| st.bg(palette.hover_bg))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, window, cx| {
                                                    let mut next_meta =
                                                        this.active_tab().document.meta.clone();
                                                    let f = (next_meta.initial_key.fifths + 1)
                                                        .clamp(-7, 7);
                                                    next_meta.initial_key = KeySignature::new(f);
                                                    this.apply_metadata_update(
                                                        next_meta, window, cx,
                                                    );
                                                }),
                                            )
                                            .child("♯"),
                                    ),
                            ),
                    )
                    // Time Signature
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .text_xs()
                                    .text_color(palette.text_muted)
                                    .child(s.label_time),
                            )
                            .child(div().flex().flex_row().gap_1().children(meter_pills)),
                    )
                    // Tempo BPM Stepper
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .text_xs()
                            .child(div().text_color(palette.text_muted).child(s.label_tempo))
                            .child(
                                div()
                                    .flex()
                                    .flex_row()
                                    .items_center()
                                    .gap_1()
                                    .child(
                                        div()
                                            .id("insp-bpm-down")
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded_sm()
                                            .cursor_pointer()
                                            .bg(palette.pill_bg)
                                            .text_color(palette.text_primary)
                                            .hover(|st| st.bg(palette.hover_bg))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, window, cx| {
                                                    let mut next_meta =
                                                        this.active_tab().document.meta.clone();
                                                    next_meta.initial_tempo_bpm = next_meta
                                                        .initial_tempo_bpm
                                                        .saturating_sub(5)
                                                        .clamp(30, 280);
                                                    this.apply_metadata_update(
                                                        next_meta, window, cx,
                                                    );
                                                }),
                                            )
                                            .child("−5"),
                                    )
                                    .child(
                                        div()
                                            .min_w(px(52.0))
                                            .flex()
                                            .justify_center()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(palette.text_primary)
                                            .child(format!("♩={current_bpm}")),
                                    )
                                    .child(
                                        div()
                                            .id("insp-bpm-up")
                                            .px_1p5()
                                            .py_0p5()
                                            .rounded_sm()
                                            .cursor_pointer()
                                            .bg(palette.pill_bg)
                                            .text_color(palette.text_primary)
                                            .hover(|st| st.bg(palette.hover_bg))
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, window, cx| {
                                                    let mut next_meta =
                                                        this.active_tab().document.meta.clone();
                                                    next_meta.initial_tempo_bpm = next_meta
                                                        .initial_tempo_bpm
                                                        .saturating_add(5)
                                                        .clamp(30, 280);
                                                    this.apply_metadata_update(
                                                        next_meta, window, cx,
                                                    );
                                                }),
                                            )
                                            .child("+5"),
                                    ),
                            ),
                    ),
            )
    }

    fn render_inline_ribbon(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.theme.palette();
        let s = tr(self.locale);
        let tab = self.active_tab();
        let dialect_badge = self
            .active_text_dialect()
            .map(|d| d.capabilities().short_badge)
            .unwrap_or("DIALECT");
        let supports_guard = self
            .active_text_dialect()
            .map(|d| d.capabilities().supports_downstream_compensation)
            .unwrap_or(false);

        let time = tab
            .document
            .effective_time(tab.selection.part_idx, tab.selection.measure_idx);
        let key = tab
            .document
            .effective_key(tab.selection.part_idx, tab.selection.measure_idx);

        let (beat_text, beat_color, diag_info) = if let Some(sess) = &tab.inline_session {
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
            .shadow_sm()
            .bg(palette.chrome_bg)
            .border_1()
            .border_color(palette.ribbon_border.opacity(0.7))
            .flex()
            .flex_col()
            .gap_1()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .id("ribbon-prev-bar")
                            .px_1p5()
                            .py_0p5()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(palette.pill_bg)
                            .text_color(palette.text_primary)
                            .text_xs()
                            .hover(|st| st.bg(palette.hover_bg))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    this.step_to_prev_measure(window, cx);
                                }),
                            )
                            .child("‹"),
                    )
                    .child(
                        div()
                            .px_2()
                            .py_0p5()
                            .rounded_md()
                            .bg(palette.pill_active_bg)
                            .text_color(palette.pill_active_fg)
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .child(self.locale.ribbon_header(
                                dialect_badge,
                                tab.selection.measure_idx + 1,
                                &time.to_string(),
                                key.display_name(),
                            )),
                    )
                    .child(
                        div()
                            .id("ribbon-next-bar")
                            .px_1p5()
                            .py_0p5()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(palette.pill_bg)
                            .text_color(palette.text_primary)
                            .text_xs()
                            .hover(|st| st.bg(palette.hover_bg))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    this.advance_to_next_measure(true, window, cx);
                                }),
                            )
                            .child("›"),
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
                                        this.status_toast = this
                                            .locale
                                            .toast_octave_guard(this.downstream_compensation);
                                        this.save_prefs();
                                        cx.notify();
                                    }),
                                )
                                .child(if guard_on {
                                    s.octave_guard_on
                                } else {
                                    s.octave_guard_off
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
                            .hover(|st| st.bg(palette.hover_bg))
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
                    .child(s.inline_quick_guide),
            );
        }
        ribbon
    }

    fn render_projected_source_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.theme.palette();
        let s = tr(self.locale);
        let tab = self.active_tab();
        let dialect = self
            .active_text_dialect()
            .unwrap_or_else(|| self.registry.get_text_dialect("lily-relative").unwrap());
        let caps = dialect.capabilities();

        let mut rows = Vec::new();
        for (p_idx, part) in tab.document.parts.iter().enumerate() {
            rows.push(
                div()
                    .mt_3()
                    .mb_1()
                    .text_sm()
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(palette.accent)
                    .child(self.locale.part_header(
                        p_idx + 1,
                        &part.name,
                        part.initial_clef.as_str(),
                    ))
                    .into_any_element(),
            );
            for (m_idx, measure) in part.measures.iter().enumerate() {
                let ctx = DialectContext::from_document(
                    &tab.document,
                    p_idx,
                    m_idx,
                    0,
                    self.downstream_compensation,
                );
                let projected = dialect.project_measure(&ctx, measure, &tab.document, 0);
                let is_selected =
                    tab.selection.part_idx == p_idx && tab.selection.measure_idx == m_idx;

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
                        .hover(|st| st.bg(palette.hover_bg))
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
                                {
                                    let t = this.active_tab_mut();
                                    t.selection.part_idx = p_idx;
                                    t.selection.measure_idx = m_idx;
                                    t.selection.event_idx = Some(0);
                                }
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
            .shadow_md()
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
                    .flex_wrap()
                    .justify_between()
                    .items_center()
                    .mb_2()
                    .gap_2()
                    .child(
                        div()
                            .text_base()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(palette.text_primary)
                            .child(self.locale.source_view_title(caps.display_name)),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(palette.text_muted)
                            .child(s.source_view_hint),
                    ),
            )
            .children(rows)
    }

    fn render_shortcuts_modal(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.theme.palette();
        let s = tr(self.locale);

        let group_cards: Vec<_> = s
            .shortcut_groups
            .iter()
            .map(|group| {
                let rows: Vec<_> = group
                    .items
                    .iter()
                    .map(|(keys, desc)| {
                        div()
                            .py_1()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_between()
                            .gap_3()
                            .border_b_1()
                            .border_color(palette.border.opacity(0.5))
                            .child(
                                div()
                                    .flex_1()
                                    .text_xs()
                                    .text_color(palette.text_primary)
                                    .child(*desc),
                            )
                            .child(
                                div()
                                    .px_1p5()
                                    .py_0p5()
                                    .rounded_sm()
                                    .bg(palette.pill_bg)
                                    .border_1()
                                    .border_color(palette.border)
                                    .font_family("Menlo")
                                    .text_xs()
                                    .text_color(palette.accent)
                                    .whitespace_nowrap()
                                    .child(*keys),
                            )
                    })
                    .collect();

                div()
                    .w(px(330.0))
                    .p_3()
                    .rounded_lg()
                    .bg(palette.chrome_bg)
                    .border_1()
                    .border_color(palette.border)
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .mb_1()
                            .text_xs()
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(palette.accent)
                            .child(group.title),
                    )
                    .children(rows)
            })
            .collect();

        div()
            .id("shortcuts-modal-backdrop")
            .size_full()
            .absolute()
            .top_0()
            .left_0()
            .occlude()
            .bg(palette.modal_backdrop)
            .flex()
            .items_center()
            .justify_center()
            .p_6()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, window, cx| {
                    this.shortcuts_help_open = false;
                    window.focus(&this.canvas_focus, cx);
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("shortcuts-modal-card")
                    .w_full()
                    .max_w(px(740.0))
                    .max_h(px(640.0))
                    .p_5()
                    .rounded_xl()
                    .shadow_xl()
                    .bg(palette.page_bg)
                    .border_1()
                    .border_color(palette.border)
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_3()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _, _, cx| {
                            cx.stop_propagation();
                        }),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_start()
                            .justify_between()
                            .gap_3()
                            .child(
                                div()
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .text_lg()
                                            .font_weight(gpui::FontWeight::BOLD)
                                            .text_color(palette.text_primary)
                                            .child(s.shortcuts_modal_title),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_muted)
                                            .child(s.shortcuts_modal_subtitle),
                                    ),
                            )
                            .child(
                                div()
                                    .id("btn-close-shortcuts")
                                    .px_2()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .bg(palette.pill_bg)
                                    .text_color(palette.text_primary)
                                    .text_xs()
                                    .hover(|st| st.bg(palette.hover_bg))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, window, cx| {
                                            this.shortcuts_help_open = false;
                                            window.focus(&this.canvas_focus, cx);
                                            cx.notify();
                                        }),
                                    )
                                    .child("Esc ×"),
                            ),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .flex_wrap()
                            .gap_3()
                            .children(group_cards),
                    )
                    .child(
                        div()
                            .pt_1()
                            .text_xs()
                            .text_color(palette.text_muted)
                            .child(s.shortcuts_modal_close_hint),
                    ),
            )
    }

    fn toggle_source_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.source_view_mode = !self.source_view_mode;
        if self.source_view_mode {
            window.focus(&self.canvas_focus, cx);
        } else if self.ribbon_open && self.authoring_mode != AuthoringMode::VimStep {
            self.reopen_inline_session(window, cx, true);
        }
        cx.notify();
    }

    fn render_mode_pill(&self, mode: AuthoringMode, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.theme.palette();
        let active = self.authoring_mode == mode;
        div()
            .id(("mode", mode as usize))
            .px_2()
            .py_0p5()
            .rounded_md()
            .cursor_pointer()
            .bg(if active {
                palette.accent
            } else {
                gpui::transparent_black()
            })
            .when(!active, |el| el.hover(|st| st.bg(palette.hover_bg)))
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
            .child(mode.localized_label(self.locale))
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
        let s = tr(self.locale);
        let vp_w: f32 = window.viewport_size().width.into();
        let engraved = self.ensure_engraved(vp_w);
        let active_event_id = self.active_selected_event_id();
        let playback_cursor = if playback.is_playing {
            engraved.cursor_for_global_quarter_beat(playback.current_quarter_beat)
        } else {
            None
        };

        let tab = self.active_tab();
        let selected_part = tab.selection.part_idx;
        let selected_measure = tab.selection.measure_idx;
        let doc_title = tab.document.meta.title.clone();
        let doc_composer = tab.document.meta.composer.clone();
        let doc_subtitle = self.locale.score_subtitle(
            &doc_composer,
            tab.document.meta.initial_key.display_name(),
            &tab.document.meta.initial_time.to_string(),
            tab.document.meta.initial_tempo_bpm,
        );
        let doc_measure_count = tab.document.measure_count();
        let undo_len = tab.history.undo_len();
        let redo_len = tab.history.redo_len();
        let tab_dirty = tab.is_dirty();
        let file_label = tab
            .file_path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map(str::to_owned)
            .unwrap_or_else(|| s.status_untitled.to_owned());

        let center_content = if self.source_view_mode {
            self.render_projected_source_view(cx).into_any_element()
        } else {
            let mut system_blocks = Vec::with_capacity(engraved.systems.len());
            for sys in &engraved.systems {
                let sys_idx = sys.system_idx;
                let sys_arc = Arc::new(sys.clone());
                let contains_selected = sys.measure_range.contains(&selected_measure);
                let active_measure_frame = if contains_selected {
                    sys.measure_frame(selected_part, selected_measure)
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

                if contains_selected
                    && self.ribbon_open
                    && self.authoring_mode != AuthoringMode::VimStep
                {
                    block = block.child(self.render_inline_ribbon(cx));
                }

                system_blocks.push(block);
            }

            let title_is_ascii = doc_title.is_ascii();
            let subtitle_is_ascii = doc_subtitle.is_ascii();

            let paper_header = if self.editing_metadata {
                div()
                    .w_full()
                    .max_w(px(620.0))
                    .mb_5()
                    .p_3()
                    .rounded_lg()
                    .bg(palette.chrome_bg)
                    .border_1()
                    .border_color(palette.accent.opacity(0.6))
                    .flex()
                    .flex_col()
                    .gap_2()
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .w(px(64.0))
                                    .text_xs()
                                    .text_color(palette.text_muted)
                                    .child(s.label_title),
                            )
                            .child(self.title_input.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_2()
                            .child(
                                div()
                                    .w(px(64.0))
                                    .text_xs()
                                    .text_color(palette.text_muted)
                                    .child(s.label_composer),
                            )
                            .child(self.composer_input.clone()),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .justify_end()
                            .gap_2()
                            .child(
                                div()
                                    .id("btn-meta-cancel")
                                    .px_2p5()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .text_xs()
                                    .bg(palette.pill_bg)
                                    .text_color(palette.text_primary)
                                    .hover(|st| st.bg(palette.hover_bg))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, window, cx| {
                                            this.editing_metadata = false;
                                            window.focus(&this.canvas_focus, cx);
                                            cx.notify();
                                        }),
                                    )
                                    .child(format!("{} (Esc)", s.btn_cancel)),
                            )
                            .child(
                                div()
                                    .id("btn-meta-apply")
                                    .px_3()
                                    .py_1()
                                    .rounded_md()
                                    .cursor_pointer()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .bg(palette.accent)
                                    .text_color(gpui::white())
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(|this, _, window, cx| {
                                            this.commit_metadata_editor(window, cx);
                                        }),
                                    )
                                    .child(format!("{} (↵)", s.btn_apply)),
                            ),
                    )
                    .into_any_element()
            } else {
                div()
                    .id("score-paper-header")
                    .w_full()
                    .mb_5()
                    .px_4()
                    .py_2()
                    .rounded_lg()
                    .cursor_pointer()
                    .hover(|st| st.bg(palette.hover_bg))
                    .flex()
                    .flex_col()
                    .items_center()
                    .gap_1()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            this.open_metadata_editor(window, cx);
                        }),
                    )
                    .child(
                        div()
                            .text_2xl()
                            .when(title_is_ascii, |el| el.font_family("Georgia"))
                            .font_weight(gpui::FontWeight::BOLD)
                            .text_color(palette.text_primary)
                            .child(doc_title),
                    )
                    .child(
                        div()
                            .text_sm()
                            .when(subtitle_is_ascii, |el| el.font_family("Georgia").italic())
                            .text_color(palette.text_muted)
                            .child(doc_subtitle),
                    )
                    .into_any_element()
            };

            div()
                .w_full()
                .max_w(px(1160.0))
                .mx_auto()
                .px_8()
                .py_7()
                .rounded_xl()
                .shadow_md()
                .bg(palette.page_bg)
                .border_1()
                .border_color(palette.border)
                .flex()
                .flex_col()
                .items_center()
                .child(paper_header)
                .children(system_blocks)
                .into_any_element()
        };

        let mode_badge = if self.authoring_mode == AuthoringMode::VimStep {
            self.vim_controller.status_badge()
        } else {
            self.authoring_mode.localized_label(self.locale).to_owned()
        };

        let status_bar = div()
            .w_full()
            .px_3p5()
            .py_1()
            .bg(palette.chrome_bg)
            .border_t_1()
            .border_color(palette.border)
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .text_xs()
            .text_color(palette.text_muted)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .child(
                        div()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(palette.accent)
                            .child(mode_badge),
                    )
                    .child(
                        self.locale
                            .measure_indicator(selected_measure + 1, doc_measure_count),
                    )
                    .child(format!("↶{undo_len} ↷{redo_len}"))
                    .child(
                        div()
                            .text_color(if tab_dirty {
                                palette.warn_fg
                            } else {
                                palette.ok_fg
                            })
                            .child(if tab_dirty {
                                s.status_unsaved
                            } else {
                                s.status_saved
                            }),
                    )
                    .child(file_label),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .child(self.locale.audio_backend_display(&self.audio.backend_label))
                    .child(self.status_toast.clone()),
            );

        div()
            .relative()
            .size_full()
            .bg(palette.window_bg)
            .flex()
            .flex_col()
            .key_context("TacetCanvas")
            .track_focus(&self.canvas_focus)
            .on_key_down(cx.listener(Self::handle_canvas_key_down))
            // System & Help actions
            .on_action(cx.listener(|this, _: &ToggleShortcutsHelp, _, cx| {
                this.shortcuts_help_open = !this.shortcuts_help_open;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleLocaleAction, window, cx| {
                this.toggle_locale(window, cx);
            }))
            .on_action(cx.listener(|this, _: &DismissModalOrRibbon, window, cx| {
                this.dismiss_top_overlay(window, cx);
            }))
            // File & Tab actions
            .on_action(cx.listener(|this, _: &NewTabAction, window, cx| {
                this.new_blank_tab(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenFileAction, window, cx| {
                this.open_file_dialog(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SaveTacetAction, window, cx| {
                this.save_active_tab(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SaveAsAction, window, cx| {
                this.save_active_tab_as(window, cx, false);
            }))
            .on_action(cx.listener(|this, _: &ExportSvgAction, window, cx| {
                this.export_svg_dialog(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ExportAbcAction, window, cx| {
                this.export_abc_dialog(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseTabAction, window, cx| {
                let idx = this.active_tab_idx;
                this.request_close_tab(idx, window, cx);
            }))
            .on_action(cx.listener(|this, _: &NextTabAction, window, cx| {
                this.next_tab(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PrevTabAction, window, cx| {
                this.prev_tab(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectTab1, window, cx| {
                this.select_tab_number(1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectTab2, window, cx| {
                this.select_tab_number(2, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectTab3, window, cx| {
                this.select_tab_number(3, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectTab4, window, cx| {
                this.select_tab_number(4, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectTab5, window, cx| {
                this.select_tab_number(5, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectTab6, window, cx| {
                this.select_tab_number(6, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectTab7, window, cx| {
                this.select_tab_number(7, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectTab8, window, cx| {
                this.select_tab_number(8, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectTab9, window, cx| {
                this.select_tab_number(9, window, cx);
            }))
            .on_action(cx.listener(|this, _: &RevealInFinderAction, _, cx| {
                if let Some(path) = this.active_tab().file_path.clone() {
                    cx.reveal_path(&path);
                }
            }))
            // Edit & Score Structure actions
            .on_action(cx.listener(|this, _: &UndoAction, window, cx| {
                this.undo(window, cx);
            }))
            .on_action(cx.listener(|this, _: &RedoAction, window, cx| {
                this.redo(window, cx);
            }))
            .on_action(cx.listener(|this, _: &EditMetadataAction, window, cx| {
                if this.editing_metadata {
                    this.commit_metadata_editor(window, cx);
                } else {
                    this.open_metadata_editor(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &AppendMeasureAction, window, cx| {
                this.append_measure(window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &DeleteLastMeasureAction, window, cx| {
                    this.delete_last_measure(window, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &ToggleOctaveGuardAction, _, cx| {
                this.downstream_compensation = !this.downstream_compensation;
                this.status_toast = this.locale.toast_octave_guard(this.downstream_compensation);
                this.save_prefs();
                cx.notify();
            }))
            // Authoring & Navigation actions
            .on_action(cx.listener(|this, _: &CycleAuthoringMode, window, cx| {
                this.set_authoring_mode(this.authoring_mode.next(), window, cx);
            }))
            .on_action(cx.listener(|this, _: &SetModeLilyAction, window, cx| {
                this.set_authoring_mode(AuthoringMode::LilyRelative, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SetModeJianpuAction, window, cx| {
                this.set_authoring_mode(AuthoringMode::JianpuMovableDo, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SetModeVimAction, window, cx| {
                this.set_authoring_mode(AuthoringMode::VimStep, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenInlineRibbon, window, cx| {
                if this.authoring_mode == AuthoringMode::VimStep {
                    this.authoring_mode = AuthoringMode::LilyRelative;
                    this.sync_input_placeholders(cx);
                }
                this.ribbon_open = true;
                this.reopen_inline_session(window, cx, true);
                cx.notify();
            }))
            .on_action(
                cx.listener(|this, _: &SelectPrevMeasureAction, window, cx| {
                    this.step_to_prev_measure(window, cx);
                }),
            )
            .on_action(
                cx.listener(|this, _: &SelectNextMeasureAction, window, cx| {
                    this.advance_to_next_measure(false, window, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &SelectPrevNoteAction, window, cx| {
                this.step_selected_note(-1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectNextNoteAction, window, cx| {
                this.step_selected_note(1, window, cx);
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
            // View & Playback actions
            .on_action(cx.listener(|this, _: &TogglePlayback, window, cx| {
                this.toggle_playback(window, cx);
            }))
            .on_action(cx.listener(|this, _: &PlayFromStartAction, window, cx| {
                this.play_from_start(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebarAction, _, cx| {
                this.focus_mode = false;
                this.sidebar_open = !this.sidebar_open;
                this.save_prefs();
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleFocusModeAction, _, cx| {
                this.focus_mode = !this.focus_mode;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleSourceView, window, cx| {
                this.toggle_source_view(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CycleTheme, _, cx| {
                this.cycle_theme(cx);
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
            // Chrome Row 1: Tab bar (hidden only in Focus Mode)
            .when(!self.focus_mode, |el| el.child(self.render_tab_bar(cx)))
            // Chrome Row 2: Segmented Editor Toolbar (hidden in Focus Mode)
            .when(!self.focus_mode, |el| {
                el.child(self.render_toolbar(playback.is_playing, cx))
            })
            // Focus mode subtle exit pill
            .when(self.focus_mode, |el| {
                el.child(
                    div().w_full().px_4().py_1().flex().justify_end().child(
                        div()
                            .id("btn-exit-focus")
                            .px_2p5()
                            .py_0p5()
                            .rounded_md()
                            .cursor_pointer()
                            .bg(palette.chrome_bg)
                            .border_1()
                            .border_color(palette.border)
                            .text_xs()
                            .text_color(palette.text_muted)
                            .hover(|st| st.bg(palette.hover_bg).text_color(palette.text_primary))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    this.focus_mode = false;
                                    cx.notify();
                                }),
                            )
                            .child(s.btn_exit_zen),
                    ),
                )
            })
            // Main Split Workspace: Collapsible Sidebar + Scrollable Score Paper
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .flex()
                    .flex_row()
                    .when(self.sidebar_open && !self.focus_mode, |el| {
                        el.child(self.render_sidebar(cx))
                    })
                    .child(
                        div()
                            .id("score-scroll")
                            .flex_1()
                            .h_full()
                            .overflow_scroll()
                            .p_6()
                            .child(center_content),
                    ),
            )
            // Bottom Status Bar
            .when(!self.focus_mode, |el| el.child(status_bar))
            // Keyboard Shortcuts Modal Overlay
            .when(self.shortcuts_help_open, |el| {
                el.child(self.render_shortcuts_modal(cx))
            })
    }
}
