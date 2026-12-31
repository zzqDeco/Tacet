mod actions;
mod breadcrumbs;
mod canvas_input;
mod editing;
mod file_ops;
mod find_bar;
mod manual_view;
mod menus;
mod palette;
mod split_panes;
mod tabs_ui;
mod views;

pub use actions::*;
pub use palette::PaletteMode;
pub use split_panes::SplitDirection;
pub use tabs_ui::OpenTabMode;

use std::collections::{HashMap, HashSet};
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex};

use gpui::{
    canvas, div, point, prelude::*, px, App, Bounds, Context, Entity, FocusHandle, Focusable,
    MouseButton, MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, Render, ScrollHandle,
    Window,
};
use tacet_audio::{render_score_to_wav, AudioEngine, ExternalSynthSpec, MidiInputBridge};
use tacet_authoring_api::{InlineSessionState, TextDialect};
use tacet_dialects::{
    default_plugin_dir, seed_default_plugins_in_dir, DialectRegistry, VimStepController,
};
use tacet_engraving::{EngravedPage, EngravedScore, NotationViewMode, PageLayoutConfig};
use tacet_format::{export_midi, export_musicxml, export_mxl};
use tacet_i18n::{bundle, Locale};
use tacet_ir::{ArticulationSet, ScoreDocument};
use tacet_synth_protocol::{discover_adapters, DiscoveredAdapter};

use crate::autosave::AutosaveManager;
use crate::inline_input::{Copy, Cut, InlineInputEvent, InlineTextInput, Paste, SelectAll};
use crate::prefs::UserPreferences;
use crate::score_canvas::GhostNotePreview;
use crate::session::{
    restore_workspace_tabs, PersistedTabState, PersistedWindowBounds, WorkspaceSession,
};
use crate::tab::EditorTab;
use crate::theme::StudioTheme;
use crate::ui_icons::render_dirty_dot;
use crate::workspace_fs::WorkspaceFolderState;

/// State driving smooth music-stand-style playback auto-scroll and page turns while
/// yielding cleanly whenever the user manually scrolls with the trackpad or mouse wheel.
#[derive(Debug, Default)]
pub(crate) struct PlaybackAutoScrollState {
    /// Target `offset.y` (in pixels, `<= 0.0`) currently gliding toward during playback.
    pub(crate) target_y: Option<f32>,
    /// Last `offset.y` observed or written by Tacet on the previous frame, used to detect
    /// manual user scroll gestures without fighting trackpad momentum.
    pub(crate) last_observed_y: Option<f32>,
    /// Cooldown deadline during which auto-follow yields to a manual user scroll gesture.
    pub(crate) manual_scroll_until: Option<std::time::Instant>,
    /// Previous animation frame timestamp for frame-rate-independent smooth glide.
    pub(crate) last_frame_at: Option<std::time::Instant>,
    /// System index most recently targeted by auto-follow.
    pub(crate) last_followed_sys: Option<usize>,
}

/// Computes the desired vertical scroll offset (`<= 0.0`) to keep the active playback system
/// comfortably inside the viewport using music-stand page-turn semantics.
///
/// Returns `None` while the active system sits comfortably inside the viewport (keeping the sheet
/// paper completely still) or when no further scroll is possible (e.g. clamped at bottom/top, or a
/// tall multi-staff orchestral system already anchored near the top reading edge).
#[allow(clippy::too_many_arguments)]
pub(crate) fn compute_playback_follow_target_y(
    sys_idx: usize,
    sb_top: f32,
    sb_bottom: f32,
    vp_top: f32,
    vp_bottom: f32,
    cur_y: f32,
    min_y: f32,
    extra_bottom_pad: f32,
) -> Option<f32> {
    let vp_h = vp_bottom - vp_top;
    if vp_h <= 80.0 || min_y >= -0.5 {
        return None;
    }
    let top_anchor = (vp_h * 0.14).clamp(24.0, 96.0);
    let bottom_margin = ((vp_h * 0.16).clamp(28.0, 110.0) + extra_bottom_pad).min(vp_h * 0.45);
    let top_margin = 20.0_f32.min(top_anchor * 0.75);
    let unscrolled_top = sb_top - cur_y;
    let unscrolled_bottom = sb_bottom - cur_y;

    let desired_y = if sys_idx == 0 && unscrolled_bottom <= vp_bottom - bottom_margin {
        0.0
    } else {
        ((vp_top + top_anchor) - unscrolled_top).clamp(min_y, 0.0)
    };

    // 1. System lies above the visible top edge (e.g. repeat / D.C. / Play from Start).
    if sb_top < vp_top + top_margin && desired_y > cur_y + 2.0 {
        return Some(desired_y);
    }
    // 2. System overflows below the bottom reading comfort zone: turn the page forward so the
    //    newly entered system lands near the upper reading anchor with look-ahead below.
    //    The `sb_top > vp_top + top_anchor + 8.0` guard prevents oscillation on tall multi-part
    //    orchestral systems taller than the viewport itself.
    if sb_bottom > vp_bottom - bottom_margin
        && sb_top > vp_top + top_anchor + 8.0
        && desired_y < cur_y - 2.0
    {
        return Some(desired_y);
    }
    None
}

pub(crate) type TabPillBoundsMap = Arc<Mutex<HashMap<u64, (usize, Bounds<Pixels>)>>>;

/// Top-level minimalist multi-tab Tacet GPUI Studio Editor View.
pub struct TacetStudio {
    pub(crate) canvas_focus: FocusHandle,
    pub(crate) tabs: Vec<EditorTab>,
    pub(crate) active_tab_idx: usize,
    pub(super) next_tab_id: u64,
    pub(super) next_untitled_num: u32,
    pub(crate) tab_strip_scroll_handle: ScrollHandle,
    pub(crate) hovered_tab_id: Option<u64>,
    pub(crate) tab_drag_over: Option<(u64, bool)>,
    pub(crate) tab_drag: Option<tabs_ui::ActiveTabDrag>,
    pub(crate) tab_pill_bounds: TabPillBoundsMap,
    pub(crate) tab_bar_bounds: Arc<Mutex<[Option<Bounds<Pixels>>; 2]>>,
    pub(crate) window_is_fullscreen: bool,
    pub(crate) titlebar_drag_armed: bool,
    pub(crate) tab_context_menu: Option<tabs_ui::TabContextMenuState>,
    pub(crate) tab_overflow_open: Option<usize>,
    pub(crate) closed_tabs: Vec<tabs_ui::ClosedTabEntry>,
    pub(crate) mru_tab_ids: Vec<u64>,
    pub(crate) split_direction: Option<SplitDirection>,
    pub(crate) split_ratio: f32,
    pub(crate) split_dragging: bool,
    pub(crate) focused_pane: usize,
    pub(crate) pane_active_tab_id: [Option<u64>; 2],
    pub(crate) secondary_scroll_handle: ScrollHandle,
    pub(crate) secondary_tab_strip_scroll: ScrollHandle,
    pub(crate) secondary_system_origins: Arc<Mutex<HashMap<usize, Bounds<Pixels>>>>,
    pub(crate) split_container_bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,

    pub(super) registry: DialectRegistry,
    pub(crate) authoring_mode: AuthoringMode,
    pub(crate) downstream_compensation: bool,
    pub(super) vim_controller: VimStepController,

    pub(crate) ribbon_open: bool,
    pub(crate) lyrics_mode: bool,
    pub(crate) active_lyric_verse: u8,
    pub(crate) source_view_mode: bool,
    pub(crate) source_editing_active: bool,
    pub(crate) page_view_mode: bool,
    pub(crate) concert_pitch_mode: bool,
    pub(crate) sidebar_open: bool,
    pub(crate) focus_mode: bool,
    pub(crate) about_manual_open: bool,
    pub(crate) manual_chapter_idx: usize,
    pub(crate) palette_open: bool,
    pub(crate) palette_mode: PaletteMode,
    pub(crate) palette_selected_idx: usize,
    pub(crate) palette_input: Entity<InlineTextInput>,
    pub(crate) recent_palette_cmd_ids: Vec<String>,
    pub(crate) workspace_folder: Option<WorkspaceFolderState>,
    pub(crate) workspace_files: Vec<PathBuf>,
    pub(crate) breadcrumb_popover: Option<(usize, breadcrumbs::BreadcrumbPopoverKind)>,
    pub(crate) find_open: bool,
    pub(crate) find_input: Entity<InlineTextInput>,
    pub(crate) find_matches: Vec<find_bar::ScoreSearchHit>,
    pub(crate) find_active_idx: usize,
    pub(crate) header_edit: Option<HeaderEditField>,
    pub(crate) clipboard_measures: Vec<ClipboardMeasure>,
    pub(super) next_paste_nonce: u64,
    pub(super) synth_adapters: Vec<DiscoveredAdapter>,
    pub(super) active_external_synth: Option<ExternalSynthSpec>,
    pub(super) active_synth_label: Option<String>,

    pub(crate) inline_input: Entity<InlineTextInput>,
    pub(crate) title_input: Entity<InlineTextInput>,
    pub(crate) composer_input: Entity<InlineTextInput>,
    pub(crate) tempo_input: Entity<InlineTextInput>,

    pub(crate) locale: Locale,
    pub(crate) prefs: UserPreferences,
    pub(super) persist_prefs: bool,

    pub(crate) theme: StudioTheme,
    pub(crate) notation_view: NotationViewMode,
    pub(crate) px_per_sp: f32,
    pub(crate) count_in_enabled: bool,
    pub(crate) playback_speed: f64,
    pub(crate) loop_range: Option<(usize, usize)>,
    pub(crate) score_scroll_handle: ScrollHandle,
    pub(super) pending_scroll_to_selection: bool,
    pub(crate) playback_scroll: PlaybackAutoScrollState,
    pub(crate) system_origins: Arc<Mutex<HashMap<usize, Bounds<Pixels>>>>,
    pub(crate) last_paper_bounds: Arc<Mutex<Option<Bounds<Pixels>>>>,
    pub(crate) active_drag: Option<ActiveNoteDrag>,
    pub(crate) hover_ghost: Option<GhostNotePreview>,

    pub(crate) audio: AudioEngine,
    pub(super) midi: MidiInputBridge,
    pub(super) midi_out_ports: Vec<String>,
    pub(super) recorder: tacet_audio::MidiRecorder,
    pub(super) rec_start_beat: f64,
    pub(super) autosave: AutosaveManager,
    pub(super) last_autosave: std::time::Instant,
    pub(super) last_window_bounds: Option<PersistedWindowBounds>,
    pub(super) session_dirty: bool,
    pub(super) last_flushed_scroll_y: f32,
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
        let inline_input = cx.new(|cx| {
            let mut inp = InlineTextInput::new(cx, theme);
            inp.frameless = true;
            inp.font_size_px = 13.5;
            inp
        });
        let title_input = cx.new(|cx| InlineTextInput::new_plain(cx, theme, ""));
        let composer_input = cx.new(|cx| InlineTextInput::new_plain(cx, theme, ""));
        let tempo_input = cx.new(|cx| InlineTextInput::new_plain(cx, theme, ""));
        let palette_input = cx.new(|cx| {
            let mut inp = InlineTextInput::new_plain(cx, theme, "");
            inp.frameless = true;
            inp.font_size_px = 14.0;
            inp
        });
        let find_input = cx.new(|cx| {
            let mut inp = InlineTextInput::new_plain(cx, theme, "");
            inp.frameless = true;
            inp.font_size_px = 13.0;
            inp
        });

