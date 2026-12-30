//! Zed-style full workspace & hot-exit session persistence (`session.json` + autosave buffers).

use std::fs;
use std::path::{Path, PathBuf};

use gpui::{point, px, size, Bounds, WindowBounds};
use serde::{Deserialize, Serialize};
use tacet_authoring_api::ScoreSelection;
use tacet_engraving::NotationViewMode;
use tacet_i18n::Locale;
use tacet_ir::ScoreDocument;

use crate::autosave::AutosaveManager;
use crate::cli::load_score_from_path;
use crate::prefs::UserPreferences;
use crate::studio::{AuthoringMode, SamplePreset};
use crate::tab::{compute_doc_fingerprint, EditorTab, TabViewConfig};

const SESSION_SCHEMA_VERSION: u32 = 1;

fn default_version() -> u32 {
    SESSION_SCHEMA_VERSION
}

fn default_px_per_sp() -> f32 {
    11.5
}

fn default_next_tab_id() -> u64 {
    2
}

fn default_next_untitled_num() -> u32 {
    1
}

fn default_ribbon_open() -> bool {
    true
}

fn default_lyric_verse() -> u8 {
    1
}

fn default_split_ratio() -> f32 {
    0.5
}

fn default_playback_speed() -> f64 {
    1.0
}

/// Serializable OS window bounds and mode (`windowed` / `maximized` / `fullscreen`).
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PersistedWindowBounds {
    pub origin_x: f32,
    pub origin_y: f32,
    pub width: f32,
    pub height: f32,
    pub mode: String,
}

impl Default for PersistedWindowBounds {
    fn default() -> Self {
        Self {
            origin_x: 0.0,
            origin_y: 0.0,
            width: 1360.0,
            height: 860.0,
            mode: "windowed".to_owned(),
        }
    }
}

impl PersistedWindowBounds {
    pub fn from_gpui(wb: WindowBounds) -> Self {
        let mode = match wb {
            WindowBounds::Windowed(_) => "windowed",
            WindowBounds::Maximized(_) => "maximized",
            WindowBounds::Fullscreen(_) => "fullscreen",
        };
        let b = wb.get_bounds();
        Self {
            origin_x: f32::from(b.origin.x),
            origin_y: f32::from(b.origin.y),
            width: f32::from(b.size.width),
            height: f32::from(b.size.height),
            mode: mode.to_owned(),
        }
    }

    pub fn to_gpui(&self) -> Option<WindowBounds> {
        if !self.origin_x.is_finite()
            || !self.origin_y.is_finite()
            || !self.width.is_finite()
            || !self.height.is_finite()
        {
            return None;
        }
        if self.width < 480.0 || self.height < 360.0 {
            return None;
        }
        let origin_x = self.origin_x.clamp(-16_000.0, 16_000.0);
        let origin_y = self.origin_y.clamp(-16_000.0, 16_000.0);
        let width = self.width.clamp(480.0, 8192.0);
        let height = self.height.clamp(360.0, 8192.0);
        let bounds = Bounds::new(
            point(px(origin_x), px(origin_y)),
            size(px(width), px(height)),
        );
        Some(match self.mode.as_str() {
            "maximized" => WindowBounds::Maximized(bounds),
            "fullscreen" => WindowBounds::Fullscreen(bounds),
            _ => WindowBounds::Windowed(bounds),
        })
    }
}

/// Serializable state for a single open editor tab, including score location, view mode, and scroll offset.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct PersistedTabState {
    pub tab_id: u64,
    pub file_path: Option<PathBuf>,
    pub untitled_num: Option<u32>,
    pub active_preset: Option<String>,
    pub is_dirty: bool,
    pub has_snapshot: bool,
    pub is_pinned: bool,
    pub is_preview: bool,
    pub pane_idx: usize,
    pub buffer_group_id: Option<u64>,
    pub notation_view: Option<String>,
    pub page_view_mode: Option<bool>,
    pub source_view_mode: Option<bool>,
    pub concert_pitch_mode: Option<bool>,
    pub px_per_sp: Option<f32>,
    pub authoring_mode: Option<String>,
    pub lyrics_mode: Option<bool>,
    pub active_lyric_verse: Option<u8>,
    pub part_idx: usize,
    pub measure_idx: usize,
    pub voice_idx: usize,
    pub event_idx: Option<usize>,
    pub range_anchor: Option<usize>,
    pub inline_cursor_byte: usize,
    pub focused_part_idx: Option<usize>,
    pub scroll_offset_y: f32,
}

