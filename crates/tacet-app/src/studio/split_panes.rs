//! Split Editor Panes (`⌘\` Horizontal Left/Right, `⇧⌘\` Vertical Top/Bottom) with zero-latency
//! shared-document synchronization (`buffer_group_id`), independent per-pane view state and scroll
//! handles, draggable splitter divider, and automatic single-pane collapse.

use std::collections::HashMap;
use std::sync::{Arc, Mutex};

use gpui::{
    canvas, div, point, prelude::*, px, AnyElement, Bounds, Context, ExternalPaths, MouseButton,
    MouseDownEvent, MouseMoveEvent, MouseUpEvent, Pixels, ScrollHandle, Window,
};
use serde::{Deserialize, Serialize};
use tacet_audio::PlaybackSnapshot;
use tacet_i18n::bundle;
use tacet_ui::{ChromeMetrics, SplitDivider, StyledRadiusExt, StyledTypographyExt};

use crate::score_canvas::ScoreSystemElement;
use crate::studio::actions::{AuthoringMode, HeaderEditField};
use crate::studio::canvas_input;
use crate::studio::TacetStudio;
use crate::tab::EditorTab;
use crate::theme::{StudioThemeAppExt, UiTheme};

/// Orientation of the two-pane split workspace.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
pub enum SplitDirection {
    /// Side-by-side panes (Left = Pane 0, Right = Pane 1).
    Horizontal,
    /// Stacked panes (Top = Pane 0, Bottom = Pane 1).
    Vertical,
}

impl SplitDirection {
    pub fn pref_key(self) -> &'static str {
        match self {
            Self::Horizontal => "horizontal",
            Self::Vertical => "vertical",
        }
    }

    pub fn from_pref_key(key: &str) -> Option<Self> {
        match key {
            "horizontal" => Some(Self::Horizontal),
            "vertical" => Some(Self::Vertical),
            _ => None,
        }
    }
}

impl TacetStudio {
    /// Returns the scroll handle belonging to `pane_idx` (`0` = primary, `1` = secondary).
    pub(crate) fn pane_scroll_handle(&self, pane_idx: usize) -> &ScrollHandle {
        if pane_idx == 1 {
            &self.secondary_scroll_handle
        } else {
            &self.score_scroll_handle
        }
    }

    /// Returns the scroll handle of the currently focused pane.
    pub(crate) fn active_scroll_handle(&self) -> &ScrollHandle {
        let pane = if self.split_direction.is_some() {
            self.focused_pane
        } else {
            0
        };
        self.pane_scroll_handle(pane)
    }

    /// Returns the tab strip horizontal scroll handle for `pane_idx`.
    pub(crate) fn pane_tab_strip_scroll(&self, pane_idx: usize) -> &ScrollHandle {
        if pane_idx == 1 {
            &self.secondary_tab_strip_scroll
        } else {
            &self.tab_strip_scroll_handle
        }
    }

    /// Returns the engraved system screen-bounds map for `pane_idx`.
    pub(crate) fn pane_system_origins(
        &self,
        pane_idx: usize,
    ) -> &Arc<Mutex<HashMap<usize, Bounds<Pixels>>>> {
        if pane_idx == 1 {
            &self.secondary_system_origins
        } else {
            &self.system_origins
        }
    }

    /// Returns the system screen-bounds map for the currently focused pane.
    pub(crate) fn active_system_origins(&self) -> &Arc<Mutex<HashMap<usize, Bounds<Pixels>>>> {
        let pane = if self.split_direction.is_some() {
            self.focused_pane
        } else {
            0
        };
        self.pane_system_origins(pane)
    }

    /// Returns `true` when at least one open tab belongs to `pane_idx`.
    pub(crate) fn pane_has_tabs(&self, pane_idx: usize) -> bool {
        self.tabs.iter().any(|t| t.pane_idx == pane_idx)
    }