        cx.subscribe_in(
            &find_input,
            window,
            |this, _entity, event: &InlineInputEvent, window, cx| match event {
                InlineInputEvent::TextEdited { text, .. } => {
                    this.update_find_query(text, window, cx);
                }
                InlineInputEvent::RequestCommit
                | InlineInputEvent::RequestDown
                | InlineInputEvent::RequestNextMeasure => {
                    this.find_next_match(window, cx);
                }
                InlineInputEvent::RequestShiftCommit
                | InlineInputEvent::RequestUp
                | InlineInputEvent::RequestPrevMeasure => {
                    this.find_prev_match(window, cx);
                }
                InlineInputEvent::RequestDismiss => {
                    this.close_find_in_score(window, cx);
                }
                InlineInputEvent::CursorMoved { .. }
                | InlineInputEvent::RequestStepPrevMeasureTail
                | InlineInputEvent::RequestStepNextMeasureHead
                | InlineInputEvent::RequestTogglePlayback => {}
            },
        )
        .detach();

        cx.subscribe_in(
            &palette_input,
            window,
            |this, entity, event: &InlineInputEvent, window, cx| match event {
                InlineInputEvent::TextEdited { .. } => {
                    this.palette_selected_idx = 0;
                    cx.notify();
                }
                InlineInputEvent::RequestCommit | InlineInputEvent::RequestShiftCommit => {
                    let q = entity.read(cx).content.to_string();
                    let matches = this.filtered_palette_entries(&q);
                    if let Some(entry) = matches
                        .get(
                            this.palette_selected_idx
                                .min(matches.len().saturating_sub(1)),
                        )
                        .cloned()
                    {
                        this.execute_palette_entry(entry, window, cx);
                    } else {
                        this.close_command_palette(window, cx);
                    }
                }
                InlineInputEvent::RequestNextMeasure | InlineInputEvent::RequestDown => {
                    let q = entity.read(cx).content.to_string();
                    let len = this.filtered_palette_entries(&q).len().min(12);
                    if len > 0 {
                        this.palette_selected_idx = (this.palette_selected_idx + 1) % len;
                    }
                    cx.notify();
                }
                InlineInputEvent::RequestPrevMeasure | InlineInputEvent::RequestUp => {
                    let q = entity.read(cx).content.to_string();
                    let len = this.filtered_palette_entries(&q).len().min(12);
                    if len > 0 {
                        this.palette_selected_idx = if this.palette_selected_idx == 0 {
                            len - 1
                        } else {
                            this.palette_selected_idx - 1
                        };
                    }
                    cx.notify();
                }
                InlineInputEvent::RequestDismiss => {
                    this.close_command_palette(window, cx);
                }
                InlineInputEvent::CursorMoved { .. }
                | InlineInputEvent::RequestStepPrevMeasureTail
                | InlineInputEvent::RequestStepNextMeasureHead
                | InlineInputEvent::RequestTogglePlayback => {}
            },
        )
        .detach();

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
        let synth_adapters = if launch.headless_audio {
            Vec::new()
        } else {
            discover_adapters()
        };
        let saved_session = if launch.persist_prefs {
            WorkspaceSession::load()
        } else {
            None
        };

        let mut active_external_synth = None;
        let mut active_synth_label = None;
        if !launch.headless_audio {
            if let Some(pref_id) = prefs.synth_adapter_id.as_deref() {
                if let Some(found) = synth_adapters.iter().find(|a| a.manifest.id == pref_id) {
                    let spec = ExternalSynthSpec {
                        executable: found.executable_path.clone(),
                        adapter_id: found.manifest.id.clone(),
                        target: prefs.synth_target.clone(),
                    };
                    if let Ok(label) = audio.load_external_synth(&spec) {
                        let friendly = if label.trim().is_empty() {
                            saved_session
                                .as_ref()
                                .and_then(|s| s.synth_label.clone())
                                .unwrap_or_else(|| found.manifest.display_name.clone())
                        } else {
                            label
                        };
                        active_external_synth = Some(spec);
                        active_synth_label = Some(friendly);
                    }
                }
            }
        }
        let mut restored_count_in = false;
        let mut restored_playback_speed = 1.0f64;
        if let Some(ref sess) = saved_session {
            audio.set_metronome(sess.metronome_enabled);
            audio.set_loop_enabled(sess.loop_enabled);
            restored_count_in = sess.count_in_enabled;
            let spd = if sess.playback_speed.is_finite() {
                sess.playback_speed.clamp(0.50, 1.50)
            } else {
                1.0
            };
            restored_playback_speed = spd;
            audio.set_playback_speed(spd);
        }
        let midi = if launch.headless_audio {
            MidiInputBridge::new_disconnected()
        } else {
            MidiInputBridge::connect_preferred_or_auto(prefs.midi_input_port.as_deref())
        };
        let midi_out_ports = if launch.headless_audio {
            Vec::new()
        } else {
            let ports = AudioEngine::list_midi_output_ports();
            if let Some(pref_out) = prefs.midi_output_port.as_deref() {
                audio.select_midi_output(Some(pref_out));
            }
            ports
        };

        let autosave = AutosaveManager::new(launch.persist_prefs);
        let restored = restore_workspace_tabs(
            &prefs,
            saved_session.as_ref(),
            &autosave,
            file_path,
            initial_doc,
            locale,
        );

        let restored_px_per_sp = saved_session
            .as_ref()
            .map(|s| s.px_per_sp)
            .filter(|v| v.is_finite() && *v >= 7.0)
            .map(|v| v.clamp(7.0, 22.0))
            .unwrap_or(11.5);
        let restored_page_view = saved_session.as_ref().is_some_and(|s| s.page_view_mode);
        let restored_source_view = saved_session
            .as_ref()
            .is_some_and(|s| s.source_view_mode && !s.page_view_mode);
        let restored_concert_pitch = saved_session.as_ref().is_some_and(|s| s.concert_pitch_mode);
        let restored_focus_mode = saved_session.as_ref().is_some_and(|s| s.focus_mode);
        let restored_lyrics_mode = authoring_mode != AuthoringMode::VimStep
            && saved_session.as_ref().is_some_and(|s| s.lyrics_mode);
        let restored_lyric_verse = saved_session
            .as_ref()
            .map(|s| s.active_lyric_verse.max(1))
            .unwrap_or(1);
        let initial_ribbon = if authoring_mode == AuthoringMode::VimStep {
            false
        } else {
            saved_session
                .as_ref()
                .map(|s| s.ribbon_open)
                .unwrap_or(true)
        };

        let restored_split_dir = saved_session
            .as_ref()
            .and_then(|s| s.split_direction.as_deref())
            .and_then(SplitDirection::from_pref_key)
            .filter(|_| {
                restored.tabs.iter().any(|t| t.pane_idx == 0)
                    && restored.tabs.iter().any(|t| t.pane_idx == 1)
            });
        let restored_split_ratio = saved_session
            .as_ref()
            .map(|s| s.split_ratio)
            .filter(|r| r.is_finite())
            .map(|r| r.clamp(0.2, 0.8))
            .unwrap_or(0.5);
        let restored_focused_pane = if restored_split_dir.is_some() {
            saved_session
                .as_ref()
                .map(|s| s.focused_pane.min(1))
                .unwrap_or(0)
        } else {
            0
        };
        let restored_pane_active = saved_session
            .as_ref()
            .map(|s| s.pane_active_tab_ids)
            .unwrap_or([None, None]);

        let restored_workspace_folder = saved_session
            .as_ref()
            .and_then(|s| s.workspace_root.clone())
            .and_then(WorkspaceFolderState::open);
        let restored_workspace_files = restored_workspace_folder
            .as_ref()
            .map(|w| w.all_score_files.clone())
            .unwrap_or_default();

        let mut studio = Self {
            canvas_focus: cx.focus_handle(),
            tabs: restored.tabs,
            active_tab_idx: restored.active_tab_idx,
            next_tab_id: restored.next_tab_id,
            next_untitled_num: restored.next_untitled_num,
            tab_strip_scroll_handle: ScrollHandle::new(),
            hovered_tab_id: None,
            tab_drag_over: None,
            tab_drag: None,
            tab_pill_bounds: Arc::new(Mutex::new(HashMap::new())),
            tab_bar_bounds: Arc::new(Mutex::new([None, None])),
            window_is_fullscreen: false,
            titlebar_drag_armed: false,
            tab_context_menu: None,
            tab_overflow_open: None,
            closed_tabs: Vec::new(),
            mru_tab_ids: Vec::new(),
            split_direction: restored_split_dir,
            split_ratio: restored_split_ratio,
            split_dragging: false,
            focused_pane: restored_focused_pane,
            pane_active_tab_id: restored_pane_active,
            secondary_scroll_handle: ScrollHandle::new(),
            secondary_tab_strip_scroll: ScrollHandle::new(),
            secondary_system_origins: Arc::new(Mutex::new(HashMap::new())),
            split_container_bounds: Arc::new(Mutex::new(None)),
            registry,
            authoring_mode,
            downstream_compensation,
            vim_controller: VimStepController::default(),
            ribbon_open: initial_ribbon,
            lyrics_mode: restored_lyrics_mode,
            active_lyric_verse: restored_lyric_verse,
            source_view_mode: restored_source_view,
            source_editing_active: false,
            page_view_mode: restored_page_view,
            concert_pitch_mode: restored_concert_pitch,
            sidebar_open,
            focus_mode: restored_focus_mode,
            about_manual_open: false,
            manual_chapter_idx: 0,
            palette_open: false,
            palette_mode: PaletteMode::Commands,
            palette_selected_idx: 0,
            palette_input,
            recent_palette_cmd_ids: Vec::new(),
            workspace_folder: restored_workspace_folder,
            workspace_files: restored_workspace_files,
            breadcrumb_popover: None,
            find_open: false,
            find_input,
            find_matches: Vec::new(),
            find_active_idx: 0,
            header_edit: None,
            clipboard_measures: Vec::new(),
            next_paste_nonce: 1,
            synth_adapters,
            active_external_synth,
            active_synth_label,
            inline_input,
            title_input,
            composer_input,
            tempo_input,
            locale,
            notation_view: NotationViewMode::from_pref_key(&prefs.notation_view),
            prefs,
            persist_prefs: launch.persist_prefs,
            theme,
            px_per_sp: restored_px_per_sp,
            count_in_enabled: restored_count_in,
            playback_speed: restored_playback_speed,
            loop_range: None,
            score_scroll_handle: ScrollHandle::new(),
            pending_scroll_to_selection: false,
            playback_scroll: PlaybackAutoScrollState::default(),
            system_origins: Arc::new(Mutex::new(HashMap::new())),
            last_paper_bounds: Arc::new(Mutex::new(None)),
            active_drag: None,
            hover_ghost: None,
            audio,
            midi,
            midi_out_ports,
            recorder: tacet_audio::MidiRecorder::default(),
            rec_start_beat: 0.0,
            autosave,
            last_autosave: std::time::Instant::now(),
            last_window_bounds: Some(PersistedWindowBounds::from_gpui(window.window_bounds())),
            session_dirty: saved_session.is_none() && launch.persist_prefs,
            last_flushed_scroll_y: 0.0,
            status_toast: String::new(),
        };
        for tab in &mut studio.tabs {
            Self::clamp_tab_selection(tab);
        }
        studio.normalize_split_panes_after_change();
        if saved_session.is_some() {
            studio.load_active_tab_view_state();
        } else {
            studio.save_active_tab_view_state();
        }
        let active_id = studio.active_tab().id;
        studio.record_mru_tab(active_id);
        let restored_scroll_y = studio.active_tab().scroll_offset_y;
        studio
            .active_scroll_handle()
            .set_offset(point(px(0.0), px(restored_scroll_y)));
        if let Some(p1_idx) = studio.pane_active_tab_index(1) {
            let p1_y = studio.tabs[p1_idx].scroll_offset_y;
            studio
                .secondary_scroll_handle
                .set_offset(point(px(0.0), px(p1_y)));
        }
        studio.last_flushed_scroll_y = restored_scroll_y;