impl Default for PersistedTabState {
    fn default() -> Self {
        Self {
            tab_id: 1,
            file_path: None,
            untitled_num: None,
            active_preset: None,
            is_dirty: false,
            has_snapshot: false,
            is_pinned: false,
            is_preview: false,
            pane_idx: 0,
            buffer_group_id: None,
            notation_view: None,
            page_view_mode: None,
            source_view_mode: None,
            concert_pitch_mode: None,
            px_per_sp: None,
            authoring_mode: None,
            lyrics_mode: None,
            active_lyric_verse: None,
            part_idx: 0,
            measure_idx: 0,
            voice_idx: 0,
            event_idx: Some(0),
            range_anchor: None,
            inline_cursor_byte: 0,
            focused_part_idx: None,
            scroll_offset_y: 0.0,
        }
    }
}

/// Complete persisted workspace session stored alongside `preferences.json`.
#[derive(Debug, Clone, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct WorkspaceSession {
    #[serde(default = "default_version")]
    pub version: u32,
    pub window_bounds: Option<PersistedWindowBounds>,
    pub tabs: Vec<PersistedTabState>,
    pub active_tab_idx: usize,
    #[serde(default = "default_next_tab_id")]
    pub next_tab_id: u64,
    #[serde(default = "default_next_untitled_num")]
    pub next_untitled_num: u32,
    #[serde(default = "default_px_per_sp")]
    pub px_per_sp: f32,
    pub page_view_mode: bool,
    pub source_view_mode: bool,
    pub concert_pitch_mode: bool,
    pub focus_mode: bool,
    #[serde(default = "default_ribbon_open")]
    pub ribbon_open: bool,
    pub lyrics_mode: bool,
    #[serde(default = "default_lyric_verse")]
    pub active_lyric_verse: u8,
    pub metronome_enabled: bool,
    #[serde(default)]
    pub loop_enabled: bool,
    #[serde(default)]
    pub count_in_enabled: bool,
    #[serde(default = "default_playback_speed")]
    pub playback_speed: f64,
    pub synth_label: Option<String>,
    pub split_direction: Option<String>,
    #[serde(default = "default_split_ratio")]
    pub split_ratio: f32,
    pub focused_pane: usize,
    pub pane_active_tab_ids: [Option<u64>; 2],
    pub workspace_root: Option<PathBuf>,
}

impl Default for WorkspaceSession {
    fn default() -> Self {
        Self {
            version: SESSION_SCHEMA_VERSION,
            window_bounds: None,
            tabs: Vec::new(),
            active_tab_idx: 0,
            next_tab_id: default_next_tab_id(),
            next_untitled_num: default_next_untitled_num(),
            px_per_sp: default_px_per_sp(),
            page_view_mode: false,
            source_view_mode: false,
            concert_pitch_mode: false,
            focus_mode: false,
            ribbon_open: default_ribbon_open(),
            lyrics_mode: false,
            active_lyric_verse: default_lyric_verse(),
            metronome_enabled: false,
            loop_enabled: false,
            count_in_enabled: false,
            playback_speed: default_playback_speed(),
            synth_label: None,
            split_direction: None,
            split_ratio: default_split_ratio(),
            focused_pane: 0,
            pane_active_tab_ids: [None, None],
            workspace_root: None,
        }
    }
}

impl WorkspaceSession {
    /// Returns the OS-appropriate workspace session file path (sibling to `preferences.json`).
    pub fn default_path() -> Option<PathBuf> {
        Some(UserPreferences::default_path()?.with_file_name("session.json"))
    }

    /// Loads the persisted workspace session if it exists and parses cleanly.
    pub fn load() -> Option<Self> {
        let path = Self::default_path()?;
        Self::load_from(&path)
    }

    /// Loads a workspace session from an explicit path (returns `None` when absent or corrupt).
    pub fn load_from(path: &Path) -> Option<Self> {
        let raw = fs::read_to_string(path).ok()?;
        serde_json::from_str(&raw).ok()
    }

