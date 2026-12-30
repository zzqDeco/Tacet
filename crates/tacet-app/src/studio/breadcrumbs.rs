//! Minimalist 22px clickable Breadcrumb navigation bar (`Folder ▸ Score ▸ Part ▸ [Section] M#`)
//! with inline Part and Rehearsal/Section jump popovers (automatically hidden in Focus Mode).

use gpui::{div, prelude::*, px, Context, MouseButton};
use tacet_i18n::bundle;

use crate::studio::palette::PaletteMode;
use crate::studio::TacetStudio;
use crate::tab::compute_disambiguated_tab_titles;
use crate::ui_icons::{render_kbd_badge, ui_icon, UiIcon};
use crate::workspace_fs::DiskConflictKind;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum BreadcrumbPopoverKind {
    Parts,
    Sections,
}

impl TacetStudio {
    pub(super) fn render_breadcrumbs_for_pane(
        &self,
        pane_idx: usize,
        tab_idx: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(tab) = self.tabs.get(tab_idx) else {
            return div().into_any_element();
        };
        let palette = self.theme.palette();
        let b = bundle(self.locale);
        let titles = compute_disambiguated_tab_titles(&self.tabs, self.locale);
        let score_title = titles
            .get(tab_idx)
            .cloned()
            .unwrap_or_else(|| tab.tab_title(self.locale));

        let folder_label = tab
            .file_path
            .as_ref()
            .and_then(|p| p.parent())
            .and_then(|d| d.file_name())
            .and_then(|n| n.to_str())
            .map(str::to_owned)
            .or_else(|| self.workspace_folder.as_ref().map(|w| w.root_name.clone()));

        let part_idx = tab
            .selection
            .part_idx
            .min(tab.document.parts.len().saturating_sub(1));
        let part_name = tab
            .document
            .parts
            .get(part_idx)
            .map(|p| p.name.clone())
            .unwrap_or_else(|| "Part 1".to_owned());
        let part_label = if tab.focused_part_idx.is_some() {
            format!("[Solo] {part_name}")
        } else {
            part_name
        };

        let cur_measure = tab.selection.measure_idx;
        let total_measures = tab.document.measure_count().max(1);
        let cur_rehearsal = tab.document.parts.first().and_then(|p| {
            p.measures
                .iter()
                .take(cur_measure + 1)
                .rev()
                .find_map(|m| m.rehearsal_mark.as_ref().cloned())
        });
        let section_label = match cur_rehearsal {
            Some(ref r) => format!("[{r}] · M{} / {total_measures}", cur_measure + 1),
            None => format!("M{} / {total_measures}", cur_measure + 1),
        };

        let parts_active =
            self.breadcrumb_popover == Some((pane_idx, BreadcrumbPopoverKind::Parts));
        let sections_active =
            self.breadcrumb_popover == Some((pane_idx, BreadcrumbPopoverKind::Sections));

        let sep = || {
            div()
                .flex_none()
                .text_color(palette.text_muted.opacity(0.55))
                .child(ui_icon(UiIcon::ChevronRight, 11.0))
        };

        div()
            .id(("breadcrumb-bar", pane_idx))
            .w_full()
            .h(px(26.0))
            .px_3()
            .bg(palette.chrome_bg)
            .border_b_1()
            .border_color(palette.border)
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .text_xs()
            .line_height(px(16.0))
            .text_color(palette.text_muted)
            .when_some(folder_label, |el, dir_name| {
                el.child(
                    div()
                        .id(("bc-folder", pane_idx))
                        .px_1p5()
                        .py_0p5()
                        .rounded(px(4.0))
                        .cursor_pointer()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .hover(|st| st.bg(palette.hover_bg).text_color(palette.text_primary))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.breadcrumb_popover = None;
                                this.open_quick_open("", PaletteMode::Files, window, cx);
                            }),
                        )
                        .child(ui_icon(UiIcon::Folder, 12.0))
                        .child(dir_name),
                )
                .child(sep())
            })
            .child(
                div()
                    .id(("bc-file", pane_idx))
                    .max_w(px(240.0))
                    .truncate()
                    .px_1p5()
                    .py_0p5()
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .hover(|st| st.bg(palette.hover_bg).text_color(palette.text_primary))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.breadcrumb_popover = None;
                            this.open_quick_open("", PaletteMode::Files, window, cx);
                        }),
                    )
                    .child(score_title),
            )
            .child(sep())
            .child(
                div()
                    .id(("bc-part", pane_idx))
                    .px_1p5()
                    .py_0p5()
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .bg(if parts_active {
                        palette.accent_soft
                    } else {
                        gpui::transparent_black()
                    })
                    .text_color(if parts_active {
                        palette.accent
                    } else {
                        palette.text_muted
                    })
                    .hover(|st| st.bg(palette.hover_bg).text_color(palette.text_primary))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.tab_context_menu = None;
                            this.tab_overflow_open = None;
                            this.breadcrumb_popover = if this.breadcrumb_popover
                                == Some((pane_idx, BreadcrumbPopoverKind::Parts))
                            {
                                None
                            } else {
                                Some((pane_idx, BreadcrumbPopoverKind::Parts))
                            };
                            cx.notify();
                        }),
                    )
                    .child(part_label)
                    .child(ui_icon(UiIcon::ChevronDown, 10.5)),
            )
            .child(sep())
            .child(
                div()
                    .id(("bc-section", pane_idx))
                    .px_1p5()
                    .py_0p5()
                    .rounded(px(4.0))
                    .cursor_pointer()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .bg(if sections_active {
                        palette.accent_soft
                    } else {
                        gpui::transparent_black()
                    })
                    .text_color(if sections_active {
                        palette.accent
                    } else {
                        palette.text_muted
                    })
                    .hover(|st| st.bg(palette.hover_bg).text_color(palette.text_primary))
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(move |this, _, _, cx| {
                            cx.stop_propagation();
                            this.tab_context_menu = None;
                            this.tab_overflow_open = None;
                            this.breadcrumb_popover = if this.breadcrumb_popover
                                == Some((pane_idx, BreadcrumbPopoverKind::Sections))
                            {
                                None
                            } else {
                                Some((pane_idx, BreadcrumbPopoverKind::Sections))
                            };
                            cx.notify();
                        }),
                    )
                    .child(section_label)
                    .child(ui_icon(UiIcon::ChevronDown, 10.5)),
            )
            .child(div().flex_1())
            .child(
                div()
                    .text_xs()
                    .text_color(palette.text_muted.opacity(0.75))
                    .child(format!(
                        "{} · {} · ♩={}",
                        b.key_display(tab.document.meta.initial_key.display_name()),
                        tab.document.meta.initial_time,
                        tab.document.meta.initial_tempo_bpm,
                    )),
            )
            .into_any_element()
    }

    /// Renders the floating dropdown popover for Breadcrumb Parts or Rehearsal Sections.
    pub(super) fn render_breadcrumb_popover(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let Some((_pane_idx, kind)) = self.breadcrumb_popover else {
            return div().into_any_element();
        };
        let palette = self.theme.palette();
        let b = bundle(self.locale);
        let tab = self.active_tab();

        let left_px = match kind {
            BreadcrumbPopoverKind::Parts => 180.0,
            BreadcrumbPopoverKind::Sections => 310.0,
        };

        let mut rows: Vec<gpui::AnyElement> = Vec::new();
        match kind {
            BreadcrumbPopoverKind::Parts => {
                let is_full = tab.focused_part_idx.is_none();
                rows.push(
                    div()
                        .id("bc-pop-full-score")
                        .w_full()
                        .px_2p5()
                        .py_1()
                        .rounded_sm()
                        .cursor_pointer()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .bg(if is_full {
                            palette.accent_soft
                        } else {
                            gpui::transparent_black()
                        })
                        .hover(|st| st.bg(palette.hover_bg))
                        .text_xs()
                        .text_color(if is_full {
                            palette.accent
                        } else {
                            palette.text_primary
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.breadcrumb_popover = None;
                                this.active_tab_mut().focused_part_idx = None;
                                this.bump_doc_revision(window);
                                this.refresh_app_menus(cx);
                                cx.notify();
                            }),
                        )
                        .child(b.actions.part_view_full.clone())
                        .into_any_element(),
                );
                for (p_idx, part) in tab.document.parts.iter().enumerate() {
                    let is_sel = tab.selection.part_idx == p_idx;
                    let is_solo = tab.focused_part_idx == Some(p_idx);
                    let label = format!("P{} · {}", p_idx + 1, part.name);
                    rows.push(
                        div()
                            .id(("bc-pop-part", p_idx))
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
                            .bg(if is_sel {
                                palette.accent_soft
                            } else {
                                gpui::transparent_black()
                            })
                            .hover(|st| st.bg(palette.hover_bg))
                            .text_xs()
                            .text_color(if is_sel {
                                palette.accent
                            } else {
                                palette.text_primary
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.breadcrumb_popover = None;
                                    let t = this.active_tab_mut();
                                    t.selection.part_idx = p_idx;
                                    if t.focused_part_idx.is_some() {
                                        t.focused_part_idx = Some(p_idx);
                                    }
                                    this.sync_active_ribbon_from_ir(window, cx);
                                    this.bump_doc_revision(window);
                                    this.refresh_app_menus(cx);
                                    cx.notify();
                                }),
                            )
                            .child(label)
                            .child(
                                div()
                                    .id(("bc-pop-part-solo", p_idx))
                                    .px_1()
                                    .rounded_sm()
                                    .text_xs()
                                    .text_color(if is_solo {
                                        palette.accent
                                    } else {
                                        palette.text_muted
                                    })
                                    .hover(|st| st.bg(palette.active_bg))
                                    .on_mouse_down(
                                        MouseButton::Left,
                                        cx.listener(move |this, _, window, cx| {
                                            cx.stop_propagation();
                                            this.breadcrumb_popover = None;
                                            let next = if this.active_tab().focused_part_idx
                                                == Some(p_idx)
                                            {
                                                None
                                            } else {
                                                Some(p_idx)
                                            };
                                            let t = this.active_tab_mut();
                                            t.focused_part_idx = next;
                                            t.selection.part_idx = p_idx;
                                            this.bump_doc_revision(window);
                                            this.refresh_app_menus(cx);
                                            cx.notify();
                                        }),
                                    )
                                    .child(if is_solo { "● Solo" } else { "Solo" }),
                            )
                            .into_any_element(),
                    );
                }
            }
            BreadcrumbPopoverKind::Sections => {
                if let Some(part0) = tab.document.parts.first() {
                    for (m_idx, m) in part0.measures.iter().enumerate() {
                        let mut tags = Vec::new();
                        if let Some(ref r) = m.rehearsal_mark {
                            tags.push(format!("[{r}]"));
                        }
                        for &nav in &m.navigation {
                            tags.push(nav.display_label().to_owned());
                        }
                        if tags.is_empty() {
                            continue;
                        }
                        let title = format!("{} · M{}", tags.join(" "), m.number);
                        let is_cur = tab.selection.measure_idx == m_idx;
                        rows.push(
                            div()
                                .id(("bc-pop-sec", m_idx))
                                .w_full()
                                .px_2p5()
                                .py_1()
                                .rounded_sm()
                                .cursor_pointer()
                                .bg(if is_cur {
                                    palette.accent_soft
                                } else {
                                    gpui::transparent_black()
                                })
                                .hover(|st| st.bg(palette.hover_bg))
                                .text_xs()
                                .text_color(if is_cur {
                                    palette.accent
                                } else {
                                    palette.text_primary
                                })
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.breadcrumb_popover = None;
                                        this.jump_to_measure_and_part(None, m_idx, window, cx);
                                    }),
                                )
                                .child(title)
                                .into_any_element(),
                        );
                    }
                }
                if !rows.is_empty() {
                    rows.push(
                        div()
                            .w_full()
                            .h(px(1.0))
                            .my_1()
                            .bg(palette.border)
                            .into_any_element(),
                    );
                }
                rows.push(
                    div()
                        .id("bc-pop-goto-bar")
                        .w_full()
                        .px_2p5()
                        .py_1()
                        .rounded_sm()
                        .cursor_pointer()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .hover(|st| st.bg(palette.hover_bg))
                        .text_xs()
                        .text_color(palette.text_primary)
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.breadcrumb_popover = None;
                                this.open_quick_open(":", PaletteMode::Files, window, cx);
                            }),
                        )
                        .child(b.workbench.go_to_measure_action.clone())
                        .child(render_kbd_badge("⌘G", &palette))
                        .into_any_element(),
                );
            }
        }

        div()
            .id("breadcrumb-popover-backdrop")
            .absolute()
            .inset_0()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|this, _, _, cx| {
                    this.breadcrumb_popover = None;
                    cx.notify();
                }),
            )
            .child(
                div()
                    .id("breadcrumb-popover-card")
                    .absolute()
                    .top(px(64.0))
                    .left(px(left_px))
                    .w(px(250.0))
                    .max_h(px(320.0))
                    .p_1p5()
                    .rounded_lg()
                    .bg(palette.popover_bg)
                    .border_1()
                    .border_color(palette.border)
                    .shadow_lg()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|_, _, _, cx| cx.stop_propagation()),
                    )
                    .children(rows),
            )
            .into_any_element()
    }

    /// Renders a slim 26px non-destructive conflict banner beneath the breadcrumb bar when an
    /// open file changed or was deleted on disk while holding unsaved local edits.
    pub(super) fn render_disk_conflict_banner_for_tab(
        &self,
        pane_idx: usize,
        tab_idx: usize,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let Some(kind) = self.tabs.get(tab_idx).and_then(|t| t.disk_conflict) else {
            return div().into_any_element();
        };
        let palette = self.theme.palette();
        let b = bundle(self.locale);
        let msg = match kind {
            DiskConflictKind::ModifiedOnDisk => b.workbench.disk_conflict_modified.as_str(),
            DiskConflictKind::DeletedOnDisk => b.workbench.disk_conflict_deleted.as_str(),
        };
        let can_reload = kind == DiskConflictKind::ModifiedOnDisk;

        div()
            .id(("disk-conflict-banner", pane_idx))
            .w_full()
            .h(px(26.0))
            .px_3()
            .bg(palette.warn_fg.opacity(0.12))
            .border_b_1()
            .border_color(palette.warn_fg.opacity(0.45))
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .text_xs()
            .child(
                div()
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(palette.warn_fg)
                    .child(format!("⚠ {msg}")),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .when(can_reload, |el| {
                        el.child(
                            div()
                                .id(("disk-reload-btn", pane_idx))
                                .px_2()
                                .py_0p5()
                                .rounded_sm()
                                .cursor_pointer()
                                .bg(palette.accent)
                                .text_color(palette.page_bg)
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .on_mouse_down(
                                    MouseButton::Left,
                                    cx.listener(move |this, _, window, cx| {
                                        cx.stop_propagation();
                                        if this.focused_pane != pane_idx {
                                            this.focus_pane(pane_idx, window, cx);
                                        }
                                        this.reload_active_tab_from_disk(window, cx);
                                    }),
                                )
                                .child(b.workbench.disk_reload_btn.clone()),
                        )
                    })
                    .child(
                        div()
                            .id(("disk-keep-btn", pane_idx))
                            .px_2()
                            .py_0p5()
                            .rounded_sm()
                            .cursor_pointer()
                            .border_1()
                            .border_color(palette.border)
                            .text_color(palette.text_primary)
                            .hover(|st| st.bg(palette.hover_bg))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    if this.focused_pane != pane_idx {
                                        this.focus_pane(pane_idx, window, cx);
                                    }
                                    this.dismiss_active_disk_conflict(window, cx);
                                }),
                            )
                            .child(b.workbench.disk_keep_btn.clone()),
                    ),
            )
            .into_any_element()
    }
}
