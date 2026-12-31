use gpui::{actions, App, KeyBinding, SharedString};
use tacet_dialects::DialectRegistry;
use tacet_i18n::{bundle, Locale};
use tacet_ir::{AnchoredChordSymbol, LyricToken, MeasureRepeat, TimedEvent};

use crate::inline_input::{Copy, Cut, Paste, SelectAll};

pub(super) const COMMON_METERS: &[(u8, u8)] = &[(4, 4), (3, 4), (2, 4), (6, 8), (12, 8), (5, 4)];
pub(super) const DURATION_CYCLE_DENOMS: &[u32] = &[4, 8, 2, 16, 1];

#[derive(Clone, PartialEq, Debug, gpui::Action)]
#[action(namespace = tacet_studio, no_json)]
pub struct SelectLocaleAction(pub Locale);

/// Data-driven action selecting any native or WASM text authoring dialect by its ID.
#[derive(Clone, PartialEq, Debug, gpui::Action)]
#[action(namespace = tacet_studio, no_json)]
pub struct SelectDialectAction(pub SharedString);

/// Selects a specific MIDI input port (`None` = auto-select / disconnect).
#[derive(Clone, PartialEq, Debug, gpui::Action)]
#[action(namespace = tacet_studio, no_json)]
pub struct SelectMidiInputAction(pub Option<SharedString>);

/// Selects a specific MIDI output port (`None` = disabled, `"__virtual__"` = Tacet Virtual MIDI).
#[derive(Clone, PartialEq, Debug, gpui::Action)]
#[action(namespace = tacet_studio, no_json)]
pub struct SelectMidiOutputAction(pub Option<SharedString>);

/// Activates an external `TSP v1` synthesizer adapter and optional target instrument/patch.
#[derive(Clone, PartialEq, Debug, gpui::Action)]
#[action(namespace = tacet_studio, no_json)]
pub struct SelectExternalSynthAction {
    pub adapter_id: SharedString,
    pub target: Option<SharedString>,
    pub label: SharedString,
}

actions!(
    tacet_studio,
    [
        QuitApp,
        ToggleAboutManualAction,
        ToggleCommandPaletteAction,
        OpenQuickOpenAction,
        OpenGoToMeasureAction,
        OpenGoToSymbolAction,
        ToggleFindInScoreAction,
        ToggleLocaleAction,
        SetThemeClassicAction,
        SetThemeRealBookAction,
        SetThemeMidnightAction,
        OpenTemplateAutumnAction,
        OpenTemplateOdeAction,
        OpenTemplateMinuetAction,
        OpenTemplateGuitarTabAction,
        OpenTemplateDrumGrooveAction,
        DismissModalOrRibbon,
        NewTabAction,
        OpenFileAction,
        OpenFolderAction,
        CloseFolderAction,
        RefreshFolderAction,
        ReloadFromDiskAction,
        DismissDiskConflictAction,
        SaveTacetAction,
        SaveAsAction,
        ExportSvgAction,
        ExportPngAction,
        ExportPdfAction,
        ExportAllPartsPdfAction,
        ExportMusicXmlAction,
        ExportMxlAction,
        ExportGpAction,
        ExportGp5Action,
        ExportMidiAction,
        ExportWavAction,
        ExportAbcAction,
        CloseTabAction,
        ReopenClosedTabAction,
        MruNextTabAction,
        MruPrevTabAction,
        PinActiveTabAction,
        KeepPreviewTabOpenAction,
        CloseOtherTabsAction,
        CloseSavedTabsAction,
        CloseTabsToRightAction,
        CopyActivePathAction,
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
        InsertMeasureBeforeAction,
        InsertMeasureAfterAction,
        DeleteSelectedMeasuresAction,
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
        SelectPrevPartAction,
        SelectNextPartAction,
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
        ToggleLoopPlaybackAction,
        ToggleCountInAction,
        PlaybackSpeedDownAction,
        PlaybackSpeedUpAction,
        PlaybackSpeedResetAction,
        ToggleMetronomeAction,
        ToggleMidiRecordAction,
        LoadSynthFileAction,
        ReloadSynthAdaptersAction,
        UseBuiltinPianoAction,
        CycleSynthAction,
        OpenSynthAdaptersDirAction,
        RefreshMidiPortsAction,
        ToggleSidebarAction,
        ToggleFocusModeAction,
        ToggleSourceView,
        TogglePageViewAction,
        SplitEditorRightAction,
        SplitEditorDownAction,
        CloseSplitPaneAction,
        FocusPrimaryPaneAction,
        FocusSecondaryPaneAction,
        CycleFocusPaneAction,
        CycleNotationViewAction,
        CyclePartViewAction,
        ToggleConcertPitchAction,
        ToggleChordDiagramsAction,
        TogglePartSoloAction,
        TogglePartMuteAction,
        ClearAllMuteSoloAction,
        CycleTheme,
        ZoomInAction,
        ZoomOutAction,
        ZoomResetAction,
    ]
);

