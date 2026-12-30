//! VS Code / Zed-grade tab strip, lifecycle management (Pinned / Preview / MRU / Reopen Closed),
//! drag-and-drop tab reordering, OS file drop (`ExternalPaths`), overflow picker, and localized
//! right-click tab context menu.

use std::fs;
use std::path::PathBuf;

use gpui::{
    canvas, div, point, prelude::*, px, ClipboardItem, Context, ExternalPaths, MouseButton,
    MouseDownEvent, Pixels, Point, Render, ScrollDelta, ScrollEvent, SharedString, Window,
    WindowControlArea,
};
use tacet_authoring_api::ScoreSelection;
use tacet_i18n::bundle;
use tacet_ir::ScoreDocument;

use crate::cli::load_score_from_path;
use crate::studio::actions::SamplePreset;
use crate::studio::TacetStudio;
use crate::tab::{compute_disambiguated_tab_titles, EditorTab, TabViewConfig};
use crate::theme::StudioTheme;
use crate::ui_icons::{render_dirty_dot, render_kbd_badge, ui_icon, UiIcon};

const MAX_CLOSED_TABS: usize = 20;

/// Controls whether opening a file creates a permanent tab or reuses the italic Preview tab slot.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum OpenTabMode {
    Permanent,
    Preview,
}

/// Drag payload for reordering tabs within a tab strip or moving across split panes.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DraggedTab {
    pub tab_id: u64,
    pub source_pane: usize,
}

/// Active interactive tab drag state driving live horizontal midpoint swapping & cross-pane transfer.
#[derive(Debug, Clone, Copy)]
pub(crate) struct ActiveTabDrag {
    pub(crate) tab_id: u64,
    pub(crate) start_pos: Point<Pixels>,
    pub(crate) engaged: bool,
}

/// Floating semi-transparent drag ghost shown while dragging a tab pill.
struct DraggedTabPreview {
    title: SharedString,
    theme: StudioTheme,
}

impl Render for DraggedTabPreview {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.theme.palette();
        div()
            .px_2p5()
            .py_1()
            .rounded_md()
            .bg(palette.popover_bg.opacity(0.95))
            .border_1()
            .border_color(palette.accent)
            .shadow_md()
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            .text_xs()
            .font_weight(gpui::FontWeight::MEDIUM)
            .text_color(palette.text_primary)
            .child(
                div()
                    .flex_none()
                    .text_color(palette.accent)
                    .child(ui_icon(UiIcon::MusicNote, 13.0)),
            )
            .child(self.title.clone())
    }
}

/// Hover tooltip view rendered by GPUI when hovering a tab pill.
struct TabTooltipView {
    primary_line: SharedString,
    badges: SharedString,
    meta_line: SharedString,
    theme: StudioTheme,
}

impl Render for TabTooltipView {
    fn render(&mut self, _window: &mut Window, _cx: &mut Context<Self>) -> impl IntoElement {
        let palette = self.theme.palette();
        div()
            .max_w(px(440.0))
            .px_2p5()
            .py_1p5()
            .rounded_md()
            .bg(palette.popover_bg)
            .border_1()
            .border_color(palette.border)
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_0p5()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .child(
                        div()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(palette.text_primary)
                            .child(self.primary_line.clone()),
                    )
                    .when(!self.badges.is_empty(), |el| {
                        el.child(
                            div()
                                .text_xs()
                                .text_color(palette.accent)
                                .child(self.badges.clone()),
                        )
                    }),
            )
            .child(
                div()
                    .text_xs()
                    .text_color(palette.text_muted)
                    .child(self.meta_line.clone()),
            )
    }
}

/// Anchor state for the floating right-click tab context menu.
#[derive(Debug, Clone, Copy)]
pub(crate) struct TabContextMenuState {
    pub(crate) tab_id: u64,
    pub(crate) position: Point<Pixels>,
}

/// Snapshot pushed onto `TacetStudio::closed_tabs` so `⇧⌘T` restores document, scroll & view state.
#[derive(Debug, Clone)]
pub(crate) struct ClosedTabEntry {
    pub(crate) file_path: Option<PathBuf>,
    pub(crate) untitled_num: Option<u32>,
    pub(crate) active_preset: Option<SamplePreset>,
    pub(crate) document: ScoreDocument,
    pub(crate) was_dirty: bool,
    pub(crate) saved_fingerprint: u64,
    pub(crate) selection: ScoreSelection,
    pub(crate) range_anchor: Option<usize>,
    pub(crate) focused_part_idx: Option<usize>,
    pub(crate) scroll_offset_y: f32,
    pub(crate) view: TabViewConfig,
    pub(crate) is_pinned: bool,
    pub(crate) pane_idx: usize,
}

fn is_droppable_score_file(path: &std::path::Path) -> bool {
    let Some(ext) = path.extension().and_then(|s| s.to_str()) else {
        return false;
    };
    matches!(
        ext.to_ascii_lowercase().as_str(),
        "tacet" | "musicxml" | "xml" | "mxl" | "mid" | "midi" | "abc"
    )
}

impl TacetStudio {
    /// Copies the studio's active mirrored view/authoring fields into `self.tabs[active_tab_idx].view`.
    pub(crate) fn save_active_tab_view_state(&mut self) {
        if self.tabs.is_empty() {
            return;
        }
        let idx = self.active_tab_idx.min(self.tabs.len() - 1);
        let view = TabViewConfig {
            notation_view: self.notation_view,
            page_view_mode: self.page_view_mode,
            source_view_mode: self.source_view_mode,
            concert_pitch_mode: self.concert_pitch_mode,
            px_per_sp: self.px_per_sp.clamp(7.0, 22.0),
            authoring_mode: self.authoring_mode.clone(),
            lyrics_mode: self.lyrics_mode,
            active_lyric_verse: self.active_lyric_verse.max(1),
        };
        self.tabs[idx].view = view;
    }

    /// Hydrates the studio's active mirrored view/authoring fields from `self.tabs[active_tab_idx].view`.
    pub(crate) fn load_active_tab_view_state(&mut self) {
        if self.tabs.is_empty() {
            return;
        }
        let idx = self.active_tab_idx.min(self.tabs.len() - 1);
        let view = self.tabs[idx].view.clone();
        self.notation_view = view.notation_view;
        self.page_view_mode = view.page_view_mode;
        self.source_view_mode = view.source_view_mode && !view.page_view_mode;
        self.concert_pitch_mode = view.concert_pitch_mode;
        self.px_per_sp = if view.px_per_sp.is_finite() {
            view.px_per_sp.clamp(7.0, 22.0)
        } else {
            11.5
        };
        self.authoring_mode = view.authoring_mode;
        self.lyrics_mode = view.lyrics_mode && self.authoring_mode != super::AuthoringMode::VimStep;
        self.active_lyric_verse = view.active_lyric_verse.max(1);
    }

    /// Creates a fresh `TabViewConfig` initialized from global defaults (`prefs`).
    pub(crate) fn default_new_tab_view_config(&self) -> TabViewConfig {
        TabViewConfig {
            notation_view: tacet_engraving::NotationViewMode::from_pref_key(
                &self.prefs.notation_view,
            ),
            page_view_mode: false,
            source_view_mode: false,
            concert_pitch_mode: false,
            px_per_sp: 11.5,
            authoring_mode: super::AuthoringMode::from_pref_key(&self.prefs.authoring_mode),
            lyrics_mode: false,
            active_lyric_verse: 1,
        }
    }

