use gpui::{div, prelude::*, AnyElement, App, FontWeight, SharedString, Window};

use crate::theme::UiTheme;
use crate::tokens::StyledTypographyExt;

/// Uppercase / subtle grouping heading for sidebar sections and floating pickers.
#[derive(IntoElement)]
pub struct SectionHeader {
    title: SharedString,
    top_margin: bool,
    trailing: Vec<AnyElement>,
}

impl SectionHeader {
    pub fn new(title: impl Into<SharedString>) -> Self {
        Self {
            title: title.into(),
            top_margin: true,
            trailing: Vec::new(),
        }
    }

    pub fn top_margin(mut self, top_margin: bool) -> Self {
        self.top_margin = top_margin;
        self
    }

    pub fn trailing(mut self, el: impl IntoElement) -> Self {
        self.trailing.push(el.into_any_element());
        self
    }
}

impl RenderOnce for SectionHeader {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = UiTheme::get(cx).colors;
        let has_trailing = !self.trailing.is_empty();

        div()
            .w_full()
            .when(self.top_margin, |el| el.mt_3().mb_1())
            .when(!self.top_margin, |el| el.py_0p5())
            .px_2()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_1()
            .child(
                div()
                    .flex_1()
                    .truncate()
                    .ui_micro()
                    .font_weight(FontWeight::SEMIBOLD)
                    .text_color(colors.text.muted)
                    .child(self.title),
            )
            .when(has_trailing, |el| {
                el.child(
                    div()
                        .flex_none()
                        .flex()
                        .flex_row()
                        .items_center()
                        .gap_0p5()
                        .children(self.trailing),
                )
            })
    }
}