    /// Resolves the active tab index in `self.tabs` for `pane_idx`.
    pub(crate) fn pane_active_tab_index(&self, pane_idx: usize) -> Option<usize> {
        if self.focused_pane == pane_idx
            && self
                .tabs
                .get(self.active_tab_idx)
                .is_some_and(|t| t.pane_idx == pane_idx)
        {
            return Some(self.active_tab_idx);
        }
        if let Some(id) = self.pane_active_tab_id.get(pane_idx).copied().flatten() {
            if let Some(idx) = self
                .tabs
                .iter()
                .position(|t| t.id == id && t.pane_idx == pane_idx)
            {
                return Some(idx);
            }
        }
        self.tabs.iter().position(|t| t.pane_idx == pane_idx)
    }

    /// Counts sibling tabs sharing the exact same underlying `buffer_group_id` as `self.tabs[idx]`.
    pub(crate) fn shared_buffer_sibling_count(&self, idx: usize) -> usize {
        let Some(group_id) = self.tabs.get(idx).map(|t| t.buffer_group_id) else {
            return 0;
        };
        self.tabs
            .iter()
            .enumerate()
            .filter(|&(i, t)| i != idx && t.buffer_group_id == group_id)
            .count()
    }

    /// Propagates logical document edits, Undo/Redo history, dirty fingerprints, and saved file
    /// path from `source_idx` to every linked split-pane sibling sharing `buffer_group_id`.
    pub(crate) fn propagate_shared_buffer(&mut self, source_idx: usize) {
        let Some(src) = self.tabs.get(source_idx) else {
            return;
        };
        let group_id = src.buffer_group_id;
        let has_sibling = self
            .tabs
            .iter()
            .enumerate()
            .any(|(i, t)| i != source_idx && t.buffer_group_id == group_id);
        if !has_sibling {
            return;
        }
        let doc = src.document.clone();
        let history = src.history.clone();
        let doc_revision = src.doc_revision;
        let saved_fp = src.saved_fingerprint;
        let current_fp = src.current_fingerprint;
        let file_path = src.file_path.clone();
        let untitled_num = src.untitled_num;
        let active_preset = src.active_preset;
        let disk_stamp = src.disk_stamp;
        let disk_conflict = src.disk_conflict;

        for (i, tab) in self.tabs.iter_mut().enumerate() {
            if i == source_idx || tab.buffer_group_id != group_id {
                continue;
            }
            tab.document = doc.clone();
            tab.history = history.clone();
            tab.doc_revision = doc_revision;
            tab.saved_fingerprint = saved_fp;
            tab.current_fingerprint = current_fp;
            tab.file_path = file_path.clone();
            tab.untitled_num = untitled_num;
            tab.active_preset = active_preset;
            tab.disk_stamp = disk_stamp;
            tab.disk_conflict = disk_conflict;
            tab.is_preview = false;
            tab.engraved_cache = None;
            tab.paginated_cache = None;
            tab.incremental_cache.invalidate();
            tab.dirty_measures.clear();
            Self::clamp_tab_selection(tab);
        }
    }

    /// Switches keyboard focus to `target_pane` (`0` or `1`), mirroring its active tab's `TabViewConfig`.
    pub(crate) fn focus_pane(
        &mut self,
        target_pane: usize,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        if target_pane > 1 || (target_pane == 1 && self.split_direction.is_none()) {
            return;
        }
        if self.focused_pane == target_pane {
            return;
        }
        let Some(target_idx) = self.pane_active_tab_index(target_pane) else {
            return;
        };
        self.save_active_tab_scroll();
        self.save_active_tab_view_state();
        if let Some(cur) = self.tabs.get(self.active_tab_idx) {
            self.pane_active_tab_id[self.focused_pane] = Some(cur.id);
        }
        self.header_edit = None;
        self.active_drag = None;
        self.hover_ghost = None;
        self.focused_pane = target_pane;
        self.active_tab_idx = target_idx;
        let new_id = self.tabs[target_idx].id;
        self.pane_active_tab_id[target_pane] = Some(new_id);
        self.load_active_tab_view_state();
        self.record_mru_tab(new_id);
        let should_focus = !self.source_view_mode
            && self.ribbon_open
            && self.authoring_mode != AuthoringMode::VimStep;
        self.refresh_inline_ribbon(window, cx, should_focus);
        self.sync_window_title(window);
        self.refresh_app_menus(cx);
        self.session_dirty = true;
        cx.notify();
    }

