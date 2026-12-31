use std::fs;
use std::path::{Path, PathBuf};

use gpui::{point, px, Context, PathPromptOptions, PromptLevel, Window};
use tacet_audio::ExternalSynthSpec;
use tacet_engraving::{
    engrave_score_with_options, render_document_to_png_sheet_with_options, render_to_svg,
    EngraveOptions, PageLayoutConfig, PRINT_DPI_DEFAULT,
};
use tacet_format::{export_abc, export_gp, export_gp5, to_tacet_string};
use tacet_i18n::bundle;
use tacet_ir::ScoreDocument;

use crate::cli::load_score_from_path;
use crate::tab::{compute_doc_fingerprint, EditorTab};
use crate::theme::{StudioTheme, StudioThemeAppExt};
use crate::workspace_fs::{DiskConflictKind, DiskFileStamp, WorkspaceFolderState};

use super::actions::*;
use super::tabs_ui::OpenTabMode;
use super::TacetStudio;

/// Projects `doc` through optional Concert Pitch transposition and Part Extraction so every
/// SVG, PNG, and PDF export matches the active canvas view faithfully.
pub(super) fn project_doc_for_export(
    doc: &ScoreDocument,
    concert_pitch: bool,
    focused_part: Option<usize>,
) -> ScoreDocument {
    let has_transposing = doc.parts.iter().any(|p| p.transposition_semitones != 0);
    let base = if concert_pitch && has_transposing {
        doc.to_concert_pitch_view()
    } else {
        doc.clone()
    };
    if let Some(p_idx) = focused_part {
        base.extract_part(p_idx).unwrap_or(base)
    } else {
        base
    }
}

impl TacetStudio {
    // -------------------------------------------------------------------------
    // Multi-Tab Lifecycle & Native File Dialogs
    // -------------------------------------------------------------------------

