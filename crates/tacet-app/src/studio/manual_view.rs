use gpui::{div, prelude::*, px, Context};
use tacet_i18n::bundle;
use tacet_ui::{
    ChromeMetrics, ControlSize, IconButton, ListItem, ModalCard, RowDensity, SectionHeader,
    StyledRadiusExt, StyledTypographyExt, UiIcon, UiTheme,
};

use super::TacetStudio;

impl TacetStudio {
    pub(super) fn render_about_manual_modal(&self, cx: &mut Context<Self>) -> impl IntoElement {
        let colors = UiTheme::get(cx).colors;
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
                ListItem::new(("manual-ch", i), ch.title.as_str())
                    .density(RowDensity::Comfortable)
                    .eyebrow(ch.number.as_str())
                    .selected(selected)
                    .on_click(cx.listener(move |this, _, _, cx| {
                        cx.stop_propagation();
                        this.manual_chapter_idx = i;
                        cx.notify();
                    }))
            })
            .collect();

        let section_blocks: Vec<_> = chapter
            .sections
            .iter()
            .map(|sec| {
                let mut block = div().mt_4().flex().flex_col().gap_2().child(
                    div()
                        .ui_heading_sm()
                        .text_color(colors.text.primary)
                        .child(sec.heading.as_str()),
                );

                for p in &sec.paragraphs {
                    block = block.child(
                        div()
                            .ui_prose()
                            .text_color(colors.text.secondary)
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
                                .border_color(colors.border.subtle)
                                .flex()
                                .flex_row()
                                .items_start()
                                .gap_3()
                                .child(
                                    div()
                                        .w(px(184.0))
                                        .px_1p5()
                                        .py_0p5()
                                        .radius_xs()
                                        .bg(colors.surface.pill_bg)
                                        .ui_code_line(lhs.as_str())
                                        .text_color(colors.text.accent)
                                        .child(lhs.as_str()),
                                )
                                .child(
                                    div()
                                        .flex_1()
                                        .ui_prose()
                                        .text_color(colors.text.primary)
                                        .child(rhs.as_str()),
                                )
                        })
                        .collect();

                    block = block.child(
                        div()
                            .mt_1()
                            .radius_md()
                            .bg(colors.surface.chrome_bg)
                            .border_1()
                            .border_color(colors.border.default)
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
                                .ui_code_line(line)
                                .text_color(if line.trim_start().starts_with('#') {
                                    colors.text.muted
                                } else {
                                    colors.text.primary
                                })
                                .child(if line.is_empty() { " " } else { line })
                        })
                        .collect();
                    block = block.child(
                        div()
                            .mt_1()
                            .p_3()
                            .radius_md()
                            .bg(colors.surface.chrome_bg)
                            .border_1()
                            .border_color(colors.border.default)
                            .flex()
                            .flex_col()
                            .gap_0p5()
                            .children(code_lines),
                    );
                }

                block
            })
            .collect();

        ModalCard::new("about-manual-card")
            .max_width(ChromeMetrics::MANUAL_MODAL_MAX_W)
            .height(ChromeMetrics::MANUAL_MODAL_H)
            .row_layout(true)
            .paper_surface(true)
            .on_dismiss(cx.listener(|this, _, window, cx| {
                this.about_manual_open = false;
                window.focus(&this.canvas_focus, cx);
                cx.notify();
            }))
            // Left Table-of-Contents & About Identity Rail
            .child(
                div()
                    .id("manual-toc-rail")
                    .w(px(ChromeMetrics::MANUAL_TOC_W))
                    .h_full()
                    .p_4()
                    .radius_left_inner_lg()
                    .bg(colors.surface.sidebar_bg)
                    .border_r_1()
                    .border_color(colors.border.default)
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_1()
                    .child(
                        div()
                            .pb_3()
                            .mb_2()
                            .border_b_1()
                            .border_color(colors.border.default)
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
                                            .ui_heading_lg()
                                            .text_color(colors.text.primary)
                                            .child("Tacet"),
                                    )
                                    .child(
                                        div()
                                            .ui_mono_caption()
                                            .text_color(colors.text.accent)
                                            .child(format!("v{}", env!("CARGO_PKG_VERSION"))),
                                    ),
                            )
                            .child(
                                div()
                                    .ui_caption()
                                    .text_color(colors.text.muted)
                                    .child(b.meta.about_subtitle.as_str()),
                            ),
                    )
                    .child(SectionHeader::new(b.meta.manual_toc_heading.as_str()).top_margin(false))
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
                            .border_color(colors.border.default)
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
                                            .ui_micro()
                                            .font_weight(gpui::FontWeight::SEMIBOLD)
                                            .text_color(colors.text.accent)
                                            .child(chapter.number.as_str()),
                                    )
                                    .child(
                                        div()
                                            .ui_heading_xl()
                                            .text_color(colors.text.primary)
                                            .child(chapter.title.as_str()),
                                    )
                                    .child(
                                        div()
                                            .ui_caption()
                                            .text_color(colors.text.muted)
                                            .child(chapter.subtitle.as_str()),
                                    ),
                            )
                            .child(
                                IconButton::new("btn-close-manual", UiIcon::Close)
                                    .size(ControlSize::Sm)
                                    .on_click(cx.listener(|this, _, window, cx| {
                                        cx.stop_propagation();
                                        this.about_manual_open = false;
                                        window.focus(&this.canvas_focus, cx);
                                        cx.notify();
                                    })),
                            ),
                    )
                    .children(section_blocks),
            )
    }
}