    /// Records `tab_id` at the head of the Most-Recently-Used tab stack.
    pub(crate) fn record_mru_tab(&mut self, tab_id: u64) {
        self.mru_tab_ids.retain(|&id| id != tab_id);
        self.mru_tab_ids.insert(0, tab_id);
        self.prune_mru_tabs();
    }

    /// Removes closed tab IDs from `mru_tab_ids` and appends any untracked open tabs.
    pub(crate) fn prune_mru_tabs(&mut self) {
        self.mru_tab_ids
            .retain(|id| self.tabs.iter().any(|t| t.id == *id));
        for tab in &self.tabs {
            if !self.mru_tab_ids.contains(&tab.id) {
                self.mru_tab_ids.push(tab.id);
            }
        }
    }

    /// Switches to the next (`forward = true`, `Ctrl+Tab`) or previous (`Ctrl+Shift+Tab`) tab
    /// in Most-Recently-Used (MRU) order.
    pub(crate) fn switch_mru_tab(
        &mut self,
        forward: bool,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.prune_mru_tabs();
        if self.mru_tab_ids.len() <= 1 {
            return;
        }
        let target_id = if forward {
            // `mru_tab_ids[0]` is current active tab; `[1]` is most recently used previous tab.
            self.mru_tab_ids[1]
        } else {
            *self.mru_tab_ids.last().unwrap_or(&self.mru_tab_ids[0])
        };
        if let Some(target_idx) = self.tabs.iter().position(|t| t.id == target_id) {
            self.switch_to_tab(target_idx, window, cx);
        }
    }

    /// Scrolls the tab strip horizontally so `tab_idx` is fully visible inside `#tab-strip`.
    pub(crate) fn scroll_tab_into_view(&self, tab_idx: usize) {
        let Some(tab) = self.tabs.get(tab_idx) else {
            return;
        };
        let pane_idx = tab.pane_idx;
        let visual_pos = self
            .tabs
            .iter()
            .take(tab_idx)
            .filter(|t| t.pane_idx == pane_idx)
            .count();
        self.pane_tab_strip_scroll(pane_idx)
            .scroll_to_item(visual_pos);
    }

    /// Records a snapshot of `self.tabs[idx]` into `self.closed_tabs` before closing it.
    pub(crate) fn push_closed_tab_snapshot(&mut self, idx: usize) {
        let Some(tab) = self.tabs.get(idx) else {
            return;
        };
        let is_empty_untouched_blank = tab.file_path.is_none()
            && !tab.is_dirty()
            && tab.active_preset == Some(SamplePreset::BlankScore);
        if is_empty_untouched_blank {
            return;
        }
        self.closed_tabs.push(ClosedTabEntry {
            file_path: tab.file_path.clone(),
            untitled_num: tab.untitled_num,
            active_preset: tab.active_preset,
            document: tab.document.clone(),
            was_dirty: tab.is_dirty(),
            saved_fingerprint: tab.saved_fingerprint,
            selection: tab.selection,
            range_anchor: tab.range_anchor,
            focused_part_idx: tab.focused_part_idx,
            scroll_offset_y: tab.scroll_offset_y,
            view: tab.view.clone(),
            is_pinned: tab.is_pinned,
            pane_idx: tab.pane_idx,
        });
        if self.closed_tabs.len() > MAX_CLOSED_TABS {
            let excess = self.closed_tabs.len() - MAX_CLOSED_TABS;
            self.closed_tabs.drain(0..excess);
        }
    }

    /// Reopens the most recently closed tab (`⇧⌘T`), restoring its buffer, selection, scroll, and view state.
    pub(crate) fn reopen_closed_tab(
        &mut self,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) -> bool {
        let Some(entry) = self.closed_tabs.pop() else {
            return false;
        };
        self.save_active_tab_scroll();
        self.save_active_tab_view_state();

        // If clean and still on disk, deduplicate or reload from disk while restoring view/scroll.
        if !entry.was_dirty {
            if let Some(ref path) = entry.file_path {
                let canonical = fs::canonicalize(path).unwrap_or_else(|_| path.clone());
                if let Some(existing_idx) = self.tabs.iter().position(|t| {
                    t.file_path
                        .as_ref()
                        .map(|p| fs::canonicalize(p).unwrap_or_else(|_| p.clone()) == canonical)
                        .unwrap_or(false)
                }) {
                    self.switch_to_tab(existing_idx, window, cx);
                    return true;
                }
            }
        }

        let doc = if !entry.was_dirty {
            entry
                .file_path
                .as_deref()
                .and_then(|p| load_score_from_path(p).ok())
                .unwrap_or(entry.document)
        } else {
            entry.document
        };

        self.audio.stop();
        self.header_edit = None;
        self.reset_canvas_transient_state();
        self.status_toast.clear();

        let id = self.next_tab_id;
        self.next_tab_id += 1;
        let mut restored = EditorTab::from_document(id, doc, entry.file_path, entry.active_preset);
        restored.untitled_num = entry.untitled_num;
        restored.is_pinned = entry.is_pinned;
        restored.is_preview = false;
        restored.pane_idx = entry.pane_idx;
        restored.selection = entry.selection;
        restored.range_anchor = entry.range_anchor;
        restored.focused_part_idx = entry.focused_part_idx;
        restored.scroll_offset_y = entry.scroll_offset_y;
        restored.view = entry.view;
        if entry.was_dirty {
            restored.saved_fingerprint = if entry.saved_fingerprint == restored.current_fingerprint
            {
                restored.current_fingerprint.wrapping_add(1)
            } else {
                entry.saved_fingerprint
            };
        }
        Self::clamp_tab_selection(&mut restored);

        let insert_pos = if restored.is_pinned {
            self.tabs
                .iter()
                .rposition(|t| t.pane_idx == restored.pane_idx && t.is_pinned)
                .map(|i| i + 1)
                .unwrap_or(0)
        } else {
            self.tabs.len()
        };
        let restored_scroll_y = restored.scroll_offset_y;
        self.tabs.insert(insert_pos, restored);
        self.active_tab_idx = insert_pos;
        self.load_active_tab_view_state();
        self.record_mru_tab(id);
        self.score_scroll_handle
            .set_offset(point(px(0.0), px(restored_scroll_y)));
        self.scroll_tab_into_view(insert_pos);
        self.session_dirty = true;

        let should_focus = !self.source_view_mode
            && self.ribbon_open
            && self.authoring_mode != super::AuthoringMode::VimStep;
        self.refresh_inline_ribbon(window, cx, should_focus);
        self.sync_window_title(window);
        self.refresh_app_menus(cx);
        self.flush_workspace_session(Some(window));
        cx.notify();
        true
    }

    /// Toggles pinned state for `tab_id`, maintaining the invariant that all pinned tabs sit
    /// contiguously at the left of their pane's tab strip.
    pub(crate) fn toggle_pin_tab(
        &mut self,
        tab_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(cur_idx) = self.tabs.iter().position(|t| t.id == tab_id) else {
            return;
        };
        let active_id = self.active_tab().id;
        let pane_idx = self.tabs[cur_idx].pane_idx;
        let next_pinned = !self.tabs[cur_idx].is_pinned;
        let mut tab = self.tabs.remove(cur_idx);
        tab.is_pinned = next_pinned;
        if next_pinned {
            tab.is_preview = false;
        }
        let target_idx = self
            .tabs
            .iter()
            .rposition(|t| t.pane_idx == pane_idx && t.is_pinned)
            .map(|i| i + 1)
            .unwrap_or_else(|| {
                self.tabs
                    .iter()
                    .position(|t| t.pane_idx == pane_idx)
                    .unwrap_or(self.tabs.len())
            });
        self.tabs.insert(target_idx, tab);
        if let Some(new_active) = self.tabs.iter().position(|t| t.id == active_id) {
            self.active_tab_idx = new_active;
        }
        self.scroll_tab_into_view(self.active_tab_idx);
        self.session_dirty = true;
        self.sync_window_title(window);
        self.flush_workspace_session(Some(window));
        cx.notify();
    }