    pub(crate) fn new_blank_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.save_active_tab_scroll();
        self.save_active_tab_view_state();
        self.audio.stop();
        self.header_edit = None;
        self.reset_canvas_transient_state();
        self.status_toast.clear();
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let num = self.next_untitled_num;
        self.next_untitled_num += 1;
        let mut tab = EditorTab::new_blank(id, num, self.locale);
        let pane_idx = if self.split_direction.is_some() {
            self.focused_pane
        } else {
            0
        };
        tab.pane_idx = pane_idx;
        tab.view = self.default_new_tab_view_config();
        self.tabs.push(tab);
        let idx = self.tabs.len() - 1;
        self.active_tab_idx = idx;
        self.pane_active_tab_id[pane_idx] = Some(id);
        self.load_active_tab_view_state();
        self.record_mru_tab(id);
        self.scroll_tab_into_view(idx);
        self.session_dirty = true;
        let should_focus = !self.source_view_mode && self.authoring_mode != AuthoringMode::VimStep;
        if should_focus {
            self.ribbon_open = true;
        }
        self.refresh_inline_ribbon(window, cx, should_focus);
        self.sync_window_title(window);
        self.refresh_app_menus(cx);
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
        self.save_active_tab_scroll();
        self.save_active_tab_view_state();
        self.audio.stop();
        self.header_edit = None;
        self.reset_canvas_transient_state();
        self.status_toast.clear();
        let doc = match preset {
            SamplePreset::BlankScore => ScoreDocument::sample_blank_lead_sheet(),
            SamplePreset::AutumnLeaves => ScoreDocument::sample_autumn_leaves_etude(),
            SamplePreset::OdeToJoy => ScoreDocument::sample_ode_to_joy(),
            SamplePreset::MinuetTwoPart => ScoreDocument::sample_minuet_two_part(),
            SamplePreset::GuitarTab => ScoreDocument::sample_acoustic_guitar_tab(),
            SamplePreset::DrumGroove => ScoreDocument::sample_drum_kit_groove(),
        };
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let mut tab = EditorTab::from_document(id, doc, None, Some(preset));
        let pane_idx = if self.split_direction.is_some() {
            self.focused_pane
        } else {
            0
        };
        tab.pane_idx = pane_idx;
        tab.view = self.default_new_tab_view_config();
        match preset {
            SamplePreset::GuitarTab => {
                tab.view.notation_view = tacet_engraving::NotationViewMode::Staff;
                if self.registry.get_text_dialect("guitar-tab-wasm").is_some() {
                    tab.view.authoring_mode =
                        AuthoringMode::ExternalWasm("guitar-tab-wasm".to_owned());
                }
            }
            SamplePreset::DrumGroove => {
                tab.view.notation_view = tacet_engraving::NotationViewMode::Staff;
                if self.registry.get_text_dialect("drum-grid-wasm").is_some() {
                    tab.view.authoring_mode =
                        AuthoringMode::ExternalWasm("drum-grid-wasm".to_owned());
                }
            }
            _ => {}
        }
        self.tabs.push(tab);
        let idx = self.tabs.len() - 1;
        self.active_tab_idx = idx;
        self.pane_active_tab_id[pane_idx] = Some(id);
        self.load_active_tab_view_state();
        self.record_mru_tab(id);
        self.scroll_tab_into_view(idx);
        self.session_dirty = true;
        let should_focus = !self.source_view_mode && self.authoring_mode != AuthoringMode::VimStep;
        if should_focus && matches!(preset, SamplePreset::GuitarTab | SamplePreset::DrumGroove) {
            self.ribbon_open = true;
        }
        self.refresh_inline_ribbon(window, cx, should_focus);
        self.sync_window_title(window);
        self.refresh_app_menus(cx);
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
        self.reset_canvas_transient_state();
        let doc = match preset {
            SamplePreset::BlankScore => ScoreDocument::sample_blank_lead_sheet(),
            SamplePreset::AutumnLeaves => ScoreDocument::sample_autumn_leaves_etude(),
            SamplePreset::OdeToJoy => ScoreDocument::sample_ode_to_joy(),
            SamplePreset::MinuetTwoPart => ScoreDocument::sample_minuet_two_part(),
            SamplePreset::GuitarTab => ScoreDocument::sample_acoustic_guitar_tab(),
            SamplePreset::DrumGroove => ScoreDocument::sample_drum_kit_groove(),
        };
        let tab_id = self.active_tab().id;
        let view = self.active_tab().view.clone();
        let mut replacement = EditorTab::from_document(tab_id, doc, None, Some(preset));
        replacement.view = view;
        self.tabs[self.active_tab_idx] = replacement;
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
        self.save_active_tab_scroll();
        self.save_active_tab_view_state();
        self.audio.stop();
        self.header_edit = None;
        self.reset_canvas_transient_state();
        self.status_toast.clear();
        self.active_tab_idx = idx;
        let target_pane = self.tabs[idx].pane_idx;
        self.focused_pane = target_pane;
        let new_id = self.tabs[idx].id;
        self.pane_active_tab_id[target_pane] = Some(new_id);
        self.load_active_tab_view_state();
        self.record_mru_tab(new_id);
        let restored_y = self.active_tab().scroll_offset_y;
        self.pane_scroll_handle(target_pane)
            .set_offset(point(px(0.0), px(restored_y)));
        self.scroll_tab_into_view(idx);
        self.session_dirty = true;
        let should_focus = !self.source_view_mode
            && self.ribbon_open
            && self.authoring_mode != AuthoringMode::VimStep;
        self.refresh_inline_ribbon(window, cx, should_focus);
        self.sync_window_title(window);
        self.refresh_app_menus(cx);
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

