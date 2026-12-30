use gpui::{div, prelude::*, px, Context, MouseButton};
use tacet_i18n::bundle;

use super::TacetStudio;

impl TacetStudio {
    pub(super) fn render_about_manual_modal(&self, cx: &mut Context<Self>) -> impl IntoElement {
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
                            .rounded_l(px(11.0))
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
}