    /// Promotes a Preview tab to a permanent tab.
    pub(crate) fn keep_preview_tab_open(&mut self, tab_id: u64, cx: &mut Context<Self>) {
        if let Some(tab) = self.tabs.iter_mut().find(|t| t.id == tab_id) {
            if tab.is_preview {
                tab.is_preview = false;
                self.session_dirty = true;
                cx.notify();
            }
        }
    }

    /// Drives live Zed/VS Code-style tab reordering as the cursor moves horizontally across
    /// neighboring tab midpoints (tolerating vertical drift) or enters another split pane's tab bar.
    pub(crate) fn handle_tab_drag_move(
        &mut self,
        pos: Point<Pixels>,
        _window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(mut drag) = self.tab_drag else {
            return;
        };
        if !drag.engaged {
            let dx = f32::from(pos.x - drag.start_pos.x);
            let dy = f32::from(pos.y - drag.start_pos.y);
            if dx.hypot(dy) < 4.0 {
                return;
            }
            drag.engaged = true;
            self.tab_drag = Some(drag);
            self.tab_context_menu = None;
            self.tab_overflow_open = None;
            cx.notify();
        }

        let Some(init_idx) = self.tabs.iter().position(|t| t.id == drag.tab_id) else {
            self.tab_drag = None;
            return;
        };

        let mut changed = false;

        // Cross-pane transfer when dragging into the other pane's tab bar band.
        if self.split_direction.is_some() {
            let cur_pane = self.tabs[init_idx].pane_idx;
            let other_pane = 1 - cur_pane.min(1);
            let other_bar = self
                .tab_bar_bounds
                .lock()
                .ok()
                .and_then(|arr| arr[other_pane]);
            if let Some(bar_b) = other_bar {
                let in_other_bar = pos.x >= bar_b.origin.x
                    && pos.x <= bar_b.origin.x + bar_b.size.width
                    && pos.y >= bar_b.origin.y - px(12.0)
                    && pos.y <= bar_b.origin.y + bar_b.size.height + px(24.0);
                let source_count = self.tabs.iter().filter(|t| t.pane_idx == cur_pane).count();
                if in_other_bar && source_count > 1 {
                    let active_id = self.active_tab().id;
                    let mut tab = self.tabs.remove(init_idx);
                    tab.pane_idx = other_pane;
                    let insert_idx = if tab.is_pinned {
                        self.tabs
                            .iter()
                            .rposition(|t| t.pane_idx == other_pane && t.is_pinned)
                            .map(|i| i + 1)
                            .unwrap_or_else(|| {
                                self.tabs
                                    .iter()
                                    .position(|t| t.pane_idx == other_pane)
                                    .unwrap_or(self.tabs.len())
                            })
                    } else {
                        self.tabs.len()
                    };
                    self.tabs.insert(insert_idx.min(self.tabs.len()), tab);
                    self.focused_pane = other_pane;
                    self.pane_active_tab_id[other_pane] = Some(drag.tab_id);
                    if let Some(new_active) = self.tabs.iter().position(|t| t.id == active_id) {
                        self.active_tab_idx = new_active;
                    }
                    self.normalize_split_panes_after_change();
                    changed = true;
                }
            }
        }

        // Live horizontal midpoint swapping within the active `(pane_idx, is_pinned)` partition.
        let active_id = self.active_tab().id;
        let max_steps = self.tabs.len();
        let mut did_swap = false;
        for _ in 0..max_steps {
            let Some(cur_idx) = self.tabs.iter().position(|t| t.id == drag.tab_id) else {
                break;
            };
            let cur_pane = self.tabs[cur_idx].pane_idx;
            let is_pinned = self.tabs[cur_idx].is_pinned;
            let group: Vec<usize> = self
                .tabs
                .iter()
                .enumerate()
                .filter(|(_, t)| t.pane_idx == cur_pane && t.is_pinned == is_pinned)
                .map(|(i, _)| i)
                .collect();
            let Some(g_pos) = group.iter().position(|&i| i == cur_idx) else {
                break;
            };

            let (cur_b, right_candidate, left_candidate) = {
                let Ok(bounds_map) = self.tab_pill_bounds.lock() else {
                    break;
                };
                let lookup = |id: u64| {
                    bounds_map
                        .get(&id)
                        .and_then(|&(p, b)| (p == cur_pane).then_some(b))
                };
                let cur_b = lookup(drag.tab_id);
                let right_c = if g_pos + 1 < group.len() {
                    let r_idx = group[g_pos + 1];
                    let r_id = self.tabs[r_idx].id;
                    lookup(r_id).map(|rb| (r_idx, r_id, rb))
                } else {
                    None
                };
                let left_c = if g_pos > 0 {
                    let l_idx = group[g_pos - 1];
                    let l_id = self.tabs[l_idx].id;
                    lookup(l_id).map(|lb| (l_idx, l_id, lb))
                } else {
                    None
                };
                (cur_b, right_c, left_c)
            };

            if let Some((right_idx, right_id, rb)) = right_candidate {
                if pos.x > rb.origin.x + rb.size.width * 0.5 {
                    let tab = self.tabs.remove(cur_idx);
                    self.tabs.insert(right_idx, tab);
                    if let (Some(cb), Ok(mut bounds_map)) = (cur_b, self.tab_pill_bounds.lock()) {
                        let gap = px((f32::from(rb.origin.x)
                            - f32::from(cb.origin.x + cb.size.width))
                        .max(0.0));
                        let mut new_rb = rb;
                        new_rb.origin.x = cb.origin.x;
                        let mut new_cb = cb;
                        new_cb.origin.x = cb.origin.x + rb.size.width + gap;
                        bounds_map.insert(right_id, (cur_pane, new_rb));
                        bounds_map.insert(drag.tab_id, (cur_pane, new_cb));
                    }
                    did_swap = true;
                    continue;
                }
            }

            if let Some((left_idx, left_id, lb)) = left_candidate {
                if pos.x < lb.origin.x + lb.size.width * 0.5 {
                    let tab = self.tabs.remove(cur_idx);
                    self.tabs.insert(left_idx, tab);
                    if let (Some(cb), Ok(mut bounds_map)) = (cur_b, self.tab_pill_bounds.lock()) {
                        let gap = px((f32::from(cb.origin.x)
                            - f32::from(lb.origin.x + lb.size.width))
                        .max(0.0));
                        let mut new_cb = cb;
                        new_cb.origin.x = lb.origin.x;
                        let mut new_lb = lb;
                        new_lb.origin.x = lb.origin.x + cb.size.width + gap;
                        bounds_map.insert(drag.tab_id, (cur_pane, new_cb));
                        bounds_map.insert(left_id, (cur_pane, new_lb));
                    }
                    did_swap = true;
                    continue;
                }
            }

            break;
        }

        if did_swap {
            if let Some(new_active) = self.tabs.iter().position(|t| t.id == active_id) {
                self.active_tab_idx = new_active;
            }
            changed = true;
        }

        if changed {
            self.session_dirty = true;
            cx.notify();
        }
    }