    /// Opens or updates a split editor pane showing a live linked view of `source_tab_id`
    /// (defaulting to the currently active tab) sharing `buffer_group_id`.
    pub(crate) fn split_editor(
        &mut self,
        direction: SplitDirection,
        source_tab_id: Option<u64>,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.save_active_tab_scroll();
        self.save_active_tab_view_state();
        let src_idx = source_tab_id
            .and_then(|id| self.tabs.iter().position(|t| t.id == id))
            .unwrap_or(self.active_tab_idx);
        if src_idx >= self.tabs.len() {
            return;
        }
        let src_pane = self.tabs[src_idx].pane_idx;
        let target_pane = if self.split_direction.is_none() {
            1
        } else {
            1 - src_pane
        };
        self.pane_active_tab_id[src_pane] = Some(self.tabs[src_idx].id);
        self.split_direction = Some(direction);
        if !self.split_ratio.is_finite() {
            self.split_ratio = 0.5;
        }
        self.split_ratio = self.split_ratio.clamp(0.2, 0.8);

        let src = &self.tabs[src_idx];
        let new_id = self.next_tab_id;
        self.next_tab_id += 1;
        let mut linked = EditorTab::from_document(
            new_id,
            src.document.clone(),
            src.file_path.clone(),
            src.active_preset,
        );
        linked.doc_revision = src.doc_revision;
        linked.saved_fingerprint = src.saved_fingerprint;
        linked.current_fingerprint = src.current_fingerprint;
        linked.history = src.history.clone();
        linked.untitled_num = src.untitled_num;
        linked.is_pinned = false;
        linked.is_preview = false;
        linked.pane_idx = target_pane;
        linked.buffer_group_id = src.buffer_group_id;
        linked.view = src.view.clone();
        linked.selection = src.selection;
        linked.range_anchor = None;
        linked.focused_part_idx = src.focused_part_idx;
        linked.scroll_offset_y = src.scroll_offset_y;
        let restored_y = linked.scroll_offset_y;

        self.tabs.push(linked);
        let new_idx = self.tabs.len() - 1;
        self.focused_pane = target_pane;
        self.active_tab_idx = new_idx;
        self.pane_active_tab_id[target_pane] = Some(new_id);
        self.load_active_tab_view_state();
        self.record_mru_tab(new_id);
        self.pane_scroll_handle(target_pane)
            .set_offset(point(px(0.0), px(restored_y)));
        self.scroll_tab_into_view(new_idx);
        self.session_dirty = true;
        let should_focus = !self.source_view_mode
            && self.ribbon_open
            && self.authoring_mode != AuthoringMode::VimStep;
        self.refresh_inline_ribbon(window, cx, should_focus);
        self.sync_window_title(window);
        self.refresh_app_menus(cx);
        self.flush_workspace_session(Some(window));
        cx.notify();
    }

