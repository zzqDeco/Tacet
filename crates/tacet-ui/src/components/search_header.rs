use gpui::{div, prelude::*, px, AnyElement, App, Window};

use crate::components::badge::{BadgeTone, PillBadge};
use crate::icons::{ui_icon, IconSize, UiIcon};
use crate::theme::UiTheme;
use crate::tokens::ChromeMetrics;

enum SearchLeading {
    Icon(UiIcon, IconSize, bool),
    PrefixPill(&'static str),
}

/// Unified flush embedded search header shared across Command Palette (`44px`) and Find Bar (`36px`).
#[derive(IntoElement)]
pub struct SearchHeader {
    leading: Option<SearchLeading>,
    input: AnyElement,
    trailing: Vec<AnyElement>,
    height: f32,
    pad_x: f32,
    gap: f32,
    bottom_border: bool,
}

impl SearchHeader {
    pub fn new(input: impl IntoElement) -> Self {
        Self {
            leading: None,
            input: input.into_any_element(),
            trailing: Vec::new(),
            height: ChromeMetrics::PALETTE_HEADER_H,
            pad_x: 14.0,
            gap: 10.0,
            bottom_border: false,
        }
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = height;
        self
    }

    pub fn pad_x(mut self, pad_x: f32) -> Self {
        self.pad_x = pad_x;
        self
    }

    pub fn gap(mut self, gap: f32) -> Self {
        self.gap = gap;
        self
    }

    pub fn bottom_border(mut self, show: bool) -> Self {
        self.bottom_border = show;
        self
    }

    pub fn leading_icon(mut self, icon: UiIcon, size: IconSize, accented: bool) -> Self {
        self.leading = Some(SearchLeading::Icon(icon, size, accented));
        self
    }

    pub fn leading_prefix_pill(mut self, prefix: &'static str) -> Self {
        self.leading = Some(SearchLeading::PrefixPill(prefix));
        self
    }

    pub fn trailing(mut self, el: impl IntoElement) -> Self {
        self.trailing.push(el.into_any_element());
        self
    }
}

impl RenderOnce for SearchHeader {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = UiTheme::get(cx).colors;

        let leading_el = self.leading.map(|lead| match lead {
            SearchLeading::Icon(icon, sz, accented) => div()
                .flex_none()
                .text_color(if accented {
                    colors.text.accent
                } else {
                    colors.text.muted
                })
                .child(ui_icon(icon, sz))
                .into_any_element(),
            SearchLeading::PrefixPill(prefix) => PillBadge::new(prefix)
                .tone(BadgeTone::Accent)
                .into_any_element(),
        });

        div()
            .w_full()
            .h(px(self.height))
            .px(px(self.pad_x))
            .when(self.bottom_border, |el| {
                el.border_b_1().border_color(colors.border.subtle)
            })
            .flex()
            .flex_row()
            .items_center()
            .gap(px(self.gap))
            .when_some(leading_el, |el, lead| el.child(lead))
            .child(self.input)
            .children(self.trailing)
    }
}