    /// Completes an active interactive tab drag and flushes the updated order to workspace session.
    pub(crate) fn finish_tab_drag(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if let Some(drag) = self.tab_drag.take() {
            self.tab_drag_over = None;
            if drag.engaged {
                self.flush_workspace_session(Some(window));
                cx.notify();
            }
        }
    }

    /// Reorders `dragged_id` onto `target_id` (respecting pinned/unpinned partition in the target pane).
    pub(crate) fn reorder_tab_onto(
        &mut self,
        dragged_id: u64,
        target_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if dragged_id == target_id {
            return;
        }
        let Some(from_idx) = self.tabs.iter().position(|t| t.id == dragged_id) else {
            return;
        };
        let Some(to_idx_orig) = self.tabs.iter().position(|t| t.id == target_id) else {
            return;
        };
        let target_pane = self.tabs[to_idx_orig].pane_idx;
        let dragged_pinned = self.tabs[from_idx].is_pinned;
        let target_pinned = self.tabs[to_idx_orig].is_pinned;

        let active_id = self.active_tab().id;
        let mut tab = self.tabs.remove(from_idx);
        tab.pane_idx = target_pane;

        // Re-locate target after removal and enforce pinned-left partition.
        let mut insert_idx = self
            .tabs
            .iter()
            .position(|t| t.id == target_id)
            .map(|i| if from_idx < to_idx_orig { i + 1 } else { i })
            .unwrap_or(self.tabs.len());

        let pinned_end = self
            .tabs
            .iter()
            .rposition(|t| t.pane_idx == target_pane && t.is_pinned)
            .map(|i| i + 1)
            .unwrap_or_else(|| {
                self.tabs
                    .iter()
                    .position(|t| t.pane_idx == target_pane)
                    .unwrap_or(0)
            });

        if dragged_pinned != target_pinned {
            insert_idx = pinned_end;
        }

        let insert_idx = insert_idx.min(self.tabs.len());
        self.tabs.insert(insert_idx, tab);
        if let Some(new_active) = self.tabs.iter().position(|t| t.id == active_id) {
            self.active_tab_idx = new_active;
        }
        self.normalize_split_panes_after_change();
        self.tab_drag_over = None;
        self.session_dirty = true;
        self.flush_workspace_session(Some(window));
        cx.notify();
    }

    /// Moves a dragged tab to the end of `target_pane`'s appropriate (pinned/unpinned) block.
    pub(crate) fn move_tab_to_pane_end(
        &mut self,
        dragged_id: u64,
        target_pane: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(from_idx) = self.tabs.iter().position(|t| t.id == dragged_id) else {
            return;
        };
        let active_id = self.active_tab().id;
        let mut tab = self.tabs.remove(from_idx);
        tab.pane_idx = target_pane;
        let insert_idx = if tab.is_pinned {
            self.tabs
                .iter()
                .rposition(|t| t.pane_idx == target_pane && t.is_pinned)
                .map(|i| i + 1)
                .unwrap_or(0)
        } else {
            self.tabs.len()
        };
        self.tabs.insert(insert_idx.min(self.tabs.len()), tab);
        if let Some(new_active) = self.tabs.iter().position(|t| t.id == active_id) {
            self.active_tab_idx = new_active;
        }
        self.normalize_split_panes_after_change();
        self.tab_drag_over = None;
        self.session_dirty = true;
        self.flush_workspace_session(Some(window));
        cx.notify();
    }

    /// Closes a tab interactively (`⌘W` / middle-click), protecting pinned tabs from accidental closure.
    pub(crate) fn request_close_tab_interactive(
        &mut self,
        idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(tab) = self.tabs.get(idx) else {
            return;
        };
        if tab.is_pinned {
            self.status_toast = bundle(self.locale).workbench.notice_tab_pinned.clone();
            cx.notify();
            return;
        }
        self.request_close_tab(idx, window, cx);
    }

    /// Closes all other unpinned tabs in the same pane as `keep_tab_id`.
    pub(crate) fn close_other_tabs(
        &mut self,
        keep_tab_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(pane_idx) = self
            .tabs
            .iter()
            .find(|t| t.id == keep_tab_id)
            .map(|t| t.pane_idx)
        else {
            return;
        };
        let target_ids: Vec<u64> = self
            .tabs
            .iter()
            .filter(|t| t.pane_idx == pane_idx && t.id != keep_tab_id && !t.is_pinned)
            .map(|t| t.id)
            .collect();
        self.close_tab_id_batch(target_ids, window, cx);
    }

    /// Closes all unpinned tabs strictly to the right of `anchor_tab_id` in the same pane.
    pub(crate) fn close_tabs_to_right(
        &mut self,
        anchor_tab_id: u64,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let Some(anchor_pos) = self.tabs.iter().position(|t| t.id == anchor_tab_id) else {
            return;
        };
        let pane_idx = self.tabs[anchor_pos].pane_idx;
        let target_ids: Vec<u64> = self
            .tabs
            .iter()
            .skip(anchor_pos + 1)
            .filter(|t| t.pane_idx == pane_idx && !t.is_pinned)
            .map(|t| t.id)
            .collect();
        self.close_tab_id_batch(target_ids, window, cx);
    }

    /// Closes all clean (saved), unpinned tabs in `pane_idx`.
    pub(crate) fn close_saved_tabs(
        &mut self,
        pane_idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target_ids: Vec<u64> = self
            .tabs
            .iter()
            .filter(|t| t.pane_idx == pane_idx && !t.is_pinned && !t.is_dirty())
            .map(|t| t.id)
            .collect();
        self.close_tab_id_batch(target_ids, window, cx);
    }

    /// Closes all unpinned tabs in `pane_idx`.
    pub(crate) fn close_all_unpinned_tabs(
        &mut self,
        pane_idx: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        let target_ids: Vec<u64> = self
            .tabs
            .iter()
            .filter(|t| t.pane_idx == pane_idx && !t.is_pinned)
            .map(|t| t.id)
            .collect();
        self.close_tab_id_batch(target_ids, window, cx);
    }

    fn close_tab_id_batch(
        &mut self,
        target_ids: Vec<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        // Close clean tabs immediately; prompt for the first dirty tab if any remains.
        let mut first_dirty: Option<u64> = None;
        for id in target_ids {
            if let Some(idx) = self.tabs.iter().position(|t| t.id == id) {
                if self.tabs[idx].is_dirty() {
                    if first_dirty.is_none() {
                        first_dirty = Some(id);
                    }
                } else {
                    self.close_tab_force(idx, window, cx);
                }
            }
        }
        if let Some(dirty_id) = first_dirty {
            if let Some(idx) = self.tabs.iter().position(|t| t.id == dirty_id) {
                self.request_close_tab(idx, window, cx);
            }
        }
    }

    /// Copies the on-disk path of `tab_id` to the system clipboard.
    pub(crate) fn copy_tab_path(&mut self, tab_id: u64, cx: &mut Context<Self>) {
        if let Some(path) = self
            .tabs
            .iter()
            .find(|t| t.id == tab_id)
            .and_then(|t| t.file_path.clone())
        {
            cx.write_to_clipboard(ClipboardItem::new_string(
                path.to_string_lossy().into_owned(),
            ));
            self.status_toast = bundle(self.locale).workbench.notice_path_copied.clone();
            cx.notify();
        }
    }