        studio.refresh_app_menus(cx);
        let focus_ribbon = studio.ribbon_open
            && !studio.source_view_mode
            && studio.authoring_mode != AuthoringMode::VimStep;
        if studio.lyrics_mode {
            studio.open_lyrics_for_current_measure(window, cx, focus_ribbon);
        } else if studio.authoring_mode != AuthoringMode::VimStep {
            let cursor = studio.active_tab().inline_cursor_byte;
            studio.reopen_inline_session_with_cursor(window, cx, focus_ribbon, Some(cursor));
        }
        if !focus_ribbon {
            window.focus(&studio.canvas_focus, cx);
        }
        studio.sync_window_title(window);

        if launch.persist_prefs {
            cx.observe_window_bounds(window, |this, window, _| {
                this.last_window_bounds =
                    Some(PersistedWindowBounds::from_gpui(window.window_bounds()));
                this.session_dirty = true;
            })
            .detach();
            cx.observe_window_activation(window, |this, window, _| {
                if !window.is_window_active() {
                    this.flush_workspace_session(Some(window));
                }
            })
            .detach();
        }
        if launch.enable_disk_watcher {
            let studio_weak = cx.weak_entity();
            window
                .spawn(cx, async move |cx| loop {
                    cx.background_executor()
                        .timer(std::time::Duration::from_millis(1500))
                        .await;
                    let alive = cx
                        .update(|window, cx| {
                            studio_weak
                                .update(cx, |this, cx| {
                                    this.poll_disk_changes_now(window, cx);
                                })
                                .is_ok()
                        })
                        .unwrap_or(false);
                    if !alive {
                        break;
                    }
                })
                .detach();
        }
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

    pub(super) fn preview_active_note(&self, midi: u8) {
        let tab = self.active_tab();
        let p_idx = tab.selection.part_idx;
        let (ch, prog, trans) = tab
            .document
            .parts
            .get(p_idx)
            .map(|p| {
                let ch = p.effective_midi_channel(p_idx);
                let trans = if ch == 9 || p.initial_clef.is_percussion() {
                    0
                } else {
                    p.transposition_semitones
                };
                (ch, p.effective_gm_program(), trans)
            })
            .unwrap_or((0, 0, 0));
        let sounding = (midi as i32 + trans as i32).clamp(0, 127) as u8;
        self.audio.preview_note_on_channel(sounding, ch, prog);
    }

    pub(super) fn save_prefs(&mut self) {
        self.prefs.locale = Some(self.locale);
        self.prefs.theme = self.theme.pref_key().to_owned();
        self.prefs.authoring_mode = self.authoring_mode.pref_key().to_owned();
        self.prefs.downstream_compensation = self.downstream_compensation;
        self.prefs.sidebar_open = self.sidebar_open;
        self.prefs.notation_view = self.notation_view.pref_key().to_owned();
        self.session_dirty = true;
        if self.persist_prefs {
            self.prefs.save();
        }
    }

    pub(super) fn save_active_tab_scroll(&mut self) {
        if self.tabs.is_empty() {
            return;
        }
        let cur_y = f32::from(self.active_scroll_handle().offset().y);
        if cur_y.is_finite() {
            self.active_tab_mut().scroll_offset_y = cur_y.min(0.0);
        }
        if self.split_direction.is_some() {
            let other_pane = 1 - self.focused_pane;
            if let Some(other_idx) = self.pane_active_tab_index(other_pane) {
                let other_y = f32::from(self.pane_scroll_handle(other_pane).offset().y);
                if other_y.is_finite() {
                    self.tabs[other_idx].scroll_offset_y = other_y.min(0.0);
                }
            }
        }
    }

    /// Serializes preferences, full workspace session, and hot-exit autosave snapshots atomically.
    pub(crate) fn save_workspace_state_to(
        &mut self,
        prefs_path: &Path,
        session_path: &Path,
        autosave: &AutosaveManager,
        window: Option<&Window>,
    ) -> std::io::Result<()> {
        self.prefs.locale = Some(self.locale);
        self.prefs.theme = self.theme.pref_key().to_owned();
        self.prefs.authoring_mode = self.authoring_mode.pref_key().to_owned();
        self.prefs.downstream_compensation = self.downstream_compensation;
        self.prefs.sidebar_open = self.sidebar_open;
        self.prefs.notation_view = self.notation_view.pref_key().to_owned();

        self.save_active_tab_scroll();
        self.save_active_tab_view_state();
        if let Some(w) = window {
            self.last_window_bounds = Some(PersistedWindowBounds::from_gpui(w.window_bounds()));
        }

        let mut kept_snapshot_ids = HashSet::new();
        let mut persisted_tabs = Vec::with_capacity(self.tabs.len());
        for tab in &mut self.tabs {
            let dirty = tab.is_dirty();
            let needs_snapshot = dirty || tab.file_path.is_none();
            let mut has_snapshot = false;
            if needs_snapshot {
                let already_fresh = tab.last_snapshotted_fingerprint
                    == Some(tab.current_fingerprint)
                    && autosave.has_snapshot(tab.id);
                if already_fresh || autosave.save_snapshot(tab.id, &tab.document).is_ok() {
                    tab.last_snapshotted_fingerprint = Some(tab.current_fingerprint);
                    kept_snapshot_ids.insert(tab.id);
                    has_snapshot = true;
                }
            } else {
                autosave.remove_snapshot(tab.id);
                tab.last_snapshotted_fingerprint = None;
            }
            persisted_tabs.push(PersistedTabState {
                tab_id: tab.id,
                file_path: tab.file_path.clone(),
                untitled_num: tab.untitled_num,
                active_preset: tab.active_preset.map(|p| p.pref_key().to_owned()),
                is_dirty: dirty,
                has_snapshot,
                is_pinned: tab.is_pinned,
                is_preview: tab.is_preview,
                pane_idx: tab.pane_idx,
                buffer_group_id: Some(tab.buffer_group_id),
                notation_view: Some(tab.view.notation_view.pref_key().to_owned()),
                page_view_mode: Some(tab.view.page_view_mode),
                source_view_mode: Some(tab.view.source_view_mode),
                concert_pitch_mode: Some(tab.view.concert_pitch_mode),
                px_per_sp: Some(tab.view.px_per_sp),
                authoring_mode: Some(tab.view.authoring_mode.pref_key().to_owned()),
                lyrics_mode: Some(tab.view.lyrics_mode),
                active_lyric_verse: Some(tab.view.active_lyric_verse.max(1)),
                part_idx: tab.selection.part_idx,
                measure_idx: tab.selection.measure_idx,
                voice_idx: tab.selection.voice_idx,
                event_idx: tab.selection.event_idx,
                range_anchor: tab.range_anchor,
                inline_cursor_byte: tab.inline_cursor_byte,
                focused_part_idx: tab.focused_part_idx,
                scroll_offset_y: tab.scroll_offset_y,
            });
        }
        autosave.retain_only(&kept_snapshot_ids);

        let session = WorkspaceSession {
            version: 1,
            window_bounds: self.last_window_bounds.clone(),
            tabs: persisted_tabs,
            active_tab_idx: self.active_tab_idx.min(self.tabs.len().saturating_sub(1)),
            next_tab_id: self.next_tab_id,
            next_untitled_num: self.next_untitled_num,
            px_per_sp: self.px_per_sp,
            page_view_mode: self.page_view_mode,
            source_view_mode: self.source_view_mode,
            concert_pitch_mode: self.concert_pitch_mode,
            focus_mode: self.focus_mode,
            ribbon_open: self.ribbon_open,
            lyrics_mode: self.lyrics_mode,
            active_lyric_verse: self.active_lyric_verse.max(1),
            metronome_enabled: self.audio.metronome_enabled(),
            loop_enabled: self.audio.loop_enabled(),
            count_in_enabled: self.count_in_enabled,
            playback_speed: self.playback_speed,
            synth_label: self.active_synth_label.clone(),
            split_direction: self.split_direction.map(|d| d.pref_key().to_owned()),
            split_ratio: self.split_ratio.clamp(0.2, 0.8),
            focused_pane: self.focused_pane.min(1),
            pane_active_tab_ids: self.pane_active_tab_id,
            workspace_root: self.workspace_folder.as_ref().map(|w| w.root.clone()),
        };

        self.prefs.save_to(prefs_path)?;
        session.save_to(session_path)?;
        self.session_dirty = false;
        self.last_flushed_scroll_y = self
            .tabs
            .get(self.active_tab_idx)
            .map(|t| t.scroll_offset_y)
            .unwrap_or(0.0);
        Ok(())
    }

    /// Flushes the complete workspace session to default OS paths when persistence is enabled.
    pub(crate) fn flush_workspace_session(&mut self, window: Option<&Window>) {
        if !self.persist_prefs {
            return;
        }
        let (Some(prefs_path), Some(session_path)) = (
            UserPreferences::default_path(),
            WorkspaceSession::default_path(),
        ) else {
            return;
        };
        let autosave = self.autosave.clone();
        let _ = self.save_workspace_state_to(&prefs_path, &session_path, &autosave, window);
    }