    /// Collapses split view cleanly back to single-pane mode, deduplicating linked views while
    /// preserving any unique tabs from Pane 1 inside Pane 0 so zero unsaved work is lost.
    pub(crate) fn close_split_pane(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.split_direction.is_none() {
            return;
        }
        self.save_active_tab_scroll();
        self.save_active_tab_view_state();
        let pane0_groups: std::collections::HashSet<u64> = self
            .tabs
            .iter()
            .filter(|t| t.pane_idx == 0)
            .map(|t| t.buffer_group_id)
            .collect();

        let mut retained = Vec::with_capacity(self.tabs.len());
        let mut removed_ids = Vec::new();
        for mut tab in self.tabs.drain(..) {
            if tab.pane_idx == 1 {
                if pane0_groups.contains(&tab.buffer_group_id) {
                    removed_ids.push(tab.id);
                    continue;
                }
                tab.pane_idx = 0;
            }
            retained.push(tab);
        }
        for rid in removed_ids {
            self.autosave.remove_snapshot(rid);
        }
        self.tabs = retained;
        self.split_direction = None;
        self.focused_pane = 0;
        self.pane_active_tab_id[1] = None;
        self.active_tab_idx = self.pane_active_tab_index(0).unwrap_or(0);
        if let Some(t) = self.tabs.get(self.active_tab_idx) {
            self.pane_active_tab_id[0] = Some(t.id);
        }
        self.load_active_tab_view_state();
        self.prune_mru_tabs();
        let restored_y = self.active_tab().scroll_offset_y;
        self.score_scroll_handle
            .set_offset(point(px(0.0), px(restored_y)));
        self.clear_system_origins();
        let should_focus = !self.source_view_mode
            && self.ribbon_open
            && self.authoring_mode != AuthoringMode::VimStep;
        self.refresh_inline_ribbon(window, cx, should_focus);
        self.sync_window_title(window);
        self.refresh_app_menus(cx);
        self.flush_workspace_session(Some(window));
        cx.notify();
    }

    /// Collapses split layout automatically if either Pane 0 or Pane 1 has no tabs left.
    pub(crate) fn normalize_split_panes_after_change(&mut self) {
        if self.split_direction.is_none() {
            for t in &mut self.tabs {
                t.pane_idx = 0;
            }
            self.focused_pane = 0;
            if let Some(t) = self.tabs.get(self.active_tab_idx) {
                self.pane_active_tab_id[0] = Some(t.id);
            }
            return;
        }
        let has0 = self.pane_has_tabs(0);
        let has1 = self.pane_has_tabs(1);
        if !has1 {
            self.split_direction = None;
            self.focused_pane = 0;
            self.pane_active_tab_id[1] = None;
            self.active_tab_idx = self.pane_active_tab_index(0).unwrap_or(0);
        } else if !has0 {
            let sec_offset = self.secondary_scroll_handle.offset();
            for t in &mut self.tabs {
                t.pane_idx = 0;
            }
            self.score_scroll_handle.set_offset(sec_offset);
            self.pane_active_tab_id[0] = self.pane_active_tab_id[1];
            self.pane_active_tab_id[1] = None;
            self.split_direction = None;
            self.focused_pane = 0;
            self.active_tab_idx = self.pane_active_tab_index(0).unwrap_or(0);
        } else if let Some(cur) = self.tabs.get(self.active_tab_idx) {
            self.focused_pane = cur.pane_idx;
            self.pane_active_tab_id[cur.pane_idx] = Some(cur.id);
        }
    }

