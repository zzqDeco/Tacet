use gpui::{div, prelude::*, px, AnyElement, App, ElementId, FontWeight, SharedString, Window};

use crate::icons::{ui_icon, IconSize, UiIcon};
use crate::theme::UiTheme;
use crate::tokens::{ChromeMetrics, StyledTypographyExt};

/// Non-destructive `26px` chrome notification banner (used for external disk conflict alerts).
#[derive(IntoElement)]
pub struct BannerStrip {
    id: ElementId,
    message: SharedString,
    actions: Vec<AnyElement>,
}

impl BannerStrip {
    pub fn warning(id: impl Into<ElementId>, message: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            message: message.into(),
            actions: Vec::new(),
        }
    }

    pub fn action(mut self, action: impl IntoElement) -> Self {
        self.actions.push(action.into_any_element());
        self
    }
}

impl RenderOnce for BannerStrip {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = UiTheme::get(cx).colors;

        div()
            .id(self.id)
            .w_full()
            .h(px(ChromeMetrics::BANNER_HEIGHT))
            .px_3()
            .bg(colors.semantic.warn_bg)
            .border_b_1()
            .border_color(colors.semantic.warn_border)
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .ui_caption()
                    .font_weight(FontWeight::MEDIUM)
                    .text_color(colors.semantic.warn_fg)
                    .child(ui_icon(UiIcon::AlertTriangle, IconSize::Sm))
                    .child(self.message),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .children(self.actions),
            )
    }
}
