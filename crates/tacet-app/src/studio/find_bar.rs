//! `⌘F` Find in Score floating search bar across lyrics, chord symbols, rehearsal/navigation
//! marks, measure numbers, and projected dialect note phrases.

use std::collections::HashSet;

use gpui::{div, prelude::*, px, Context, MouseButton, Window};
use tacet_authoring_api::{DialectContext, TextDialect};
use tacet_i18n::bundle;
use tacet_ir::ScoreDocument;

use crate::studio::TacetStudio;
use crate::ui_icons::{ui_icon, UiIcon};

/// A single matched location inside a `ScoreDocument`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScoreSearchHit {
    pub part_idx: usize,
    pub measure_idx: usize,
    pub event_idx: Option<usize>,
    pub summary: String,
}

/// Deterministically searches `doc` for `raw_query` in `(measure_idx, part_idx)` reading order,
/// matching lyrics, chord symbols, rehearsal marks, navigation marks, measure numbers, and
/// projected dialect tokens (deduplicated per `(part_idx, measure_idx)`).
pub fn search_score_document(
    doc: &ScoreDocument,
    raw_query: &str,
    dialect: Option<&dyn TextDialect>,
    downstream_comp: bool,
) -> Vec<ScoreSearchHit> {
    let q = raw_query.trim().to_lowercase();
    if q.is_empty() {
        return Vec::new();
    }
    let bar_query_num: Option<u32> = q
        .strip_prefix('m')
        .unwrap_or(&q)
        .trim()
        .parse::<u32>()
        .ok()
        .filter(|&n| n >= 1);

    let mut hits = Vec::new();
    let mut seen: HashSet<(usize, usize)> = HashSet::new();
    let measure_count = doc.measure_count();

    for m_idx in 0..measure_count {
        for (p_idx, part) in doc.parts.iter().enumerate() {
            let Some(measure) = part.measures.get(m_idx) else {
                continue;
            };
            let mut matched_summary: Option<String> = None;

            // 1. Lyrics
            if matched_summary.is_none() {
                if let Some(lyric) = measure
                    .lyrics
                    .iter()
                    .find(|l| l.text.to_lowercase().contains(&q))
                {
                    matched_summary = Some(format!("M{} · \"{}\"", measure.number, lyric.text));
                }
            }
            // 2. Chord symbols
            if matched_summary.is_none() {
                if let Some(chord) = measure
                    .chords
                    .iter()
                    .find(|c| c.text.to_lowercase().contains(&q))
                {
                    matched_summary = Some(format!("M{} · {}", measure.number, chord.text));
                }
            }
            // 3. Rehearsal mark
            if matched_summary.is_none() {
                if let Some(ref reh) = measure.rehearsal_mark {
                    if reh.to_lowercase().contains(&q) {
                        matched_summary = Some(format!("M{} · [{reh}]", measure.number));
                    }
                }
            }
            // 4. Navigation marks
            if matched_summary.is_none() {
                for &nav in &measure.navigation {
                    let hay = format!("{} {}", nav.display_label().to_lowercase(), nav.as_str());
                    if hay.contains(&q) {
                        matched_summary =
                            Some(format!("M{} · {}", measure.number, nav.display_label()));
                        break;
                    }
                }
            }
            // 5. Measure number (part 0 only to avoid redundant hits per staff)
            if matched_summary.is_none() && p_idx == 0 && bar_query_num == Some(measure.number) {
                matched_summary = Some(format!("M{}", measure.number));
            }
            // 6. Projected dialect tokens (notes / rhythm phrases)
            if matched_summary.is_none() {
                if let Some(d) = dialect {
                    let ctx = DialectContext::from_document(doc, p_idx, m_idx, 0, downstream_comp);
                    let proj = d.project_measure(&ctx, measure, doc, 0);
                    if proj.text.to_lowercase().contains(&q) {
                        matched_summary = Some(format!("M{} · {}", measure.number, proj.text));
                    }
                }
            }

            if let Some(summary) = matched_summary {
                if seen.insert((p_idx, m_idx)) {
                    hits.push(ScoreSearchHit {
                        part_idx: p_idx,
                        measure_idx: m_idx,
                        event_idx: Some(0),
                        summary,
                    });
                }
            }
        }
    }
    hits
}

impl TacetStudio {
    /// Opens or focuses the `⌘F` Find in Score floating bar.
    pub(crate) fn open_find_in_score(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find_open = true;
        self.tab_context_menu = None;
        self.tab_overflow_open = None;
        self.breadcrumb_popover = None;
        let theme = self.theme;
        let placeholder = bundle(self.locale).workbench.find_placeholder.clone();
        let mut focus_fh = None;
        self.find_input.update(cx, |inp, cx| {
            inp.theme = theme;
            inp.monospace = false;
            inp.pipe_advances_measure = false;
            inp.set_placeholder(placeholder, cx);
            let len = inp.content.len();
            inp.selected_range = 0..len;
            focus_fh = Some(inp.focus_handle.clone());
        });
        let q = self.find_input.read(cx).content.to_string();
        if !q.is_empty() {
            self.recompute_find_matches(&q);
        }
        if let Some(fh) = focus_fh {
            window.focus(&fh, cx);
        }
        cx.notify();
    }