    /// Opens `path` in a permanent tab (deduplicating if the file is already open).
    pub(crate) fn open_path_in_tab(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> anyhow::Result<usize> {
        self.open_path_in_tab_with_mode(path, OpenTabMode::Permanent, window, cx)
    }

    /// Opens `path` in either Permanent mode or Preview mode (reusing any clean unpinned Preview tab).
    pub(crate) fn open_path_in_tab_with_mode(
        &mut self,
        path: PathBuf,
        mode: OpenTabMode,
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
            if mode == OpenTabMode::Permanent && self.tabs[existing_idx].is_preview {
                self.tabs[existing_idx].is_preview = false;
                self.session_dirty = true;
            }
            self.switch_to_tab(existing_idx, window, cx);
            return Ok(existing_idx);
        }

        let doc = load_score_from_path(&canonical)?;
        self.save_active_tab_scroll();
        self.save_active_tab_view_state();
        self.audio.stop();
        self.header_edit = None;
        self.reset_canvas_transient_state();
        self.status_toast.clear();

        let pane_idx = if self.split_direction.is_some() {
            self.focused_pane
        } else {
            0
        };
        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let primary_clef = doc.parts.first().map(|p| p.initial_clef);
        let mut new_tab = EditorTab::from_document(id, doc, Some(canonical.clone()), None);
        new_tab.is_preview = mode == OpenTabMode::Preview;
        new_tab.pane_idx = pane_idx;
        new_tab.view = self.default_new_tab_view_config();
        match primary_clef {
            Some(tacet_ir::Clef::Tab) => {
                new_tab.view.notation_view = tacet_engraving::NotationViewMode::Staff;
                if self.registry.get_text_dialect("guitar-tab-wasm").is_some() {
                    new_tab.view.authoring_mode =
                        AuthoringMode::ExternalWasm("guitar-tab-wasm".to_owned());
                }
            }
            Some(tacet_ir::Clef::Percussion) => {
                new_tab.view.notation_view = tacet_engraving::NotationViewMode::Staff;
                if self.registry.get_text_dialect("drum-grid-wasm").is_some() {
                    new_tab.view.authoring_mode =
                        AuthoringMode::ExternalWasm("drum-grid-wasm".to_owned());
                }
            }
            _ => {}
        }

        let idx = if mode == OpenTabMode::Preview {
            if let Some(preview_idx) = self.tabs.iter().position(|t| {
                t.pane_idx == pane_idx && t.is_preview && !t.is_pinned && !t.is_dirty()
            }) {
                let old_id = self.tabs[preview_idx].id;
                self.autosave.remove_snapshot(old_id);
                self.tabs[preview_idx] = new_tab;
                preview_idx
            } else {
                self.tabs.push(new_tab);
                self.tabs.len() - 1
            }
        } else {
            self.tabs.push(new_tab);
            self.tabs.len() - 1
        };

        self.active_tab_idx = idx;
        self.pane_active_tab_id[pane_idx] = Some(id);
        self.load_active_tab_view_state();
        self.record_mru_tab(id);
        self.scroll_tab_into_view(idx);
        self.prefs.record_recent_file(canonical);
        self.save_prefs();

        let should_focus = !self.source_view_mode && self.authoring_mode != AuthoringMode::VimStep;
        self.refresh_inline_ribbon(window, cx, should_focus);
        self.sync_window_title(window);
        self.refresh_app_menus(cx);
        self.flush_workspace_session(Some(window));
        cx.notify();
        Ok(idx)
    }

    pub(super) fn open_file_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    // -------------------------------------------------------------------------
    // Workspace Folder Project Tree & External Disk File Watcher (Phase 4)
    // -------------------------------------------------------------------------