    /// Handles external file or folder paths dropped from Finder onto the tab bar or score workspace.
    pub(crate) fn handle_external_paths_drop(
        &mut self,
        paths: &[PathBuf],
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        for path in paths {
            if path.is_dir() {
                if self.open_workspace_folder(path.clone(), cx) {
                    self.sidebar_open = true;
                    self.save_prefs();
                    self.flush_workspace_session(Some(window));
                    self.refresh_app_menus(cx);
                }
                continue;
            }
            if !path.is_file() || !is_droppable_score_file(path) {
                continue;
            }
            if let Err(err) =
                self.open_path_in_tab_with_mode(path.clone(), OpenTabMode::Permanent, window, cx)
            {
                let b = bundle(self.locale);
                self.status_toast = b.notice_error(b.actions.open_file.as_str(), &err.to_string());
                cx.notify();
            }
        }
    }

    /// Renders the VS Code / Zed-grade tab strip for `pane_idx`.
    pub(super) fn render_tab_bar_for_pane(
        &self,
        pane_idx: usize,
        is_focused_pane: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme.palette();
        let b = bundle(self.locale);
        let display_titles = compute_disambiguated_tab_titles(&self.tabs, self.locale);
        let pane_tab_indices: Vec<usize> = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, t)| t.pane_idx == pane_idx)
            .map(|(i, _)| i)
            .collect();
        let pane_tab_count = pane_tab_indices.len();

        let active_for_pane = self.pane_active_tab_index(pane_idx);
        let mut tab_items = Vec::with_capacity(pane_tab_count);
        for &idx in &pane_tab_indices {
            let tab = &self.tabs[idx];
            let active = active_for_pane == Some(idx);
            let dirty = tab.is_dirty();
            let pinned = tab.is_pinned;
            let preview = tab.is_preview;
            let tab_id = tab.id;
            let title = display_titles[idx].clone();
            let is_hovered = self.hovered_tab_id == Some(tab_id);
            let drag_over_here = self.tab_drag_over.is_some_and(|(id, _)| id == tab_id);
            let is_dragging_this = self
                .tab_drag
                .is_some_and(|d| d.engaged && d.tab_id == tab_id);
            let pill_bounds_sink = self.tab_pill_bounds.clone();

            let tooltip_primary: SharedString = tab
                .file_path
                .as_ref()
                .map(|p| p.to_string_lossy().into_owned())
                .unwrap_or_else(|| title.clone())
                .into();
            let mut badge_parts = Vec::new();
            if pinned {
                badge_parts.push(b.workbench.badge_pinned.as_str());
            }
            if preview {
                badge_parts.push(b.workbench.badge_preview.as_str());
            }
            if dirty {
                badge_parts.push(b.workbench.badge_unsaved.as_str());
            }
            let tooltip_badges: SharedString = badge_parts.join(" · ").into();
            let tooltip_meta: SharedString = format!(
                "{} · {} · {} · ♩= {}",
                b.measure_indicator(tab.selection.measure_idx + 1, tab.document.measure_count()),
                b.key_display(tab.document.meta.initial_key.display_name()),
                tab.document.meta.initial_time,
                tab.document.meta.initial_tempo_bpm,
            )
            .into();
            let tooltip_theme = self.theme;
            let drag_title: SharedString = title.clone().into();
            let drag_theme = self.theme;
            let studio_for_drag = cx.entity().clone();

            // Right-slot unified indicator (`● ↔ ×` morphing, vector pin for pinned tabs).
            let right_slot = if pinned {
                let show_dirty_dot = dirty && !is_hovered;
                div()
                    .id(("tab-close", tab_id))
                    .flex_none()
                    .w(px(18.0))
                    .h(px(18.0))
                    .rounded(px(4.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(if active {
                        palette.accent
                    } else {
                        palette.text_muted
                    })
                    .hover(|st| st.bg(palette.active_bg).text_color(palette.text_primary))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.toggle_pin_tab(tab_id, window, cx);
                        }),
                    )
                    .child(if show_dirty_dot {
                        render_dirty_dot(7.0, palette.accent).into_any_element()
                    } else {
                        ui_icon(UiIcon::Pin, 12.0).into_any_element()
                    })
            } else {
                let show_close = is_hovered || (active && !dirty);
                let show_dot = dirty && !is_hovered;
                div()
                    .id(("tab-close", tab_id))
                    .flex_none()
                    .w(px(18.0))
                    .h(px(18.0))
                    .rounded(px(4.0))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_color(palette.text_muted)
                    .hover(|st| st.bg(palette.active_bg).text_color(palette.text_primary))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.request_close_tab(idx, window, cx);
                        }),
                    )
                    .when(show_close, |el| el.child(ui_icon(UiIcon::Close, 11.5)))
                    .when(show_dot, |el| {
                        el.child(render_dirty_dot(7.0, palette.accent))
                    })
            };

            tab_items.push(
                div()
                    .id(("tab", tab_id))
                    .relative()
                    .flex_none()
                    .overflow_hidden()
                    .h(px(36.0))
                    .min_w(if pinned { px(72.0) } else { px(112.0) })
                    .max_w(if pinned { px(148.0) } else { px(216.0) })
                    .pl(px(11.0))
                    .pr(px(7.0))
                    .cursor_pointer()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .border_r_1()
                    .when(!active, |el| el.border_b_1())
                    .border_color(palette.border)
                    .bg(if active {
                        palette.chrome_bg
                    } else {
                        palette.tab_bar_bg
                    })
                    .when(is_dragging_this, |el| el.opacity(0.68))
                    .when(!active, |el| el.hover(|st| st.bg(palette.hover_bg)))
                    .child(
                        canvas(
                            move |bounds, _, _| {
                                if let Ok(mut map) = pill_bounds_sink.lock() {
                                    map.insert(tab_id, (pane_idx, bounds));
                                }
                            },
                            |_, _, _, _| (),
                        )
                        .absolute()
                        .inset_0(),
                    )
                    .when(active, |el| {
                        el.child(div().absolute().top_0().left_0().right_0().h(px(2.0)).bg(
                            if is_focused_pane {
                                palette.accent
                            } else {
                                palette.text_muted.opacity(0.45)
                            },
                        ))
                    })
                    .when(drag_over_here, |el| {
                        el.child(
                            div()
                                .absolute()
                                .top_0()
                                .bottom_0()
                                .left_0()
                                .w(px(2.0))
                                .bg(palette.accent),
                        )
                    })
                    .on_hover(cx.listener(move |this, hovered: &bool, _, cx| {
                        if *hovered {
                            if this.hovered_tab_id != Some(tab_id) {
                                this.hovered_tab_id = Some(tab_id);
                                cx.notify();
                            }
                        } else if this.hovered_tab_id == Some(tab_id) {
                            this.hovered_tab_id = None;
                            cx.notify();
                        }
                    }))
                    .tooltip(move |_, cx| {
                        cx.new(|_| TabTooltipView {
                            primary_line: tooltip_primary.clone(),
                            badges: tooltip_badges.clone(),
                            meta_line: tooltip_meta.clone(),
                            theme: tooltip_theme,
                        })
                        .into()
                    })
                    .on_drag(
                        DraggedTab {
                            tab_id,
                            source_pane: pane_idx,
                        },
                        move |_, _, window, cx| {
                            let pos = window.mouse_position();
                            studio_for_drag.update(cx, |this, cx| {
                                this.handle_tab_drag_move(pos, window, cx);
                            });
                            cx.new(|_| DraggedTabPreview {
                                title: drag_title.clone(),
                                theme: drag_theme,
                            })
                        },
                    )
                    .on_drop(cx.listener(move |this, dragged: &DraggedTab, window, cx| {
                        if this.tab_drag.is_some() {
                            this.finish_tab_drag(window, cx);
                        } else {
                            this.reorder_tab_onto(dragged.tab_id, tab_id, window, cx);
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            this.titlebar_drag_armed = false;
                            this.tab_context_menu = None;
                            this.tab_overflow_open = None;
                            if ev.click_count >= 2 {
                                this.keep_preview_tab_open(tab_id, cx);
                            }
                            this.switch_to_tab(idx, window, cx);
                            this.tab_drag = Some(ActiveTabDrag {
                                tab_id,
                                start_pos: ev.position,
                                engaged: false,
                            });
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Middle,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.tab_context_menu = None;
                            this.request_close_tab_interactive(idx, window, cx);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, _, cx| {
                            cx.stop_propagation();
                            this.tab_overflow_open = None;
                            this.tab_context_menu = Some(TabContextMenuState {
                                tab_id,
                                position: ev.position,
                            });
                            cx.notify();
                        }),
                    )
                    .when(!pinned, |el| {
                        el.child(
                            div()
                                .flex_none()
                                .text_color(if active {
                                    palette.accent
                                } else {
                                    palette.text_muted.opacity(0.72)
                                })
                                .child(ui_icon(UiIcon::MusicNote, 13.0)),
                        )
                    })
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .whitespace_nowrap()
                            .text_size(px(12.5))
                            .line_height(px(16.0))
                            .when(preview, |el| el.italic())
                            .font_weight(if active {
                                gpui::FontWeight::MEDIUM
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .text_color(if active || is_hovered {
                                palette.text_primary
                            } else {
                                palette.text_muted
                            })
                            .child(title),
                    )
                    .child(right_slot),
            );
        }

        let scroll_handle = self.pane_tab_strip_scroll(pane_idx).clone();
        let scroll_handle_for_wheel = scroll_handle.clone();
        let bar_bounds_sink = self.tab_bar_bounds.clone();
        let has_macos_traffic_lights = cfg!(target_os = "macos") && !self.window_is_fullscreen;
        let needs_traffic_light_inset =
            has_macos_traffic_lights && !self.sidebar_open && pane_idx == 0;
        let show_left_sidebar_toggle = !self.sidebar_open && pane_idx == 0;
        let is_top_edge_bar =
            pane_idx == 0 || self.split_direction == Some(super::SplitDirection::Horizontal);
        let is_split_open = self.split_direction.is_some();

        div()
            .id(("tab-bar", pane_idx))
            .relative()
            .w_full()
            .h(px(36.0))
            .bg(palette.tab_bar_bg)
            .flex()
            .flex_row()
            .items_center()
            .child(
                canvas(
                    move |bounds, _, _| {
                        if let Ok(mut arr) = bar_bounds_sink.lock() {
                            if pane_idx < arr.len() {
                                arr[pane_idx] = Some(bounds);
                            }
                        }
                    },
                    |_, _, _, _| (),
                )
                .absolute()
                .inset_0(),
            )
            .on_drop(cx.listener(|this, ext: &ExternalPaths, window, cx| {
                this.handle_external_paths_drop(ext.paths(), window, cx);
            }))
            .when(needs_traffic_light_inset, |el| {
                el.child(
                    div()
                        .id("macos-traffic-light-spacer")
                        .flex_none()
                        .w(px(76.0))
                        .h_full()
                        .border_b_1()
                        .border_color(palette.border)
                        .window_control_area(WindowControlArea::Drag)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, ev: &MouseDownEvent, window, cx| {
                                this.tab_context_menu = None;
                                this.tab_overflow_open = None;
                                if ev.click_count >= 2 {
                                    this.titlebar_drag_armed = false;
                                    window.zoom_window();
                                } else {
                                    this.titlebar_drag_armed = true;
                                }
                                cx.notify();
                            }),
                        ),
                )
            })
            .when(show_left_sidebar_toggle, |el| {
                el.child(
                    div()
                        .flex_none()
                        .h_full()
                        .px_1p5()
                        .border_b_1()
                        .border_r_1()
                        .border_color(palette.border)
                        .flex()
                        .items_center()
                        .child(
                            div()
                                .id("btn-sidebar-open")
                                .w(px(26.0))
                                .h(px(26.0))
                                .rounded(px(6.0))
                                .cursor_pointer()
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_color(palette.text_muted)
                                .hover(|st| {
                                    st.bg(palette.hover_bg).text_color(palette.text_primary)
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(|this, _, _, cx| {
                                        cx.stop_propagation();
                                        this.titlebar_drag_armed = false;
                                        this.tab_context_menu = None;
                                        this.tab_overflow_open = None;
                                        this.sidebar_open = true;
                                        this.save_prefs();
                                        this.refresh_app_menus(cx);
                                        cx.notify();
                                    }),
                                )
                                .child(ui_icon(UiIcon::SidebarLeft, 15.0)),
                        ),
                )
            })
            .child(
                div()
                    .id(("tab-strip", pane_idx))
                    .flex_1()
                    .min_w_0()
                    .h_full()
                    .overflow_x_scroll()
                    .track_scroll(&scroll_handle)
                    .on_scroll(cx.listener(move |_, ev: &ScrollEvent, _, _| {
                        let (dx, dy) = match ev.delta {
                            ScrollDelta::Pixels(d) => (f32::from(d.x), f32::from(d.y)),
                            ScrollDelta::Lines(d) => (d.x * 28.0, d.y * 28.0),
                        };
                        // Map vertical mouse wheel over the tab strip to horizontal scrolling.
                        if dx.abs() < 0.1 && dy.abs() > 0.1 {
                            let cur = scroll_handle_for_wheel.offset();
                            let max_x = f32::from(scroll_handle_for_wheel.max_offset().x).max(0.0);
                            let next_x = (f32::from(cur.x) + dy).clamp(-max_x, 0.0);
                            scroll_handle_for_wheel.set_offset(point(px(next_x), cur.y));
                        }
                    }))
                    .flex()
                    .flex_row()
                    .items_center()
                    .children(tab_items)
                    // Flexible trailing area: window drag/zoom on integrated top edge; drop moves tab to end.
                    .child(
                        div()
                            .id(("tab-strip-spacer", pane_idx))
                            .flex_1()
                            .min_w(px(28.0))
                            .h_full()
                            .border_b_1()
                            .border_color(palette.border)
                            .when(is_top_edge_bar, |el| {
                                el.window_control_area(WindowControlArea::Drag)
                            })
                            .on_drop(cx.listener(move |this, dragged: &DraggedTab, window, cx| {
                                if this.tab_drag.is_some() {
                                    this.finish_tab_drag(window, cx);
                                } else {
                                    this.move_tab_to_pane_end(dragged.tab_id, pane_idx, window, cx);
                                }
                            }))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                    this.tab_context_menu = None;
                                    this.tab_overflow_open = None;
                                    if this.focused_pane != pane_idx {
                                        this.focus_pane(pane_idx, window, cx);
                                    }
                                    if ev.click_count >= 2 {
                                        this.titlebar_drag_armed = false;
                                        if cfg!(target_os = "macos") && is_top_edge_bar {
                                            window.zoom_window();
                                        } else {
                                            this.new_blank_tab(window, cx);
                                        }
                                    } else if is_top_edge_bar {
                                        this.titlebar_drag_armed = true;
                                    }
                                }),
                            ),
                    ),
            )
            // Fixed right-edge workbench controls: uniform 26×26 vector icon buttons (`+`, Split, `⌄`).
            .child(
                div()
                    .flex_none()
                    .h_full()
                    .px_2()
                    .bg(palette.tab_bar_bg)
                    .border_b_1()
                    .border_l_1()
                    .border_color(palette.border)
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_0p5()
                    .child(
                        div()
                            .id(("btn-new-tab", pane_idx))
                            .w(px(26.0))
                            .h(px(26.0))
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(palette.text_muted)
                            .hover(|st| st.bg(palette.hover_bg).text_color(palette.text_primary))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.titlebar_drag_armed = false;
                                    this.tab_context_menu = None;
                                    this.tab_overflow_open = None;
                                    if this.focused_pane != pane_idx {
                                        this.focus_pane(pane_idx, window, cx);
                                    }
                                    this.new_blank_tab(window, cx);
                                }),
                            )
                            .child(ui_icon(UiIcon::Plus, 14.0)),
                    )
                    .child(
                        div()
                            .id(("btn-split-pane", pane_idx))
                            .w(px(26.0))
                            .h(px(26.0))
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .bg(if is_split_open {
                                palette.accent_soft
                            } else {
                                gpui::transparent_black()
                            })
                            .text_color(if is_split_open {
                                palette.accent
                            } else {
                                palette.text_muted
                            })
                            .hover(|st| st.bg(palette.hover_bg).text_color(palette.text_primary))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.titlebar_drag_armed = false;
                                    this.tab_context_menu = None;
                                    this.tab_overflow_open = None;
                                    if this.focused_pane != pane_idx {
                                        this.focus_pane(pane_idx, window, cx);
                                    }
                                    if this.split_direction.is_some() {
                                        this.close_split_pane(window, cx);
                                    } else {
                                        this.split_editor(
                                            super::SplitDirection::Horizontal,
                                            None,
                                            window,
                                            cx,
                                        );
                                    }
                                }),
                            )
                            .on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.titlebar_drag_armed = false;
                                    this.tab_context_menu = None;
                                    this.tab_overflow_open = None;
                                    if this.focused_pane != pane_idx {
                                        this.focus_pane(pane_idx, window, cx);
                                    }
                                    this.split_editor(
                                        super::SplitDirection::Vertical,
                                        None,
                                        window,
                                        cx,
                                    );
                                }),
                            )
                            .child(ui_icon(UiIcon::SplitHorizontal, 14.0)),
                    )
                    .child(
                        div()
                            .id(("btn-tab-overflow", pane_idx))
                            .min_w(px(26.0))
                            .px_1()
                            .h(px(26.0))
                            .rounded(px(6.0))
                            .cursor_pointer()
                            .flex()
                            .flex_row()
                            .items_center()
                            .justify_center()
                            .gap_1()
                            .bg(if self.tab_overflow_open == Some(pane_idx) {
                                palette.accent_soft
                            } else {
                                gpui::transparent_black()
                            })
                            .text_color(if self.tab_overflow_open == Some(pane_idx) {
                                palette.accent
                            } else {
                                palette.text_muted
                            })
                            .hover(|st| st.bg(palette.hover_bg).text_color(palette.text_primary))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.titlebar_drag_armed = false;
                                    this.tab_context_menu = None;
                                    this.tab_overflow_open =
                                        if this.tab_overflow_open == Some(pane_idx) {
                                            None
                                        } else {
                                            Some(pane_idx)
                                        };
                                    cx.notify();
                                }),
                            )
                            .when(pane_tab_count > 6, |el| {
                                el.child(
                                    div()
                                        .text_size(px(11.5))
                                        .line_height(px(12.0))
                                        .font_weight(gpui::FontWeight::MEDIUM)
                                        .child(format!("{pane_tab_count}")),
                                )
                            })
                            .child(ui_icon(UiIcon::ChevronDown, 13.5)),
                    ),
            )
    }

    /// Renders the localized floating right-click Tab Context Menu overlay.
    pub(super) fn render_tab_context_menu(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(menu) = self.tab_context_menu else {
            return div().into_any_element();
        };
        let Some(tab_idx) = self.tabs.iter().position(|t| t.id == menu.tab_id) else {
            return div().into_any_element();
        };
        let tab = &self.tabs[tab_idx];
        let tab_id = tab.id;
        let pane_idx = tab.pane_idx;
        let is_pinned = tab.is_pinned;
        let is_preview = tab.is_preview;
        let has_path = tab.file_path.is_some();
        let file_path_opt = tab.file_path.clone();

        let palette = self.theme.palette();
        let b = bundle(self.locale);
        let wb = &b.workbench;

        let vp = window.viewport_size();
        let menu_w = 228.0_f32;
        let menu_h = 280.0_f32;
        let left_px =
            f32::from(menu.position.x).clamp(8.0, (f32::from(vp.width) - menu_w - 8.0).max(8.0));
        let top_px =
            f32::from(menu.position.y).clamp(8.0, (f32::from(vp.height) - menu_h - 8.0).max(8.0));

        let sep = || div().w_full().h(px(1.0)).my_1().bg(palette.border);

        type TabCtxHandler =
            Box<dyn Fn(&mut TacetStudio, &MouseDownEvent, &mut Window, &mut Context<TacetStudio>)>;

        let make_item = |id: &'static str,
                         label: String,
                         shortcut: &'static str,
                         enabled: bool,
                         handler: TabCtxHandler,
                         cx: &mut Context<Self>|
         -> gpui::AnyElement {
            div()
                .id(id)
                .w_full()
                .px_2p5()
                .py_1()
                .rounded_sm()
                .flex()
                .flex_row()
                .items_center()
                .justify_between()
                .gap_3()
                .text_xs()
                .text_color(if enabled {
                    palette.text_primary
                } else {
                    palette.text_muted.opacity(0.45)
                })
                .when(enabled, |el| {
                    el.cursor_pointer()
                        .hover(|st| st.bg(palette.accent_soft).text_color(palette.accent))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, ev, window, cx| {
                                cx.stop_propagation();
                                this.tab_context_menu = None;
                                handler(this, ev, window, cx);
                            }),
                        )
                })
                .child(label)
                .when(!shortcut.is_empty(), |el| {
                    el.child(render_kbd_badge(shortcut, &palette))
                })
                .into_any_element()
        };

        let mut items: Vec<gpui::AnyElement> = Vec::new();
        items.push(make_item(
            "tctx-close",
            wb.close_tab.clone(),
            "⌘W",
            true,
            Box::new(move |this, _, window, cx| {
                if let Some(i) = this.tabs.iter().position(|t| t.id == tab_id) {
                    this.request_close_tab(i, window, cx);
                }
            }),
            cx,
        ));
        items.push(make_item(
            "tctx-close-others",
            wb.close_others.clone(),
            "",
            self.tabs.iter().filter(|t| t.pane_idx == pane_idx).count() > 1,
            Box::new(move |this, _, window, cx| {
                this.close_other_tabs(tab_id, window, cx);
            }),
            cx,
        ));
        items.push(make_item(
            "tctx-close-right",
            wb.close_right.clone(),
            "",
            self.tabs
                .iter()
                .skip(tab_idx + 1)
                .any(|t| t.pane_idx == pane_idx && !t.is_pinned),
            Box::new(move |this, _, window, cx| {
                this.close_tabs_to_right(tab_id, window, cx);
            }),
            cx,
        ));
        items.push(make_item(
            "tctx-close-saved",
            wb.close_saved.clone(),
            "",
            self.tabs
                .iter()
                .any(|t| t.pane_idx == pane_idx && !t.is_pinned && !t.is_dirty()),
            Box::new(move |this, _, window, cx| {
                this.close_saved_tabs(pane_idx, window, cx);
            }),
            cx,
        ));
        items.push(make_item(
            "tctx-close-all",
            wb.close_all.clone(),
            "",
            self.tabs
                .iter()
                .any(|t| t.pane_idx == pane_idx && !t.is_pinned),
            Box::new(move |this, _, window, cx| {
                this.close_all_unpinned_tabs(pane_idx, window, cx);
            }),
            cx,
        ));
        items.push(sep().into_any_element());
        items.push(make_item(
            "tctx-pin",
            if is_pinned {
                wb.unpin_tab.clone()
            } else {
                wb.pin_tab.clone()
            },
            "",
            true,
            Box::new(move |this, _, window, cx| {
                this.toggle_pin_tab(tab_id, window, cx);
            }),
            cx,
        ));
        if is_preview {
            items.push(make_item(
                "tctx-keep-open",
                wb.keep_preview_open.clone(),
                "",
                true,
                Box::new(move |this, _, _, cx| {
                    this.keep_preview_tab_open(tab_id, cx);
                }),
                cx,
            ));
        }
        items.push(make_item(
            "tctx-reopen-closed",
            wb.reopen_closed_tab.clone(),
            "⇧⌘T",
            !self.closed_tabs.is_empty(),
            Box::new(|this, _, window, cx| {
                this.reopen_closed_tab(window, cx);
            }),
            cx,
        ));
        items.push(sep().into_any_element());
        items.push(make_item(
            "tctx-split-right",
            wb.split_right.clone(),
            "⌘\\",
            true,
            Box::new(move |this, _, window, cx| {
                this.split_editor(super::SplitDirection::Horizontal, Some(tab_id), window, cx);
            }),
            cx,
        ));
        items.push(make_item(
            "tctx-split-down",
            wb.split_down.clone(),
            "⇧⌘\\",
            true,
            Box::new(move |this, _, window, cx| {
                this.split_editor(super::SplitDirection::Vertical, Some(tab_id), window, cx);
            }),
            cx,
        ));
        if self.split_direction.is_some() {
            items.push(make_item(
                "tctx-close-split",
                wb.close_split_pane.clone(),
                "⌥⌘\\",
                true,
                Box::new(|this, _, window, cx| {
                    this.close_split_pane(window, cx);
                }),
                cx,
            ));
        }
        items.push(sep().into_any_element());
        items.push(make_item(
            "tctx-copy-path",
            wb.copy_path.clone(),
            "⌥⌘C",
            has_path,
            Box::new(move |this, _, _, cx| {
                this.copy_tab_path(tab_id, cx);
            }),
            cx,
        ));
        items.push(make_item(
            "tctx-reveal",
            b.actions.reveal_in_finder.clone(),
            "⌥⌘R",
            has_path,
            Box::new(move |_, _, _, cx| {
                if let Some(ref p) = file_path_opt {
                    cx.reveal_path(p);
                }
            }),
            cx,
        ));

        div()
            .id("tab-context-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.tab_context_menu = None;
                    cx.notify();
                }),
            )
            .on_mouse_down(
                MouseButton::Right,
                cx.listener(|this, _, _, cx| {
                    this.tab_context_menu = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("tab-context-card")
                    .absolute()
                    .left(px(left_px))
                    .top(px(top_px))
                    .w(px(menu_w))
                    .p_1p5()
                    .rounded_lg()
                    .bg(palette.popover_bg)
                    .border_1()
                    .border_color(palette.border)
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _, _, cx| cx.stop_propagation()),
                    )
                    .children(items),
            )
            .into_any_element()
    }

    /// Renders the right-aligned All-Open-Tabs overflow dropdown popover (`▾`).
    pub(super) fn render_tab_overflow_popover(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let Some(pane_idx) = self.tab_overflow_open else {
            return div().into_any_element();
        };
        let palette = self.theme.palette();
        let b = bundle(self.locale);
        let titles = compute_disambiguated_tab_titles(&self.tabs, self.locale);

        let rows: Vec<_> = self
            .tabs
            .iter()
            .enumerate()
            .filter(|(_, t)| t.pane_idx == pane_idx)
            .map(|(idx, tab)| {
                let is_cur = idx == self.active_tab_idx;
                let dirty = tab.is_dirty();
                let pinned = tab.is_pinned;
                let preview = tab.is_preview;
                let label = titles[idx].clone();
                div()
                    .id(("tab-ovf-row", tab.id))
                    .w_full()
                    .px_2p5()
                    .py_1()
                    .rounded_sm()
                    .cursor_pointer()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_2()
                    .bg(if is_cur {
                        palette.accent_soft
                    } else {
                        gpui::transparent_black()
                    })
                    .hover(|st| st.bg(palette.hover_bg))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            this.tab_overflow_open = None;
                            this.switch_to_tab(idx, window, cx);
                        }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_xs()
                            .when(preview, |el| el.italic())
                            .font_weight(if is_cur {
                                gpui::FontWeight::SEMIBOLD
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .text_color(if is_cur {
                                palette.accent
                            } else {
                                palette.text_primary
                            })
                            .child(label),
                    )
                    .child(
                        div()
                            .flex()
                            .flex_row()
                            .items_center()
                            .gap_1p5()
                            .when(pinned, |el| {
                                el.child(
                                    div()
                                        .text_color(palette.text_muted)
                                        .child(ui_icon(UiIcon::Pin, 12.0)),
                                )
                            })
                            .when(dirty, |el| el.child(render_dirty_dot(6.5, palette.accent))),
                    )
            })
            .collect();

        div()
            .id("tab-overflow-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.tab_overflow_open = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("tab-overflow-card")
                    .absolute()
                    .top(px(38.0))
                    .right(px(8.0))
                    .w(px(276.0))
                    .max_h(px(380.0))
                    .p_1p5()
                    .rounded_lg()
                    .bg(palette.popover_bg)
                    .border_1()
                    .border_color(palette.border)
                    .shadow_lg()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _, _, cx| cx.stop_propagation()),
                    )
                    .child(
                        div()
                            .px_2()
                            .py_0p5()
                            .text_xs()
                            .font_weight(gpui::FontWeight::SEMIBOLD)
                            .text_color(palette.text_muted)
                            .child(b.workbench.all_open_tabs.as_str()),
                    )
                    .child(
                        div()
                            .id("tab-overflow-list")
                            .flex_1()
                            .min_h_0()
                            .overflow_y_scroll()
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .children(rows),
                    )
                    .child(div().w_full().h(px(1.0)).bg(palette.border))
                    .child(
                        div()
                            .id("tab-overflow-close-saved")
                            .w_full()
                            .px_2p5()
                            .py_1()
                            .rounded_sm()
                            .cursor_pointer()
                            .text_xs()
                            .text_color(palette.text_muted)
                            .hover(|st| st.bg(palette.hover_bg).text_color(palette.text_primary))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.tab_overflow_open = None;
                                    this.close_saved_tabs(pane_idx, window, cx);
                                }),
                            )
                            .child(b.workbench.close_saved.as_str()),
                    ),
            )
            .into_any_element()
    }
}