    /// Renders one complete editor pane (Tab Bar + Breadcrumbs + Scrollable Score Paper / Source / A4).
    pub(super) fn render_editor_pane(
        &mut self,
        pane_idx: usize,
        pane_width_px: f32,
        playback: &PlaybackSnapshot,
        cx: &mut Context<Self>,
    ) -> AnyElement {
        let Some(tab_idx) = self.pane_active_tab_index(pane_idx) else {
            return div().flex_1().into_any_element();
        };
        let is_focused = self.split_direction.is_none() || self.focused_pane == pane_idx;
        let colors = UiTheme::get(cx).colors;
        let tab_view = self.tabs[tab_idx].view.clone();
        let tab_group_id = self.tabs[tab_idx].buffer_group_id;
        let playing_this_buffer =
            playback.is_playing && self.active_tab().buffer_group_id == tab_group_id;
        let origins_sink = self.pane_system_origins(pane_idx).clone();
        let scroll_handle = self.pane_scroll_handle(pane_idx).clone();

        let (engraved_opt, pages_opt, playback_cursor) = if tab_view.source_view_mode {
            if is_focused {
                self.update_playback_auto_scroll(false, None);
            }
            (None, None, None)
        } else if tab_view.page_view_mode {
            let pages = self.ensure_paginated_for_tab(tab_idx);
            let cursor = if playing_this_buffer {
                pages
                    .iter()
                    .flat_map(|p| p.systems.iter().map(|(_, s)| s))
                    .find_map(|sys| {
                        sys.cursor_for_global_quarter_beat(playback.current_quarter_beat)
                            .map(|rect| (sys.system_idx, rect))
                    })
            } else {
                None
            };
            if is_focused {
                self.update_playback_auto_scroll(playback.is_playing, cursor.map(|(idx, _)| idx));
            }
            (None, Some(pages), cursor)
        } else {
            let engraved = self.ensure_engraved_for_tab(tab_idx, pane_width_px);
            if is_focused && self.pending_scroll_to_selection {
                self.scroll_active_system_into_view(&engraved);
            }
            let cursor = if playing_this_buffer {
                engraved.cursor_for_global_quarter_beat(playback.current_quarter_beat)
            } else {
                None
            };
            if is_focused {
                self.update_playback_auto_scroll(playback.is_playing, cursor.map(|(idx, _)| idx));
            }
            (Some(engraved), None, cursor)
        };

        let active_event_id = if is_focused {
            self.active_selected_event_id()
        } else {
            None
        };

        let center_content = if tab_view.source_view_mode {
            self.render_projected_source_view_for_tab(pane_idx, tab_idx, is_focused, cx)
                .into_any_element()
        } else if let Some(pages) = pages_opt {
            self.render_paginated_view_for_tab(pane_idx, tab_idx, &pages, playback_cursor, cx)
                .into_any_element()
        } else {
            let engraved = engraved_opt.expect("engraved score present in continuous view");
            let tab = &self.tabs[tab_idx];
            let selected_part = tab.selection.part_idx;
            let selected_measure = tab.selection.measure_idx;
            let doc_title = tab.document.meta.title.clone();
            let doc_composer = tab.document.meta.composer.clone();
            let doc_key = tab.document.meta.initial_key;
            let doc_time = tab.document.meta.initial_time;
            let doc_bpm = tab.document.meta.initial_tempo_bpm;
            let selected_range = tab.selected_measure_range();
            let tab_px_per_sp = tab_view.px_per_sp;

            let mut system_blocks = Vec::with_capacity(engraved.systems.len());
            for sys in &engraved.systems {
                let sys_idx = sys.system_idx;
                let sys_arc = Arc::clone(sys);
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
                let sys_ghost = if is_focused {
                    self.hover_ghost
                        .filter(|g| g.system_idx == sys_idx && self.active_drag.is_none())
                } else {
                    None
                };
                let drag_badge = if is_focused {
                    self.active_drag.as_ref().and_then(|d| {
                        if d.engaged && sys.measure_range.contains(&d.measure_idx) {
                            Some((
                                d.event_id,
                                canvas_input::format_pitch_badge(d.current_pitch),
                            ))
                        } else {
                            None
                        }
                    })
                } else {
                    None
                };

                let active_tab_cursor = if is_focused && contains_selected {
                    active_event_id.and_then(|aid| {
                        sys.hit_regions
                            .iter()
                            .find_map(|(rect, target)| match *target {
                                tacet_engraving::HitTarget::Note {
                                    event_id,
                                    part_idx,
                                    clef: tacet_ir::Clef::Tab,
                                    staff_top_y_sp,
                                    ..
                                } if event_id == aid => {
                                    let n_str = tab
                                        .document
                                        .parts
                                        .get(part_idx)
                                        .map(|p| p.effective_string_count())
                                        .unwrap_or(6);
                                    let s = self.active_tab_string.clamp(1, n_str as u8);
                                    let cx = rect.x + rect.w * 0.5;
                                    let sy = staff_top_y_sp + (s - 1) as f32 * 1.35;
                                    Some(tacet_engraving::RectSp::new(
                                        cx - 0.62,
                                        sy - 0.54,
                                        1.24,
                                        1.08,
                                    ))
                                }
                                _ => None,
                            })
                    })
                } else {
                    None
                };

                let sys_elem = ScoreSystemElement {
                    system: sys_arc,
                    font_theme: self.theme.music_font_theme(),
                    colors,
                    px_per_sp: tab_px_per_sp,
                    active_measure_frame,
                    selected_measure_frames,
                    active_note_id: if contains_selected {
                        active_event_id
                    } else {
                        None
                    },
                    active_tab_cursor,
                    playback_cursor_sp: sys_cursor,
                    ghost_note: sys_ghost,
                    drag_pitch_badge: drag_badge,
                    system_bounds_sink: origins_sink.clone(),
                };

                let sys_w = px(sys.width_sp * tab_px_per_sp);
                let sys_h = px(sys.height_sp * tab_px_per_sp);
                let origins_for_left = origins_sink.clone();
                let origins_for_right = origins_sink.clone();
                let origins_for_move = origins_sink.clone();

                let interactive_sys = div()
                    .id(("score-sys", pane_idx * 10_000 + sys_idx))
                    .flex_none()
                    .relative()
                    .w(sys_w)
                    .h(sys_h)
                    .cursor_pointer()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            if this.focused_pane != pane_idx {
                                this.focus_pane(pane_idx, window, cx);
                            }
                            let origin = origins_for_left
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
                            if this.focused_pane != pane_idx {
                                this.focus_pane(pane_idx, window, cx);
                            }
                            let origin = origins_for_right
                                .lock()
                                .ok()
                                .and_then(|m| m.get(&sys_idx).map(|b| b.origin))
                                .unwrap_or_else(|| point(px(0.0), px(0.0)));
                            let local = point(ev.position.x - origin.x, ev.position.y - origin.y);
                            this.handle_system_right_click(
                                sys_idx,
                                local,
                                ev.modifiers.shift,
                                window,
                                cx,
                            );
                        }),
                    )
                    .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, window, cx| {
                        if this.focused_pane != pane_idx {
                            return;
                        }
                        let origin = origins_for_move
                            .lock()
                            .ok()
                            .and_then(|m| m.get(&sys_idx).map(|b| b.origin))
                            .unwrap_or_else(|| point(px(0.0), px(0.0)));
                        let local = point(ev.position.x - origin.x, ev.position.y - origin.y);
                        if this.active_drag.is_some() {
                            let chromatic = ev.modifiers.alt || ev.modifiers.shift;
                            this.handle_system_mouse_move(local, chromatic, window, cx);
                        } else {
                            this.handle_system_hover(sys_idx, local, window, cx);
                        }
                    }))
                    .on_mouse_up(
                        MouseButton::Left,
                        cx.listener(|this, _: &MouseUpEvent, _, cx| {
                            if this.active_drag.take().is_some() {
                                cx.notify();
                            }
                        }),
                    )
                    .child(sys_elem);

                let mut block = div()
                    .w_full()
                    .flex()
                    .flex_col()
                    .items_center()
                    .child(interactive_sys);

                if is_focused
                    && contains_selected
                    && self.ribbon_open
                    && self.authoring_mode != AuthoringMode::VimStep
                {
                    block = block.child(self.render_inline_ribbon(
                        active_measure_frame,
                        sys.width_sp,
                        cx,
                    ));
                }

                system_blocks.push(block);
            }

            let b = bundle(self.locale);
            let composer_display = if doc_composer.is_empty() {
                b.sidebar.untitled_composer.clone()
            } else {
                doc_composer
            };
            let key_label = b.key_display(doc_key.display_name());
            let meter_label = doc_time.to_string();
            let tempo_label = format!("♩= {doc_bpm}");

            let title_node = if is_focused && self.header_edit == Some(HeaderEditField::Title) {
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
                    .id(("hdr-title", pane_idx))
                    .px_3()
                    .py_0p5()
                    .radius_sm()
                    .cursor_pointer()
                    .hover(|st| st.bg(colors.interactive.hover_bg))
                    .ui_editorial_title(&doc_title)
                    .text_color(colors.text.primary)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            if this.focused_pane != pane_idx {
                                this.focus_pane(pane_idx, window, cx);
                            }
                            this.start_header_edit(HeaderEditField::Title, window, cx);
                        }),
                    )
                    .child(doc_title)
                    .into_any_element()
            };

            let composer_node = if is_focused && self.header_edit == Some(HeaderEditField::Composer)
            {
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
                    .id(("hdr-composer", pane_idx))
                    .px_1p5()
                    .py_0p5()
                    .radius_xs()
                    .cursor_pointer()
                    .hover(|st| st.bg(colors.interactive.hover_bg))
                    .ui_editorial_meta(&composer_display)
                    .text_color(colors.text.muted)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            if this.focused_pane != pane_idx {
                                this.focus_pane(pane_idx, window, cx);
                            }
                            this.start_header_edit(HeaderEditField::Composer, window, cx);
                        }),
                    )
                    .child(composer_display)
                    .into_any_element()
            };

            let key_node = div()
                .id(("hdr-key", pane_idx))
                .px_1p5()
                .py_0p5()
                .radius_xs()
                .cursor_pointer()
                .hover(|st| {
                    st.bg(colors.interactive.hover_bg)
                        .text_color(colors.text.primary)
                })
                .ui_editorial_meta(&key_label)
                .text_color(colors.text.muted)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        if this.focused_pane != pane_idx {
                            this.focus_pane(pane_idx, window, cx);
                        }
                        let delta = if ev.modifiers.shift { -1 } else { 1 };
                        this.step_key_fifths(delta, window, cx);
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        if this.focused_pane != pane_idx {
                            this.focus_pane(pane_idx, window, cx);
                        }
                        this.step_key_fifths(-1, window, cx);
                    }),
                )
                .child(key_label);

            let meter_node = div()
                .id(("hdr-meter", pane_idx))
                .px_1p5()
                .py_0p5()
                .radius_xs()
                .cursor_pointer()
                .hover(|st| {
                    st.bg(colors.interactive.hover_bg)
                        .text_color(colors.text.primary)
                })
                .ui_editorial_meta(&meter_label)
                .text_color(colors.text.muted)
                .on_mouse_down(
                    MouseButton::Left,
                    cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                        cx.stop_propagation();
                        if this.focused_pane != pane_idx {
                            this.focus_pane(pane_idx, window, cx);
                        }
                        this.cycle_time_signature(!ev.modifiers.shift, window, cx);
                    }),
                )
                .on_mouse_down(
                    MouseButton::Right,
                    cx.listener(move |this, _, window, cx| {
                        cx.stop_propagation();
                        if this.focused_pane != pane_idx {
                            this.focus_pane(pane_idx, window, cx);
                        }
                        this.cycle_time_signature(false, window, cx);
                    }),
                )
                .child(meter_label);

            let tempo_node = if is_focused && self.header_edit == Some(HeaderEditField::Tempo) {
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
                    .id(("hdr-tempo", pane_idx))
                    .px_1p5()
                    .py_0p5()
                    .radius_xs()
                    .cursor_pointer()
                    .hover(|st| {
                        st.bg(colors.interactive.hover_bg)
                            .text_color(colors.text.primary)
                    })
                    .ui_editorial_meta(&tempo_label)
                    .text_color(colors.text.muted)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            cx.stop_propagation();
                            if this.focused_pane != pane_idx {
                                this.focus_pane(pane_idx, window, cx);
                            }
                            this.start_header_edit(HeaderEditField::Tempo, window, cx);
                        }),
                    )
                    .on_mouse_down(
                        MouseButton::Right,
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            cx.stop_propagation();
                            if this.focused_pane != pane_idx {
                                this.focus_pane(pane_idx, window, cx);
                            }
                            let delta = if ev.modifiers.shift { 4 } else { -4 };
                            this.step_tempo(delta, window, cx);
                        }),
                    )
                    .child(tempo_label)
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
                        .text_color(colors.text.muted)
                        .child(composer_node)
                        .child("·")
                        .child(key_node)
                        .child("·")
                        .child(meter_node)
                        .child("·")
                        .child(tempo_node),
                );

            let paper_bounds_sink = if pane_idx == 0 {
                Some(self.last_paper_bounds.clone())
            } else {
                None
            };

            div()
                .relative()
                .w_full()
                .max_w(px(ChromeMetrics::SCORE_PAPER_MAX_W))
                .mx_auto()
                .px_8()
                .py_8()
                .radius_lg()
                .shadow_md()
                .bg(colors.surface.paper_bg)
                .border_1()
                .border_color(colors.border.default)
                .overflow_x_hidden()
                .flex()
                .flex_col()
                .items_center()
                .when_some(paper_bounds_sink, |el, sink| {
                    el.child(
                        canvas(
                            move |bounds, _, _| {
                                if let Ok(mut slot) = sink.lock() {
                                    *slot = Some(bounds);
                                }
                            },
                            |_, _, _, _| (),
                        )
                        .absolute()
                        .inset_0(),
                    )
                })
                .child(paper_header)
                .children(system_blocks)
                .into_any_element()
        };

        let scroll_id = if pane_idx == 0 {
            "score-scroll"
        } else {
            "score-scroll-secondary"
        };
        let origins_for_hover_clear = origins_sink.clone();

        div()
            .id(("editor-pane", pane_idx))
            .size_full()
            .min_w_0()
            .min_h_0()
            .flex()
            .flex_col()
            .when(!self.focus_mode, |el| {
                el.child(self.render_tab_bar_for_pane(pane_idx, is_focused, cx))
                    .child(self.render_breadcrumbs_for_pane(pane_idx, tab_idx, cx))
                    .when(self.tabs[tab_idx].disk_conflict.is_some(), |el2| {
                        el2.child(self.render_disk_conflict_banner_for_tab(pane_idx, tab_idx, cx))
                    })
            })
            .child(
                div()
                    .id(scroll_id)
                    .flex_1()
                    .min_h_0()
                    .min_w_0()
                    .h_full()
                    .overflow_scroll()
                    .track_scroll(&scroll_handle)
                    .p_6()
                    .on_drop(cx.listener(move |this, ext: &ExternalPaths, window, cx| {
                        if this.focused_pane != pane_idx {
                            this.focus_pane(pane_idx, window, cx);
                        }
                        this.handle_external_paths_drop(ext.paths(), window, cx);
                    }))
                    .on_mouse_move(cx.listener(move |this, ev: &MouseMoveEvent, _, cx| {
                        if this.focused_pane == pane_idx
                            && this.hover_ghost.is_some()
                            && this.active_drag.is_none()
                        {
                            let inside_any = origins_for_hover_clear
                                .lock()
                                .ok()
                                .map(|m| m.values().any(|b| b.contains(&ev.position)))
                                .unwrap_or(false);
                            if !inside_any {
                                this.hover_ghost = None;
                                cx.notify();
                            }
                        }
                    }))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, window, cx| {
                            if this.focused_pane != pane_idx {
                                this.focus_pane(pane_idx, window, cx);
                            }
                            this.hover_ghost = None;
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
            )
            .into_any_element()
    }

    /// Renders the interactive 4px splitter handle between Pane 0 and Pane 1.
    pub(super) fn render_split_divider(
        &self,
        direction: SplitDirection,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        SplitDivider::new(
            "split-divider",
            direction == SplitDirection::Horizontal,
            self.split_dragging,
        )
        .on_mouse_down(cx.listener(|this, ev: &MouseDownEvent, _, cx| {
            cx.stop_propagation();
            if ev.click_count >= 2 {
                this.split_ratio = 0.5;
                this.split_dragging = false;
                this.session_dirty = true;
                cx.notify();
            } else {
                this.split_dragging = true;
                cx.notify();
            }
        }))
    }
}