    pub(crate) fn close_find_in_score(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        self.find_open = false;
        window.focus(&self.canvas_focus, cx);
        cx.notify();
    }

    pub(crate) fn recompute_find_matches(&mut self, query: &str) {
        let dialect = self.active_text_dialect();
        let comp = self.downstream_compensation;
        let doc = &self.active_tab().document;
        self.find_matches = search_score_document(doc, query, dialect.as_deref(), comp);
        if self.find_matches.is_empty() {
            self.find_active_idx = 0;
        } else {
            self.find_active_idx = self.find_active_idx.min(self.find_matches.len() - 1);
        }
    }

    pub(crate) fn update_find_query(
        &mut self,
        query: &str,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        self.recompute_find_matches(query);
        self.find_active_idx = 0;
        if let Some(hit) = self.find_matches.first().cloned() {
            self.jump_to_find_hit(&hit, window, cx);
        } else {
            cx.notify();
        }
    }

    pub(crate) fn find_next_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find_matches.is_empty() {
            let q = self.find_input.read(cx).content.to_string();
            self.recompute_find_matches(&q);
        }
        if self.find_matches.is_empty() {
            return;
        }
        self.find_active_idx = (self.find_active_idx + 1) % self.find_matches.len();
        let hit = self.find_matches[self.find_active_idx].clone();
        self.jump_to_find_hit(&hit, window, cx);
    }

    pub(crate) fn find_prev_match(&mut self, window: &mut Window, cx: &mut Context<Self>) {
        if self.find_matches.is_empty() {
            let q = self.find_input.read(cx).content.to_string();
            self.recompute_find_matches(&q);
        }
        if self.find_matches.is_empty() {
            return;
        }
        self.find_active_idx = if self.find_active_idx == 0 {
            self.find_matches.len() - 1
        } else {
            self.find_active_idx - 1
        };
        let hit = self.find_matches[self.find_active_idx].clone();
        self.jump_to_find_hit(&hit, window, cx);
    }

    fn jump_to_find_hit(
        &mut self,
        hit: &ScoreSearchHit,
        window: &mut Window,
        cx: &mut Context<Self>,
    ) {
        {
            let tab = self.active_tab_mut();
            tab.range_anchor = None;
            tab.selection.part_idx = hit.part_idx;
            tab.selection.measure_idx = hit.measure_idx;
            tab.selection.event_idx = hit.event_idx;
        }
        self.clamp_active_selection();
        self.pending_scroll_to_selection = true;
        self.sync_active_ribbon_from_ir(window, cx);
        cx.notify();
    }

    /// Renders the sleek unified top-right `⌘F` Find in Score floating search bar.
    pub(super) fn render_find_in_score_bar(
        &self,
        window: &Window,
        cx: &mut Context<Self>,
    ) -> impl IntoElement {
        let palette = self.theme.palette();
        let b = bundle(self.locale);
        let input_state = self.find_input.read(cx);
        let q = input_state.content.to_string();
        let input_focused = input_state.focus_handle.is_focused(window);
        let counter_text = if q.trim().is_empty() {
            String::new()
        } else if self.find_matches.is_empty() {
            b.workbench.find_no_results.clone()
        } else {
            format!("{} / {}", self.find_active_idx + 1, self.find_matches.len())
        };
        let has_hits = !self.find_matches.is_empty();
        let active_summary = self
            .find_matches
            .get(self.find_active_idx)
            .map(|h| h.summary.clone());

        div()
            .id("find-in-score-bar")
            .absolute()
            .top(if self.focus_mode { px(16.0) } else { px(68.0) })
            .right(px(20.0))
            .w(px(388.0))
            .rounded_lg()
            .bg(palette.popover_bg)
            .border_1()
            .border_color(if input_focused {
                palette.accent.opacity(0.6)
            } else {
                palette.border
            })
            .shadow_lg()
            .overflow_hidden()
            .flex()
            .flex_col()
            .on_mouse_down(
                MouseButton::Left,
                cx.listener(|_, _, _, cx| cx.stop_propagation()),
            )
            .child(
                div()
                    .w_full()
                    .h(px(36.0))
                    .px_2p5()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .child(
                        div()
                            .flex_none()
                            .text_color(if has_hits {
                                palette.accent
                            } else {
                                palette.text_muted
                            })
                            .child(ui_icon(UiIcon::Search, 14.0)),
                    )
                    .child(self.find_input.clone())
                    .when(!counter_text.is_empty(), |el| {
                        el.child(
                            div()
                                .flex_none()
                                .h(px(20.0))
                                .px_1p5()
                                .rounded(px(4.0))
                                .bg(if has_hits {
                                    palette.pill_bg.opacity(0.75)
                                } else {
                                    palette.warn_fg.opacity(0.14)
                                })
                                .flex()
                                .items_center()
                                .justify_center()
                                .text_size(px(11.5))
                                .line_height(px(12.0))
                                .whitespace_nowrap()
                                .text_color(if has_hits {
                                    palette.text_muted
                                } else {
                                    palette.warn_fg
                                })
                                .child(counter_text),
                        )
                    })
                    .child(div().flex_none().w(px(1.0)).h(px(16.0)).bg(palette.border))
                    .child(
                        div()
                            .id("find-prev-btn")
                            .flex_none()
                            .w(px(24.0))
                            .h(px(24.0))
                            .rounded(px(5.0))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(palette.text_muted)
                            .hover(|st| st.bg(palette.hover_bg).text_color(palette.text_primary))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.find_prev_match(window, cx);
                                }),
                            )
                            .child(ui_icon(UiIcon::ChevronUp, 13.0)),
                    )
                    .child(
                        div()
                            .id("find-next-btn")
                            .flex_none()
                            .w(px(24.0))
                            .h(px(24.0))
                            .rounded(px(5.0))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(palette.text_muted)
                            .hover(|st| st.bg(palette.hover_bg).text_color(palette.text_primary))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.find_next_match(window, cx);
                                }),
                            )
                            .child(ui_icon(UiIcon::ChevronDown, 13.0)),
                    )
                    .child(
                        div()
                            .id("find-close-btn")
                            .flex_none()
                            .w(px(24.0))
                            .h(px(24.0))
                            .rounded(px(5.0))
                            .cursor_pointer()
                            .flex()
                            .items_center()
                            .justify_center()
                            .text_color(palette.text_muted)
                            .hover(|st| st.bg(palette.hover_bg).text_color(palette.text_primary))
                            .on_mouse_down(
                                MouseButton::Left,
                                cx.listener(|this, _, window, cx| {
                                    cx.stop_propagation();
                                    this.close_find_in_score(window, cx);
                                }),
                            )
                            .child(ui_icon(UiIcon::Close, 12.0)),
                    ),
            )
            .when_some(active_summary, |el, summary| {
                el.child(
                    div()
                        .w_full()
                        .h(px(24.0))
                        .px_2p5()
                        .border_t_1()
                        .border_color(palette.border.opacity(0.8))
                        .flex()
                        .flex_row()
                        .items_center()
                        .justify_between()
                        .gap_2()
                        .text_size(px(11.5))
                        .line_height(px(14.0))
                        .text_color(palette.text_muted)
                        .child(div().flex_1().truncate().child(summary))
                        .child(
                            div()
                                .flex_none()
                                .text_color(palette.text_muted.opacity(0.75))
                                .child("↵ · ⇧↵"),
                        ),
                )
            })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tacet_dialects::LilyRelativeDialect;
    use tacet_ir::{AnchoredChordSymbol, LyricToken};

    #[test]
    fn find_in_score_matches_lyrics_chords_rehearsals_measures_and_notes() {
        let mut doc = ScoreDocument::sample_ode_to_joy();
        doc.parts[0].measures[1].rehearsal_mark = Some("Chorus".to_owned());
        doc.parts[0].measures[2]
            .lyrics
            .push(LyricToken::new(0, "春眠", false, 1));
        doc.parts[0].measures[3].chords.push(AnchoredChordSymbol {
            beat_offset: num_rational::Ratio::new(0, 1),
            text: "Gbmaj7".to_owned(),
        });

        let dialect = LilyRelativeDialect;

        let lyric_hits = search_score_document(&doc, "春眠", Some(&dialect), true);
        assert_eq!(lyric_hits.len(), 1);
        assert_eq!(lyric_hits[0].measure_idx, 2);

        let chord_hits = search_score_document(&doc, "gbmaj7", Some(&dialect), true);
        assert_eq!(chord_hits.len(), 1);
        assert_eq!(chord_hits[0].measure_idx, 3);

        let reh_hits = search_score_document(&doc, "chorus", Some(&dialect), true);
        assert_eq!(reh_hits.len(), 1);
        assert_eq!(reh_hits[0].measure_idx, 1);

        let bar_hits = search_score_document(&doc, "M4", None, true);
        assert_eq!(bar_hits.len(), 1);
        assert_eq!(bar_hits[0].measure_idx, 3);

        let note_hits = search_score_document(&doc, "e", Some(&dialect), true);
        assert!(!note_hits.is_empty());
    }
}