    /// Atomically writes `self` to the default session path.
    #[allow(dead_code)]
    pub fn save(&self) {
        if let Some(path) = Self::default_path() {
            let _ = self.save_to(&path);
        }
    }

    /// Atomically writes `self` to `path` using a sibling temporary file and rename.
    pub fn save_to(&self, path: &Path) -> std::io::Result<()> {
        if let Some(parent) = path.parent() {
            fs::create_dir_all(parent)?;
        }
        let body = serde_json::to_string_pretty(self)
            .map_err(|e| std::io::Error::new(std::io::ErrorKind::InvalidData, e))?;
        let tmp = path.with_extension("json.tmp");
        fs::write(&tmp, &body)?;
        if fs::rename(&tmp, path).is_err() {
            // Windows rename can fail when target already exists; fall back safely.
            let _ = fs::remove_file(path);
            if fs::rename(&tmp, path).is_err() {
                fs::write(path, body)?;
                let _ = fs::remove_file(&tmp);
            }
        }
        Ok(())
    }
}

/// Reconstructed workspace tabs and numbering ready to hydrate `TacetStudio`.
pub struct RestoredWorkspace {
    pub tabs: Vec<EditorTab>,
    pub active_tab_idx: usize,
    pub next_tab_id: u64,
    pub next_untitled_num: u32,
}

fn preset_document(
    preset: SamplePreset,
    untitled_num: Option<u32>,
    locale: Locale,
) -> ScoreDocument {
    match preset {
        SamplePreset::BlankScore => {
            let b = tacet_i18n::bundle(locale);
            let mut doc = ScoreDocument::sample_blank_lead_sheet();
            doc.meta.title = b.untitled_title(untitled_num.unwrap_or(1));
            doc.meta.composer = b.sidebar.untitled_composer.clone();
            doc
        }
        SamplePreset::AutumnLeaves => ScoreDocument::sample_autumn_leaves_etude(),
        SamplePreset::OdeToJoy => ScoreDocument::sample_ode_to_joy(),
        SamplePreset::MinuetTwoPart => ScoreDocument::sample_minuet_two_part(),
        SamplePreset::GuitarTab => ScoreDocument::sample_acoustic_guitar_tab(),
        SamplePreset::DrumGroove => ScoreDocument::sample_drum_kit_groove(),
    }
}

fn canonical_path_eq(a: &Path, b: &Path) -> bool {
    let ca = fs::canonicalize(a).unwrap_or_else(|_| a.to_path_buf());
    let cb = fs::canonicalize(b).unwrap_or_else(|_| b.to_path_buf());
    ca == cb
}