    pub(super) fn sync_window_title(&self, window: &mut Window) {
        let tab = self.active_tab();
        let dirty = if tab.is_dirty() { "● " } else { "" };
        window.set_window_title(&format!("{dirty}{} — Tacet", tab.tab_title(self.locale)));
    }

    pub(super) fn sync_input_themes(&self, cx: &mut Context<Self>) {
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
        self.find_input.update(cx, |inp, cx| {
            inp.theme = theme;
            cx.notify();
        });
    }

    /// Jumps selection to `measure_idx` (and optional `part_idx`), scrolls into view, and syncs ribbon.
    pub(crate) fn jump_to_measure_and_part(
        &mut self,
        part_idx: Option<usize>,
        measure_idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        {
            let tab = self.active_tab_mut();
            let max_m = tab.document.measure_count().saturating_sub(1);
            tab.selection.measure_idx = measure_idx.min(max_m);
            if let Some(p) = part_idx {
                let max_p = tab.document.parts.len().saturating_sub(1);
                tab.selection.part_idx = p.min(max_p);
            }
            tab.selection.event_idx = Some(0);
            tab.range_anchor = None;
        }
        self.clamp_active_selection();
        self.pending_scroll_to_selection = true;
        self.sync_active_ribbon_from_ir(window, cx);
        cx.notify();
    }

    pub(super) fn active_text_dialect(&self) -> Option<Arc<dyn TextDialect>> {
        self.authoring_mode
            .dialect_id()
            .and_then(|id| self.registry.get_text_dialect(id))
    }

    pub(super) fn bump_doc_revision(&mut self, window: &mut Window) {
        let idx = self.active_tab_idx;
        self.active_tab_mut().bump_revision();
        self.propagate_shared_buffer(idx);
        self.sync_window_title(window);
    }

    pub(super) fn sync_after_mutation(&mut self, window: &mut Window) {
        self.propagate_shared_buffer(self.active_tab_idx);
        self.session_dirty = true;
        self.sync_window_title(window);
    }

    pub(crate) fn ensure_engraved(&mut self, viewport_w_px: f32) -> Arc<EngravedScore> {
        self.save_active_tab_view_state();
        let sidebar_px = if self.sidebar_open && !self.focus_mode {
            224.0
        } else {
            0.0
        };
        let pane_w = if self.split_direction == Some(SplitDirection::Horizontal) {
            let total = (viewport_w_px - sidebar_px - 4.0).max(360.0);
            if self.focused_pane == 0 {
                total * self.split_ratio
            } else {
                total * (1.0 - self.split_ratio)
            }
        } else {
            (viewport_w_px - sidebar_px).max(360.0)
        };
        self.ensure_engraved_for_tab(self.active_tab_idx, pane_w)
    }

    pub(crate) fn ensure_engraved_for_tab(
        &mut self,
        tab_idx: usize,
        pane_w_px: f32,
    ) -> Arc<EngravedScore> {
        let scroll_inner_px = (pane_w_px - 56.0).max(300.0);
        let paper_card_px = scroll_inner_px.min(1160.0);
        let avail_px = (paper_card_px - 68.0).max(240.0);
        let theme = self.theme;

        let idx = tab_idx.min(self.tabs.len().saturating_sub(1));
        let tab = &mut self.tabs[idx];
        let view_mode = tab.view.notation_view;
        let concert_pitch = tab.view.concert_pitch_mode;
        let tab_px_per_sp = tab.view.px_per_sp.clamp(7.0, 22.0);
        let width_sp = (avail_px / tab_px_per_sp).max(24.0);
        let quantized = (width_sp * 2.0).round() as i32;

        let focused = tab
            .focused_part_idx
            .filter(|&p| p < tab.document.parts.len());
        tab.focused_part_idx = focused;
        if let Some((rev, th, q, vm, fp, cp, ref cached)) = tab.engraved_cache {
            if rev == tab.doc_revision
                && th == theme
                && q == quantized
                && vm == view_mode
                && fp == focused
                && cp == concert_pitch
            {
                return cached.clone();
            }
        }
        let has_transposing = tab
            .document
            .parts
            .iter()
            .any(|p| p.transposition_semitones != 0);
        let projected_concert =
            (concert_pitch && has_transposing).then(|| tab.document.to_concert_pitch_view());
        let doc_ref = projected_concert.as_ref().unwrap_or(&tab.document);
        let opts = tacet_engraving::EngraveOptions {
            view_mode,
            collapse_multimeasure_rests: focused.is_some(),
        };
        let engraved = if let Some(p_idx) = focused {
            if let Some(part_doc) = doc_ref.extract_part(p_idx) {
                Arc::new(tacet_engraving::engrave_score_with_options(
                    &part_doc,
                    theme.music_font_theme(),
                    width_sp,
                    opts,
                ))
            } else {
                Arc::new(tacet_engraving::engrave_score_with_options(
                    doc_ref,
                    theme.music_font_theme(),
                    width_sp,
                    opts,
                ))
            }
        } else if view_mode == NotationViewMode::Staff && projected_concert.is_none() {
            let dirty = std::mem::take(&mut tab.dirty_measures);
            Arc::new(tacet_engraving::engrave_score_incremental(
                doc_ref,
                theme.music_font_theme(),
                width_sp,
                opts.collapse_multimeasure_rests,
                &dirty,
                &mut tab.incremental_cache,
            ))
        } else {
            Arc::new(tacet_engraving::engrave_score_with_options(
                doc_ref,
                theme.music_font_theme(),
                width_sp,
                opts,
            ))
        };
        tab.engraved_cache = Some((
            tab.doc_revision,
            theme,
            quantized,
            view_mode,
            focused,
            concert_pitch,
            engraved.clone(),
        ));
        engraved
    }

    pub(crate) fn ensure_paginated_for_tab(&mut self, tab_idx: usize) -> Arc<Vec<EngravedPage>> {
        let theme = self.theme;
        let idx = tab_idx.min(self.tabs.len().saturating_sub(1));
        let tab = &mut self.tabs[idx];
        let view_mode = tab.view.notation_view;
        let concert_pitch = tab.view.concert_pitch_mode;

        let focused = tab
            .focused_part_idx
            .filter(|&p| p < tab.document.parts.len());
        tab.focused_part_idx = focused;
        if let Some((rev, th, vm, fp, cp, ref cached)) = tab.paginated_cache {
            if rev == tab.doc_revision
                && th == theme
                && vm == view_mode
                && fp == focused
                && cp == concert_pitch
            {
                return cached.clone();
            }
        }
        let has_transposing = tab
            .document
            .parts
            .iter()
            .any(|p| p.transposition_semitones != 0);
        let projected_concert =
            (concert_pitch && has_transposing).then(|| tab.document.to_concert_pitch_view());
        let doc_ref = projected_concert.as_ref().unwrap_or(&tab.document);
        let opts = tacet_engraving::EngraveOptions {
            view_mode,
            collapse_multimeasure_rests: focused.is_some(),
        };
        let cfg = PageLayoutConfig::default();
        let pages = if let Some(p_idx) = focused {
            if let Some(part_doc) = doc_ref.extract_part(p_idx) {
                Arc::new(tacet_engraving::paginate_score_with_options(
                    &part_doc,
                    theme.music_font_theme(),
                    cfg,
                    opts,
                ))
            } else {
                Arc::new(tacet_engraving::paginate_score_with_options(
                    doc_ref,
                    theme.music_font_theme(),
                    cfg,
                    opts,
                ))
            }
        } else {
            Arc::new(tacet_engraving::paginate_score_with_options(
                doc_ref,
                theme.music_font_theme(),
                cfg,
                opts,
            ))
        };
        tab.paginated_cache = Some((
            tab.doc_revision,
            theme,
            view_mode,
            focused,
            concert_pitch,
            pages.clone(),
        ));
        pages
    }

