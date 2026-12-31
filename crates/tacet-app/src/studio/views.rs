use gpui::{div, prelude::*, px, Context, MouseButton, MouseDownEvent, Window, WindowControlArea};
use tacet_authoring_api::{DiagnosticSeverity, DialectContext};
use tacet_engraving::{EngravedPage, RectSp};
use tacet_i18n::bundle;

use crate::score_canvas::ScoreSystemElement;
use crate::tab::compute_disambiguated_tab_titles;
use crate::theme::prefers_serif_latin;
use crate::ui_icons::{render_dirty_dot, ui_icon, UiIcon};

use super::actions::*;
use super::tabs_ui::OpenTabMode;
use super::TacetStudio;

impl TacetStudio {
    // -------------------------------------------------------------------------
    // Minimalist Chrome Renderers (File Drawer, Buttonless Ribbon, Source/A4 Views)
    // (Tab bar, context menu & overflow picker live in `tabs_ui.rs`)
    // -------------------------------------------------------------------------

    /// Optional minimal file drawer (`⌘B`, closed by default): tabs, parts, rehearsals, recents, templates.
    pub(super) fn render_sidebar(&self, cx: &mut Context<Self>) -> impl IntoElement {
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

        let display_titles = compute_disambiguated_tab_titles(&self.tabs, self.locale);
        let mut open_tab_rows = Vec::with_capacity(self.tabs.len());
        for (idx, tab) in self.tabs.iter().enumerate() {
            let is_cur = idx == self.active_tab_idx;
            let title = display_titles[idx].clone();
            let dirty = tab.is_dirty();
            let pinned = tab.is_pinned;
            let preview = tab.is_preview;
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
                            .when(preview, |el| el.italic())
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
                    .when(pinned, |el| {
                        el.child(
                            div()
                                .text_color(palette.text_muted)
                                .child(ui_icon(UiIcon::Pin, 11.5)),
                        )
                    })
                    .when(dirty, |el| el.child(render_dirty_dot(6.0, palette.accent))),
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
                        cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                            let mode = if ev.click_count >= 2 {
                                OpenTabMode::Permanent
                            } else {
                                OpenTabMode::Preview
                            };
                            if let Err(err) =
                                this.open_path_in_tab_with_mode(p_clone.clone(), mode, window, cx)
                            {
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
            (
                b.sidebar.template_guitar_tab.as_str(),
                SamplePreset::GuitarTab,
            ),
            (
                b.sidebar.template_drum_groove.as_str(),
                SamplePreset::DrumGroove,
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

        let part_rows: Vec<_> = self
            .active_tab()
            .document
            .parts
            .iter()
            .enumerate()
            .map(|(p_idx, part)| {
                let muted = part.muted;
                let solo = part.solo;
                let pname = part.name.clone();
                let is_focused = self.active_tab().focused_part_idx == Some(p_idx);
                div()
                    .id(("side-part", p_idx))
                    .px_2()
                    .py_1()
                    .rounded_md()
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_1()
                    .bg(if is_focused {
                        palette.active_bg
                    } else {
                        gpui::transparent_black()
                    })
                    .hover(|st| st.bg(palette.hover_bg))
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .cursor_pointer()
                            .text_xs()
                            .text_color(palette.text_primary)
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    let next = if this.active_tab().focused_part_idx == Some(p_idx)
                                    {
                                        None
                                    } else {
                                        Some(p_idx)
                                    };
                                    this.active_tab_mut().focused_part_idx = next;
                                    this.active_tab_mut().selection.part_idx = p_idx;
                                    this.bump_doc_revision(window);
                                    this.refresh_app_menus(cx);
                                    cx.notify();
                                }),
                            )
                            .child(pname),
                    )
                    .child(
                        div()
                            .id(("part-m", p_idx))
                            .px_1()
                            .rounded_sm()
                            .cursor_pointer()
                            .text_xs()
                            .font_weight(if muted {
                                gpui::FontWeight::BOLD
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .text_color(if muted {
                                gpui::hsla(0.0, 0.72, 0.50, 1.0)
                            } else {
                                palette.text_muted
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    let applied = {
                                        let tab = this.active_tab_mut();
                                        if let Some(p) = tab.document.parts.get(p_idx) {
                                            let m = !p.muted;
                                            let s = p.solo;
                                            tab.apply_transaction(tacet_ir::ScoreTransaction::new(
                                                "Toggle mute",
                                                tacet_ir::EditOrigin::CanvasInteraction,
                                                vec![tacet_ir::ScoreOp::SetPartMixer {
                                                    part_idx: p_idx,
                                                    muted: m,
                                                    solo: s,
                                                }],
                                            ))
                                        } else {
                                            false
                                        }
                                    };
                                    if applied {
                                        this.sync_after_mutation(window);
                                    }
                                    cx.notify();
                                }),
                            )
                            .child("M"),
                    )
                    .child(
                        div()
                            .id(("part-s", p_idx))
                            .px_1()
                            .rounded_sm()
                            .cursor_pointer()
                            .text_xs()
                            .font_weight(if solo {
                                gpui::FontWeight::BOLD
                            } else {
                                gpui::FontWeight::NORMAL
                            })
                            .text_color(if solo {
                                palette.accent
                            } else {
                                palette.text_muted
                            })
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    let applied = {
                                        let tab = this.active_tab_mut();
                                        if let Some(p) = tab.document.parts.get(p_idx) {
                                            let m = p.muted;
                                            let s = !p.solo;
                                            tab.apply_transaction(tacet_ir::ScoreTransaction::new(
                                                "Toggle solo",
                                                tacet_ir::EditOrigin::CanvasInteraction,
                                                vec![tacet_ir::ScoreOp::SetPartMixer {
                                                    part_idx: p_idx,
                                                    muted: m,
                                                    solo: s,
                                                }],
                                            ))
                                        } else {
                                            false
                                        }
                                    };
                                    if applied {
                                        this.sync_after_mutation(window);
                                    }
                                    cx.notify();
                                }),
                            )
                            .child("S"),
                    )
            })
            .collect();

        let rehearsal_rows: Vec<_> = self
            .active_tab()
            .document
            .parts
            .first()
            .map(|p| {
                p.measures
                    .iter()
                    .enumerate()
                    .filter_map(|(m_idx, m)| {
                        let lbl = m.rehearsal_mark.as_ref()?.clone();
                        Some(
                            div()
                                .id(("side-reh", m_idx))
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
                                        this.active_tab_mut().selection.measure_idx = m_idx;
                                        this.pending_scroll_to_selection = true;
                                        this.sync_active_ribbon_from_ir(window, cx);
                                        cx.notify();
                                    }),
                                )
                                .child(format!("[{lbl}] · M{}", m.number)),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default();

        let active_canon_path = self
            .active_tab()
            .file_path
            .as_ref()
            .map(|p| std::fs::canonicalize(p).unwrap_or_else(|_| p.clone()));

        let workspace_section = if let Some(ref ws) = self.workspace_folder {
            let tree_rows: Vec<_> = ws
                .visible_tree
                .iter()
                .enumerate()
                .map(|(idx, node)| {
                    let indent = px((node.depth as f32) * 12.0 + 6.0);
                    let node_path = node.path.clone();
                    let is_dir = node.is_dir;
                    let is_cur = !is_dir
                        && active_canon_path.as_ref().is_some_and(|cur| {
                            let np = std::fs::canonicalize(&node.path)
                                .unwrap_or_else(|_| node.path.clone());
                            &np == cur
                        });
                    let node_name = node.name.clone();
                    let is_expanded = node.is_expanded;
                    let path_for_right = node_path.clone();
                    div()
                        .id(("ws-tree-node", idx))
                        .pl(indent)
                        .pr_2()
                        .py_1()
                        .rounded_md()
                        .cursor_pointer()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .bg(if is_cur {
                            palette.accent_soft
                        } else {
                            gpui::transparent_black()
                        })
                        .font_weight(if is_dir || is_cur {
                            gpui::FontWeight::SEMIBOLD
                        } else {
                            gpui::FontWeight::NORMAL
                        })
                        .text_color(if is_cur {
                            palette.accent
                        } else if is_dir {
                            palette.text_muted
                        } else {
                            palette.text_primary
                        })
                        .hover(|st| st.bg(palette.hover_bg))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                if is_dir {
                                    if let Some(ws) = this.workspace_folder.as_mut() {
                                        ws.toggle_dir(&node_path);
                                        this.workspace_files = ws.all_score_files.clone();
                                        cx.notify();
                                    }
                                } else {
                                    let mode = if ev.click_count >= 2 {
                                        OpenTabMode::Permanent
                                    } else {
                                        OpenTabMode::Preview
                                    };
                                    if let Err(err) = this.open_path_in_tab_with_mode(
                                        node_path.clone(),
                                        mode,
                                        window,
                                        cx,
                                    ) {
                                        let b = bundle(this.locale);
                                        this.status_toast = b.notice_error(
                                            b.actions.open_file.as_str(),
                                            &err.to_string(),
                                        );
                                        cx.notify();
                                    }
                                }
                            }),
                        )
                        .when(!is_dir, |el| {
                            el.on_mouse_down(
                                MouseButton::Right,
                                cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.split_open_path(path_for_right.clone(), window, cx);
                                }),
                            )
                        })
                        .child(if is_dir {
                            ui_icon(
                                if is_expanded {
                                    UiIcon::ChevronDown
                                } else {
                                    UiIcon::ChevronRight
                                },
                                11.0,
                            )
                            .into_any_element()
                        } else {
                            ui_icon(UiIcon::MusicNote, 11.5).into_any_element()
                        })
                        .child(div().flex_1().truncate().child(node_name))
                })
                .collect();

            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .mt_2()
                        .mb_1()
                        .px_1()
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_1()
                        .child(
                            div()
                                .flex_1()
                                .truncate()
                                .text_xs()
                                .font_weight(gpui::FontWeight::SEMIBOLD)
                                .text_color(palette.text_primary)
                                .child(ws.root_name.clone()),
                        )
                        .child(
                            div()
                                .id("ws-refresh-btn")
                                .w(px(20.0))
                                .h(px(20.0))
                                .rounded(px(4.0))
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
                                        this.refresh_workspace_folder(cx);
                                    }),
                                )
                                .child(ui_icon(UiIcon::Refresh, 12.5)),
                        )
                        .child(
                            div()
                                .id("ws-close-btn")
                                .w(px(20.0))
                                .h(px(20.0))
                                .rounded(px(4.0))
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
                                        this.close_workspace_folder(cx);
                                    }),
                                )
                                .child(ui_icon(UiIcon::Close, 11.5)),
                        ),
                )
                .children(tree_rows)
                .into_any_element()
        } else {
            let recent_folder_rows: Vec<_> = self
                .prefs
                .recent_folders
                .iter()
                .enumerate()
                .filter(|(_, p)| p.is_dir())
                .map(|(i, dir)| {
                    let label = dir
                        .file_name()
                        .and_then(|s| s.to_str())
                        .unwrap_or("Folder")
                        .to_owned();
                    let dir_clone = dir.clone();
                    div()
                        .id(("recent-folder", i))
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .cursor_pointer()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_1p5()
                        .text_xs()
                        .text_color(palette.text_muted)
                        .hover(|st| st.bg(palette.hover_bg).text_color(palette.text_primary))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(move |this, _, window, cx| {
                                this.open_workspace_folder(dir_clone.clone(), cx);
                                this.flush_workspace_session(Some(window));
                            }),
                        )
                        .child(ui_icon(UiIcon::Folder, 12.0))
                        .child(div().flex_1().truncate().child(label))
                })
                .collect();

            div()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(section_hdr(b.workbench.workspace_folder_section.as_str()))
                .child(
                    div()
                        .id("btn-open-folder-sidebar")
                        .px_2()
                        .py_1()
                        .rounded_md()
                        .cursor_pointer()
                        .text_xs()
                        .text_color(palette.accent)
                        .hover(|st| st.bg(palette.hover_bg))
                        .on_mouse_down(
                            MouseButton::Left,
                            cx.listener(|this, _, window, cx| {
                                this.open_folder_dialog(window, cx);
                            }),
                        )
                        .child(format!("{} (⌥⌘O)", b.workbench.no_folder_open)),
                )
                .children(recent_folder_rows)
                .into_any_element()
        };

        let sidebar_header_title = self
            .workspace_folder
            .as_ref()
            .map(|w| w.root_name.clone())
            .unwrap_or_else(|| "Tacet".to_owned());
        let has_macos_traffic_lights = cfg!(target_os = "macos") && !self.window_is_fullscreen;

        div()
            .id("editor-sidebar")
            .w(px(224.0))
            .h_full()
            .bg(palette.sidebar_bg)
            .border_r_1()
            .border_color(palette.border)
            .flex()
            .flex_col()
            // Integrated 36px top header matching `#tab-bar` height & bottom border seamlessly.
            .child(
                div()
                    .id("sidebar-titlebar")
                    .flex_none()
                    .w_full()
                    .h(px(36.0))
                    .pl(if has_macos_traffic_lights {
                        px(78.0)
                    } else {
                        px(12.0)
                    })
                    .pr_2()
                    .border_b_1()
                    .border_color(palette.border)
                    .flex()
                    .flex_row()
                    .items_center()
                    .justify_between()
                    .gap_1p5()
                    .window_control_area(WindowControlArea::Drag)
                    .on_mouse_down(
                        MouseButton::Left,
                        cx.listener(|this, ev: &MouseDownEvent, window, _| {
                            this.tab_context_menu = None;
                            this.tab_overflow_open = None;
                            if ev.click_count >= 2 {
                                this.titlebar_drag_armed = false;
                                window.zoom_window();
                            } else {
                                this.titlebar_drag_armed = true;
                            }
                        }),
                    )
                    .child(
                        div()
                            .flex_1()
                            .truncate()
                            .text_xs()
                            .font_weight(gpui::FontWeight::MEDIUM)
                            .text_color(palette.text_muted)
                            .child(sidebar_header_title),
                    )
                    .child(
                        div()
                            .id("btn-sidebar-collapse")
                            .flex_none()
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
                                cx.listener(|this, _, _, cx| {
                                    cx.stop_propagation();
                                    this.titlebar_drag_armed = false;
                                    this.tab_context_menu = None;
                                    this.tab_overflow_open = None;
                                    this.sidebar_open = false;
                                    this.save_prefs();
                                    this.refresh_app_menus(cx);
                                    cx.notify();
                                }),
                            )
                            .child(ui_icon(UiIcon::SidebarLeft, 15.0)),
                    ),
            )
            .child(
                div()
                    .id("editor-sidebar-scroll")
                    .flex_1()
                    .min_h_0()
                    .px_2p5()
                    .pb_4()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .child(workspace_section)
                    .child(section_hdr(b.sidebar.open_tabs.as_str()))
                    .child(div().flex().flex_col().gap_0p5().children(open_tab_rows))
                    .child(section_hdr(b.sidebar.parts.as_str()))
                    .child(div().flex().flex_col().gap_0p5().children(part_rows))
                    .when(!rehearsal_rows.is_empty(), |el| {
                        el.child(section_hdr(b.sidebar.rehearsals.as_str()))
                            .child(div().flex().flex_col().gap_0p5().children(rehearsal_rows))
                    })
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
                    .child(div().flex().flex_col().gap_0p5().children(template_rows)),
            )
    }

    /// Buttonless, guideless fixed-height single-line inline measure input anchored directly
    /// beneath the active measure frame so typing never bounces vertical system layout.
    pub(super) fn render_inline_ribbon(
        &self,
        active_measure_frame: Option<RectSp>,
        sys_width_sp: f32,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme.palette();
        let b = bundle(self.locale);
        let tab = self.active_tab();
        let time = tab
            .document
            .effective_time(tab.selection.part_idx, tab.selection.measure_idx);

        let (beat_text, beat_color, err_text) = if self.lyrics_mode {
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
            } else if filled > expected {
                palette.warn_fg
            } else {
                palette.text_muted
            };
            let err = sess
                .parsed
                .diagnostics
                .iter()
                .find(|d| d.severity == DiagnosticSeverity::Error)
                .map(|d| b.format_diagnostic(&d.kind));
            (txt, color, err)
        } else {
            (String::new(), palette.text_muted, None)
        };

        let left_tag = if self.lyrics_mode {
            format!(
                "{}·V{}",
                b.lyrics_ribbon_tag(tab.selection.measure_idx + 1),
                self.active_lyric_verse.max(1)
            )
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

        let sys_w_px = (sys_width_sp * self.px_per_sp).max(320.0);
        let (left_px, ribbon_w_px) = if let Some(frame) = active_measure_frame {
            let w = (frame.w * self.px_per_sp).max(340.0).min(sys_w_px);
            let x = (frame.x * self.px_per_sp).clamp(0.0, (sys_w_px - w).max(0.0));
            (x, w)
        } else {
            (0.0, sys_w_px)
        };

        let ribbon = div()
            .id("inline-measure-ribbon")
            .w(px(ribbon_w_px))
            .mt_1()
            .mb_3()
            .px_2()
            .py_1()
            .rounded_lg()
            .shadow_sm()
            .bg(palette.popover_bg)
            .border_1()
            .border_color(if err_text.is_some() {
                palette.err_fg.opacity(0.7)
            } else {
                palette.ribbon_border.opacity(0.6)
            })
            .flex()
            .flex_row()
            .items_center()
            .gap_2()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| {
                    cx.stop_propagation();
                }),
            )
            .child(
                div()
                    .flex_none()
                    .h(px(22.0))
                    .px_1p5()
                    .rounded(px(4.0))
                    .bg(palette.pill_bg.opacity(0.8))
                    .flex()
                    .items_center()
                    .justify_center()
                    .text_size(px(11.5))
                    .line_height(px(13.0))
                    .font_weight(gpui::FontWeight::MEDIUM)
                    .text_color(palette.text_muted)
                    .whitespace_nowrap()
                    .child(left_tag),
            )
            .child(self.inline_input.clone())
            .when_some(err_text, |el, msg| {
                el.child(
                    div()
                        .max_w(px(180.0))
                        .truncate()
                        .text_xs()
                        .line_height(px(16.0))
                        .text_color(palette.err_fg)
                        .child(msg),
                )
            })
            .when(!beat_text.is_empty(), |el| {
                el.child(
                    div()
                        .flex_none()
                        .h(px(22.0))
                        .px_1p5()
                        .rounded(px(4.0))
                        .bg(palette.pill_bg.opacity(0.8))
                        .flex()
                        .items_center()
                        .justify_center()
                        .text_size(px(11.5))
                        .line_height(px(13.0))
                        .font_weight(gpui::FontWeight::MEDIUM)
                        .text_color(beat_color)
                        .whitespace_nowrap()
                        .child(beat_text),
                )
            });

        div().w(px(sys_w_px)).pl(px(left_px)).child(ribbon)
    }

    pub(super) fn render_projected_source_view_for_tab(
        &self,
        pane_idx: usize,
        tab_idx: usize,
        is_focused_pane: bool,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme.palette();
        let b = bundle(self.locale);
        let Some(tab) = self.tabs.get(tab_idx) else {
            return div();
        };
        let Some(dialect) = tab
            .view
            .authoring_mode
            .dialect_id()
            .and_then(|id| self.registry.get_text_dialect(id))
            .or_else(|| self.registry.get_text_dialect("lily-relative"))
        else {
            return div();
        };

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
                let is_editing_here = is_focused_pane && is_selected && self.source_editing_active;

                let row_content = if is_editing_here {
                    let time = tab.document.effective_time(p_idx, m_idx);
                    let (beat_text, beat_color) = if let Some(sess) = &tab.inline_session {
                        let (filled, expected, exact) = sess.beat_meter(time);
                        let txt = if exact {
                            format!("{filled:.0}/{expected:.0}")
                        } else {
                            format!("{filled:.1}/{expected:.0}")
                        };
                        let col = if exact {
                            palette.ok_fg
                        } else if filled > expected {
                            palette.warn_fg
                        } else {
                            palette.text_muted
                        };
                        (txt, col)
                    } else {
                        (String::new(), palette.text_muted)
                    };
                    div()
                        .flex_1()
                        .min_w_0()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_2()
                        .child(self.inline_input.clone())
                        .child(
                            div()
                                .px_1()
                                .font_family("Menlo")
                                .text_xs()
                                .text_color(beat_color)
                                .whitespace_nowrap()
                                .child(beat_text),
                        )
                        .into_any_element()
                } else {
                    div()
                        .flex_1()
                        .text_sm()
                        .font_family("Menlo")
                        .text_color(palette.text_primary)
                        .child(projected.text)
                        .into_any_element()
                };

                rows.push(
                    div()
                        .id(("src-row", pane_idx * 100_000 + p_idx * 1000 + m_idx))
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
                            cx.listener(move |this, ev: &MouseDownEvent, window, cx| {
                                cx.stop_propagation();
                                if this.focused_pane != pane_idx {
                                    this.focus_pane(pane_idx, window, cx);
                                }
                                {
                                    let t = this.active_tab_mut();
                                    t.selection.part_idx = p_idx;
                                    t.selection.measure_idx = m_idx;
                                    t.selection.event_idx = Some(0);
                                }
                                if ev.click_count >= 2 {
                                    this.source_view_mode = false;
                                    this.source_editing_active = false;
                                    this.clear_system_origins();
                                    this.pending_scroll_to_selection = true;
                                    this.ribbon_open = true;
                                    this.refresh_app_menus(cx);
                                    this.reopen_inline_session(window, cx, true);
                                } else {
                                    if this.authoring_mode == AuthoringMode::VimStep {
                                        this.authoring_mode = AuthoringMode::LilyRelative;
                                        this.refresh_app_menus(cx);
                                    }
                                    this.source_editing_active = true;
                                    this.lyrics_mode = false;
                                    this.reopen_inline_session(window, cx, true);
                                }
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
                        .child(row_content)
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

    /// Renders cached A4 paginated print preview with live playback cursor and auto-page-turn bounds.
    pub(super) fn render_paginated_view_for_tab(
        &self,
        pane_idx: usize,
        _tab_idx: usize,
        pages: &[EngravedPage],
        playback_cursor: Option<(usize, RectSp)>,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme.palette();
        let b = bundle(self.locale);
        let preview_scale = 1.25f32;
        let origins_sink = self.pane_system_origins(pane_idx).clone();

        let page_cards: Vec<_> = pages
            .iter()
            .map(|page| {
                let page_w = px(page.width_pt * preview_scale);
                let page_h = px(page.height_pt * preview_scale);
                let title_serif = prefers_serif_latin(&page.title);
                let sys_nodes: Vec<_> = page
                    .systems
                    .iter()
                    .map(|(_, sys)| {
                        let jump_measure = sys.measure_range.start;
                        let elem_id = (
                            "a4-sys",
                            pane_idx * 100_000 + page.page_number * 1000 + sys.system_idx,
                        );
                        let sys_cursor = playback_cursor
                            .filter(|(idx, _)| *idx == sys.system_idx)
                            .map(|(_, rect)| rect);
                        div()
                            .id(elem_id)
                            .cursor_pointer()
                            .rounded_md()
                            .hover(|st| st.bg(palette.hover_bg))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(move |this, _, window, cx| {
                                    cx.stop_propagation();
                                    if this.focused_pane != pane_idx {
                                        this.focus_pane(pane_idx, window, cx);
                                    }
                                    {
                                        let t = this.active_tab_mut();
                                        t.selection.measure_idx = jump_measure;
                                        t.selection.event_idx = Some(0);
                                        t.range_anchor = None;
                                    }
                                    this.page_view_mode = false;
                                    this.clear_system_origins();
                                    this.pending_scroll_to_selection = true;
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
                                system: sys.clone(),
                                font_theme: page.font_theme,
                                palette,
                                px_per_sp: page.pt_per_sp * preview_scale,
                                active_measure_frame: None,
                                selected_measure_frames: Vec::new(),
                                active_note_id: None,
                                playback_cursor_sp: sys_cursor,
                                ghost_note: None,
                                drag_pitch_badge: None,
                                system_bounds_sink: origins_sink.clone(),
                            })
                    })
                    .collect();

                div()
                    .flex_none()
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

    pub(super) fn toggle_source_view(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.source_view_mode = !self.source_view_mode;
        self.source_editing_active = false;
        self.clear_system_origins();
        if self.source_view_mode {
            window.focus(&self.canvas_focus, cx);
        } else if self.ribbon_open && self.authoring_mode != AuthoringMode::VimStep {
            self.reopen_inline_session(window, cx, true);
        }
        self.refresh_app_menus(cx);
        cx.notify();
    }
}
