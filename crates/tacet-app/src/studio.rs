use std::collections::HashMap;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use gpui::{
    actions, canvas, div, point, prelude::*, px, App, Bounds, Context, Entity, FocusHandle,
    Focusable, KeyBinding, KeyDownEvent, Menu, MenuItem, MouseButton, MouseDownEvent,
    MouseMoveEvent, MouseUpEvent, OsAction, PathPromptOptions, Pixels, Point, PromptLevel, Render,
    SharedString, Window,
};
use tacet_audio::{render_score_to_wav, AudioEngine, MidiInputBridge};
use tacet_authoring_api::{
    DialectContext, InlineSessionState, KeystrokeInput, ModalInputController, ScoreSelection,
    TextDialect,
};
use tacet_dialects::{
    default_plugin_dir, seed_default_plugins_in_dir, DialectRegistry, VimStepController,
};
use tacet_engraving::{
    engrave_score, paginate_score, render_to_pdf, render_to_svg, EngravedScore, HitTarget,
    PageLayoutConfig, PointSp,
};
use tacet_format::{export_abc, export_midi, export_musicxml, export_mxl, to_tacet_string};
use tacet_i18n::{bundle, Locale};
use tacet_ir::{
    decompose_duration, duration_from_denom_and_dots, split_duration_into_standard_atoms,
    AnchoredChordSymbol, ArticulationSet, Clef, DynamicMark, EditOrigin, EventKind, KeySignature,
    LyricToken, MeasureRepeat, ScoreDocument, ScoreMetadata, ScoreOp, ScoreTransaction,
    TimeSignature, TimedEvent, VoiceEventSpec,
};

use crate::cli::load_score_from_path;
use crate::inline_input::{Copy, Cut, InlineInputEvent, InlineTextInput, Paste, SelectAll};
use crate::prefs::UserPreferences;
use crate::score_canvas::ScoreSystemElement;
use crate::tab::EditorTab;
use crate::theme::{prefers_serif_latin, StudioTheme};

/// Data-driven parameterized GPUI action selecting any locale in `tacet_i18n::Locale::ALL`.
#[derive(Clone, PartialEq, Debug, gpui::Action)]
#[action(namespace = tacet_studio, no_json)]
pub struct SelectLocaleAction(pub Locale);

/// Data-driven action selecting any native or WASM text authoring dialect by its ID.
#[derive(Clone, PartialEq, Debug, gpui::Action)]
#[action(namespace = tacet_studio, no_json)]
pub struct SelectDialectAction(pub SharedString);

actions!(
    tacet_studio,
    [
        QuitApp,
        ToggleAboutManualAction,
        ToggleLocaleAction,
        SetThemeClassicAction,
        SetThemeRealBookAction,
        SetThemeMidnightAction,
        OpenTemplateAutumnAction,
        OpenTemplateOdeAction,
        OpenTemplateMinuetAction,
        DismissModalOrRibbon,
        NewTabAction,
        OpenFileAction,
        SaveTacetAction,
        SaveAsAction,
        ExportSvgAction,
        ExportPdfAction,
        ExportMusicXmlAction,
        ExportMxlAction,
        ExportMidiAction,
        ExportWavAction,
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
        ReloadWasmPluginsAction,
        ToggleDotAction,
        ToggleTieAction,
        ToggleStaccatoAction,
        ToggleAccentAction,
        ToggleTenutoAction,
        ToggleFermataAction,
        CycleDynamicAction,
        CycleRepeatAction,
        ToggleVolta1Action,
        ToggleVolta2Action,
        ToggleLyricsRibbonAction,
        CycleClefAction,
        AddStaffPartAction,
        RemoveLastPartAction,
        SwitchVoiceAction,
        CycleDurationAction,
        KeyFifthsUpAction,
        KeyFifthsDownAction,
        CycleMeterAction,
        TempoUpAction,
        TempoDownAction,
        CycleAuthoringMode,
        SetModeLilyAction,
        SetModeJianpuAction,
        SetModeVimAction,
        OpenInlineRibbon,
        SelectPrevMeasureAction,
        SelectNextMeasureAction,
        ExtendRangePrevMeasureAction,
        ExtendRangeNextMeasureAction,
        SelectPrevNoteAction,
        SelectNextNoteAction,
        TransposeStepUp,
        TransposeStepDown,
        TransposeOctaveUp,
        TransposeOctaveDown,
        TogglePlayback,
        PlayFromStartAction,
        ToggleMetronomeAction,
        LoadSoundFontAction,
        UseBuiltinPianoAction,
        ToggleSidebarAction,
        ToggleFocusModeAction,
        ToggleSourceView,
        TogglePageViewAction,
        CycleTheme,
        ZoomInAction,
        ZoomOutAction,
        ZoomResetAction,
    ]
);

const COMMON_METERS: &[(u8, u8)] = &[(4, 4), (3, 4), (2, 4), (6, 8), (12, 8), (5, 4)];
const DURATION_CYCLE_DENOMS: &[u32] = &[4, 8, 2, 16, 1];