    pub(super) fn clamp_tab_selection(tab: &mut EditorTab) {
        let max_p = tab.document.parts.len().saturating_sub(1);
        tab.selection.part_idx = tab.selection.part_idx.min(max_p);
        let max_m = tab.document.measure_count().saturating_sub(1);
        tab.selection.measure_idx = tab.selection.measure_idx.min(max_m);
        if let Some(anchor) = tab.range_anchor {
            tab.range_anchor = Some(anchor.min(max_m));
        }
        if let Some(focused) = tab.focused_part_idx {
            if focused >= tab.document.parts.len() {
                tab.focused_part_idx = None;
            }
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

    pub(super) fn clamp_active_selection(&mut self) {
        Self::clamp_tab_selection(self.active_tab_mut());
    }

    pub(super) fn refresh_inline_ribbon(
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

    pub(super) fn sync_active_ribbon_from_ir(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clamp_active_selection();
        if self.lyrics_mode {
            self.open_lyrics_for_current_measure(window, cx, false);
        } else {
            self.sync_inline_from_ir(window, cx);
        }
    }

    pub(super) fn reset_playback_scroll_state(&mut self) {
        self.playback_scroll = PlaybackAutoScrollState::default();
    }

    pub(super) fn clear_system_origins(&mut self) {
        if let Ok(mut map) = self.system_origins.lock() {
            map.clear();
        }
        if let Ok(mut map) = self.secondary_system_origins.lock() {
            map.clear();
        }
        self.reset_playback_scroll_state();
    }

    pub(super) fn reset_canvas_transient_state(&mut self) {
        self.active_drag = None;
        self.hover_ghost = None;
        self.pending_scroll_to_selection = false;
        self.clear_system_origins();
        self.active_scroll_handle()
            .set_offset(point(px(0.0), px(0.0)));
    }

    pub(super) fn update_playback_auto_scroll(
        &mut self,
        is_playing: bool,
        active_play_sys: Option<usize>,
    ) {
        if !is_playing || self.source_view_mode {
            if self.playback_scroll.target_y.is_some()
                || self.playback_scroll.last_observed_y.is_some()
                || self.playback_scroll.last_followed_sys.is_some()
            {
                self.reset_playback_scroll_state();
            }
            return;
        }

        let vp = self.active_scroll_handle().bounds();
        if f32::from(vp.size.height) <= 80.0 {
            return;
        }
        let cur = self.active_scroll_handle().offset();
        let max_off = self.active_scroll_handle().max_offset();
        let min_y = -f32::from(max_off.y).max(0.0);
        let cur_y = f32::from(cur.y);
        let now = std::time::Instant::now();
        let dt = self
            .playback_scroll
            .last_frame_at
            .map(|t| now.saturating_duration_since(t).as_secs_f32())
            .unwrap_or(1.0 / 60.0)
            .clamp(1.0 / 240.0, 0.05);
        self.playback_scroll.last_frame_at = Some(now);

        // Detect manual user scroll gestures (trackpad / mousewheel / keyboard jump) and yield
        // cleanly so auto-follow never fights the user's fingers or momentum scrolling.
        if let Some(prev_y) = self.playback_scroll.last_observed_y {
            if (cur_y - prev_y).abs() > 1.5 {
                self.playback_scroll.target_y = None;
                self.playback_scroll.manual_scroll_until =
                    Some(now + std::time::Duration::from_millis(2200));
                self.playback_scroll.last_observed_y = Some(cur_y);
                return;
            }
        }
        if self
            .playback_scroll
            .manual_scroll_until
            .is_some_and(|until| now < until)
        {
            self.playback_scroll.last_observed_y = Some(cur_y);
            return;
        }

        if let Some(sys_idx) = active_play_sys {
            if self.playback_scroll.target_y.is_none()
                || self.playback_scroll.last_followed_sys != Some(sys_idx)
            {
                let sys_bounds = self
                    .active_system_origins()
                    .lock()
                    .ok()
                    .and_then(|m| m.get(&sys_idx).copied());
                if let Some(sb) = sys_bounds {
                    let extra_pad = if self.ribbon_open
                        && !self.page_view_mode
                        && self.authoring_mode != AuthoringMode::VimStep
                    {
                        36.0
                    } else {
                        0.0
                    };
                    if let Some(target) = compute_playback_follow_target_y(
                        sys_idx,
                        f32::from(sb.top()),
                        f32::from(sb.bottom()),
                        f32::from(vp.top()),
                        f32::from(vp.bottom()),
                        cur_y,
                        min_y,
                        extra_pad,
                    ) {
                        self.playback_scroll.target_y = Some(target);
                        self.playback_scroll.last_followed_sys = Some(sys_idx);
                    }
                }
            }
        }

        if let Some(raw_target) = self.playback_scroll.target_y {
            let target = raw_target.clamp(min_y, 0.0);
            let diff = target - cur_y;
            let next_y = if diff.abs() <= 1.0 {
                self.playback_scroll.target_y = None;
                target
            } else {
                let alpha = 1.0 - (-14.0 * dt).exp();
                let step = diff * alpha;
                let min_step = diff.signum() * 1.0;
                let applied = if step.abs() < 1.0 { min_step } else { step };
                (cur_y + applied).clamp(min_y, 0.0)
            };
            self.active_scroll_handle()
                .set_offset(point(cur.x, px(next_y)));
            self.playback_scroll.last_observed_y = Some(next_y);
        } else {
            self.playback_scroll.last_observed_y = Some(cur_y);
        }
    }

    pub(super) fn next_paste_coalesce_key(&mut self) -> u64 {
        let nonce = self.next_paste_nonce;
        self.next_paste_nonce = self.next_paste_nonce.wrapping_add(1);
        0x5041_5354_0000_0000 | (nonce & 0xFFFF_FFFF)
    }

    pub(super) fn scroll_active_system_into_view(&mut self, engraved: &EngravedScore) {
        if self.source_view_mode || self.page_view_mode {
            self.pending_scroll_to_selection = false;
            return;
        }
        let measure_idx = self.active_tab().selection.measure_idx;
        let Some(sys_idx) = engraved.system_index_for_measure(measure_idx) else {
            self.pending_scroll_to_selection = false;
            return;
        };
        let vp = self.active_scroll_handle().bounds();
        if vp.size.height <= px(40.0) {
            self.pending_scroll_to_selection = false;
            return;
        }
        let cur = self.active_scroll_handle().offset();
        let min_y = -self.active_scroll_handle().max_offset().y.max(px(0.0));
        let sys_bounds = self
            .active_system_origins()
            .lock()
            .ok()
            .and_then(|m| m.get(&sys_idx).copied());
        if let Some(sb) = sys_bounds {
            let bottom_needed = sb.bottom() + px(if self.ribbon_open { 68.0 } else { 24.0 });
            let top_needed = sb.top() - px(28.0);
            if bottom_needed > vp.bottom() {
                let delta = bottom_needed - vp.bottom();
                let target_y = (cur.y - delta).clamp(min_y, px(0.0));
                self.active_scroll_handle()
                    .set_offset(point(cur.x, target_y));
            } else if top_needed < vp.top() {
                let delta = vp.top() - top_needed;
                let target_y = (cur.y + delta).clamp(min_y, px(0.0));
                self.active_scroll_handle()
                    .set_offset(point(cur.x, target_y));
            }
            self.pending_scroll_to_selection = false;
        } else if sys_idx + 1 == engraved.systems.len() && sys_idx > 0 {
            self.active_scroll_handle().scroll_to_bottom();
            self.pending_scroll_to_selection = false;
        }
    }

    pub(super) fn reopen_inline_session(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        focus_input: bool,
    ) {
        self.reopen_inline_session_with_cursor(window, cx, focus_input, None);
    }

    pub(super) fn reopen_inline_session_with_cursor(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
        focus_input: bool,
        cursor_override: Option<usize>,
    ) {
        let Some(dialect) = self.active_text_dialect() else {
            self.active_tab_mut().inline_session = None;
            return;
        };
        let comp = self.downstream_compensation;
        let theme = self.theme;

        let (raw, cursor_pos) = {
            let tab = self.active_tab_mut();
            tab.break_history_coalescing();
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
            let cursor_pos = match cursor_override {
                Some(pos) => pos.min(sess.raw_buffer.len()),
                None => tab
                    .selection
                    .event_idx
                    .and_then(|ei| sess.parsed.span_for_event_index(ei))
                    .map(|r| r.start)
                    .unwrap_or(sess.raw_buffer.len()),
            };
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

    pub(super) fn sync_inline_from_ir(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    /// Re-projects the active measure into the inline ribbon and selects the exact byte span of
    /// `selection.event_idx`, keeping keyboard focus on `canvas_focus` unless `focus_ribbon` is true.
    pub(super) fn sync_ribbon_highlighting_selected_event(
        &mut self,
        focus_ribbon: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.clamp_active_selection();
        if self.authoring_mode == AuthoringMode::VimStep {
            if !focus_ribbon {
                window.focus(&self.canvas_focus, cx);
            }
            return;
        }
        if self.lyrics_mode {
            self.open_lyrics_for_current_measure(window, cx, focus_ribbon);
            if !focus_ribbon {
                window.focus(&self.canvas_focus, cx);
            }
            return;
        }
        let Some(dialect) = self.active_text_dialect() else {
            return;
        };
        let comp = self.downstream_compensation;
        let theme = self.theme;
        let (raw, span) = {
            let tab = self.active_tab_mut();
            tab.break_history_coalescing();
            let Some(sess) = InlineSessionState::open(
                dialect.as_ref(),
                &tab.document,
                tab.selection.part_idx,
                tab.selection.measure_idx,
                tab.selection.voice_idx,
                comp,
            ) else {
                tab.inline_session = None;
                return;
            };
            let span = tab
                .selection
                .event_idx
                .and_then(|ei| sess.parsed.span_for_event_index(ei))
                .unwrap_or(sess.raw_buffer.len()..sess.raw_buffer.len());
            let raw = sess.raw_buffer.clone();
            tab.inline_cursor_byte = span.start;
            tab.inline_session = Some(sess);
            (raw, span)
        };

        let mut inline_fh = None;
        self.inline_input.update(cx, |input, cx| {
            input.theme = theme;
            input.monospace = true;
            input.pipe_advances_measure = true;
            input.set_text_and_selection(raw, span, window, cx);
            inline_fh = Some(input.focus_handle.clone());
        });
        if focus_ribbon {
            if let Some(fh) = inline_fh {
                window.focus(&fh, cx);
            }
        } else {
            window.focus(&self.canvas_focus, cx);
        }
    }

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
}

impl Focusable for TacetStudio {
    fn focus_handle(&self, _: &App) -> FocusHandle {
        self.canvas_focus.clone()
    }
}

impl Render for TacetStudio {
    fn render(&mut self, window: &mut Window, cx: &mut Context<Self>) -> impl IntoElement {
        self.poll_hardware_midi(window, cx);
        if self.audio.take_adapter_fault() {
            self.active_external_synth = None;
            self.active_synth_label = None;
            self.status_toast = bundle(self.locale).notice_synth_fallback();
            self.refresh_app_menus(cx);
        }
        let playback = self.audio.playback_snapshot();
        if playback.is_playing {
            window.request_animation_frame();
        }

        self.window_is_fullscreen = window.is_fullscreen();
        self.save_active_tab_view_state();
        if let Ok(mut map) = self.tab_pill_bounds.lock() {
            map.retain(|id, _| self.tabs.iter().any(|t| t.id == *id));
        }
        if self.split_direction.is_none() {
            if let Ok(mut arr) = self.tab_bar_bounds.lock() {
                arr[1] = None;
            }
        }
        let palette = self.theme.palette();
        let vp_w: f32 = window.viewport_size().width.into();
        let sidebar_px = if self.sidebar_open && !self.focus_mode {
            224.0
        } else {
            0.0
        };
        let avail_editor_w = (vp_w - sidebar_px).max(360.0);

        let editor_panes = if let Some(dir) = self.split_direction {
            let ratio = self.split_ratio.clamp(0.2, 0.8);
            let (p0_w, p1_w) = match dir {
                SplitDirection::Horizontal => {
                    let usable = (avail_editor_w - 4.0).max(360.0);
                    (usable * ratio, usable * (1.0 - ratio))
                }
                SplitDirection::Vertical => (avail_editor_w, avail_editor_w),
            };
            let pane0 = self.render_editor_pane(0, p0_w, &playback, cx);
            let pane1 = self.render_editor_pane(1, p1_w, &playback, cx);
            let divider = self.render_split_divider(dir, cx);
            let container_sink = self.split_container_bounds.clone();
            let container_h: f32 = self
                .split_container_bounds
                .lock()
                .ok()
                .and_then(|b| b.map(|r| f32::from(r.size.height)))
                .unwrap_or_else(|| (f32::from(window.viewport_size().height) - 24.0).max(320.0));
            let p0_h = ((container_h - 4.0).max(200.0)) * ratio;

            div()
                .id("split-pane-container")
                .relative()
                .flex_1()
                .min_w_0()
                .min_h_0()
                .h_full()
                .overflow_hidden()
                .flex()
                .when(dir == SplitDirection::Horizontal, |el| el.flex_row())
                .when(dir == SplitDirection::Vertical, |el| el.flex_col())
                .child(
                    canvas(
                        move |bounds, _, _| {
                            if let Ok(mut slot) = container_sink.lock() {
                                *slot = Some(bounds);
                            }
                        },
                        |_, _, _, _| (),
                    )
                    .absolute()
                    .inset_0(),
                )
                .child(
                    div()
                        .flex_none()
                        .min_w_0()
                        .min_h_0()
                        .overflow_hidden()
                        .when(dir == SplitDirection::Horizontal, |el| {
                            el.w(px(p0_w)).h_full()
                        })
                        .when(dir == SplitDirection::Vertical, |el| {
                            el.w_full().h(px(p0_h))
                        })
                        .child(pane0),
                )
                .child(divider)
                .child(
                    div()
                        .flex_1()
                        .min_w_0()
                        .min_h_0()
                        .overflow_hidden()
                        .child(pane1),
                )
                .into_any_element()
        } else {
            self.render_editor_pane(0, avail_editor_w, &playback, cx)
        };

        let tab = self.active_tab();
        let selected_measure = tab.selection.measure_idx;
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

        let b = bundle(self.locale);
        let active_voice_idx = self.active_tab().selection.voice_idx;
        let mode_badge = if self.authoring_mode == AuthoringMode::VimStep {
            b.vim_status_badge(self.vim_controller.active_denom())
        } else {
            self.authoring_mode
                .localized_label(self.locale, &self.registry)
        };

        let has_transposing_parts = self
            .active_tab()
            .document
            .parts
            .iter()
            .any(|p| p.transposition_semitones != 0);
        let notation_short = match self.notation_view {
            NotationViewMode::Staff => b.actions.notation_view_staff.as_str(),
            NotationViewMode::Jianpu => b.actions.notation_view_jianpu.as_str(),
            NotationViewMode::Dual => b.actions.notation_view_dual.as_str(),
            NotationViewMode::StaffTab => b.actions.notation_view_staff_tab.as_str(),
        };
        let layout_short = if self.source_view_mode {
            b.workbench.layout_source.as_str()
        } else if self.page_view_mode {
            b.workbench.layout_a4.as_str()
        } else {
            b.workbench.layout_continuous.as_str()
        };
        let synth_badge = self
            .active_synth_label
            .clone()
            .unwrap_or_else(|| b.workbench.builtin_piano_short.clone());

        let status_sep = || div().w(px(1.0)).h(px(11.0)).bg(palette.border);

        // Interactive quiet status footer (zero guide/tutorial copy; clickable workbench controls).
        let status_bar = div()
            .w_full()
            .h(px(24.0))
            .px_3()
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
                    .gap_2()
                    .child(
                        div()
                            .id("status-measure")
                            .px_1p5()
                            .py_0p5()
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .hover(|st| st.bg(palette.hover_bg).text_color(palette.text_primary))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.open_quick_open(":", PaletteMode::Files, window, cx);
                                }),
                            )
                            .child(b.measure_indicator(selected_measure + 1, doc_measure_count)),
                    )
                    .child(status_sep())
                    .child(
                        div()
                            .id("status-dialect")
                            .px_1p5()
                            .py_0p5()
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .hover(|st| st.bg(palette.hover_bg).text_color(palette.text_primary))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.set_authoring_mode(this.authoring_mode.next(), window, cx);
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(|this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.open_quick_open(">", PaletteMode::Commands, window, cx);
                                }),
                            )
                            .child(mode_badge),
                    )
                    .child(status_sep())
                    .child(
                        div()
                            .id("status-notation")
                            .px_1p5()
                            .py_0p5()
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .hover(|st| st.bg(palette.hover_bg).text_color(palette.text_primary))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.notation_view = this.notation_view.next();
                                    this.prefs.notation_view =
                                        this.notation_view.pref_key().to_owned();
                                    this.save_prefs();
                                    this.bump_doc_revision(window);
                                    this.refresh_app_menus(cx);
                                    cx.notify();
                                }),
                            )
                            .child(notation_short),
                    )
                    .child(
                        div()
                            .id("status-layout")
                            .px_1()
                            .rounded_sm()
                            .cursor_pointer()
                            .text_color(if self.page_view_mode || self.source_view_mode {
                                palette.accent
                            } else {
                                palette.text_muted
                            })
                            .hover(|st| st.bg(palette.hover_bg).text_color(palette.text_primary))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.page_view_mode = !this.page_view_mode;
                                    if this.page_view_mode {
                                        this.source_view_mode = false;
                                    }
                                    this.session_dirty = true;
                                    this.clear_system_origins();
                                    this.refresh_app_menus(cx);
                                    cx.notify();
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(|this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.toggle_source_view(window, cx);
                                    this.session_dirty = true;
                                }),
                            )
                            .child(layout_short),
                    )
                    .when(self.concert_pitch_mode || has_transposing_parts, |el| {
                        el.child(
                            div()
                                .id("status-concert-pitch")
                                .px_1()
                                .rounded_sm()
                                .cursor_pointer()
                                .text_color(if self.concert_pitch_mode {
                                    palette.accent
                                } else {
                                    palette.text_muted
                                })
                                .hover(|st| st.bg(palette.hover_bg))
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.concert_pitch_mode = !this.concert_pitch_mode;
                                        this.session_dirty = true;
                                        this.refresh_app_menus(cx);
                                        cx.notify();
                                    }),
                                )
                                .child("C"),
                        )
                    })
                    .when(active_voice_idx > 0, |el| {
                        el.child(b.voice_indicator(active_voice_idx + 1))
                    })
                    .child(
                        div()
                            .id("status-zoom")
                            .px_1()
                            .rounded_sm()
                            .cursor_pointer()
                            .hover(|st| st.bg(palette.hover_bg).text_color(palette.text_primary))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.px_per_sp = 11.5;
                                    this.session_dirty = true;
                                    cx.notify();
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.px_per_sp = if this.px_per_sp < 11.0 {
                                        11.5
                                    } else if this.px_per_sp < 14.0 {
                                        14.5
                                    } else if this.px_per_sp < 17.0 {
                                        17.5
                                    } else {
                                        9.5
                                    };
                                    this.session_dirty = true;
                                    cx.notify();
                                }),
                            )
                            .child(format!("{zoom_pct}%")),
                    )
                    .child(status_sep())
                    .child(
                        div()
                            .id("status-active-synth")
                            .px_1p5()
                            .py_0p5()
                            .rounded(px(4.0))
                            .cursor_pointer()
                            .text_color(if self.active_external_synth.is_some() {
                                palette.accent
                            } else {
                                palette.text_muted
                            })
                            .hover(|st| st.bg(palette.hover_bg).text_color(palette.text_primary))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.cycle_synthesizer(window, cx);
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(|this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.open_quick_open(
                                        ">synth",
                                        PaletteMode::Commands,
                                        window,
                                        cx,
                                    );
                                }),
                            )
                            .child(format!("♪ {synth_badge}")),
                    ),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .when(self.audio.loop_enabled(), |el| {
                        let lbl = match self.loop_range {
                            Some((lo, hi)) => {
                                format!("{} M{}–M{}", b.workbench.badge_loop, lo + 1, hi + 1)
                            }
                            None => b.workbench.badge_loop.clone(),
                        };
                        el.child(
                            div()
                                .id("status-loop")
                                .px_1()
                                .rounded_sm()
                                .text_color(palette.accent)
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(lbl),
                        )
                    })
                    .when(self.count_in_enabled, |el| {
                        el.child(
                            div()
                                .id("status-count-in")
                                .px_1()
                                .rounded_sm()
                                .text_color(palette.accent)
                                .font_weight(gpui::FontWeight::MEDIUM)
                                .child(b.workbench.badge_count_in.clone()),
                        )
                    })
                    .when((self.playback_speed - 1.0).abs() > 0.01, |el| {
                        let pct = (self.playback_speed * 100.0).round() as i32;
                        el.child(
                            div()
                                .id("status-speed")
                                .px_1()
                                .rounded_sm()
                                .text_color(palette.accent)
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(format!("{pct}%")),
                        )
                    })
                    .when(playback.is_playing, |el| {
                        let speed_pct = (self.playback_speed * 100.0).round() as i32;
                        let play_lbl = if speed_pct == 100 {
                            format!("▶ {doc_bpm} BPM")
                        } else {
                            let eff_bpm = ((doc_bpm as f64) * self.playback_speed).round() as u16;
                            format!("▶ {eff_bpm} BPM ({speed_pct}%)")
                        };
                        el.child(
                            div()
                                .text_color(palette.playback_cursor)
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .child(play_lbl),
                        )
                    })
                    .when(self.recorder.is_recording(), |el| {
                        el.child(
                            div()
                                .text_xs()
                                .font_weight(gpui::FontWeight::BOLD)
                                .text_color(gpui::hsla(0.0, 0.78, 0.50, 1.0))
                                .child(b.sidebar.recording_badge.as_str()),
                        )
                    })
                    .when(!self.status_toast.is_empty(), |el| {
                        el.child(self.status_toast.clone())
                    })
                    .when(tab_dirty || saved_file_name.is_some(), |el| {
                        let name = saved_file_name.unwrap_or_default();
                        el.child(
                            div()
                                .flex()
                                .flex_row()
                                .items_center()
                                .gap_1p5()
                                .text_color(if tab_dirty {
                                    palette.warn_fg
                                } else {
                                    palette.text_muted
                                })
                                .when(tab_dirty, |el2| {
                                    el2.child(render_dirty_dot(6.5, palette.warn_fg))
                                })
                                .when(!name.is_empty(), |el2| el2.child(name)),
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
            .on_drag_move::<tabs_ui::DraggedTab>(cx.listener(
                |this, ev: &gpui::DragMoveEvent<tabs_ui::DraggedTab>, window, cx| {
                    this.handle_tab_drag_move(ev.event.position, window, cx);
                },
            ))
            .on_mouse_move(cx.listener(|this, ev: &MouseMoveEvent, window, cx| {
                if this.titlebar_drag_armed {
                    this.titlebar_drag_armed = false;
                    if ev.pressed_button == Some(MouseButton::Left) && this.tab_drag.is_none() {
                        window.start_window_move();
                        return;
                    }
                }
                if this.tab_drag.is_some() {
                    if ev.pressed_button == Some(MouseButton::Left) {
                        this.handle_tab_drag_move(ev.position, window, cx);
                    } else {
                        this.finish_tab_drag(window, cx);
                    }
                }
                if !this.split_dragging {
                    return;
                }
                let Some(dir) = this.split_direction else {
                    this.split_dragging = false;
                    return;
                };
                if let Some(bounds) = this.split_container_bounds.lock().ok().and_then(|b| *b) {
                    let ratio = match dir {
                        SplitDirection::Horizontal => {
                            let w = f32::from(bounds.size.width).max(1.0);
                            (f32::from(ev.position.x - bounds.origin.x) / w).clamp(0.2, 0.8)
                        }
                        SplitDirection::Vertical => {
                            let h = f32::from(bounds.size.height).max(1.0);
                            (f32::from(ev.position.y - bounds.origin.y) / h).clamp(0.2, 0.8)
                        }
                    };
                    if (this.split_ratio - ratio).abs() > 0.002 {
                        this.split_ratio = ratio;
                        this.session_dirty = true;
                        cx.notify();
                    }
                }
            }))
            .on_mouse_up(
                MouseButton::Left,
                cx.listener(|this, _: &MouseUpEvent, window, cx| {
                    this.titlebar_drag_armed = false;
                    if this.tab_drag.is_some() {
                        this.finish_tab_drag(window, cx);
                    }
                    if this.split_dragging {
                        this.split_dragging = false;
                        cx.notify();
                    }
                }),
            )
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
            .on_action(
                cx.listener(|this, _: &OpenTemplateGuitarTabAction, window, cx| {
                    this.open_template_tab(SamplePreset::GuitarTab, window, cx);
                }),
            )
            .on_action(
                cx.listener(|this, _: &OpenTemplateDrumGrooveAction, window, cx| {
                    this.open_template_tab(SamplePreset::DrumGroove, window, cx);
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
            .on_action(cx.listener(|this, _: &OpenFolderAction, window, cx| {
                this.open_folder_dialog(window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseFolderAction, _, cx| {
                this.close_workspace_folder(cx);
            }))
            .on_action(cx.listener(|this, _: &RefreshFolderAction, _, cx| {
                this.refresh_workspace_folder(cx);
            }))
            .on_action(cx.listener(|this, _: &ReloadFromDiskAction, window, cx| {
                this.reload_active_tab_from_disk(window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &DismissDiskConflictAction, window, cx| {
                    this.dismiss_active_disk_conflict(window, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &SaveTacetAction, window, cx| {
                this.save_active_tab(window, cx);
            }))
            .on_action(cx.listener(|this, _: &SaveAsAction, window, cx| {
                this.save_active_tab_as(window, cx, false);
            }))
            .on_action(cx.listener(|this, _: &ExportSvgAction, window, cx| {
                this.export_svg_dialog(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ExportPngAction, window, cx| {
                this.export_png_dialog(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ExportPdfAction, window, cx| {
                let vm = this.notation_view;
                let focused = this.active_tab().focused_part_idx;
                let concert = this.concert_pitch_mode;
                this.export_binary_dialog(
                    "pdf",
                    "PDF",
                    move |doc, theme, _, _| {
                        let projected = file_ops::project_doc_for_export(doc, concert, focused);
                        let opts = tacet_engraving::EngraveOptions {
                            view_mode: vm,
                            collapse_multimeasure_rests: focused.is_some(),
                        };
                        Ok(tacet_engraving::render_to_pdf_with_options(
                            &projected,
                            theme.music_font_theme(),
                            PageLayoutConfig::default(),
                            opts,
                        ))
                    },
                    window,
                    cx,
                );
            }))
            .on_action(cx.listener(|this, _: &ExportAllPartsPdfAction, _, cx| {
                let base_doc = file_ops::project_doc_for_export(
                    &this.active_tab().document,
                    this.concert_pitch_mode,
                    None,
                );
                let theme = this.theme.music_font_theme();
                let vm = this.notation_view;
                let out_dir = this
                    .active_tab()
                    .file_path
                    .as_ref()
                    .and_then(|p| p.parent())
                    .map(|p| p.to_path_buf())
                    .unwrap_or_else(|| std::env::temp_dir().join("tacet-parts"));
                let _ = std::fs::create_dir_all(&out_dir);
                let mut exported = 0usize;
                for p_idx in 0..base_doc.parts.len() {
                    if let Some(part_doc) = base_doc.extract_part(p_idx) {
                        let safe_name = base_doc.parts[p_idx]
                            .name
                            .chars()
                            .map(|c| if c.is_alphanumeric() { c } else { '-' })
                            .collect::<String>();
                        let path = out_dir.join(format!("part-{}-{}.pdf", p_idx + 1, safe_name));
                        let pdf = tacet_engraving::render_to_pdf_with_options(
                            &part_doc,
                            theme,
                            PageLayoutConfig::default(),
                            tacet_engraving::EngraveOptions {
                                view_mode: vm,
                                collapse_multimeasure_rests: true,
                            },
                        );
                        if std::fs::write(&path, pdf).is_ok() {
                            exported += 1;
                        }
                    }
                }
                let b = bundle(this.locale);
                this.status_toast = b.notice_exported(
                    "Parts PDF",
                    &format!("{exported} parts -> {}", out_dir.display()),
                );
                cx.notify();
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
                    |doc, _, ext_synth, metro| render_score_to_wav(doc, ext_synth, 44_100, metro),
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
                    this.session_dirty = true;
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
                this.session_dirty = true;
                this.refresh_app_menus(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleMidiRecordAction, window, cx| {
                if this.recorder.is_recording() {
                    let cur_beat = (this.audio.playback_snapshot().current_quarter_beat
                        - this.rec_start_beat)
                        .max(0.25);
                    this.audio.stop();
                    let idx = this.active_tab_idx.min(this.tabs.len().saturating_sub(1));
                    let p_idx = this.tabs[idx].selection.part_idx;
                    let v_idx = this.tabs[idx].selection.voice_idx;
                    let tx_opt = this.recorder.stop_and_build_transaction(
                        cur_beat,
                        &this.tabs[idx].document,
                        p_idx,
                        v_idx,
                    );
                    if let Some(tx) = tx_opt {
                        let tab = &mut this.tabs[idx];
                        if tab.apply_transaction(tx) {
                            this.sync_after_mutation(window);
                            this.sync_active_ribbon_from_ir(window, cx);
                        }
                    }
                } else {
                    let start_m = this.active_tab().selection.measure_idx;
                    this.reset_playback_scroll_state();
                    this.audio.set_metronome(true);
                    this.audio.play_score(&this.active_tab().document, start_m);
                    this.rec_start_beat = this.audio.playback_snapshot().current_quarter_beat;
                    this.recorder.start(start_m, 16);
                }
                this.refresh_app_menus(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &LoadSynthFileAction, window, cx| {
                this.load_synth_file_dialog(window, cx);
            }))
            .on_action(cx.listener(|this, _: &ReloadSynthAdaptersAction, _, cx| {
                this.synth_adapters = discover_adapters();
                this.refresh_app_menus(cx);
                cx.notify();
            }))
            .on_action(
                cx.listener(|this, action: &SelectExternalSynthAction, window, cx| {
                    let adapter_id = action.adapter_id.as_ref();
                    if let Some(found) = this
                        .synth_adapters
                        .iter()
                        .find(|a| a.manifest.id == adapter_id)
                    {
                        let spec = ExternalSynthSpec {
                            executable: found.executable_path.clone(),
                            adapter_id: found.manifest.id.clone(),
                            target: action.target.as_ref().map(|s| s.to_string()),
                        };
                        this.activate_external_synth_async(
                            spec,
                            action.label.to_string(),
                            window,
                            cx,
                        );
                    }
                }),
            )
            .on_action(cx.listener(|this, _: &UseBuiltinPianoAction, _, cx| {
                this.use_builtin_piano(cx);
            }))
            .on_action(cx.listener(|this, _: &CycleSynthAction, window, cx| {
                this.cycle_synthesizer(window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenSynthAdaptersDirAction, _, cx| {
                this.open_synth_adapters_dir(cx);
            }))
            .on_action(cx.listener(|this, action: &SelectMidiInputAction, _, cx| {
                let target = action.0.as_ref().map(|s| s.as_ref());
                this.midi.preferred_port = target.map(str::to_owned);
                this.prefs.midi_input_port = target.map(str::to_owned);
                match target {
                    Some(name) => {
                        this.midi.refresh_and_connect(Some(name));
                    }
                    None => this.midi.refresh_and_connect(None),
                }
                this.save_prefs();
                this.refresh_app_menus(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, action: &SelectMidiOutputAction, _, cx| {
                let target = action.0.as_ref().map(|s| s.as_ref());
                this.prefs.midi_output_port = target.map(str::to_owned);
                this.audio.select_midi_output(target);
                this.midi_out_ports = AudioEngine::list_midi_output_ports();
                this.save_prefs();
                this.refresh_app_menus(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &RefreshMidiPortsAction, _, cx| {
                let target = this.midi.preferred_port.clone();
                this.midi.refresh_and_connect(target.as_deref());
                this.midi_out_ports = AudioEngine::list_midi_output_ports();
                this.refresh_app_menus(cx);
                cx.notify();
            }))
            .on_action(
                cx.listener(|this, _: &CycleNotationViewAction, window, cx| {
                    this.notation_view = this.notation_view.next();
                    this.prefs.notation_view = this.notation_view.pref_key().to_owned();
                    this.save_prefs();
                    this.bump_doc_revision(window);
                    this.refresh_app_menus(cx);
                    cx.notify();
                }),
            )
            .on_action(cx.listener(|this, _: &CyclePartViewAction, window, cx| {
                let part_count = this.active_tab().document.parts.len();
                let next = match this.active_tab().focused_part_idx {
                    None if part_count > 0 => Some(0),
                    Some(i) if i + 1 < part_count => Some(i + 1),
                    _ => None,
                };
                let tab = this.active_tab_mut();
                tab.focused_part_idx = next;
                if let Some(p) = next {
                    tab.selection.part_idx = p;
                }
                this.bump_doc_revision(window);
                this.refresh_app_menus(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &TogglePageViewAction, _, cx| {
                this.page_view_mode = !this.page_view_mode;
                if this.page_view_mode {
                    this.source_view_mode = false;
                }
                this.session_dirty = true;
                this.clear_system_origins();
                this.refresh_app_menus(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &CloseTabAction, window, cx| {
                let idx = this.active_tab_idx;
                this.request_close_tab_interactive(idx, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ReopenClosedTabAction, window, cx| {
                this.reopen_closed_tab(window, cx);
            }))
            .on_action(cx.listener(|this, _: &MruNextTabAction, window, cx| {
                this.switch_mru_tab(true, window, cx);
            }))
            .on_action(cx.listener(|this, _: &MruPrevTabAction, window, cx| {
                this.switch_mru_tab(false, window, cx);
            }))
            .on_action(cx.listener(|this, _: &PinActiveTabAction, window, cx| {
                let tab_id = this.active_tab().id;
                this.toggle_pin_tab(tab_id, window, cx);
                this.refresh_app_menus(cx);
            }))
            .on_action(cx.listener(|this, _: &KeepPreviewTabOpenAction, _, cx| {
                let tab_id = this.active_tab().id;
                this.keep_preview_tab_open(tab_id, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseOtherTabsAction, window, cx| {
                let tab_id = this.active_tab().id;
                this.close_other_tabs(tab_id, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseSavedTabsAction, window, cx| {
                let pane_idx = this.active_tab().pane_idx;
                this.close_saved_tabs(pane_idx, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseTabsToRightAction, window, cx| {
                let tab_id = this.active_tab().id;
                this.close_tabs_to_right(tab_id, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CopyActivePathAction, _, cx| {
                let tab_id = this.active_tab().id;
                this.copy_tab_path(tab_id, cx);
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
                cx.listener(|this, _: &InsertMeasureBeforeAction, window, cx| {
                    this.insert_measure_before(window, cx);
                }),
            )
            .on_action(
                cx.listener(|this, _: &InsertMeasureAfterAction, window, cx| {
                    this.insert_measure_after(window, cx);
                }),
            )
            .on_action(
                cx.listener(|this, _: &DeleteSelectedMeasuresAction, window, cx| {
                    this.delete_selected_measures(window, cx);
                }),
            )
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
                    this.cycle_duration_on(sel.part_idx, sel.measure_idx, ev_id, true, window, cx);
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
                if this.source_view_mode {
                    if this.authoring_mode == AuthoringMode::VimStep {
                        this.authoring_mode = AuthoringMode::LilyRelative;
                        this.refresh_app_menus(cx);
                    }
                    this.source_editing_active = true;
                    this.reopen_inline_session(window, cx, true);
                    cx.notify();
                    return;
                }
                if this.authoring_mode == AuthoringMode::VimStep {
                    this.authoring_mode = AuthoringMode::LilyRelative;
                    this.refresh_app_menus(cx);
                }
                this.ribbon_open = true;
                this.sync_ribbon_highlighting_selected_event(true, window, cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &SelectPrevPartAction, window, cx| {
                this.step_selected_part(-1, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SelectNextPartAction, window, cx| {
                this.step_selected_part(1, window, cx);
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
            .on_action(
                cx.listener(|this, _: &ToggleLoopPlaybackAction, window, cx| {
                    this.toggle_loop_playback(window, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &ToggleCountInAction, _, cx| {
                this.toggle_count_in(cx);
            }))
            .on_action(cx.listener(|this, _: &PlaybackSpeedDownAction, _, cx| {
                this.step_playback_speed(-1, cx);
            }))
            .on_action(cx.listener(|this, _: &PlaybackSpeedUpAction, _, cx| {
                this.step_playback_speed(1, cx);
            }))
            .on_action(cx.listener(|this, _: &PlaybackSpeedResetAction, _, cx| {
                this.reset_playback_speed(cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleSidebarAction, _, cx| {
                this.focus_mode = false;
                this.sidebar_open = !this.sidebar_open;
                this.save_prefs();
                this.refresh_app_menus(cx);
                cx.notify();
            }))
            .on_action(
                cx.listener(|this, _: &ToggleCommandPaletteAction, window, cx| {
                    if this.palette_open && this.palette_mode == PaletteMode::Commands {
                        this.close_command_palette(window, cx);
                    } else {
                        this.open_command_palette(window, cx);
                    }
                }),
            )
            .on_action(cx.listener(|this, _: &OpenQuickOpenAction, window, cx| {
                if this.palette_open && this.palette_mode == PaletteMode::Files {
                    this.close_command_palette(window, cx);
                } else {
                    this.open_quick_open("", PaletteMode::Files, window, cx);
                }
            }))
            .on_action(cx.listener(|this, _: &OpenGoToMeasureAction, window, cx| {
                this.open_quick_open(":", PaletteMode::Files, window, cx);
            }))
            .on_action(cx.listener(|this, _: &OpenGoToSymbolAction, window, cx| {
                this.open_quick_open("@", PaletteMode::Files, window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &ToggleFindInScoreAction, window, cx| {
                    if this.find_open {
                        this.close_find_in_score(window, cx);
                    } else {
                        this.open_find_in_score(window, cx);
                    }
                }),
            )
            .on_action(cx.listener(|this, _: &ToggleFocusModeAction, _, cx| {
                this.focus_mode = !this.focus_mode;
                this.session_dirty = true;
                this.refresh_app_menus(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ToggleSourceView, window, cx| {
                this.toggle_source_view(window, cx);
                this.session_dirty = true;
            }))
            .on_action(cx.listener(|this, _: &SplitEditorRightAction, window, cx| {
                this.split_editor(SplitDirection::Horizontal, None, window, cx);
            }))
            .on_action(cx.listener(|this, _: &SplitEditorDownAction, window, cx| {
                this.split_editor(SplitDirection::Vertical, None, window, cx);
            }))
            .on_action(cx.listener(|this, _: &CloseSplitPaneAction, window, cx| {
                this.close_split_pane(window, cx);
            }))
            .on_action(cx.listener(|this, _: &FocusPrimaryPaneAction, window, cx| {
                this.focus_pane(0, window, cx);
            }))
            .on_action(
                cx.listener(|this, _: &FocusSecondaryPaneAction, window, cx| {
                    this.focus_pane(1, window, cx);
                }),
            )
            .on_action(cx.listener(|this, _: &CycleFocusPaneAction, window, cx| {
                let next = if this.focused_pane == 0 { 1 } else { 0 };
                this.focus_pane(next, window, cx);
            }))
            .on_action(cx.listener(|this, _: &ToggleConcertPitchAction, _, cx| {
                this.concert_pitch_mode = !this.concert_pitch_mode;
                this.session_dirty = true;
                this.refresh_app_menus(cx);
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &CycleTheme, _, cx| {
                let next = this.theme.next();
                this.set_theme(next, cx);
            }))
            .on_action(cx.listener(|this, _: &ZoomInAction, _, cx| {
                this.px_per_sp = (this.px_per_sp + 1.5).min(22.0);
                this.session_dirty = true;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ZoomOutAction, _, cx| {
                this.px_per_sp = (this.px_per_sp - 1.5).max(7.0);
                this.session_dirty = true;
                cx.notify();
            }))
            .on_action(cx.listener(|this, _: &ZoomResetAction, _, cx| {
                this.px_per_sp = 11.5;
                this.session_dirty = true;
                cx.notify();
            }))
            // Main Workspace: Optional File Drawer + Single or Split Editor Panes
            .child(
                div()
                    .flex_1()
                    .min_h_0()
                    .w_full()
                    .overflow_hidden()
                    .flex()
                    .flex_row()
                    .when(self.sidebar_open && !self.focus_mode, |el| {
                        el.child(self.render_sidebar(cx))
                    })
                    .child(editor_panes),
            )
            // Quiet Status Footer (hidden in Focus Mode)
            .when(!self.focus_mode, |el| el.child(status_bar))
            // Seamless top drag strip while Focus Mode hides Tab Bar and Sidebar
            .when(self.focus_mode && !self.window_is_fullscreen, |el| {
                el.child(
                    div()
                        .id("focus-mode-titlebar-drag")
                        .absolute()
                        .top_0()
                        .left(if cfg!(target_os = "macos") {
                            px(78.0)
                        } else {
                            px(0.0)
                        })
                        .right_0()
                        .h(px(28.0))
                        .window_control_area(gpui::WindowControlArea::Drag)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, ev: &MouseDownEvent, window, _| {
                                if ev.click_count >= 2 {
                                    this.titlebar_drag_armed = false;
                                    window.zoom_window();
                                } else {
                                    this.titlebar_drag_armed = true;
                                }
                            }),
                        ),
                )
            })
            // About Tacet & 7-Chapter User Manual Modal (Menu Bar `Tacet -> 关于 Tacet…`)
            .when(self.about_manual_open, |el| {
                el.child(self.render_about_manual_modal(cx))
            })
            // Unified Command Palette (`⌘K` / `/`)
            .when(self.palette_open, |el| {
                el.child(self.render_command_palette(cx))
            })
            // Floating Tab Context Menu (Right-click on any tab pill)
            .when(self.tab_context_menu.is_some(), |el| {
                el.child(self.render_tab_context_menu(window, cx))
            })
            // All-Open-Tabs Overflow Picker (`▾` on tab strip right edge)
            .when(self.tab_overflow_open.is_some(), |el| {
                el.child(self.render_tab_overflow_popover(cx))
            })
            // Breadcrumb Parts / Sections Jump Popover
            .when(self.breadcrumb_popover.is_some(), |el| {
                el.child(self.render_breadcrumb_popover(cx))
            })
            // `⌘F` Find in Score Floating Bar
            .when(self.find_open, |el| {
                el.child(self.render_find_in_score_bar(window, cx))
            })
    }
}

#[cfg(test)]
mod tests {
    use super::compute_playback_follow_target_y;

    #[test]
    fn playback_follow_stays_still_inside_comfort_zone() {
        // Viewport [35..835] (height 800), cur_y = 0, system [325..465] well inside comfort zone.
        let target =
            compute_playback_follow_target_y(1, 325.0, 465.0, 35.0, 835.0, 0.0, -3000.0, 0.0);
        assert_eq!(target, None);
    }

    #[test]
    fn playback_follow_turns_page_forward_when_entering_bottom_margin() {
        // Viewport [35..835], top_anchor = 96.0 -> screen target top = 131.0.
        // System 3 at [645..785] crosses bottom margin (835 - 110 = 725).
        let target =
            compute_playback_follow_target_y(3, 645.0, 785.0, 35.0, 835.0, 0.0, -3000.0, 0.0);
        assert_eq!(target, Some(-514.0));
        // Once scrolled to -514.0, system 3 sits at [131..271] -> must not trigger again.
        let settled = compute_playback_follow_target_y(
            3,
            645.0 - 514.0,
            785.0 - 514.0,
            35.0,
            835.0,
            -514.0,
            -3000.0,
            0.0,
        );
        assert_eq!(settled, None);
    }

    #[test]
    fn playback_follow_scrolls_back_up_on_repeat_or_da_capo() {
        // Scrolled down to -1350.0, D.C. jumps to system 0 (unscrolled [165..305]).
        let target_sys0 = compute_playback_follow_target_y(
            0,
            165.0 - 1350.0,
            305.0 - 1350.0,
            35.0,
            835.0,
            -1350.0,
            -3000.0,
            0.0,
        );
        assert_eq!(target_sys0, Some(0.0));

        // Repeat sign jumps back to system 2 (unscrolled [485..625]), above viewport top.
        let target_sys2 = compute_playback_follow_target_y(
            2,
            485.0 - 1350.0,
            625.0 - 1350.0,
            35.0,
            835.0,
            -1350.0,
            -3000.0,
            0.0,
        );
        // Expected: (35 + 96) - 485 = -354.0.
        assert_eq!(target_sys2, Some(-354.0));
    }

    #[test]
    fn playback_follow_never_oscillates_on_tall_orchestral_system() {
        // Giant 16-part orchestral system (height 900px > viewport height 800px) starting at 600px.
        let first =
            compute_playback_follow_target_y(4, 600.0, 1500.0, 35.0, 835.0, 0.0, -5000.0, 0.0);
        assert_eq!(first, Some(-469.0));
        // After scrolling to -469.0, system sits at [131..1031] (still overflows bottom!),
        // but its top is already anchored at vp_top + top_anchor (131) -> must return None!
        let second = compute_playback_follow_target_y(
            4,
            600.0 - 469.0,
            1500.0 - 469.0,
            35.0,
            835.0,
            -469.0,
            -5000.0,
            0.0,
        );
        assert_eq!(second, None);
    }

    #[test]
    fn playback_follow_clamps_cleanly_at_document_bottom() {
        // Already at bottom (cur_y == min_y == -600.0): must return None.
        let at_bottom =
            compute_playback_follow_target_y(6, 620.0, 780.0, 35.0, 835.0, -600.0, -600.0, 0.0);
        assert_eq!(at_bottom, None);
    }
}