/// Registers all keyboard shortcuts across global and canvas contexts.
pub fn bind_studio_keys(cx: &mut App) {
    cx.bind_keys([
        // System, About User Manual & Language
        KeyBinding::new("cmd-q", QuitApp, None),
        KeyBinding::new("cmd-shift-/", ToggleAboutManualAction, None),
        KeyBinding::new("cmd-k", ToggleCommandPaletteAction, None),
        KeyBinding::new("cmd-shift-p", ToggleCommandPaletteAction, None),
        KeyBinding::new("cmd-p", OpenQuickOpenAction, None),
        KeyBinding::new("cmd-g", OpenGoToMeasureAction, None),
        KeyBinding::new("ctrl-g", OpenGoToMeasureAction, None),
        KeyBinding::new("cmd-shift-o", OpenGoToSymbolAction, None),
        KeyBinding::new("cmd-f", ToggleFindInScoreAction, None),
        KeyBinding::new("/", ToggleCommandPaletteAction, Some("TacetCanvas")),
        KeyBinding::new("f1", ToggleAboutManualAction, None),
        KeyBinding::new("cmd-shift-l", ToggleLocaleAction, None),
        // File & Tabs
        KeyBinding::new("cmd-n", NewTabAction, None),
        KeyBinding::new("cmd-t", NewTabAction, None),
        KeyBinding::new("cmd-o", OpenFileAction, None),
        KeyBinding::new("alt-cmd-o", OpenFolderAction, None),
        KeyBinding::new("cmd-s", SaveTacetAction, None),
        KeyBinding::new("cmd-shift-s", SaveAsAction, None),
        KeyBinding::new("cmd-e", ExportSvgAction, None),
        KeyBinding::new("alt-cmd-g", ExportPngAction, None),
        KeyBinding::new("ctrl-cmd-p", ExportPdfAction, None),
        KeyBinding::new("alt-cmd-p", TogglePageViewAction, None),
        KeyBinding::new("alt-cmd-j", CycleNotationViewAction, None),
        KeyBinding::new("alt-cmd-e", CyclePartViewAction, None),
        KeyBinding::new("ctrl-alt-t", ToggleConcertPitchAction, None),
        KeyBinding::new("ctrl-alt-g", ExportGpAction, None),
        KeyBinding::new("ctrl-alt-shift-g", ExportGp5Action, None),
        KeyBinding::new("ctrl-alt-f", ToggleChordDiagramsAction, None),
        KeyBinding::new("ctrl-alt-s", TogglePartSoloAction, None),
        KeyBinding::new("ctrl-alt-u", TogglePartMuteAction, None),
        KeyBinding::new("ctrl-alt-shift-u", ClearAllMuteSoloAction, None),
        KeyBinding::new("alt-cmd-w", ExportWavAction, None),
        KeyBinding::new("cmd-shift-e", ExportAbcAction, None),
        KeyBinding::new("alt-cmd-r", RevealInFinderAction, None),
        KeyBinding::new("alt-cmd-c", CopyActivePathAction, None),
        KeyBinding::new("cmd-w", CloseTabAction, None),
        KeyBinding::new("cmd-shift-t", ReopenClosedTabAction, None),
        KeyBinding::new("ctrl-tab", MruNextTabAction, None),
        KeyBinding::new("cmd-shift-]", NextTabAction, None),
        KeyBinding::new("cmd-alt-right", NextTabAction, None),
        KeyBinding::new("ctrl-shift-tab", MruPrevTabAction, None),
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
        KeyBinding::new("alt-cmd-m", InsertMeasureBeforeAction, None),
        KeyBinding::new("alt-cmd-shift-m", InsertMeasureAfterAction, None),
        KeyBinding::new("alt-cmd-backspace", DeleteSelectedMeasuresAction, None),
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
        KeyBinding::new("alt-cmd-shift-p", AddStaffPartAction, None),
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
        KeyBinding::new("ctrl-up", SelectPrevPartAction, None),
        KeyBinding::new("alt-cmd-up", SelectPrevPartAction, None),
        KeyBinding::new("ctrl-down", SelectNextPartAction, None),
        KeyBinding::new("alt-cmd-down", SelectNextPartAction, None),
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
        KeyBinding::new("alt-cmd-l", ToggleLoopPlaybackAction, None),
        KeyBinding::new("ctrl-alt-k", ToggleCountInAction, None),
        KeyBinding::new("ctrl-alt-[", PlaybackSpeedDownAction, None),
        KeyBinding::new("ctrl-alt-]", PlaybackSpeedUpAction, None),
        KeyBinding::new("ctrl-alt-0", PlaybackSpeedResetAction, None),
        KeyBinding::new("alt-cmd-k", ToggleMetronomeAction, None),
        KeyBinding::new("alt-cmd-s", CycleSynthAction, None),
        KeyBinding::new("shift-cmd-r", ToggleMidiRecordAction, None),
        KeyBinding::new("cmd-b", ToggleSidebarAction, None),
        KeyBinding::new("cmd-shift-f", ToggleFocusModeAction, None),
        KeyBinding::new("cmd-/", ToggleSourceView, None),
        KeyBinding::new("cmd-\\", SplitEditorRightAction, None),
        KeyBinding::new("cmd-shift-\\", SplitEditorDownAction, None),
        KeyBinding::new("alt-cmd-\\", CloseSplitPaneAction, None),
        KeyBinding::new("alt-cmd-1", FocusPrimaryPaneAction, None),
        KeyBinding::new("alt-cmd-2", FocusSecondaryPaneAction, None),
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

    pub fn localized_dialect_label(
        dialect_id: &str,
        locale: Locale,
        registry: &DialectRegistry,
    ) -> String {
        let m = &bundle(locale).modes;
        match dialect_id {
            "lily-relative" => m.lily.clone(),
            "jianpu-movable-do" => m.jianpu.clone(),
            "fixed-do-wasm" => m.fixed_do_wasm.clone(),
            "guitar-tab-wasm" => m.guitar_tab_wasm.clone(),
            "drum-grid-wasm" => m.drum_grid_wasm.clone(),
            other => registry
                .get_text_dialect(other)
                .map(|d| d.capabilities().display_name.into_owned())
                .unwrap_or_else(|| other.to_owned()),
        }
    }

    pub fn localized_label(&self, locale: Locale, registry: &DialectRegistry) -> String {
        match self {
            Self::VimStep => bundle(locale).modes.vim.clone(),
            _ => self
                .dialect_id()
                .map(|id| Self::localized_dialect_label(id, locale, registry))
                .unwrap_or_default(),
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
    pub(crate) events: Vec<TimedEvent>,
    pub(crate) chords: Vec<AnchoredChordSymbol>,
    pub(crate) lyrics: Vec<LyricToken>,
    pub(crate) repeat: MeasureRepeat,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum SamplePreset {
    BlankScore,
    AutumnLeaves,
    OdeToJoy,
    MinuetTwoPart,
    GuitarTab,
    DrumGroove,
}

impl SamplePreset {
    pub fn pref_key(self) -> &'static str {
        match self {
            Self::BlankScore => "blank",
            Self::AutumnLeaves => "autumn_leaves",
            Self::OdeToJoy => "ode_to_joy",
            Self::MinuetTwoPart => "minuet_two_part",
            Self::GuitarTab => "guitar_tab",
            Self::DrumGroove => "drum_groove",
        }
    }

    pub fn from_pref_key(key: &str) -> Option<Self> {
        match key {
            "blank" => Some(Self::BlankScore),
            "autumn_leaves" => Some(Self::AutumnLeaves),
            "ode_to_joy" => Some(Self::OdeToJoy),
            "minuet_two_part" => Some(Self::MinuetTwoPart),
            "guitar_tab" => Some(Self::GuitarTab),
            "drum_groove" => Some(Self::DrumGroove),
            _ => None,
        }
    }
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
    pub enable_disk_watcher: bool,
}

pub(crate) struct ActiveNoteDrag {
    pub(crate) part_idx: usize,
    pub(crate) measure_idx: usize,
    pub(crate) event_id: tacet_ir::EventId,
    pub(crate) start_y_px: f32,
    pub(crate) initial_pitch: tacet_ir::Pitch,
    pub(crate) current_pitch: tacet_ir::Pitch,
    pub(crate) last_steps_delta: i32,
    pub(crate) last_chromatic: bool,
    pub(crate) engaged: bool,
    pub(crate) pushed_tx: bool,
}