/// Registers all keyboard shortcuts across global and canvas contexts.
pub fn bind_studio_keys(cx: &mut App) {
    cx.bind_keys([
        // System, About User Manual & Language
        KeyBinding::new("cmd-q", QuitApp, None),
        KeyBinding::new("cmd-shift-/", ToggleAboutManualAction, None),
        KeyBinding::new("f1", ToggleAboutManualAction, None),
        KeyBinding::new("cmd-shift-l", ToggleLocaleAction, None),
        // File & Tabs
        KeyBinding::new("cmd-n", NewTabAction, None),
        KeyBinding::new("cmd-t", NewTabAction, None),
        KeyBinding::new("cmd-o", OpenFileAction, None),
        KeyBinding::new("cmd-s", SaveTacetAction, None),
        KeyBinding::new("cmd-shift-s", SaveAsAction, None),
        KeyBinding::new("cmd-e", ExportSvgAction, None),
        KeyBinding::new("cmd-p", ExportPdfAction, None),
        KeyBinding::new("alt-cmd-p", TogglePageViewAction, None),
        KeyBinding::new("alt-cmd-e", ExportWavAction, None),
        KeyBinding::new("cmd-shift-e", ExportAbcAction, None),
        KeyBinding::new("alt-cmd-r", RevealInFinderAction, None),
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
        // Editing, Score Structure & Musical Attributes
        KeyBinding::new("cmd-z", UndoAction, None),
        KeyBinding::new("cmd-shift-z", RedoAction, None),
        KeyBinding::new("cmd-y", RedoAction, None),
        KeyBinding::new("cmd-i", EditMetadataAction, None),
        KeyBinding::new("cmd-shift-m", AppendMeasureAction, None),
        KeyBinding::new("cmd-shift-backspace", DeleteLastMeasureAction, None),
        KeyBinding::new("cmd-shift-g", ToggleOctaveGuardAction, None),
        KeyBinding::new("alt-.", ToggleDotAction, None),
        KeyBinding::new("alt-t", ToggleTieAction, None),
        KeyBinding::new("alt-s", ToggleStaccatoAction, None),
        KeyBinding::new("alt-a", ToggleAccentAction, None),
        KeyBinding::new("alt--", ToggleTenutoAction, None),
        KeyBinding::new("alt-f", ToggleFermataAction, None),
        KeyBinding::new("ctrl-alt-d", CycleDynamicAction, None),
        KeyBinding::new("ctrl-alt-r", CycleRepeatAction, None),
        KeyBinding::new("ctrl-alt-1", ToggleVolta1Action, None),
        KeyBinding::new("ctrl-alt-2", ToggleVolta2Action, None),
        KeyBinding::new("cmd-l", ToggleLyricsRibbonAction, None),
        KeyBinding::new("ctrl-alt-c", CycleClefAction, None),
        KeyBinding::new("cmd-shift-p", AddStaffPartAction, None),
        KeyBinding::new("alt-cmd-shift-backspace", RemoveLastPartAction, None),
        KeyBinding::new("alt-v", SwitchVoiceAction, None),
        KeyBinding::new("alt-d", CycleDurationAction, None),
        KeyBinding::new("ctrl-alt-up", KeyFifthsUpAction, None),
        KeyBinding::new("ctrl-alt-down", KeyFifthsDownAction, None),
        KeyBinding::new("ctrl-alt-m", CycleMeterAction, None),
        KeyBinding::new("ctrl-alt-=", TempoUpAction, None),
        KeyBinding::new("ctrl-alt--", TempoDownAction, None),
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
        KeyBinding::new("shift-[", ExtendRangePrevMeasureAction, Some("TacetCanvas")),
        KeyBinding::new("shift-]", ExtendRangeNextMeasureAction, Some("TacetCanvas")),
        KeyBinding::new(
            "shift-left",
            ExtendRangePrevMeasureAction,
            Some("TacetCanvas"),
        ),
        KeyBinding::new(
            "shift-right",
            ExtendRangeNextMeasureAction,
            Some("TacetCanvas"),
        ),
        KeyBinding::new("cmd-c", Copy, Some("TacetCanvas")),
        KeyBinding::new("cmd-x", Cut, Some("TacetCanvas")),
        KeyBinding::new("cmd-v", Paste, Some("TacetCanvas")),
        KeyBinding::new("cmd-a", SelectAll, Some("TacetCanvas")),
        // View & Playback
        KeyBinding::new("cmd-enter", TogglePlayback, None),
        KeyBinding::new("cmd-shift-enter", PlayFromStartAction, None),
        KeyBinding::new("alt-cmd-k", ToggleMetronomeAction, None),
        KeyBinding::new("cmd-b", ToggleSidebarAction, None),
        KeyBinding::new("cmd-shift-f", ToggleFocusModeAction, None),
        KeyBinding::new("cmd-/", ToggleSourceView, None),
        KeyBinding::new("cmd-alt-t", CycleTheme, None),
        KeyBinding::new("cmd-=", ZoomInAction, None),
        KeyBinding::new("cmd--", ZoomOutAction, None),
        KeyBinding::new("cmd-0", ZoomResetAction, None),
    ]);
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum AuthoringMode {
    LilyRelative,
    JianpuMovableDo,
    VimStep,
    ExternalWasm(String),
}

impl AuthoringMode {
    pub fn next(&self) -> Self {
        match self {
            Self::LilyRelative => Self::JianpuMovableDo,
            Self::JianpuMovableDo => Self::VimStep,
            Self::VimStep => Self::LilyRelative,
            Self::ExternalWasm(_) => Self::LilyRelative,
        }
    }

    pub fn pref_key(&self) -> &str {
        match self {
            Self::LilyRelative => "lily",
            Self::JianpuMovableDo => "jianpu",
            Self::VimStep => "vim",
            Self::ExternalWasm(id) => id.as_str(),
        }
    }

    pub fn from_pref_key(key: &str) -> Self {
        match key {
            "jianpu" => Self::JianpuMovableDo,
            "vim" => Self::VimStep,
            "lily" | "" => Self::LilyRelative,
            other => Self::ExternalWasm(other.to_owned()),
        }
    }

    pub fn localized_label(&self, locale: Locale, registry: &DialectRegistry) -> String {
        let m = &bundle(locale).modes;
        match self {
            Self::LilyRelative => m.lily.clone(),
            Self::JianpuMovableDo => m.jianpu.clone(),
            Self::VimStep => m.vim.clone(),
            Self::ExternalWasm(id) if id == "fixed-do-wasm" => m.fixed_do_wasm.clone(),
            Self::ExternalWasm(id) => registry
                .get_text_dialect(id)
                .map(|d| d.capabilities().display_name.to_owned())
                .unwrap_or_else(|| id.clone()),
        }
    }

    pub fn dialect_id(&self) -> Option<&str> {
        match self {
            Self::LilyRelative => Some("lily-relative"),
            Self::JianpuMovableDo => Some("jianpu-movable-do"),
            Self::VimStep => None,
            Self::ExternalWasm(id) => Some(id.as_str()),
        }
    }
}

#[derive(Debug, Clone)]
pub(crate) struct ClipboardMeasure {
    events: Vec<TimedEvent>,
    chords: Vec<AnchoredChordSymbol>,
    lyrics: Vec<LyricToken>,
    repeat: MeasureRepeat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SamplePreset {
    BlankScore,
    AutumnLeaves,
    OdeToJoy,
    MinuetTwoPart,
}

/// Active inline header field being edited directly on the score sheet.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum HeaderEditField {
    Title,
    Composer,
    Tempo,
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
    engaged: bool,
    pushed_tx: bool,
}

/// Top-level minimalist multi-tab Tacet GPUI Studio Editor View.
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
    pub(crate) lyrics_mode: bool,
    pub(crate) source_view_mode: bool,
    pub(crate) page_view_mode: bool,
    pub(crate) sidebar_open: bool,
    pub(crate) focus_mode: bool,
    pub(crate) about_manual_open: bool,
    pub(crate) manual_chapter_idx: usize,
    pub(crate) header_edit: Option<HeaderEditField>,
    pub(crate) clipboard_measures: Vec<ClipboardMeasure>,
    loaded_soundfont_bytes: Option<Vec<u8>>,

    pub(crate) inline_input: Entity<InlineTextInput>,
    pub(crate) title_input: Entity<InlineTextInput>,
    pub(crate) composer_input: Entity<InlineTextInput>,
    pub(crate) tempo_input: Entity<InlineTextInput>,

    pub(crate) locale: Locale,
    pub(crate) prefs: UserPreferences,
    persist_prefs: bool,

    pub(crate) theme: StudioTheme,
    pub(crate) px_per_sp: f32,
    pub(crate) system_origins: Arc<Mutex<HashMap<usize, Bounds<Pixels>>>>,
    pub(crate) last_paper_bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,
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

        // Zero tutorial placeholder strings: crisp empty input surfaces.
        let inline_input = cx.new(|cx| InlineTextInput::new(cx, theme));
        let title_input = cx.new(|cx| InlineTextInput::new_plain(cx, theme, ""));
        let composer_input = cx.new(|cx| InlineTextInput::new_plain(cx, theme, ""));
        let tempo_input = cx.new(|cx| InlineTextInput::new_plain(cx, theme, ""));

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
                this.handle_header_input_event(HeaderEditField::Title, event.clone(), window, cx);
            },
        )
        .detach();
        cx.subscribe_in(
            &composer_input,
            window,
            |this, _entity, event: &InlineInputEvent, window, cx| {
                this.handle_header_input_event(
                    HeaderEditField::Composer,
                    event.clone(),
                    window,
                    cx,
                );
            },
        )
        .detach();
        cx.subscribe_in(
            &tempo_input,
            window,
            |this, _entity, event: &InlineInputEvent, window, cx| {
                this.handle_header_input_event(HeaderEditField::Tempo, event.clone(), window, cx);
            },
        )
        .detach();

        let mut registry = DialectRegistry::with_builtins_and_bundled_wasm();
        if launch.persist_prefs {
            if let Some(dir) = default_plugin_dir() {
                let _ = seed_default_plugins_in_dir(&dir);
                registry.reload_wasm_plugins_from_dir(&dir);
            }
        }
        let audio = if launch.headless_audio {
            AudioEngine::new_headless()
        } else {
            AudioEngine::new()
        };
        let midi = MidiInputBridge::try_connect_first();

        let initial_preset = if file_path.is_none() {
            Some(SamplePreset::AutumnLeaves)
        } else {
            None
        };
        let initial_tab = EditorTab::from_document(1, initial_doc, file_path, initial_preset);

        let initial_ribbon = authoring_mode != AuthoringMode::VimStep;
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
            ribbon_open: initial_ribbon,
            lyrics_mode: false,
            source_view_mode: false,
            page_view_mode: false,
            sidebar_open,
            focus_mode: false,
            about_manual_open: false,
            manual_chapter_idx: 0,
            header_edit: None,
            clipboard_measures: Vec::new(),
            loaded_soundfont_bytes: None,
            inline_input,
            title_input,
            composer_input,
            tempo_input,
            locale,
            prefs,
            persist_prefs: launch.persist_prefs,
            theme,
            px_per_sp: 11.5,
            system_origins: Arc::new(Mutex::new(HashMap::new())),
            last_paper_bounds: Arc::new(Mutex::new(None)),
            active_drag: None,
            audio,
            midi,
            status_toast: String::new(),
        };
        studio.refresh_app_menus(cx);
        studio.reopen_inline_session(window, cx, initial_ribbon);
        studio.sync_window_title(window);
        studio
    }

    /// Rebuilds the native macOS Menu Bar with localized labels and live checkmarks.
    pub(crate) fn refresh_app_menus(&self, cx: &mut App) {
        let b = bundle(self.locale);
        let mut language_items: Vec<MenuItem> = Locale::ALL
            .iter()
            .map(|&loc| {
                MenuItem::action(loc.native_name(), SelectLocaleAction(loc))
                    .checked(self.locale == loc)
            })
            .collect();
        language_items.push(MenuItem::separator());
        language_items.push(MenuItem::action(
            b.actions.switch_language.as_str(),
            ToggleLocaleAction,
        ));

        cx.set_menus([
            Menu::new("Tacet").items([
                MenuItem::action(
                    b.actions.about_tacet_manual.as_str(),
                    ToggleAboutManualAction,
                ),
                MenuItem::separator(),
                MenuItem::submenu(Menu::new(b.menus.language.as_str()).items(language_items)),
                MenuItem::submenu(
                    Menu::new(b.menus.theme.as_str()).items([
                        MenuItem::action(
                            StudioTheme::ClassicEngraving.localized_name(self.locale),
                            SetThemeClassicAction,
                        )
                        .checked(self.theme == StudioTheme::ClassicEngraving),
                        MenuItem::action(
                            StudioTheme::RealBookJazz.localized_name(self.locale),
                            SetThemeRealBookAction,
                        )
                        .checked(self.theme == StudioTheme::RealBookJazz),
                        MenuItem::action(
                            StudioTheme::MidnightStudio.localized_name(self.locale),
                            SetThemeMidnightAction,
                        )
                        .checked(self.theme == StudioTheme::MidnightStudio),
                        MenuItem::separator(),
                        MenuItem::action(b.actions.cycle_theme.as_str(), CycleTheme),
                    ]),
                ),
                MenuItem::separator(),
                MenuItem::action(b.actions.quit.as_str(), QuitApp),
            ]),
            Menu::new(b.menus.file.as_str()).items([
                MenuItem::action(b.actions.new_tab.as_str(), NewTabAction),
                MenuItem::submenu(Menu::new(b.menus.new_from_template.as_str()).items([
                    MenuItem::action(b.sidebar.template_autumn.as_str(), OpenTemplateAutumnAction),
                    MenuItem::action(b.sidebar.template_ode.as_str(), OpenTemplateOdeAction),
                    MenuItem::action(b.sidebar.template_minuet.as_str(), OpenTemplateMinuetAction),
                ])),
                MenuItem::action(b.actions.open_file.as_str(), OpenFileAction),
                MenuItem::separator(),
                MenuItem::action(b.actions.save.as_str(), SaveTacetAction),
                MenuItem::action(b.actions.save_as.as_str(), SaveAsAction),
                MenuItem::separator(),
                MenuItem::action(b.actions.export_svg.as_str(), ExportSvgAction),
                MenuItem::action(b.actions.export_pdf.as_str(), ExportPdfAction),
                MenuItem::action(b.actions.export_musicxml.as_str(), ExportMusicXmlAction),
                MenuItem::action(b.actions.export_mxl.as_str(), ExportMxlAction),
                MenuItem::action(b.actions.export_midi.as_str(), ExportMidiAction),
                MenuItem::action(b.actions.export_wav.as_str(), ExportWavAction),
                MenuItem::action(b.actions.export_abc.as_str(), ExportAbcAction),
                MenuItem::separator(),
                MenuItem::action(b.actions.reveal_in_finder.as_str(), RevealInFinderAction),
                MenuItem::action(b.actions.close_tab.as_str(), CloseTabAction),
            ]),
            Menu::new(b.menus.edit.as_str()).items([
                MenuItem::os_action(b.actions.undo.as_str(), UndoAction, OsAction::Undo),
                MenuItem::os_action(b.actions.redo.as_str(), RedoAction, OsAction::Redo),
                MenuItem::separator(),
                MenuItem::os_action(b.actions.cut.as_str(), Cut, OsAction::Cut),
                MenuItem::os_action(b.actions.copy.as_str(), Copy, OsAction::Copy),
                MenuItem::os_action(b.actions.paste.as_str(), Paste, OsAction::Paste),
                MenuItem::os_action(
                    b.actions.select_all.as_str(),
                    SelectAll,
                    OsAction::SelectAll,
                ),
                MenuItem::separator(),
                MenuItem::action(b.actions.edit_metadata.as_str(), EditMetadataAction),
                MenuItem::action(b.actions.append_measure.as_str(), AppendMeasureAction),
                MenuItem::action(
                    b.actions.delete_last_measure.as_str(),
                    DeleteLastMeasureAction,
                ),
            ]),
            Menu::new(b.menus.score.as_str()).items([
                MenuItem::action(b.actions.transpose_step_up.as_str(), TransposeStepUp),
                MenuItem::action(b.actions.transpose_step_down.as_str(), TransposeStepDown),
                MenuItem::action(b.actions.transpose_octave_up.as_str(), TransposeOctaveUp),
                MenuItem::action(
                    b.actions.transpose_octave_down.as_str(),
                    TransposeOctaveDown,
                ),
                MenuItem::separator(),
                MenuItem::action(b.actions.cycle_duration.as_str(), CycleDurationAction),
                MenuItem::action(b.actions.toggle_dot.as_str(), ToggleDotAction),
                MenuItem::action(b.actions.toggle_tie.as_str(), ToggleTieAction),
                MenuItem::action(b.actions.toggle_lyrics.as_str(), ToggleLyricsRibbonAction)
                    .checked(self.lyrics_mode),
                MenuItem::separator(),
                MenuItem::action(b.actions.toggle_staccato.as_str(), ToggleStaccatoAction),
                MenuItem::action(b.actions.toggle_accent.as_str(), ToggleAccentAction),
                MenuItem::action(b.actions.toggle_tenuto.as_str(), ToggleTenutoAction),
                MenuItem::action(b.actions.toggle_fermata.as_str(), ToggleFermataAction),
                MenuItem::action(b.actions.cycle_dynamic.as_str(), CycleDynamicAction),
                MenuItem::separator(),
                MenuItem::action(b.actions.cycle_repeat.as_str(), CycleRepeatAction),
                MenuItem::action(b.actions.toggle_volta_1.as_str(), ToggleVolta1Action),
                MenuItem::action(b.actions.toggle_volta_2.as_str(), ToggleVolta2Action),
                MenuItem::separator(),
                MenuItem::action(b.actions.cycle_clef.as_str(), CycleClefAction),
                MenuItem::action(b.actions.add_staff_part.as_str(), AddStaffPartAction),
                MenuItem::action(b.actions.remove_last_part.as_str(), RemoveLastPartAction),
                MenuItem::action(b.actions.switch_voice.as_str(), SwitchVoiceAction),
                MenuItem::separator(),
                MenuItem::action(b.actions.key_fifths_up.as_str(), KeyFifthsUpAction),
                MenuItem::action(b.actions.key_fifths_down.as_str(), KeyFifthsDownAction),
                MenuItem::action(b.actions.cycle_meter.as_str(), CycleMeterAction),
                MenuItem::action(b.actions.tempo_up.as_str(), TempoUpAction),
                MenuItem::action(b.actions.tempo_down.as_str(), TempoDownAction),
            ]),
            Menu::new(b.menus.authoring.as_str()).items({
                let mut items: Vec<MenuItem> = self
                    .registry
                    .text_dialects()
                    .iter()
                    .map(|d| {
                        let id = d.capabilities().id;
                        let label = match id {
                            "lily-relative" => b.modes.lily.as_str(),
                            "jianpu-movable-do" => b.modes.jianpu.as_str(),
                            "fixed-do-wasm" => b.modes.fixed_do_wasm.as_str(),
                            _ => d.capabilities().display_name,
                        };
                        let checked = self.authoring_mode.dialect_id() == Some(id);
                        MenuItem::action(label, SelectDialectAction(id.into())).checked(checked)
                    })
                    .collect();
                items.push(
                    MenuItem::action(b.modes.vim.as_str(), SetModeVimAction)
                        .checked(self.authoring_mode == AuthoringMode::VimStep),
                );
                items.push(MenuItem::action(
                    b.actions.cycle_dialect.as_str(),
                    CycleAuthoringMode,
                ));
                items.push(MenuItem::separator());
                items.push(
                    MenuItem::action(
                        b.actions.toggle_octave_guard.as_str(),
                        ToggleOctaveGuardAction,
                    )
                    .checked(self.downstream_compensation),
                );
                items.push(MenuItem::action(
                    b.actions.reload_wasm_plugins.as_str(),
                    ReloadWasmPluginsAction,
                ));
                items
            }),
            Menu::new(b.menus.view.as_str()).items([
                MenuItem::action(b.actions.toggle_source_view.as_str(), ToggleSourceView)
                    .checked(self.source_view_mode),
                MenuItem::action(b.actions.toggle_page_view.as_str(), TogglePageViewAction)
                    .checked(self.page_view_mode),
                MenuItem::action(b.actions.toggle_focus_mode.as_str(), ToggleFocusModeAction)
                    .checked(self.focus_mode),
                MenuItem::action(b.actions.toggle_sidebar.as_str(), ToggleSidebarAction)
                    .checked(self.sidebar_open),
                MenuItem::separator(),
                MenuItem::action(b.actions.zoom_in.as_str(), ZoomInAction),
                MenuItem::action(b.actions.zoom_out.as_str(), ZoomOutAction),
                MenuItem::action(b.actions.zoom_reset.as_str(), ZoomResetAction),
            ]),
            Menu::new(b.menus.playback.as_str()).items([
                MenuItem::action(b.actions.play_stop.as_str(), TogglePlayback),
                MenuItem::action(b.actions.play_from_start.as_str(), PlayFromStartAction),
                MenuItem::separator(),
                MenuItem::action(b.actions.toggle_metronome.as_str(), ToggleMetronomeAction)
                    .checked(self.audio.metronome_enabled()),
                MenuItem::action(b.actions.load_soundfont.as_str(), LoadSoundFontAction),
                MenuItem::action(b.actions.use_builtin_piano.as_str(), UseBuiltinPianoAction)
                    .checked(self.loaded_soundfont_bytes.is_none()),
            ]),
            Menu::new(b.menus.help.as_str()).items([MenuItem::action(
                b.actions.about_tacet_manual.as_str(),
                ToggleAboutManualAction,
            )]),
        ]);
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

    fn sync_input_themes(&self, cx: &mut Context<Self>) {
        let theme = self.theme;
        self.inline_input.update(cx, |inp, cx| {
            inp.theme = theme;
            inp.set_placeholder("", cx);
        });
        self.title_input.update(cx, |inp, cx| {
            inp.theme = theme;
            cx.notify();
        });
        self.composer_input.update(cx, |inp, cx| {
            inp.theme = theme;
            cx.notify();
        });
        self.tempo_input.update(cx, |inp, cx| {
            inp.theme = theme;
            cx.notify();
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
            224.0
        } else {
            0.0
        };
        // `#score-scroll` has `p_6` (24px*2 = 48px); paper card has `max_w(1160)` and `px_8` (32px*2 = 64px) + 2px border.
        let scroll_inner_px = (viewport_w_px - sidebar_px - 56.0).max(360.0);
        let paper_card_px = scroll_inner_px.min(1160.0);
        let avail_px = (paper_card_px - 68.0).max(300.0);
        let width_sp = (avail_px / self.px_per_sp).max(28.0);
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

    fn clamp_active_selection(&mut self) {
        let tab = self.active_tab_mut();
        let max_p = tab.document.parts.len().saturating_sub(1);
        tab.selection.part_idx = tab.selection.part_idx.min(max_p);
        let max_m = tab.document.measure_count().saturating_sub(1);
        tab.selection.measure_idx = tab.selection.measure_idx.min(max_m);
        if let Some(anchor) = tab.range_anchor {
            tab.range_anchor = Some(anchor.min(max_m));
        }
        if let Some(m) = tab
            .document
            .parts
            .get(tab.selection.part_idx)
            .and_then(|p| p.measures.get(tab.selection.measure_idx))
        {
            let max_v = m.voices.len().saturating_sub(1);
            if tab.selection.voice_idx > max_v && tab.selection.voice_idx > 1 {
                tab.selection.voice_idx = max_v;
            }
            if let Some(ev_i) = tab.selection.event_idx {
                let len = m
                    .voices
                    .get(tab.selection.voice_idx)
                    .map(|v| v.events.len())
                    .unwrap_or(0);
                if len == 0 {
                    tab.selection.event_idx = None;
                } else if ev_i >= len {
                    tab.selection.event_idx = Some(len - 1);
                }
            }
        }
    }

    fn refresh_inline_ribbon(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        focus_input: bool,
    ) {
        self.clamp_active_selection();
        if self.lyrics_mode {
            self.open_lyrics_for_current_measure(window, cx, focus_input);
        } else {
            self.reopen_inline_session(window, cx, focus_input);
        }
    }

    fn sync_active_ribbon_from_ir(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.clamp_active_selection();
        if self.lyrics_mode {
            self.open_lyrics_for_current_measure(window, cx, false);
        } else {
            self.sync_inline_from_ir(window, cx);
        }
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
            input.monospace = true;
            input.pipe_advances_measure = true;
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
        self.header_edit = None;
        self.status_toast.clear();
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let num = self.next_untitled_num;
        self.next_untitled_num += 1;
        let tab = EditorTab::new_blank(id, num, self.locale);
        self.tabs.push(tab);
        self.active_tab_idx = self.tabs.len() - 1;
        let should_focus = !self.source_view_mode && self.authoring_mode != AuthoringMode::VimStep;
        if should_focus {
            self.ribbon_open = true;
        }
        self.refresh_inline_ribbon(window, cx, should_focus);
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
        self.header_edit = None;
        self.status_toast.clear();
        let doc = match preset {
            SamplePreset::BlankScore => ScoreDocument::sample_blank_lead_sheet(),
            SamplePreset::AutumnLeaves => ScoreDocument::sample_autumn_leaves_etude(),
            SamplePreset::OdeToJoy => ScoreDocument::sample_ode_to_joy(),
            SamplePreset::MinuetTwoPart => ScoreDocument::sample_minuet_two_part(),
        };
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        self.tabs
            .push(EditorTab::from_document(id, doc, None, Some(preset)));
        self.active_tab_idx = self.tabs.len() - 1;
        let should_focus = !self.source_view_mode && self.authoring_mode != AuthoringMode::VimStep;
        self.refresh_inline_ribbon(window, cx, should_focus);
        self.sync_window_title(window);
        cx.notify();
    }

    /// Replaces the active tab with `preset` (used by `--ui-self-test`).
    pub(crate) fn load_preset(
        &mut self,
        preset: SamplePreset,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.audio.stop();
        self.header_edit = None;
        let doc = match preset {
            SamplePreset::BlankScore => ScoreDocument::sample_blank_lead_sheet(),
            SamplePreset::AutumnLeaves => ScoreDocument::sample_autumn_leaves_etude(),
            SamplePreset::OdeToJoy => ScoreDocument::sample_ode_to_joy(),
            SamplePreset::MinuetTwoPart => ScoreDocument::sample_minuet_two_part(),
        };
        let tab_id = self.active_tab().id;
        self.tabs[self.active_tab_idx] = EditorTab::from_document(tab_id, doc, None, Some(preset));
        let should_focus = !self.source_view_mode && self.authoring_mode != AuthoringMode::VimStep;
        self.refresh_inline_ribbon(window, cx, should_focus);
        self.sync_window_title(window);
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
        self.header_edit = None;
        self.active_drag = None;
        self.status_toast.clear();
        self.active_tab_idx = idx;
        let should_focus = !self.source_view_mode
            && self.ribbon_open
            && self.authoring_mode != AuthoringMode::VimStep;
        self.refresh_inline_ribbon(window, cx, should_focus);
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
        self.header_edit = None;
        self.status_toast.clear();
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
        self.prefs.record_recent_file(canonical);
        self.save_prefs();

        let should_focus = !self.source_view_mode && self.authoring_mode != AuthoringMode::VimStep;
        self.refresh_inline_ribbon(window, cx, should_focus);
        self.sync_window_title(window);
        cx.notify();
        Ok(idx)
    }

    fn open_file_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = bundle(self.locale).dialogs.open_dialog_prompt.as_str();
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
                                    let b = bundle(this.locale);
                                    this.status_toast = b.notice_error(
                                        b.actions.open_file.as_str(),
                                        &err.to_string(),
                                    );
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
        let name = target
            .file_name()
            .and_then(|n| n.to_str())
            .unwrap_or("score.tacet");
        self.status_toast = bundle(self.locale).notice_saved(name);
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
                let b = bundle(self.locale);
                self.status_toast = b.notice_error(b.actions.save.as_str(), &err.to_string());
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
                                    let b = bundle(this.locale);
                                    this.status_toast =
                                        b.notice_error(b.actions.save.as_str(), &err.to_string());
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
                                    let name = chosen
                                        .file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or("score.svg");
                                    this.status_toast =
                                        bundle(this.locale).notice_exported("SVG", name);
                                }
                                Err(err) => {
                                    this.status_toast =
                                        bundle(this.locale).notice_error("SVG", &err.to_string());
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
                                    let name = chosen
                                        .file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or("score.abc");
                                    this.status_toast =
                                        bundle(this.locale).notice_exported("ABC", name);
                                }
                                Err(err) => {
                                    this.status_toast =
                                        bundle(this.locale).notice_error("ABC", &err.to_string());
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
        let b = bundle(self.locale);
        let msg = b.unsaved_prompt_title(&title);
        let rx = window.prompt(
            PromptLevel::Warning,
            &msg,
            Some(b.dialogs.unsaved_prompt_detail.as_str()),
            &[
                b.actions.save.as_str(),
                b.dialogs.dont_save.as_str(),
                b.dialogs.cancel.as_str(),
            ],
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
            self.header_edit = None;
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
        self.refresh_inline_ribbon(window, cx, should_focus);
        self.sync_window_title(window);
        cx.notify();
    }

    // Deterministic export helpers used by `--ui-self-test` without OS modal panels.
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
                let name = out_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("score.svg");
                self.status_toast = bundle(self.locale).notice_exported("SVG", name);
                cx.notify();
                Some(out_path)
            }
            Err(err) => {
                self.status_toast = bundle(self.locale).notice_error("SVG", &err.to_string());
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
                let name = out_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("score.abc");
                self.status_toast = bundle(self.locale).notice_exported("ABC", name);
                cx.notify();
                Some(out_path)
            }
            Err(err) => {
                self.status_toast = bundle(self.locale).notice_error("ABC", &err.to_string());
                cx.notify();
                None
            }
        }
    }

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

    fn step_key_fifths(&mut self, delta: i8, window: &mut Window, cx: &mut Context<Self>) {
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

    fn cycle_time_signature(&mut self, forward: bool, window: &mut Window, cx: &mut Context<Self>) {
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

    fn step_tempo(&mut self, delta: i16, window: &mut Window, cx: &mut Context<Self>) {
        let mut next_meta = self.active_tab().document.meta.clone();
        let next_bpm = (next_meta.initial_tempo_bpm as i16 + delta).clamp(30, 280) as u16;
        next_meta.initial_tempo_bpm = next_bpm;
        self.apply_metadata_update(next_meta, window, cx);
    }

    fn handle_header_input_event(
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

    fn handle_inline_event(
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

    fn open_lyrics_for_current_measure(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        focus_input: bool,
    ) {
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
                        lyrics.push(LyricToken {
                            event_index,
                            text: clean,
                            hyphenated,
                        });
                    }
                }
            }
            tab.history
                .apply(
                    &mut tab.document,
                    ScoreTransaction::new(
                        "Edit lyrics",
                        EditOrigin::DialectBuffer,
                        vec![ScoreOp::SetLyrics {
                            measure: measure_id,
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

    fn toggle_articulation_on_selected(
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

    fn cycle_dynamic_on_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    fn cycle_repeat_on_selected(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    fn toggle_volta_on_selected(&mut self, volta: u8, window: &mut Window, cx: &mut Context<Self>) {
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

    fn cycle_part_clef(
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

    fn add_staff_part(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    fn remove_last_part(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    fn copy_selected_measures(&mut self, cut: bool, window: &mut Window, cx: &mut Context<Self>) {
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

    fn paste_measures(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    // -------------------------------------------------------------------------
    // Direction B & D Dialog / Deterministic Exporters (PDF, MusicXML, MXL, MIDI, WAV, SF2)
    // -------------------------------------------------------------------------

    fn export_binary_dialog(
        &mut self,
        ext: &'static str,
        kind_label: &'static str,
        build: impl FnOnce(&ScoreDocument, StudioTheme, Option<&[u8]>, bool) -> anyhow::Result<Vec<u8>>
            + 'static,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let tab_id = self.active_tab().id;
        let dir = self.default_save_dir();
        let suggested = self.active_tab().suggested_filename(ext);
        let rx = cx.prompt_for_new_path(&dir, Some(&suggested));
        let studio = cx.weak_entity();
        window
            .spawn(cx, async move |cx| {
                if let Ok(Ok(Some(mut chosen))) = rx.await {
                    if chosen.extension().is_none() {
                        chosen.set_extension(ext);
                    }
                    let _ = cx.update(|_, cx| {
                        let _ = studio.update(cx, |this, cx| {
                            let Some(idx) = this.tabs.iter().position(|t| t.id == tab_id) else {
                                return;
                            };
                            let doc = this.tabs[idx].document.clone();
                            let sf2 = this.loaded_soundfont_bytes.as_deref();
                            let metro = this.audio.metronome_enabled();
                            match build(&doc, this.theme, sf2, metro)
                                .and_then(|bytes| Ok(fs::write(&chosen, bytes)?))
                            {
                                Ok(()) => {
                                    let name = chosen
                                        .file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or("output");
                                    this.status_toast =
                                        bundle(this.locale).notice_exported(kind_label, name);
                                }
                                Err(err) => {
                                    this.status_toast = bundle(this.locale)
                                        .notice_error(kind_label, &err.to_string());
                                }
                            }
                            cx.notify();
                        });
                    });
                }
            })
            .detach();
    }

    fn load_soundfont_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = bundle(self.locale).dialogs.open_soundfont_prompt.as_str();
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: true,
            directories: false,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        let studio = cx.weak_entity();
        window
            .spawn(cx, async move |cx| {
                if let Ok(Ok(Some(paths))) = rx.await {
                    if let Some(path) = paths.into_iter().next() {
                        let _ = cx.update(|_, cx| {
                            let _ = studio.update(cx, |this, cx| match fs::read(&path) {
                                Ok(bytes) => {
                                    this.audio.load_soundfont(bytes.clone());
                                    this.loaded_soundfont_bytes = Some(bytes);
                                    let name = path
                                        .file_name()
                                        .and_then(|n| n.to_str())
                                        .unwrap_or("bank.sf2");
                                    this.status_toast =
                                        bundle(this.locale).notice_soundfont_loaded(name);
                                    this.refresh_app_menus(cx);
                                    cx.notify();
                                }
                                Err(err) => {
                                    let b = bundle(this.locale);
                                    this.status_toast = b.notice_error(
                                        b.actions.load_soundfont.as_str(),
                                        &err.to_string(),
                                    );
                                    cx.notify();
                                }
                            });
                        });
                    }
                }
            })
            .detach();
    }

    pub(crate) fn export_bytes_to_dir(
        &mut self,
        ext: &str,
        kind_label: &str,
        bytes: Vec<u8>,
        dir: &Path,
        cx: &mut Context<Self>,
    ) -> Option<PathBuf> {
        let out_path = dir.join(self.active_tab().suggested_filename(ext));
        match fs::write(&out_path, bytes) {
            Ok(()) => {
                let name = out_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("output");
                self.status_toast = bundle(self.locale).notice_exported(kind_label, name);
                cx.notify();
                Some(out_path)
            }
            Err(err) => {
                self.status_toast = bundle(self.locale).notice_error(kind_label, &err.to_string());
                cx.notify();
                None
            }
        }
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
            self.refresh_inline_ribbon(window, cx, should_focus);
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
            self.refresh_inline_ribbon(window, cx, false);
            cx.notify();
        }
    }

    fn dismiss_top_overlay(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.about_manual_open {
            self.about_manual_open = false;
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

    // -------------------------------------------------------------------------
    // Authoring Modes, Locale, Theme, Playback & Note Mutators
    // -------------------------------------------------------------------------

    pub(crate) fn set_authoring_mode(
        &mut self,
        mode: AuthoringMode,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.lyrics_mode = false;
        self.authoring_mode = mode;
        if self.authoring_mode == AuthoringMode::VimStep {
            self.ribbon_open = false;
            window.focus(&self.canvas_focus, cx);
        } else {
            self.ribbon_open = true;
            self.reopen_inline_session(window, cx, !self.source_view_mode);
        }
        self.save_prefs();
        self.refresh_app_menus(cx);
        cx.notify();
    }

    pub(crate) fn set_locale(
        &mut self,
        locale: Locale,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.locale = locale;
        self.status_toast.clear();
        self.refresh_app_menus(cx);
        self.sync_window_title(window);
        self.save_prefs();
        cx.notify();
    }

    pub(crate) fn set_theme(&mut self, theme: StudioTheme, cx: &mut Context<Self>) {
        self.theme = theme;
        self.sync_input_themes(cx);
        self.save_prefs();
        self.refresh_app_menus(cx);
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

    fn undo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    fn redo(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    fn toggle_dot_on(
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
                self.audio.preview_note(m);
            }
            self.sync_inline_from_ir(window, cx);
            cx.notify();
        }
    }

    fn toggle_tie_on(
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
                self.audio.preview_note(m);
            }
            self.sync_inline_from_ir(window, cx);
            cx.notify();
        }
    }

    fn cycle_duration_on(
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
                self.audio.preview_note(m);
            }
            self.sync_inline_from_ir(window, cx);
            cx.notify();
        }
    }

    fn transpose_selection(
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
            self.audio.preview_note(new_pitch.to_midi());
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

    fn play_from_start(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let tab = self.active_tab();
        self.audio.play_score(&tab.document, 0);
        window.refresh();
        cx.notify();
    }

    fn handle_canvas_key_down(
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
                    if tab.history.apply(&mut tab.document, tx).is_ok() {
                        mutated = true;
                    }
                }
            }
            (outcome.handled, mutated, outcome.preview_midi)
        };
        if handled {
            if mutated {
                self.bump_doc_revision(window);
            }
            if let Some(midi) = preview_midi {
                self.audio.preview_note(midi);
            }
            cx.notify();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn handle_system_click(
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
                    self.audio.preview_note(pitch.to_midi());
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

    fn handle_system_right_click(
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

    fn handle_system_mouse_move(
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
                let _ = tab.history.undo(&mut tab.document);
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
                    if tab.history.apply(&mut tab.document, tx).is_ok() {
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
            self.bump_doc_revision(window);
            if let Some(midi) = preview_midi {
                self.audio.preview_note(midi);
            }
            self.sync_active_ribbon_from_ir(window, cx);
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
        }
        if mutated {
            self.bump_doc_revision(window);
            self.sync_inline_from_ir(window, cx);
        }
        cx.notify();
    }

    // -------------------------------------------------------------------------
    // Minimalist Chrome Renderers (Tab Strip Only, File Drawer, Buttonless Ribbon, About Manual)
    // -------------------------------------------------------------------------

    fn render_tab_bar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.theme.palette();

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
                    .overflow_hidden()
                    .h(if active { px(30.0) } else { px(28.0) })
                    .when(active, |el| el.mb(px(-1.0)))
                    .max_w(px(220.0))
                    .px_3()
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
            .h(px(35.0))
            .px_2p5()
            .pt_1p5()
            .bg(palette.tab_bar_bg)
            .border_b_1()
            .border_color(palette.border)
            .flex()
            .flex_row()
            .items_end()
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
                            .mb_0p5()
                            .w(px(24.0))
                            .h(px(24.0))
                            .rounded_md()
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_sm()
                            .text_color(palette.text_muted)
                            .hover(|st| st.bg(palette.hover_bg).text_color(palette.text_primary))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    this.new_blank_tab(window, cx);
                                }),
                            )
                            .child("+"),
                    ),
            )
    }

    /// Optional minimal file drawer (`⌘B`, closed by default): ONLY tabs, recents, templates.
    fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.theme.palette();
        let b = bundle(self.locale);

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
                                let b = bundle(this.locale);
                                this.status_toast =
                                    b.notice_error(b.actions.open_file.as_str(), &err.to_string());
                                cx.notify();
                            }
                        }),
                    )
                    .child(name),
            );
        }

        let templates = [
            (
                b.sidebar.template_autumn.as_str(),
                SamplePreset::AutumnLeaves,
            ),
            (b.sidebar.template_ode.as_str(), SamplePreset::OdeToJoy),
            (
                b.sidebar.template_minuet.as_str(),
                SamplePreset::MinuetTwoPart,
            ),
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

        div()
            .id("editor-sidebar")
            .w(px(224.0))
            .h_full()
            .px_2p5()
            .pb_4()
            .bg(palette.sidebar_bg)
            .border_r_1()
            .border_color(palette.border)
            .overflow_y_scroll()
            .flex()
            .flex_col()
            .child(section_hdr(b.sidebar.open_tabs.as_str()))
            .child(div().flex().flex_col().gap_0p5().children(open_tab_rows))
            .child(section_hdr(b.sidebar.recent_files.as_str()))
            .child(if recent_rows.is_empty() {
                div()
                    .px_2()
                    .py_1()
                    .text_xs()
                    .text_color(palette.text_muted)
                    .child(b.sidebar.no_recent.as_str())
                    .into_any_element()
            } else {
                div()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .children(recent_rows)
                    .into_any_element()
            })
            .child(section_hdr(b.sidebar.templates.as_str()))
            .child(div().flex().flex_col().gap_0p5().children(template_rows))
    }

    /// Buttonless, guideless single-line inline measure input beneath the active system.
    fn render_inline_ribbon(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.theme.palette();
        let b = bundle(self.locale);
        let tab = self.active_tab();
        let time = tab
            .document
            .effective_time(tab.selection.part_idx, tab.selection.measure_idx);

        let (beat_text, beat_color, diag_info) = if self.lyrics_mode {
            let (syllables, notes) = tab
                .document
                .parts
                .get(tab.selection.part_idx)
                .and_then(|p| p.measures.get(tab.selection.measure_idx))
                .map(|m| {
                    let pitched = m
                        .voices
                        .first()
                        .map(|v| {
                            v.events
                                .iter()
                                .filter(|id| {
                                    tab.document
                                        .events
                                        .get(**id)
                                        .and_then(|e| e.kind.primary_pitch())
                                        .is_some()
                                })
                                .count()
                        })
                        .unwrap_or(0);
                    (m.lyrics.len(), pitched)
                })
                .unwrap_or((0, 0));
            let color = if syllables > 0 && syllables == notes {
                palette.ok_fg
            } else {
                palette.text_muted
            };
            (format!("{syllables}/{notes}"), color, None)
        } else if let Some(sess) = &tab.inline_session {
            let (filled, expected, exact) = sess.beat_meter(time);
            let txt = if exact {
                format!("{filled:.0}/{expected:.0}")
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
                (b.format_diagnostic(&d.kind), is_err)
            });
            (txt, color, diag)
        } else {
            (String::new(), palette.text_muted, None)
        };

        let left_tag = if self.lyrics_mode {
            b.lyrics_ribbon_tag(tab.selection.measure_idx + 1)
        } else {
            let base = b.ribbon_measure_tag(tab.selection.measure_idx + 1);
            let mut prefix = String::new();
            if tab.document.parts.len() > 1 {
                prefix.push_str(&format!("P{}·", tab.selection.part_idx + 1));
            }
            if tab.selection.voice_idx > 0 {
                format!("{prefix}{base}·V{}", tab.selection.voice_idx + 1)
            } else if !prefix.is_empty() {
                format!("{prefix}{base}")
            } else {
                base
            }
        };

        let mut ribbon = div()
            .id("inline-measure-ribbon")
            .w_full()
            .mt_1()
            .mb_3()
            .px_2p5()
            .py_1p5()
            .rounded_lg()
            .shadow_xs()
            .bg(palette.chrome_bg)
            .border_1()
            .border_color(palette.ribbon_border.opacity(0.55))
            .flex()
            .flex_col()
            .gap_1()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| {
                    cx.stop_propagation();
                }),
            )
            .child(
                div()
                    .w_full()
                    .min_w_0()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .px_1p5()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(palette.text_muted)
                            .whitespace_nowrap()
                            .child(left_tag),
                    )
                    .child(self.inline_input.clone())
                    .child(
                        div()
                            .px_1p5()
                            .font_family("Menlo")
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(beat_color)
                            .whitespace_nowrap()
                            .child(beat_text),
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
                    .px_1p5()
                    .child(diag_text),
            );
        }
        ribbon
    }

    fn render_projected_source_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.theme.palette();
        let b = bundle(self.locale);
        let tab = self.active_tab();
        let dialect = self
            .active_text_dialect()
            .unwrap_or_else(|| self.registry.get_text_dialect("lily-relative").unwrap());

        let mut rows = Vec::new();
        for (p_idx, part) in tab.document.parts.iter().enumerate() {
            rows.push(
                div()
                    .mt_3()
                    .mb_1()
                    .text_xs()
                    .font_weight(gpui::FontWeight::SEMIBOLD)
                    .text_color(palette.text_muted)
                    .child(b.part_header(p_idx + 1, &part.name, part.initial_clef.as_str()))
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
                            palette.accent.opacity(0.6)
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
                                cx.stop_propagation();
                                {
                                    let t = this.active_tab_mut();
                                    t.selection.part_idx = p_idx;
                                    t.selection.measure_idx = m_idx;
                                    t.selection.event_idx = Some(0);
                                }
                                this.source_view_mode = false;
                                this.ribbon_open = true;
                                this.refresh_app_menus(cx);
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

        let title = tab.document.meta.title.clone();
        let title_serif = prefers_serif_latin(&title);
        div()
            .w_full()
            .max_w(px(920.0))
            .mx_auto()
            .p_7()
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
                    .mb_2()
                    .text_xl()
                    .when(title_serif, |el| el.font_family("Georgia"))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(palette.text_primary)
                    .child(title),
            )
            .children(rows)
    }

    /// Complete 7-chapter multilingual User Manual modal tucked under macOS Menu Bar `Tacet -> About Tacet…`.
    fn render_about_manual_modal(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.theme.palette();
        let b = bundle(self.locale);
        let chapters = &b.manual;
        let active_idx = self
            .manual_chapter_idx
            .min(chapters.len().saturating_sub(1));
        let chapter = &chapters[active_idx];

        let toc_items: Vec<_> = chapters
            .iter()
            .enumerate()
            .map(|(i, ch)| {
                let selected = i == active_idx;
                div()
                    .id(("manual-ch", i))
                    .px_2p5()
                    .py_2()
                    .rounded_md()
                    .cursor_pointer()
                    .bg(if selected {
                        palette.accent_soft
                    } else {
                        gpui::transparent_black()
                    })
                    .hover(|st| st.bg(palette.hover_bg))
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.manual_chapter_idx = i;
                            cx.notify();
                        }),
                    )
                    .child(
                        div()
                            .text_xs()
                            .text_color(if selected {
                                palette.accent
                            } else {
                                palette.text_muted
                            })
                            .child(ch.number.as_str()),
                    )
                    .child(
                        div()
                            .text_xs()
                            .font_weight(if selected {
                                gpui::FontWeight::SEMIBOLD
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .text_color(if selected {
                                palette.text_primary
                            } else {
                                palette.text_muted
                            })
                            .child(ch.title.as_str()),
                    )
            })
            .collect();

        let section_blocks: Vec<_> = chapter
            .sections
            .iter()
            .map(|sec| {
                let mut block = div().mt_4().flex().flex_col().gap_2().child(
                    div()
                        .text_sm()
                        .font_weight(gpui::FontWeight::BOLD)
                        .text_color(palette.text_primary)
                        .child(sec.heading.as_str()),
                );

                for p in &sec.paragraphs {
                    block = block.child(
                        div()
                            .text_xs()
                            .line_height(px(20.0))
                            .text_color(palette.text_primary.opacity(0.9))
                            .child(p.as_str()),
                    );
                }

                if !sec.table.is_empty() {
                    let rows: Vec<_> = sec
                        .table
                        .iter()
                        .map(|[lhs, rhs]| {
                            div()
                                .py_1p5()
                                .px_2()
                                .border_b_1()
                                .border_color(palette.border.opacity(0.5))
                                .flex()
                                .flex_row()
                                .items_start()
                                .gap_3()
                                .child(
                                    div()
                                        .w(px(184.0))
                                        .px_1p5()
                                        .py_0p5()
                                        .rounded_sm()
                                        .bg(palette.pill_bg)
                                        .when(lhs.chars().all(|c| (c as u32) < 0x2E80), |el| {
                                            el.font_family("Menlo")
                                        })
                                        .text_xs()
                                        .text_color(palette.accent)
                                        .child(lhs.as_str()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .text_xs()
                                        .line_height(px(19.0))
                                        .text_color(palette.text_primary)
                                        .child(rhs.as_str()),
                                )
                        })
                        .collect();

                    block = block.child(
                        div()
                            .mt_1()
                            .rounded_lg()
                            .bg(palette.chrome_bg)
                            .border_1()
                            .border_color(palette.border)
                            .flex()
                            .flex_col()
                            .children(rows),
                    );
                }

                if let Some(example) = &sec.code_example {
                    let code_lines: Vec<_> = example
                        .lines()
                        .map(|line| {
                            div()
                                .when(line.chars().all(|c| (c as u32) < 0x2E80), |el| {
                                    el.font_family("Menlo")
                                })
                                .text_xs()
                                .line_height(px(19.0))
                                .text_color(if line.trim_start().starts_with('#') {
                                    palette.text_muted
                                } else {
                                    palette.text_primary
                                })
                                .child(if line.is_empty() { " " } else { line })
                        })
                        .collect();
                    block = block.child(
                        div()
                            .mt_1()
                            .p_3()
                            .rounded_lg()
                            .bg(palette.chrome_bg)
                            .border_1()
                            .border_color(palette.border)
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .children(code_lines),
                    );
                }

                block
            })
            .collect();

        div()
            .id("about-manual-backdrop")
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
                    this.about_manual_open = false;
                    window.focus(&this.canvas_focus, cx);
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("about-manual-card")
                    .w_full()
                    .max_w(px(880.0))
                    .h(px(620.0))
                    .rounded_xl()
                    .shadow_xl()
                    .bg(palette.page_bg)
                    .border_1()
                    .border_color(palette.border)
                    .overflow_hidden()
                    .flex()
                    .flex_row()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _, _, cx| {
                            cx.stop_propagation();
                        }),
                    )
                    // Left Table-of-Contents & About Identity Rail
                    .child(
                        div()
                            .id("manual-toc-rail")
                            .w(px(244.0))
                            .h_full()
                            .p_4()
                            .bg(palette.sidebar_bg)
                            .border_r_1()
                            .border_color(palette.border)
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap_1()
                            .child(
                                div()
                                    .pb_3()
                                    .mb_2()
                                    .border_b_1()
                                    .border_color(palette.border)
                                    .flex()
                                    .flex_col()
                                    .gap_0p5()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_row()
                                            .items_baseline()
                                            .gap_2()
                                            .child(
                                                div()
                                                    .text_lg()
                                                    .font_weight(gpui::FontWeight::BOLD)
                                                    .text_color(palette.text_primary)
                                                    .child("Tacet"),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_family("Menlo")
                                                    .text_color(palette.accent)
                                                    .child(format!(
                                                        "v{}",
                                                        env!("CARGO_PKG_VERSION")
                                                    )),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .text_xs()
                                            .text_color(palette.text_muted)
                                            .child(b.meta.about_subtitle.as_str()),
                                    ),
                            )
                            .child(
                                div()
                                    .mb_1()
                                    .px_2()
                                    .text_xs()
                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                    .text_color(palette.text_muted)
                                    .child(b.meta.manual_toc_heading.as_str()),
                            )
                            .children(toc_items),
                    )
                    // Right Scrollable Chapter Reader
                    .child(
                        div()
                            .id("manual-chapter-body")
                            .flex_1()
                            .h_full()
                            .p_6()
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .child(
                                div()
                                    .pb_3()
                                    .border_b_1()
                                    .border_color(palette.border)
                                    .flex()
                                    .flex_row()
                                    .items_start()
                                    .justify_between()
                                    .gap_3()
                                    .child(
                                        div()
                                            .flex()
                                            .flex_col()
                                            .gap_1()
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .font_weight(gpui::FontWeight::SEMIBOLD)
                                                    .text_color(palette.accent)
                                                    .child(chapter.number.as_str()),
                                            )
                                            .child(
                                                div()
                                                    .text_xl()
                                                    .font_weight(gpui::FontWeight::BOLD)
                                                    .text_color(palette.text_primary)
                                                    .child(chapter.title.as_str()),
                                            )
                                            .child(
                                                div()
                                                    .text_xs()
                                                    .text_color(palette.text_muted)
                                                    .child(chapter.subtitle.as_str()),
                                            ),
                                    )
                                    .child(
                                        div()
                                            .id("btn-close-manual")
                                            .w(px(24.0))
                                            .h(px(24.0))
                                            .rounded_md()
                                            .cursor_pointer()
                                            .flex()
                                            .items_center()
                                            .justify_center()
                                            .text_sm()
                                            .text_color(palette.text_muted)
                                            .hover(|st| {
                                                st.bg(palette.hover_bg)
                                                    .text_color(palette.text_primary)
                                            })
                                            .on_mouse_down(
                                                MouseButton::Left,
                                                cx.listener(|this, _, window, cx| {
                                                    cx.stop_propagation();
                                                    this.about_manual_open = false;
                                                    window.focus(&this.canvas_focus, cx);
                                                    cx.notify();
                                                }),
                                            )
                                            .child("×"),
                                    ),
                            )
                            .children(section_blocks),
                    ),
            )
    }

    fn render_paginated_view(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.theme.palette();
        let b = bundle(self.locale);
        let tab = self.active_tab();
        let cfg = PageLayoutConfig::default();
        let pages = paginate_score(&tab.document, self.theme.music_font_theme(), cfg);
        let preview_scale = 1.25f32;
        let preview_sink = Arc::new(Mutex::new(HashMap::new()));

        let page_cards: Vec<_> = pages
            .into_iter()
            .map(|page| {
                let page_w = px(page.width_pt * preview_scale);
                let page_h = px(page.height_pt * preview_scale);
                let title_serif = prefers_serif_latin(&page.title);
                let sys_nodes: Vec<_> = page
                    .systems
                    .into_iter()
                    .map(|(_, sys)| {
                        let jump_measure = sys.measure_range.start;
                        let elem_id = ("a4-sys", page.page_number * 1000 + sys.system_idx);
                        div()
                            .id(elem_id)
                            .cursor_pointer()
                            .rounded_md()
                            .hover(|st| st.bg(palette.hover_bg))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    {
                                        let t = this.active_tab_mut();
                                        t.selection.measure_idx = jump_measure;
                                        t.selection.event_idx = Some(0);
                                        t.range_anchor = None;
                                    }
                                    this.page_view_mode = false;
                                    this.refresh_app_menus(cx);
                                    if this.authoring_mode != AuthoringMode::VimStep {
                                        this.ribbon_open = true;
                                        this.refresh_inline_ribbon(window, cx, true);
                                    } else {
                                        window.focus(&this.canvas_focus, cx);
                                    }
                                    cx.notify();
                                }),
                            )
                            .child(ScoreSystemElement {
                                system: Arc::new(sys),
                                font_theme: page.font_theme,
                                palette,
                                px_per_sp: page.pt_per_sp * preview_scale,
                                active_measure_frame: None,
                                selected_measure_frames: Vec::new(),
                                active_note_id: None,
                                playback_cursor_sp: None,
                                system_bounds_sink: preview_sink.clone(),
                            })
                    })
                    .collect();

                div()
                    .w(page_w)
                    .min_h(page_h)
                    .p(px(page.margin_pt * preview_scale))
                    .rounded_md()
                    .shadow_lg()
                    .bg(palette.page_bg)
                    .border_1()
                    .border_color(palette.border)
                    .overflow_x_hidden()
                    .flex()
                    .flex_col()
                    .justify_between()
                    .child(
                        div()
                            .flex()
                            .flex_col()
                            .items_center()
                            .gap_5()
                            .when(page.page_number == 1, |el| {
                                el.child(
                                    div()
                                        .flex()
                                        .flex_col()
                                        .items_center()
                                        .gap_1()
                                        .child(
                                            div()
                                                .text_2xl()
                                                .when(title_serif, |t| t.font_family("Georgia"))
                                                .font_weight(gpui::FontWeight::BOLD)
                                                .text_color(palette.text_primary)
                                                .child(page.title.clone()),
                                        )
                                        .when(!page.composer.is_empty(), |el2| {
                                            el2.child(
                                                div()
                                                    .text_sm()
                                                    .text_color(palette.text_muted)
                                                    .child(page.composer.clone()),
                                            )
                                        }),
                                )
                            })
                            .children(sys_nodes),
                    )
                    .child(
                        div()
                            .w_full()
                            .pt_3()
                            .flex()
                            .justify_center()
                            .text_xs()
                            .text_color(palette.text_muted)
                            .child(b.page_footer(page.page_number, page.total_pages)),
                    )
            })
            .collect();

        div()
            .w_full()
            .flex()
            .flex_col()
            .items_center()
            .gap_6()
            .children(page_cards)
    }

    fn toggle_source_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.source_view_mode = !self.source_view_mode;
        if self.source_view_mode {
            window.focus(&self.canvas_focus, cx);
        } else if self.ribbon_open && self.authoring_mode != AuthoringMode::VimStep {
            self.reopen_inline_session(window, cx, true);
        }
        self.refresh_app_menus(cx);
        cx.notify();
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

        let tab = self.active_tab();
        let selected_part = tab.selection.part_idx;
        let selected_measure = tab.selection.measure_idx;
        let doc_title = tab.document.meta.title.clone();
        let doc_composer = tab.document.meta.composer.clone();
        let doc_key = tab.document.meta.initial_key;
        let doc_time = tab.document.meta.initial_time;
        let doc_bpm = tab.document.meta.initial_tempo_bpm;
        let doc_measure_count = tab.document.measure_count();
        let tab_dirty = tab.is_dirty();
        let saved_file_name = tab
            .file_path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|n| n.to_str())
            .map(str::to_owned);
        let zoom_pct = ((self.px_per_sp / 11.5) * 100.0).round() as i32;

        let center_content = if self.source_view_mode {
            self.render_projected_source_view(cx).into_any_element()
        } else if self.page_view_mode {
            self.render_paginated_view(cx).into_any_element()
        } else {
            let selected_range = tab.selected_measure_range();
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
                let selected_measure_frames: Vec<_> =
                    if *selected_range.start() != *selected_range.end() {
                        sys.measure_range
                            .clone()
                            .filter(|m_i| selected_range.contains(m_i))
                            .filter_map(|m_i| {
                                sys.measure_frame(selected_part, m_i).map(|f| f.bounds_sp)
                            })
                            .collect()
                    } else {
                        Vec::new()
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
                    selected_measure_frames,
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
                            cx.stop_propagation();
                            let origin = this
                                .system_origins
                                .lock()
                                .ok()
                                .and_then(|m| m.get(&sys_idx).map(|b| b.origin))
                                .unwrap_or_else(|| point(px(0.0), px(0.0)));
                            let local = point(ev.position.x - origin.x, ev.position.y - origin.y);
                            this.handle_system_click(
                                sys_idx,
                                local,
                                ev.click_count,
                                ev.modifiers.alt,
                                ev.modifiers.shift,
                                window,
                                cx,
                            );
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            let origin = this
                                .system_origins
                                .lock()
                                .ok()
                                .and_then(|m| m.get(&sys_idx).map(|b| b.origin))
                                .unwrap_or_else(|| point(px(0.0), px(0.0)));
                            let local = point(ev.position.x - origin.x, ev.position.y - origin.y);
                            this.handle_system_right_click(sys_idx, local, window, cx);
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

            // Direct-Click In-Place Score Paper Header (Title, Composer, Key, Meter, Tempo)
            let b = bundle(self.locale);
            let title_serif = prefers_serif_latin(&doc_title);
            let composer_display = if doc_composer.is_empty() {
                b.sidebar.untitled_composer.clone()
            } else {
                doc_composer
            };
            let composer_serif = prefers_serif_latin(&composer_display);
            let key_label = b.key_display(doc_key.display_name());
            let key_serif = prefers_serif_latin(&key_label);

            let title_node = if self.header_edit == Some(HeaderEditField::Title) {
                div()
                    .w(px(420.0))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _, _, cx| cx.stop_propagation()),
                    )
                    .child(self.title_input.clone())
                    .into_any_element()
            } else {
                div()
                    .id("hdr-title")
                    .px_3()
                    .py_0p5()
                    .rounded_md()
                    .cursor_pointer()
                    .hover(|st| st.bg(palette.hover_bg))
                    .text_2xl()
                    .when(title_serif, |el| el.font_family("Georgia"))
                    .font_weight(gpui::FontWeight::BOLD)
                    .text_color(palette.text_primary)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.start_header_edit(HeaderEditField::Title, window, cx);
                        }),
                    )
                    .child(doc_title)
                    .into_any_element()
            };

            let composer_node = if self.header_edit == Some(HeaderEditField::Composer) {
                div()
                    .w(px(200.0))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _, _, cx| cx.stop_propagation()),
                    )
                    .child(self.composer_input.clone())
                    .into_any_element()
            } else {
                div()
                    .id("hdr-composer")
                    .px_1p5()
                    .py_0p5()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|st| st.bg(palette.hover_bg))
                    .when(composer_serif, |el| el.font_family("Georgia").italic())
                    .text_color(palette.text_muted)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.start_header_edit(HeaderEditField::Composer, window, cx);
                        }),
                    )
                    .child(composer_display)
                    .into_any_element()
            };

            let key_node = div()
                .id("hdr-key")
                .px_1p5()
                .py_0p5()
                .rounded_sm()
                .cursor_pointer()
                .hover(|st| st.bg(palette.hover_bg).text_color(palette.text_primary))
                .when(key_serif, |el| el.font_family("Georgia").italic())
                .text_color(palette.text_muted)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        let delta = if ev.modifiers.shift { -1 } else { 1 };
                        this.step_key_fifths(delta, window, cx);
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.step_key_fifths(-1, window, cx);
                    }),
                )
                .child(key_label);

            let meter_node = div()
                .id("hdr-meter")
                .px_1p5()
                .py_0p5()
                .rounded_sm()
                .cursor_pointer()
                .hover(|st| st.bg(palette.hover_bg).text_color(palette.text_primary))
                .font_family("Georgia")
                .italic()
                .text_color(palette.text_muted)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        this.cycle_time_signature(!ev.modifiers.shift, window, cx);
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(|this, _, window, cx| {
                        cx.stop_propagation();
                        this.cycle_time_signature(false, window, cx);
                    }),
                )
                .child(doc_time.to_string());

            let tempo_node = if self.header_edit == Some(HeaderEditField::Tempo) {
                div()
                    .w(px(76.0))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _, _, cx| cx.stop_propagation()),
                    )
                    .child(self.tempo_input.clone())
                    .into_any_element()
            } else {
                div()
                    .id("hdr-tempo")
                    .px_1p5()
                    .py_0p5()
                    .rounded_sm()
                    .cursor_pointer()
                    .hover(|st| st.bg(palette.hover_bg).text_color(palette.text_primary))
                    .font_family("Georgia")
                    .italic()
                    .text_color(palette.text_muted)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.start_header_edit(HeaderEditField::Tempo, window, cx);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            let delta = if ev.modifiers.shift { 4 } else { -4 };
                            this.step_tempo(delta, window, cx);
                        }),
                    )
                    .child(format!("♩= {doc_bpm}"))
                    .into_any_element()
            };

            let paper_header = div()
                .w_full()
                .mb_6()
                .flex()
                .flex_col()
                .items_center()
                .gap_1()
                .child(title_node)
                .child(
                    div()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .text_sm()
                        .text_color(palette.text_muted)
                        .child(composer_node)
                        .child("·")
                        .child(key_node)
                        .child("·")
                        .child(meter_node)
                        .child("·")
                        .child(tempo_node),
                );

            let paper_bounds_sink = self.last_paper_bounds.clone();
            div()
                .relative()
                .w_full()
                .max_w(px(1160.0))
                .mx_auto()
                .px_8()
                .py_8()
                .rounded_xl()
                .shadow_md()
                .bg(palette.page_bg)
                .border_1()
                .border_color(palette.border)
                .overflow_x_hidden()
                .flex()
                .flex_col()
                .items_center()
                .child(
                    canvas(
                        move |bounds, _, _| {
                            if let Ok(mut slot) = paper_bounds_sink.lock() {
                                *slot = Some(bounds);
                            }
                        },
                        |_, _, _, _| (),
                    )
                    .absolute()
                    .inset_0(),
                )
                .child(paper_header)
                .children(system_blocks)
                .into_any_element()
        };

        let b = bundle(self.locale);
        let active_voice_idx = self.active_tab().selection.voice_idx;
        let mode_badge = if self.authoring_mode == AuthoringMode::VimStep {
            b.vim_status_badge(self.vim_controller.active_denom())
        } else {
            self.authoring_mode
                .localized_label(self.locale, &self.registry)
        };

        // Whisper-quiet status footer (zero guide/tutorial copy).
        let status_bar = div()
            .w_full()
            .h(px(24.0))
            .px_4()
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
                    .child(b.measure_indicator(selected_measure + 1, doc_measure_count))
                    .child(mode_badge)
                    .when(self.page_view_mode, |el| el.child("A4"))
                    .when(active_voice_idx > 0, |el| {
                        el.child(b.voice_indicator(active_voice_idx + 1))
                    })
                    .when(zoom_pct != 100, |el| el.child(format!("{zoom_pct}%"))),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .when(playback.is_playing, |el| {
                        el.child(
                            div()
                                .text_color(palette.playback_cursor)
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(format!("▶ {doc_bpm} BPM")),
                        )
                    })
                    .when(!self.status_toast.is_empty(), |el| {
                        el.child(self.status_toast.clone())
                    })
                    .when(tab_dirty || saved_file_name.is_some(), |el| {
                        let name = saved_file_name.unwrap_or_default();
                        el.child(
                            div()
                                .text_color(if tab_dirty {
                                    palette.warn_fg
                                } else {
                                    palette.text_muted
                                })
                                .child(if tab_dirty {
                                    if name.is_empty() {
                                        "●".to_owned()
                                    } else {
                                        format!("● {name}")
                                    }
                                } else {
                                    name
                                }),
                        )
                    }),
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
            // System, About User Manual & Locale actions
            .on_action(cx.listener(|this, _: &ToggleAboutManualAction, _, cx| {
                this.about_manual_open = !this.about_manual_open;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleLocaleAction, window, cx| {
                let next = this.locale.next();
                this.set_locale(next, window, cx);
            }))
            .on_action(
                cx.listener(|this, action: &SelectLocaleAction, window, cx| {
                    this.set_locale(action.0, window, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &SetThemeClassicAction, _, cx| {
                this.set_theme(StudioTheme::ClassicEngraving, cx);
            }))
            .on_action(cx.listener(|this, _: &SetThemeRealBookAction, _, cx| {
                this.set_theme(StudioTheme::RealBookJazz, cx);
            }))
            .on_action(cx.listener(|this, _: &SetThemeMidnightAction, _, cx| {
                this.set_theme(StudioTheme::MidnightStudio, cx);
            }))
            .on_action(
                cx.listener(|this, _: &OpenTemplateAutumnAction, window, cx| {
                    this.open_template_tab(SamplePreset::AutumnLeaves, window, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &OpenTemplateOdeAction, window, cx| {
                this.open_template_tab(SamplePreset::OdeToJoy, window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &OpenTemplateMinuetAction, window, cx| {
                    this.open_template_tab(SamplePreset::MinuetTwoPart, window, cx);
                }),
            )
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
            .on_action(cx.listener(|this, _: &ExportPdfAction, window, cx| {
                this.export_binary_dialog(
                    "pdf",
                    "PDF",
                    |doc, theme, _, _| {
                        Ok(render_to_pdf(
                            doc,
                            theme.music_font_theme(),
                            PageLayoutConfig::default(),
                        ))
                    },
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &ExportMusicXmlAction, window, cx| {
                this.export_binary_dialog(
                    "musicxml",
                    "MusicXML",
                    |doc, _, _, _| Ok(export_musicxml(doc).into_bytes()),
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &ExportMxlAction, window, cx| {
                this.export_binary_dialog(
                    "mxl",
                    "MXL",
                    |doc, _, _, _| Ok(export_mxl(doc)?),
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &ExportMidiAction, window, cx| {
                this.export_binary_dialog(
                    "mid",
                    "MIDI",
                    |doc, _, _, _| Ok(export_midi(doc)),
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &ExportWavAction, window, cx| {
                this.export_binary_dialog(
                    "wav",
                    "WAV",
                    |doc, _, sf2, metro| render_score_to_wav(doc, sf2, 44_100, metro),
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &ExportAbcAction, window, cx| {
                this.export_abc_dialog(window, cx);
            }))
            .on_action(
                cx.listener(|this, action: &SelectDialectAction, window, cx| {
                    let id = action.0.as_ref();
                    let mode = match id {
                        "lily-relative" => AuthoringMode::LilyRelative,
                        "jianpu-movable-do" => AuthoringMode::JianpuMovableDo,
                        other => AuthoringMode::ExternalWasm(other.to_owned()),
                    };
                    this.lyrics_mode = false;
                    this.set_authoring_mode(mode, window, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &ReloadWasmPluginsAction, _, cx| {
                if let Some(dir) = default_plugin_dir() {
                    let _ = seed_default_plugins_in_dir(&dir);
                    let count = this.registry.reload_wasm_plugins_from_dir(&dir);
                    this.status_toast = bundle(this.locale).notice_wasm_reloaded(count);
                    this.refresh_app_menus(cx);
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleStaccatoAction, window, cx| {
                this.toggle_articulation_on_selected(ArticulationSet::STACCATO, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleAccentAction, window, cx| {
                this.toggle_articulation_on_selected(ArticulationSet::ACCENT, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleTenutoAction, window, cx| {
                this.toggle_articulation_on_selected(ArticulationSet::TENUTO, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleFermataAction, window, cx| {
                this.toggle_articulation_on_selected(ArticulationSet::FERMATA, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CycleDynamicAction, window, cx| {
                this.cycle_dynamic_on_selected(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CycleRepeatAction, window, cx| {
                this.cycle_repeat_on_selected(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleVolta1Action, window, cx| {
                this.toggle_volta_on_selected(1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleVolta2Action, window, cx| {
                this.toggle_volta_on_selected(2, window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &ToggleLyricsRibbonAction, window, cx| {
                    this.lyrics_mode = !this.lyrics_mode;
                    this.ribbon_open = true;
                    this.refresh_app_menus(cx);
                    if this.lyrics_mode {
                        this.open_lyrics_for_current_measure(window, cx, true);
                    } else {
                        this.reopen_inline_session(window, cx, true);
                    }
                    cx.notify();
                }),
            )
            .on_action(cx.listener(|this, _: &CycleClefAction, window, cx| {
                let p_idx = this.active_tab().selection.part_idx;
                this.cycle_part_clef(p_idx, true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &AddStaffPartAction, window, cx| {
                this.add_staff_part(window, cx);
            }))
            .on_action(cx.listener(|this, _: &RemoveLastPartAction, window, cx| {
                this.remove_last_part(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SwitchVoiceAction, window, cx| {
                {
                    let tab = this.active_tab_mut();
                    tab.selection.voice_idx = if tab.selection.voice_idx == 0 { 1 } else { 0 };
                    tab.selection.event_idx = Some(0);
                }
                this.lyrics_mode = false;
                if this.ribbon_open && this.authoring_mode != AuthoringMode::VimStep {
                    this.reopen_inline_session(window, cx, true);
                }
                cx.notify();
            }))
            .on_action(
                cx.listener(|this, _: &ExtendRangePrevMeasureAction, _, cx| {
                    let tab = this.active_tab_mut();
                    if tab.range_anchor.is_none() {
                        tab.range_anchor = Some(tab.selection.measure_idx);
                    }
                    tab.selection.measure_idx = tab.selection.measure_idx.saturating_sub(1);
                    cx.notify();
                }),
            )
            .on_action(
                cx.listener(|this, _: &ExtendRangeNextMeasureAction, _, cx| {
                    let tab = this.active_tab_mut();
                    if tab.range_anchor.is_none() {
                        tab.range_anchor = Some(tab.selection.measure_idx);
                    }
                    let max_m = tab.document.measure_count().saturating_sub(1);
                    tab.selection.measure_idx = (tab.selection.measure_idx + 1).min(max_m);
                    cx.notify();
                }),
            )
            .on_action(cx.listener(|this, _: &Copy, window, cx| {
                if this.canvas_focus.is_focused(window) {
                    this.copy_selected_measures(false, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Cut, window, cx| {
                if this.canvas_focus.is_focused(window) {
                    this.copy_selected_measures(true, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &Paste, window, cx| {
                if this.canvas_focus.is_focused(window) {
                    this.paste_measures(window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &SelectAll, window, cx| {
                if this.canvas_focus.is_focused(window) {
                    let tab = this.active_tab_mut();
                    let last = tab.document.measure_count().saturating_sub(1);
                    tab.range_anchor = Some(0);
                    tab.selection.measure_idx = last;
                    cx.notify();
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleMetronomeAction, _, cx| {
                let next = !this.audio.metronome_enabled();
                this.audio.set_metronome(next);
                this.refresh_app_menus(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &LoadSoundFontAction, window, cx| {
                this.load_soundfont_dialog(window, cx);
            }))
            .on_action(cx.listener(|this, _: &UseBuiltinPianoAction, _, cx| {
                this.audio.reset_builtin_piano();
                this.loaded_soundfont_bytes = None;
                this.refresh_app_menus(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &TogglePageViewAction, _, cx| {
                this.page_view_mode = !this.page_view_mode;
                if this.page_view_mode {
                    this.source_view_mode = false;
                }
                this.refresh_app_menus(cx);
                cx.notify();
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
                if this.header_edit.is_some() {
                    this.commit_header_edit(window, cx);
                } else {
                    this.start_header_edit(HeaderEditField::Title, window, cx);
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
                this.save_prefs();
                this.refresh_app_menus(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleDotAction, window, cx| {
                if let Some(ev_id) = this.active_selected_event_id() {
                    let sel = this.active_tab().selection;
                    this.toggle_dot_on(sel.part_idx, sel.measure_idx, ev_id, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &ToggleTieAction, window, cx| {
                if let Some(ev_id) = this.active_selected_event_id() {
                    let sel = this.active_tab().selection;
                    this.toggle_tie_on(sel.part_idx, sel.measure_idx, ev_id, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &CycleDurationAction, window, cx| {
                if let Some(ev_id) = this.active_selected_event_id() {
                    let sel = this.active_tab().selection;
                    this.cycle_duration_on(sel.part_idx, sel.measure_idx, ev_id, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &KeyFifthsUpAction, window, cx| {
                this.step_key_fifths(1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &KeyFifthsDownAction, window, cx| {
                this.step_key_fifths(-1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CycleMeterAction, window, cx| {
                this.cycle_time_signature(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &TempoUpAction, window, cx| {
                this.step_tempo(4, window, cx);
            }))
            .on_action(cx.listener(|this, _: &TempoDownAction, window, cx| {
                this.step_tempo(-4, window, cx);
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
                    this.refresh_app_menus(cx);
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
                this.refresh_app_menus(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleFocusModeAction, _, cx| {
                this.focus_mode = !this.focus_mode;
                this.refresh_app_menus(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleSourceView, window, cx| {
                this.toggle_source_view(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CycleTheme, _, cx| {
                let next = this.theme.next();
                this.set_theme(next, cx);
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
            // Pure Tab Strip (hidden in Focus Mode; ZERO editing toolbar row!)
            .when(!self.focus_mode, |el| el.child(self.render_tab_bar(cx)))
            // Main Workspace: Optional File Drawer + Pure Scrollable Score Paper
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
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    if this.header_edit.is_some() {
                                        this.commit_header_edit(window, cx);
                                    }
                                    if this.ribbon_open {
                                        this.ribbon_open = false;
                                        window.focus(&this.canvas_focus, cx);
                                        cx.notify();
                                    }
                                }),
                            )
                            .child(center_content),
                    ),
            )
            // Quiet Status Footer (hidden in Focus Mode)
            .when(!self.focus_mode, |el| el.child(status_bar))
            // About Tacet & 7-Chapter User Manual Modal (Menu Bar `Tacet -> 关于 Tacet…`)
            .when(self.about_manual_open, |el| {
                el.child(self.render_about_manual_modal(cx))
            })
    }
}
