//! Minimalist 26px clickable Breadcrumb navigation bar (`Folder ▸ Score ▸ Part ▸ [Section] M#`)
//! with inline Part and Rehearsal/Section jump popovers (automatically hidden in Focus Mode).

use gpui::{div, prelude::*, px, Context, MouseButton};
use tacet_i18n::bundle;
use tacet_ui::{
    ui_icon, ActionChipButton, BannerStrip, ChromeMetrics, IconSize, KbdBadge, ListItem,
    MenuDivider, PopoverSurface, RowDensity, StyledRadiusExt, StyledTypographyExt, UiIcon, UiTheme,
};

use crate::studio::palette::PaletteMode;
use crate::studio::TacetStudio;
use crate::tab::compute_disambiguated_tab_titles;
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
        let colors = UiTheme::get(cx).colors;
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
                .text_color(colors.text.subtle)
                .child(ui_icon(UiIcon::ChevronRight, IconSize::Xs))
        };

        div()
            .id(("breadcrumb-bar", pane_idx))
            .w_full()
            .h(px(ChromeMetrics::BREADCRUMB_HEIGHT))
            .px_3()
            .bg(colors.surface.chrome_bg)
            .border_b_1()
            .border_color(colors.border.default)
            .flex()
            .flex_row()
            .items_center()
            .gap_1()
            .ui_caption()
            .text_color(colors.text.muted)
            .when_some(folder_label, |el, dir_name| {
                el.child(
                    div()
                        .id(("bc-folder", pane_idx))
                        .px_1p5()
                        .py_0p5()
                        .radius_xs()
                        .cursor_pointer()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1()
                        .hover(|st| {
                            st.bg(colors.interactive.hover_bg)
                                .text_color(colors.text.primary)
                        })
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                cx.stop_propagation();
                                this.breadcrumb_popover = None;
                                this.open_quick_open("", PaletteMode::Files, window, cx);
                            }),
                        )
                        .child(ui_icon(UiIcon::Folder, IconSize::Sm))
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
                    .radius_xs()
                    .cursor_pointer()
                    .hover(|st| {
                        st.bg(colors.interactive.hover_bg)
                            .text_color(colors.text.primary)
                    })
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
                    .radius_xs()
                    .cursor_pointer()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .bg(if parts_active {
                        colors.interactive.selected_bg
                    } else {
                        gpui::transparent_black()
                    })
                    .text_color(if parts_active {
                        colors.interactive.selected_fg
                    } else {
                        colors.text.muted
                    })
                    .hover(|st| {
                        st.bg(colors.interactive.hover_bg)
                            .text_color(colors.text.primary)
                    })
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
                    .child(ui_icon(UiIcon::ChevronDown, IconSize::Xs)),
            )
            .child(sep())
            .child(
                div()
                    .id(("bc-section", pane_idx))
                    .px_1p5()
                    .py_0p5()
                    .radius_xs()
                    .cursor_pointer()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1()
                    .bg(if sections_active {
                        colors.interactive.selected_bg
                    } else {
                        gpui::transparent_black()
                    })
                    .text_color(if sections_active {
                        colors.interactive.selected_fg
                    } else {
                        colors.text.muted
                    })
                    .hover(|st| {
                        st.bg(colors.interactive.hover_bg)
                            .text_color(colors.text.primary)
                    })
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
                    .child(ui_icon(UiIcon::ChevronDown, IconSize::Xs)),
            )
            .child(div().flex_1())
            .child(
                div()
                    .ui_caption()
                    .text_color(colors.text.subtle)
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
        let colors = UiTheme::get(cx).colors;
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
                    ListItem::new("bc-pop-full-score", b.actions.part_view_full.clone())
                        .density(RowDensity::Compact)
                        .selected(is_full)
                        .on_click(cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.breadcrumb_popover = None;
                            this.active_tab_mut().focused_part_idx = None;
                            this.bump_doc_revision(window);
                            this.refresh_app_menus(cx);
                            cx.notify();
                        }))
                        .into_any_element(),
                );
                for (p_idx, part) in tab.document.parts.iter().enumerate() {
                    let is_sel = tab.selection.part_idx == p_idx;
                    let is_solo = tab.focused_part_idx == Some(p_idx);
                    let label = format!("P{} · {}", p_idx + 1, part.name);
                    let solo_chip = div()
                        .id(("bc-pop-part-solo", p_idx))
                        .px_1()
                        .radius_xs()
                        .ui_caption()
                        .text_color(if is_solo {
                            colors.text.accent
                        } else {
                            colors.text.muted
                        })
                        .hover(|st| st.bg(colors.interactive.active_bg))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| {
                                cx.stop_propagation();
                                this.breadcrumb_popover = None;
                                let next = if this.active_tab().focused_part_idx == Some(p_idx) {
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
                        .child(if is_solo { "● Solo" } else { "Solo" });

                    rows.push(
                        ListItem::new(("bc-pop-part", p_idx), label)
                            .density(RowDensity::Compact)
                            .selected(is_sel)
                            .trailing(solo_chip)
                            .on_click(cx.listener(move |this, _, window, cx| {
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
                            }))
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
                            ListItem::new(("bc-pop-sec", m_idx), title)
                                .density(RowDensity::Compact)
                                .selected(is_cur)
                                .on_click(cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.breadcrumb_popover = None;
                                    this.jump_to_measure_and_part(None, m_idx, window, cx);
                                }))
                                .into_any_element(),
                        );
                    }
                }
                if !rows.is_empty() {
                    rows.push(MenuDivider::new().into_any_element());
                }
                rows.push(
                    ListItem::new("bc-pop-goto-bar", b.workbench.go_to_measure_action.clone())
                        .density(RowDensity::Compact)
                        .trailing(KbdBadge::new("⌘G"))
                        .on_click(cx.listener(|this, _, window, cx| {
                            cx.stop_propagation();
                            this.breadcrumb_popover = None;
                            this.open_quick_open(":", PaletteMode::Files, window, cx);
                        }))
                        .into_any_element(),
                );
            }
        }

        PopoverSurface::new("breadcrumb-popover-card")
            .anchor_top_left(64.0, left_px)
            .width(ChromeMetrics::BREADCRUMB_POPOVER_W)
            .max_height(320.0)
            .children(rows)
            .on_dismiss(cx.listener(|this, _, _, cx| {
                this.breadcrumb_popover = None;
                cx.notify();
            }))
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
        let b = bundle(self.locale);
        let msg = match kind {
            DiskConflictKind::ModifiedOnDisk => b.workbench.disk_conflict_modified.as_str(),
            DiskConflictKind::DeletedOnDisk => b.workbench.disk_conflict_deleted.as_str(),
        };
        let can_reload = kind == DiskConflictKind::ModifiedOnDisk;

        let mut banner = BannerStrip::warning(("disk-conflict-banner", pane_idx), msg);
        if can_reload {
            banner = banner.action(
                ActionChipButton::primary(
                    ("disk-reload-btn", pane_idx),
                    b.workbench.disk_reload_btn.clone(),
                )
                .on_click(cx.listener(move |this, _, window, cx| {
                    cx.stop_propagation();
                    if this.focused_pane != pane_idx {
                        this.focus_pane(pane_idx, window, cx);
                    }
                    this.reload_active_tab_from_disk(window, cx);
                })),
            );
        }
        banner = banner.action(
            ActionChipButton::secondary(
                ("disk-keep-btn", pane_idx),
                b.workbench.disk_keep_btn.clone(),
            )
            .on_click(cx.listener(move |this, _, window, cx| {
                cx.stop_propagation();
                if this.focused_pane != pane_idx {
                    this.focus_pane(pane_idx, window, cx);
                }
                this.dismiss_active_disk_conflict(window, cx);
            })),
        );
        banner.into_any_element()
    }
}