/// Reconstructs open tabs, hot-exit unsaved buffers, selection, and per-tab scroll state.
pub fn restore_workspace_tabs(
    prefs: &UserPreferences,
    session: Option<&WorkspaceSession>,
    autosave: &AutosaveManager,
    cli_open_path: Option<PathBuf>,
    fallback_doc: ScoreDocument,
    locale: Locale,
) -> RestoredWorkspace {
    if let Some(sess) = session {
        let mut tabs = Vec::with_capacity(sess.tabs.len() + 1);
        let mut max_tab_id = 0u64;
        let mut max_untitled = 0u32;

        for pt in &sess.tabs {
            let preset = pt
                .active_preset
                .as_deref()
                .and_then(SamplePreset::from_pref_key);

            let doc_opt = if pt.has_snapshot {
                autosave.load_snapshot(pt.tab_id).or_else(|| {
                    pt.file_path
                        .as_deref()
                        .and_then(|p| load_score_from_path(p).ok())
                })
            } else {
                pt.file_path
                    .as_deref()
                    .and_then(|p| load_score_from_path(p).ok())
                    .or_else(|| autosave.load_snapshot(pt.tab_id))
            }
            .or_else(|| preset.map(|pr| preset_document(pr, pt.untitled_num, locale)));

            let Some(doc) = doc_opt else {
                continue;
            };

            let mut tab = EditorTab::from_document(pt.tab_id, doc, pt.file_path.clone(), preset);
            tab.untitled_num = pt.untitled_num;
            tab.is_pinned = pt.is_pinned;
            tab.is_preview = pt.is_preview && !pt.is_pinned && !pt.is_dirty;
            tab.pane_idx = pt.pane_idx.min(1);
            tab.buffer_group_id = pt.buffer_group_id.unwrap_or(pt.tab_id);

            let fallback_authoring = AuthoringMode::from_pref_key(&prefs.authoring_mode);
            let tab_authoring = pt
                .authoring_mode
                .as_deref()
                .map(AuthoringMode::from_pref_key)
                .unwrap_or(fallback_authoring);
            let tab_page_view = pt.page_view_mode.unwrap_or(sess.page_view_mode);
            let tab_source_view =
                pt.source_view_mode.unwrap_or(sess.source_view_mode) && !tab_page_view;
            let tab_px = pt.px_per_sp.unwrap_or(sess.px_per_sp).clamp(7.0, 22.0);
            tab.view = TabViewConfig {
                notation_view: pt
                    .notation_view
                    .as_deref()
                    .map(NotationViewMode::from_pref_key)
                    .unwrap_or_else(|| NotationViewMode::from_pref_key(&prefs.notation_view)),
                page_view_mode: tab_page_view,
                source_view_mode: tab_source_view,
                concert_pitch_mode: pt.concert_pitch_mode.unwrap_or(sess.concert_pitch_mode),
                px_per_sp: if tab_px.is_finite() { tab_px } else { 11.5 },
                lyrics_mode: tab_authoring != AuthoringMode::VimStep
                    && pt.lyrics_mode.unwrap_or(sess.lyrics_mode),
                active_lyric_verse: pt
                    .active_lyric_verse
                    .unwrap_or(sess.active_lyric_verse)
                    .max(1),
                authoring_mode: tab_authoring,
            };

            if pt.is_dirty {
                if let Some(ref p) = tab.file_path {
                    let disk_fp = load_score_from_path(p)
                        .ok()
                        .map(|d| compute_doc_fingerprint(&d));
                    tab.saved_fingerprint = disk_fp
                        .filter(|&fp| fp != tab.current_fingerprint)
                        .unwrap_or_else(|| tab.current_fingerprint.wrapping_add(1));
                } else {
                    tab.saved_fingerprint = tab.current_fingerprint.wrapping_add(1);
                }
            } else {
                tab.saved_fingerprint = tab.current_fingerprint;
            }

            if pt.has_snapshot && autosave.has_snapshot(tab.id) {
                tab.last_snapshotted_fingerprint = Some(tab.current_fingerprint);
            }

            tab.selection = ScoreSelection {
                part_idx: pt.part_idx,
                measure_idx: pt.measure_idx,
                voice_idx: pt.voice_idx,
                event_idx: pt.event_idx,
            };
            tab.range_anchor = pt.range_anchor;
            tab.inline_cursor_byte = pt.inline_cursor_byte;
            tab.focused_part_idx = pt.focused_part_idx;
            tab.scroll_offset_y = if pt.scroll_offset_y.is_finite() {
                pt.scroll_offset_y.min(0.0)
            } else {
                0.0
            };

            max_tab_id = max_tab_id.max(tab.id);
            if let Some(u) = tab.untitled_num {
                max_untitled = max_untitled.max(u);
            }
            tabs.push(tab);
        }

        if tabs.is_empty() {
            let blank = EditorTab::new_blank(1, 1, locale);
            max_tab_id = max_tab_id.max(1);
            max_untitled = max_untitled.max(1);
            tabs.push(blank);
        }

        let mut active_tab_idx = sess.active_tab_idx.min(tabs.len().saturating_sub(1));
        let mut next_tab_id = sess.next_tab_id.max(max_tab_id.saturating_add(1));
        let next_untitled_num = sess
            .next_untitled_num
            .max(max_untitled.saturating_add(1))
            .max(1);

        if let Some(cli_path) = cli_open_path {
            let canonical = fs::canonicalize(&cli_path).unwrap_or(cli_path);
            if let Some(existing) = tabs.iter().position(|t| {
                t.file_path
                    .as_deref()
                    .is_some_and(|p| canonical_path_eq(p, &canonical))
            }) {
                active_tab_idx = existing;
            } else {
                let doc = load_score_from_path(&canonical).unwrap_or(fallback_doc);
                let new_tab = EditorTab::from_document(next_tab_id, doc, Some(canonical), None);
                next_tab_id = next_tab_id.saturating_add(1);
                tabs.push(new_tab);
                active_tab_idx = tabs.len() - 1;
            }
        }

        return RestoredWorkspace {
            tabs,
            active_tab_idx,
            next_tab_id,
            next_untitled_num,
        };
    }

    // No `session.json` yet (first launch or one-time upgrade from v0.8.1).
    let initial_tab = if let Some(path) = cli_open_path {
        let canonical = fs::canonicalize(&path).unwrap_or(path);
        EditorTab::from_document(1, fallback_doc, Some(canonical), None)
    } else if let Some((recent_path, recent_doc)) = prefs
        .recent_files
        .iter()
        .find(|p| p.is_file())
        .and_then(|p| load_score_from_path(p).ok().map(|d| (p.clone(), d)))
    {
        EditorTab::from_document(1, recent_doc, Some(recent_path), None)
    } else {
        EditorTab::from_document(1, fallback_doc, None, Some(SamplePreset::AutumnLeaves))
    };

    let mut tabs = vec![initial_tab];
    let mut next_tab_id = 2u64;
    for (_path, rec_doc) in autosave.recover_orphaned() {
        let mut t = EditorTab::from_document(next_tab_id, rec_doc, None, None);
        t.saved_fingerprint = t.current_fingerprint.wrapping_add(1);
        tabs.push(t);
        next_tab_id += 1;
    }

    RestoredWorkspace {
        tabs,
        active_tab_idx: 0,
        next_tab_id,
        next_untitled_num: 1,
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::{SystemTime, UNIX_EPOCH};
    use tacet_format::to_tacet_string;
    use tacet_ir::{EditOrigin, ScoreOp, ScoreTransaction};

    fn unique_test_dir(tag: &str) -> PathBuf {
        let stamp = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .map(|d| d.as_nanos())
            .unwrap_or(0);
        std::env::temp_dir().join(format!("tacet-session-{tag}-{stamp}"))
    }

    #[test]
    fn workspace_session_and_window_bounds_roundtrip_and_sanitize() {
        let dir = unique_test_dir("roundtrip");
        let path = dir.join("session.json");

        let windowed = PersistedWindowBounds::from_gpui(WindowBounds::Windowed(Bounds::new(
            point(px(120.0), px(80.0)),
            size(px(1440.0), px(920.0)),
        )));
        assert_eq!(windowed.mode, "windowed");
        assert!(matches!(
            windowed.to_gpui(),
            Some(WindowBounds::Windowed(_))
        ));

        let maximized = PersistedWindowBounds::from_gpui(WindowBounds::Maximized(Bounds::new(
            point(px(0.0), px(0.0)),
            size(px(1600.0), px(1000.0)),
        )));
        assert!(matches!(
            maximized.to_gpui(),
            Some(WindowBounds::Maximized(_))
        ));

        let fullscreen = PersistedWindowBounds::from_gpui(WindowBounds::Fullscreen(Bounds::new(
            point(px(0.0), px(0.0)),
            size(px(1728.0), px(1117.0)),
        )));
        assert!(matches!(
            fullscreen.to_gpui(),
            Some(WindowBounds::Fullscreen(_))
        ));

        // Corrupt / NaN / tiny window bounds must be safely rejected.
        let tiny = PersistedWindowBounds {
            width: 100.0,
            height: 80.0,
            ..Default::default()
        };
        assert!(tiny.to_gpui().is_none());
        let nan_bounds = PersistedWindowBounds {
            origin_x: f32::NAN,
            ..Default::default()
        };
        assert!(nan_bounds.to_gpui().is_none());

        let sess = WorkspaceSession {
            version: SESSION_SCHEMA_VERSION,
            window_bounds: Some(windowed),
            tabs: vec![PersistedTabState {
                tab_id: 3,
                file_path: Some(PathBuf::from("/tmp/example.tacet")),
                untitled_num: None,
                active_preset: None,
                is_dirty: true,
                has_snapshot: true,
                is_pinned: true,
                is_preview: false,
                pane_idx: 0,
                buffer_group_id: Some(3),
                notation_view: Some("jianpu".to_owned()),
                page_view_mode: Some(true),
                source_view_mode: Some(false),
                concert_pitch_mode: Some(true),
                px_per_sp: Some(15.0),
                authoring_mode: Some("jianpu".to_owned()),
                lyrics_mode: Some(true),
                active_lyric_verse: Some(2),
                part_idx: 1,
                measure_idx: 12,
                voice_idx: 0,
                event_idx: Some(2),
                range_anchor: Some(10),
                inline_cursor_byte: 9,
                focused_part_idx: Some(1),
                scroll_offset_y: -480.5,
            }],
            active_tab_idx: 0,
            next_tab_id: 7,
            next_untitled_num: 3,
            px_per_sp: 14.5,
            page_view_mode: true,
            source_view_mode: false,
            concert_pitch_mode: true,
            focus_mode: false,
            ribbon_open: true,
            lyrics_mode: true,
            active_lyric_verse: 2,
            metronome_enabled: true,
            loop_enabled: true,
            count_in_enabled: true,
            playback_speed: 0.75,
            synth_label: Some("macOS AudioUnit Host · Apple DLS Music Device".to_owned()),
            split_direction: Some("horizontal".to_owned()),
            split_ratio: 0.55,
            focused_pane: 1,
            pane_active_tab_ids: [Some(3), Some(4)],
            workspace_root: Some(PathBuf::from("/tmp/my-scores")),
        };

        sess.save_to(&path).expect("save session");
        let loaded = WorkspaceSession::load_from(&path).expect("load session");
        assert_eq!(loaded, sess);

        let _ = fs::remove_dir_all(&dir);
    }

    #[test]
    fn restore_workspace_tabs_preserves_hot_exit_dirty_edits_scroll_and_cli_coexistence() {
        let dir = unique_test_dir("hotexit");
        let autosave = AutosaveManager::with_dir(dir.join("autosave"));
        fs::create_dir_all(&dir).expect("create test dir");

        // Tab 0: clean on-disk score.
        let clean_path = dir.join("clean.tacet");
        let clean_doc = ScoreDocument::sample_ode_to_joy();
        fs::write(
            &clean_path,
            to_tacet_string(&clean_doc).expect("serialize clean"),
        )
        .expect("write clean");

        // Tab 1: on-disk score with unsaved hot-exit edits in autosave snapshot!
        let dirty_path = dir.join("dirty.tacet");
        let disk_doc = ScoreDocument::sample_minuet_two_part();
        fs::write(
            &dirty_path,
            to_tacet_string(&disk_doc).expect("serialize disk"),
        )
        .expect("write dirty");
        let mut modified_tab =
            EditorTab::from_document(2, disk_doc.clone(), Some(dirty_path.clone()), None);
        assert!(modified_tab.apply_transaction(ScoreTransaction::new(
            "Append bar",
            EditOrigin::CanvasInteraction,
            vec![ScoreOp::AppendEmptyMeasure],
        )));
        assert!(modified_tab.is_dirty());
        autosave
            .save_snapshot(2, &modified_tab.document)
            .expect("save dirty snapshot");

        // Tab 2: untitled dirty scratch tab.
        let mut untitled_tab = EditorTab::new_blank(5, 2, Locale::ZhCn);
        assert!(untitled_tab.apply_transaction(ScoreTransaction::new(
            "Append bar",
            EditOrigin::CanvasInteraction,
            vec![ScoreOp::AppendEmptyMeasure],
        )));
        autosave
            .save_snapshot(5, &untitled_tab.document)
            .expect("save untitled snapshot");

        let sess = WorkspaceSession {
            tabs: vec![
                PersistedTabState {
                    tab_id: 1,
                    file_path: Some(clean_path.clone()),
                    is_dirty: false,
                    has_snapshot: false,
                    part_idx: 0,
                    measure_idx: 3,
                    voice_idx: 0,
                    event_idx: Some(1),
                    scroll_offset_y: -480.0,
                    ..Default::default()
                },
                PersistedTabState {
                    tab_id: 2,
                    file_path: Some(dirty_path.clone()),
                    is_dirty: true,
                    has_snapshot: true,
                    part_idx: 1,
                    measure_idx: 5,
                    voice_idx: 0,
                    event_idx: Some(2),
                    inline_cursor_byte: 7,
                    focused_part_idx: Some(1),
                    scroll_offset_y: -310.0,
                    ..Default::default()
                },
                PersistedTabState {
                    tab_id: 5,
                    file_path: None,
                    untitled_num: Some(2),
                    active_preset: Some("blank".to_owned()),
                    is_dirty: true,
                    has_snapshot: true,
                    scroll_offset_y: -40.0,
                    ..Default::default()
                },
            ],
            active_tab_idx: 1,
            next_tab_id: 6,
            next_untitled_num: 3,
            ..Default::default()
        };

        let prefs = UserPreferences::default();
        let restored = restore_workspace_tabs(
            &prefs,
            Some(&sess),
            &autosave,
            None,
            ScoreDocument::sample_autumn_leaves_etude(),
            Locale::ZhCn,
        );
        assert_eq!(restored.tabs.len(), 3);
        assert_eq!(restored.active_tab_idx, 1);
        assert_eq!(restored.next_tab_id, 6);
        assert_eq!(restored.next_untitled_num, 3);

        // Tab 0 clean on-disk file
        assert!(!restored.tabs[0].is_dirty());
        assert_eq!(restored.tabs[0].selection.measure_idx, 3);
        assert_eq!(restored.tabs[0].scroll_offset_y, -480.0);

        // Tab 1 dirty on-disk file preserves unsaved measure, file_path, dirty badge, selection, scroll!
        assert!(restored.tabs[1].is_dirty());
        assert_eq!(
            restored.tabs[1].file_path.as_deref(),
            Some(dirty_path.as_path())
        );
        assert_eq!(
            restored.tabs[1].document.measure_count(),
            disk_doc.measure_count() + 1
        );
        assert_eq!(restored.tabs[1].selection.part_idx, 1);
        assert_eq!(restored.tabs[1].selection.measure_idx, 5);
        assert_eq!(restored.tabs[1].selection.event_idx, Some(2));
        assert_eq!(restored.tabs[1].inline_cursor_byte, 7);
        assert_eq!(restored.tabs[1].focused_part_idx, Some(1));
        assert_eq!(restored.tabs[1].scroll_offset_y, -310.0);

        // Tab 2 untitled dirty tab
        assert!(restored.tabs[2].is_dirty());
        assert_eq!(restored.tabs[2].untitled_num, Some(2));
        assert_eq!(restored.tabs[2].scroll_offset_y, -40.0);

        // CLI open_path deduplication: opening clean_path focuses existing Tab 0 instead of duplicating.
        let dedup = restore_workspace_tabs(
            &prefs,
            Some(&sess),
            &autosave,
            Some(clean_path.clone()),
            ScoreDocument::sample_autumn_leaves_etude(),
            Locale::ZhCn,
        );
        assert_eq!(dedup.tabs.len(), 3);
        assert_eq!(dedup.active_tab_idx, 0);

        // CLI open_path new file: appends as Tab 3 and focuses it while keeping Tabs 0..2.
        let extra_path = dir.join("extra.tacet");
        let extra_doc = ScoreDocument::sample_autumn_leaves_etude();
        fs::write(
            &extra_path,
            to_tacet_string(&extra_doc).expect("serialize extra"),
        )
        .expect("write extra");
        let appended = restore_workspace_tabs(
            &prefs,
            Some(&sess),
            &autosave,
            Some(extra_path.clone()),
            extra_doc,
            Locale::ZhCn,
        );
        assert_eq!(appended.tabs.len(), 4);
        assert_eq!(appended.active_tab_idx, 3);

        // Per-tab independent view config & pinned flag roundtrip + v1 JSON backwards compatibility.
        let v1_json = r#"{
            "version": 1,
            "tabs": [{"tab_id": 1, "active_preset": "ode_to_joy", "measure_idx": 2}],
            "active_tab_idx": 0,
            "px_per_sp": 13.5,
            "concert_pitch_mode": true
        }"#;
        let v1_sess: WorkspaceSession = serde_json::from_str(v1_json).expect("v1 compat parse");
        let v1_restored = restore_workspace_tabs(
            &prefs,
            Some(&v1_sess),
            &autosave,
            None,
            ScoreDocument::sample_autumn_leaves_etude(),
            Locale::ZhCn,
        );
        assert_eq!(v1_restored.tabs.len(), 1);
        assert!(!v1_restored.tabs[0].is_pinned);
        assert!((v1_restored.tabs[0].view.px_per_sp - 13.5).abs() < 0.01);
        assert!(v1_restored.tabs[0].view.concert_pitch_mode);

        let _ = fs::remove_dir_all(&dir);
    }
}