    pub(super) fn open_folder_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = bundle(self.locale).workbench.open_folder.as_str();
        let rx = cx.prompt_for_paths(PathPromptOptions {
            files: false,
            directories: true,
            multiple: false,
            prompt: Some(prompt.into()),
        });
        let studio = cx.weak_entity();
        window
            .spawn(cx, async move |cx| {
                if let Ok(Ok(Some(paths))) = rx.await {
                    if let Some(dir) = paths.into_iter().next() {
                        let _ = cx.update(|window, cx| {
                            let _ = studio.update(cx, |this, cx| {
                                this.open_workspace_folder(dir, cx);
                                this.sidebar_open = true;
                                this.save_prefs();
                                this.flush_workspace_session(Some(window));
                                this.refresh_app_menus(cx);
                                cx.notify();
                            });
                        });
                    }
                }
            })
            .detach();
    }

    /// Opens `dir` as the active Workspace Folder, indexing supported score files for Sidebar & `⌘P`.
    pub(crate) fn open_workspace_folder(&mut self, dir: PathBuf, cx: &mut Context<Self>) -> bool {
        let Some(ws) = WorkspaceFolderState::open(dir) else {
            return false;
        };
        let canonical_root = ws.root.clone();
        self.workspace_files = ws.all_score_files.clone();
        self.workspace_folder = Some(ws);
        self.prefs.record_recent_folder(canonical_root);
        self.save_prefs();
        self.session_dirty = true;
        cx.notify();
        true
    }

    /// Closes the active Workspace Folder and clears workspace-indexed quick-open entries.
    pub(crate) fn close_workspace_folder(&mut self, cx: &mut Context<Self>) {
        self.workspace_folder = None;
        self.workspace_files.clear();
        self.session_dirty = true;
        cx.notify();
    }

    /// Re-scans the active Workspace Folder from disk.
    pub(crate) fn refresh_workspace_folder(&mut self, cx: &mut Context<Self>) {
        if let Some(ws) = self.workspace_folder.as_mut() {
            ws.refresh();
            self.workspace_files = ws.all_score_files.clone();
            cx.notify();
        }
    }

    /// Opens `path` directly into a split right pane (triggered by Right-Click in Sidebar folder tree).
    pub(crate) fn split_open_path(
        &mut self,
        path: PathBuf,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if self.split_direction.is_none() {
            self.split_editor(super::SplitDirection::Horizontal, None, window, cx);
        } else if self.focused_pane != 1 {
            self.focus_pane(1, window, cx);
        }
        if let Err(err) = self.open_path_in_tab_with_mode(path, OpenTabMode::Permanent, window, cx)
        {
            let b = bundle(self.locale);
            self.status_toast = b.notice_error(b.actions.open_file.as_str(), &err.to_string());
            cx.notify();
        }
    }

    /// Deterministically checks all open file-backed tabs (and open workspace folder) for external
    /// disk changes: clean tabs silently hot-reload; dirty tabs surface a non-destructive conflict
    /// banner; deleted files mark the buffer dirty so hot-exit autosave protects user work.
    pub(crate) fn poll_disk_changes_now(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let mut changed_any = false;
        if let Some(ws) = self.workspace_folder.as_mut() {
            if ws.root_mtime_changed() {
                ws.refresh();
                self.workspace_files = ws.all_score_files.clone();
                changed_any = true;
            }
        }

        // Deduplicate by `buffer_group_id` so split views of the same file are polled once.
        let mut seen_groups = std::collections::HashSet::new();
        let candidates: Vec<(usize, PathBuf)> = self
            .tabs
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                let p = t.file_path.clone()?;
                if seen_groups.insert(t.buffer_group_id) {
                    Some((i, p))
                } else {
                    None
                }
            })
            .collect();

        for (idx, path) in candidates {
            if idx >= self.tabs.len() {
                continue;
            }
            if !path.exists() {
                if self.tabs[idx].disk_stamp.is_some()
                    && self.tabs[idx].disk_conflict != Some(DiskConflictKind::DeletedOnDisk)
                {
                    let tab = &mut self.tabs[idx];
                    tab.disk_conflict = Some(DiskConflictKind::DeletedOnDisk);
                    if !tab.is_dirty() {
                        tab.saved_fingerprint = tab.current_fingerprint.wrapping_add(1);
                    }
                    self.propagate_shared_buffer(idx);
                    self.session_dirty = true;
                    changed_any = true;
                }
                continue;
            }

            let Some(new_stamp) = DiskFileStamp::capture(&path) else {
                continue;
            };
            if self.tabs[idx].disk_stamp == Some(new_stamp) {
                continue;
            }

            let Ok(new_doc) = load_score_from_path(&path) else {
                continue;
            };
            let new_fp = compute_doc_fingerprint(&new_doc);
            self.tabs[idx].disk_stamp = Some(new_stamp);

            if new_fp == self.tabs[idx].current_fingerprint {
                self.tabs[idx].disk_conflict = None;
                self.tabs[idx].saved_fingerprint = new_fp;
                self.propagate_shared_buffer(idx);
                changed_any = true;
                continue;
            }

            if !self.tabs[idx].is_dirty() {
                // Clean tab -> silent hot-reload preserving clamped selection & scroll!
                let tab = &mut self.tabs[idx];
                tab.document = new_doc;
                tab.history = tacet_ir::DocumentHistory::default();
                tab.doc_revision = tab.doc_revision.wrapping_add(1);
                tab.saved_fingerprint = new_fp;
                tab.current_fingerprint = new_fp;
                tab.disk_conflict = None;
                tab.engraved_cache = None;
                tab.paginated_cache = None;
                tab.incremental_cache.invalidate();
                tab.dirty_measures.clear();
                Self::clamp_tab_selection(tab);
                self.propagate_shared_buffer(idx);
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("score.tacet");
                self.status_toast = bundle(self.locale).notice_disk_reloaded(name);
                if idx == self.active_tab_idx {
                    self.sync_active_ribbon_from_ir(window, cx);
                    self.sync_window_title(window);
                }
                changed_any = true;
            } else {
                // Dirty tab -> preserve unsaved edits and raise non-destructive conflict banner!
                self.tabs[idx].disk_conflict = Some(DiskConflictKind::ModifiedOnDisk);
                self.propagate_shared_buffer(idx);
                changed_any = true;
            }
        }

        if changed_any {
            cx.notify();
        }
    }

    /// Reloads the active tab (and any linked split siblings) cleanly from disk, discarding local edits.
    pub(crate) fn reload_active_tab_from_disk(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let idx = self.active_tab_idx;
        let Some(path) = self.tabs.get(idx).and_then(|t| t.file_path.clone()) else {
            return;
        };
        match load_score_from_path(&path) {
            Ok(new_doc) => {
                let new_fp = compute_doc_fingerprint(&new_doc);
                let new_stamp = DiskFileStamp::capture(&path);
                let tab = &mut self.tabs[idx];
                tab.document = new_doc;
                tab.history = tacet_ir::DocumentHistory::default();
                tab.doc_revision = tab.doc_revision.wrapping_add(1);
                tab.saved_fingerprint = new_fp;
                tab.current_fingerprint = new_fp;
                tab.disk_stamp = new_stamp;
                tab.disk_conflict = None;
                tab.engraved_cache = None;
                tab.paginated_cache = None;
                tab.incremental_cache.invalidate();
                tab.dirty_measures.clear();
                Self::clamp_tab_selection(tab);
                self.propagate_shared_buffer(idx);
                self.sync_active_ribbon_from_ir(window, cx);
                self.sync_window_title(window);
                let name = path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("score.tacet");
                self.status_toast = bundle(self.locale).notice_disk_reloaded(name);
                self.flush_workspace_session(Some(window));
                cx.notify();
            }
            Err(err) => {
                let b = bundle(self.locale);
                self.status_toast =
                    b.notice_error(b.workbench.disk_reload_btn.as_str(), &err.to_string());
                cx.notify();
            }
        }
    }

    /// Dismisses the external disk conflict banner while keeping the user's unsaved edits dirty
    /// (so pressing `⌘S` overwrites cleanly when ready).
    pub(crate) fn dismiss_active_disk_conflict(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let idx = self.active_tab_idx;
        if let Some(tab) = self.tabs.get_mut(idx) {
            if let Some(ref path) = tab.file_path {
                tab.disk_stamp = DiskFileStamp::capture(path);
                if let Ok(disk_doc) = load_score_from_path(path) {
                    let disk_fp = compute_doc_fingerprint(&disk_doc);
                    tab.saved_fingerprint = if disk_fp == tab.current_fingerprint {
                        disk_fp.wrapping_add(1)
                    } else {
                        disk_fp
                    };
                }
            }
            tab.disk_conflict = None;
            self.propagate_shared_buffer(idx);
            self.sync_window_title(window);
            cx.notify();
        }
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
        self.tabs[idx].last_snapshotted_fingerprint = None;
        self.autosave.remove_snapshot(tab_id);
        self.propagate_shared_buffer(idx);
        self.prefs.record_recent_file(target.clone());
        self.save_prefs();
        self.sync_window_title(window);
        self.flush_workspace_session(Some(window));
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
            .or_else(|| std::env::var_os("USERPROFILE"))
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

    pub(super) fn save_active_tab(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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

    pub(super) fn save_active_tab_as(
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

    pub(super) fn export_svg_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
                            let focused = this.tabs[idx].focused_part_idx;
                            let doc = project_doc_for_export(
                                &this.tabs[idx].document,
                                this.concert_pitch_mode,
                                focused,
                            );
                            let width_sp = ((f32::from(window.viewport_size().width) - 108.0)
                                .max(460.0))
                                / this.px_per_sp;
                            let engraved = engrave_score_with_options(
                                &doc,
                                this.theme.music_font_theme(),
                                width_sp,
                                EngraveOptions {
                                    view_mode: this.notation_view,
                                    collapse_multimeasure_rests: focused.is_some(),
                                },
                            );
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

    pub(super) fn export_abc_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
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
        if !self.tabs[idx].is_dirty() || self.shared_buffer_sibling_count(idx) > 0 {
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
            self.save_active_tab_scroll();
            self.save_active_tab_view_state();
        }
        self.push_closed_tab_snapshot(idx);
        let closed_tab_id = self.tabs[idx].id;
        self.autosave.remove_snapshot(closed_tab_id);
        if idx == self.active_tab_idx {
            self.audio.stop();
            self.header_edit = None;
            self.reset_canvas_transient_state();
        }
        if self.tabs.len() == 1 {
            let id = self.next_tab_id;
            self.next_tab_id += 1;
            let num = self.next_untitled_num;
            self.next_untitled_num += 1;
            let mut blank = EditorTab::new_blank(id, num, self.locale);
            blank.view = self.default_new_tab_view_config();
            self.tabs[0] = blank;
            self.active_tab_idx = 0;
        } else {
            self.tabs.remove(idx);
            if self.active_tab_idx >= self.tabs.len() {
                self.active_tab_idx = self.tabs.len() - 1;
            } else if idx < self.active_tab_idx {
                self.active_tab_idx -= 1;
            }
        }
        self.normalize_split_panes_after_change();
        self.load_active_tab_view_state();
        self.prune_mru_tabs();
        let active_id = self.active_tab().id;
        self.record_mru_tab(active_id);
        let restored_y = self.active_tab().scroll_offset_y;
        self.active_scroll_handle()
            .set_offset(point(px(0.0), px(restored_y)));
        self.scroll_tab_into_view(self.active_tab_idx);
        let should_focus = !self.source_view_mode
            && self.ribbon_open
            && self.authoring_mode != AuthoringMode::VimStep;
        self.refresh_inline_ribbon(window, cx, should_focus);
        self.sync_window_title(window);
        self.refresh_app_menus(cx);
        self.flush_workspace_session(Some(window));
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

    pub(super) fn export_png_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let vm = self.notation_view;
        let focused = self.active_tab().focused_part_idx;
        let concert = self.concert_pitch_mode;
        self.export_binary_dialog(
            "png",
            "PNG",
            move |doc, theme, _, _| {
                let projected = project_doc_for_export(doc, concert, focused);
                let opts = EngraveOptions {
                    view_mode: vm,
                    collapse_multimeasure_rests: focused.is_some(),
                };
                Ok(render_document_to_png_sheet_with_options(
                    &projected,
                    theme.music_font_theme(),
                    PageLayoutConfig::default(),
                    opts,
                    PRINT_DPI_DEFAULT,
                ))
            },
            window,
            cx,
        );
    }

    pub(crate) fn export_png_to_dir(
        &mut self,
        dir: &Path,
        cx: &mut Context<Self>,
    ) -> Option<PathBuf> {
        let vm = self.notation_view;
        let focused = self.active_tab().focused_part_idx;
        let projected = project_doc_for_export(
            &self.active_tab().document,
            self.concert_pitch_mode,
            focused,
        );
        let opts = EngraveOptions {
            view_mode: vm,
            collapse_multimeasure_rests: focused.is_some(),
        };
        let bytes = render_document_to_png_sheet_with_options(
            &projected,
            self.theme.music_font_theme(),
            PageLayoutConfig::default(),
            opts,
            PRINT_DPI_DEFAULT,
        );
        let out_path = dir.join(self.active_tab().suggested_filename("png"));
        match fs::write(&out_path, bytes) {
            Ok(()) => {
                let name = out_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("score.png");
                self.status_toast = bundle(self.locale).notice_exported("PNG", name);
                cx.notify();
                Some(out_path)
            }
            Err(err) => {
                self.status_toast = bundle(self.locale).notice_error("PNG", &err.to_string());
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

    pub(crate) fn export_gp_to_dir(
        &mut self,
        dir: &Path,
        cx: &mut Context<Self>,
    ) -> Option<PathBuf> {
        let out_path = dir.join(self.active_tab().suggested_filename("gp"));
        match export_gp(&self.active_tab().document).and_then(|bytes| {
            fs::write(&out_path, bytes)
                .map_err(|e| tacet_format::FormatError::Serialize(e.to_string()))
        }) {
            Ok(()) => {
                let name = out_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("score.gp");
                self.status_toast = bundle(self.locale).notice_exported("Guitar Pro", name);
                cx.notify();
                Some(out_path)
            }
            Err(err) => {
                self.status_toast =
                    bundle(self.locale).notice_error("Guitar Pro", &err.to_string());
                cx.notify();
                None
            }
        }
    }

    pub(crate) fn export_gp5_to_dir(
        &mut self,
        dir: &Path,
        cx: &mut Context<Self>,
    ) -> Option<PathBuf> {
        let bytes = export_gp5(&self.active_tab().document);
        let out_path = dir.join(self.active_tab().suggested_filename("gp5"));
        match fs::write(&out_path, bytes) {
            Ok(()) => {
                let name = out_path
                    .file_name()
                    .and_then(|n| n.to_str())
                    .unwrap_or("score.gp5");
                self.status_toast = bundle(self.locale).notice_exported("Guitar Pro 5", name);
                cx.notify();
                Some(out_path)
            }
            Err(err) => {
                self.status_toast =
                    bundle(self.locale).notice_error("Guitar Pro 5", &err.to_string());
                cx.notify();
                None
            }
        }
    }

    // -------------------------------------------------------------------------
    // Direction B & D Dialog / Deterministic Exporters (PDF, MusicXML, MXL, MIDI, WAV, SF2)
    // -------------------------------------------------------------------------

    pub(super) fn export_binary_dialog(
        &mut self,
        ext: &'static str,
        kind_label: &'static str,
        build: impl FnOnce(
                &ScoreDocument,
                StudioTheme,
                Option<&ExternalSynthSpec>,
                bool,
            ) -> anyhow::Result<Vec<u8>>
            + Send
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
                    let snapshot = cx
                        .update(|_, cx| {
                            studio
                                .update(cx, |this, _| {
                                    let idx = this.tabs.iter().position(|t| t.id == tab_id)?;
                                    Some((
                                        this.tabs[idx].document.clone(),
                                        this.theme,
                                        this.active_external_synth.clone(),
                                        this.audio.metronome_enabled(),
                                    ))
                                })
                                .ok()
                                .flatten()
                        })
                        .ok()
                        .flatten();
                    let Some((doc, theme, ext_synth, metro)) = snapshot else {
                        return;
                    };
                    let out_path = chosen.clone();
                    let result = cx
                        .background_executor()
                        .spawn(async move {
                            let bytes = build(&doc, theme, ext_synth.as_ref(), metro)?;
                            fs::write(&out_path, bytes)?;
                            Ok::<(), anyhow::Error>(())
                        })
                        .await;
                    let _ = cx.update(|_, cx| {
                        let _ = studio.update(cx, |this, cx| {
                            match result {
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

    pub(super) fn activate_external_synth_async(
        &mut self,
        spec: ExternalSynthSpec,
        fallback_label: String,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let sample_rate = self.audio.sample_rate();
        let studio = cx.weak_entity();
        let action_label = bundle(self.locale).actions.load_synth_file.clone();
        window
            .spawn(cx, async move |cx| {
                let spawn_spec = spec.clone();
                let loaded = cx
                    .background_executor()
                    .spawn(async move {
                        tacet_audio::ActiveSynth::from_realtime_external(&spawn_spec, sample_rate)
                    })
                    .await;
                let _ = cx.update(|_, cx| {
                    let _ = studio.update(cx, |this, cx| match loaded {
                        Ok((synth, target_name)) => {
                            this.audio.swap_synth(synth);
                            let display = if target_name.is_empty() {
                                fallback_label
                            } else {
                                target_name
                            };
                            this.prefs.synth_adapter_id = Some(spec.adapter_id.clone());
                            this.prefs.synth_target = spec.target.clone();
                            if let Some(t) = &spec.target {
                                if Path::new(t).is_file() {
                                    this.prefs.record_recent_synth_target(
                                        spec.adapter_id.clone(),
                                        t.clone(),
                                        display.clone(),
                                    );
                                }
                            }
                            this.active_external_synth = Some(spec);
                            this.active_synth_label = Some(display.clone());
                            this.save_prefs();
                            this.status_toast = bundle(this.locale).notice_synth_loaded(&display);
                            this.refresh_app_menus(cx);
                            cx.notify();
                        }
                        Err(err) => {
                            this.status_toast =
                                bundle(this.locale).notice_error(&action_label, &err.to_string());
                            cx.notify();
                        }
                    });
                });
            })
            .detach();
    }

    pub(super) fn collect_selectable_synths(&self) -> Vec<(ExternalSynthSpec, String)> {
        let mut out: Vec<(ExternalSynthSpec, String)> = Vec::new();
        for adapter in &self.synth_adapters {
            if adapter.targets.is_empty() {
                if adapter.manifest.supports_system_targets {
                    out.push((
                        ExternalSynthSpec {
                            executable: adapter.executable_path.clone(),
                            adapter_id: adapter.manifest.id.clone(),
                            target: None,
                        },
                        adapter.manifest.display_name.clone(),
                    ));
                }
            } else {
                for target in &adapter.targets {
                    let label = format!(
                        "{} · {}",
                        adapter.manifest.display_name, target.display_name
                    );
                    out.push((
                        ExternalSynthSpec {
                            executable: adapter.executable_path.clone(),
                            adapter_id: adapter.manifest.id.clone(),
                            target: Some(target.id.clone()),
                        },
                        label,
                    ));
                }
            }
        }
        for recent in &self.prefs.recent_synth_targets {
            if !Path::new(&recent.target).is_file() {
                continue;
            }
            if let Some(adapter) = self
                .synth_adapters
                .iter()
                .find(|a| a.manifest.id == recent.adapter_id)
            {
                let already = out.iter().any(|(s, _)| {
                    s.adapter_id == recent.adapter_id
                        && s.target.as_deref() == Some(recent.target.as_str())
                });
                if !already {
                    out.push((
                        ExternalSynthSpec {
                            executable: adapter.executable_path.clone(),
                            adapter_id: adapter.manifest.id.clone(),
                            target: Some(recent.target.clone()),
                        },
                        recent.label.clone(),
                    ));
                }
            }
        }
        out
    }

    pub(super) fn use_builtin_piano(&mut self, cx: &mut Context<Self>) {
        self.audio.reset_builtin_piano();
        self.active_external_synth = None;
        self.active_synth_label = None;
        self.prefs.synth_adapter_id = None;
        self.prefs.synth_target = None;
        self.save_prefs();
        let b = bundle(self.locale);
        self.status_toast = b.notice_synth_loaded(b.actions.use_builtin_piano.as_str());
        self.refresh_app_menus(cx);
        cx.notify();
    }

    pub(super) fn cycle_synthesizer(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let choices = self.collect_selectable_synths();
        if choices.is_empty() {
            self.use_builtin_piano(cx);
            return;
        }
        let cur_idx = self.active_external_synth.as_ref().and_then(|cur| {
            choices
                .iter()
                .position(|(s, _)| s.adapter_id == cur.adapter_id && s.target == cur.target)
        });
        match cur_idx {
            None => {
                let (spec, label) = choices[0].clone();
                self.activate_external_synth_async(spec, label, window, cx);
            }
            Some(i) if i + 1 < choices.len() => {
                let (spec, label) = choices[i + 1].clone();
                self.activate_external_synth_async(spec, label, window, cx);
            }
            Some(_) => {
                self.use_builtin_piano(cx);
            }
        }
    }

    pub(super) fn open_synth_adapters_dir(&mut self, cx: &mut Context<Self>) {
        if let Some(dir) = tacet_synth_protocol::default_synth_adapter_dir() {
            let _ = fs::create_dir_all(&dir);
            cx.reveal_path(&dir);
        }
    }

    pub(super) fn load_synth_file_dialog(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        let prompt = bundle(self.locale).dialogs.open_synth_file_prompt.as_str();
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
                        let ext = path
                            .extension()
                            .and_then(|s| s.to_str())
                            .unwrap_or("")
                            .to_ascii_lowercase();
                        let target_str = path.to_string_lossy().into_owned();
                        let file_name = path
                            .file_name()
                            .and_then(|n| n.to_str())
                            .unwrap_or("synth")
                            .to_owned();
                        let _ = cx.update(|window, cx| {
                            let _ = studio.update(cx, |this, cx| {
                                let matched = this.synth_adapters.iter().find(|a| {
                                    a.manifest
                                        .file_extensions
                                        .iter()
                                        .any(|e| e.eq_ignore_ascii_case(&ext))
                                });
                                if let Some(adapter) = matched {
                                    let spec = ExternalSynthSpec {
                                        executable: adapter.executable_path.clone(),
                                        adapter_id: adapter.manifest.id.clone(),
                                        target: Some(target_str),
                                    };
                                    this.activate_external_synth_async(spec, file_name, window, cx);
                                } else {
                                    let b = bundle(this.locale);
                                    this.status_toast = b.notice_error(
                                        b.actions.load_synth_file.as_str(),
                                        &format!(
                                            "no installed TSP synth adapter handles '.{ext}' files"
                                        ),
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
}
