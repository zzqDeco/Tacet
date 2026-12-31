use gpui::{
    div, prelude::*, px, AnyElement, App, ElementId, FontWeight, MouseButton, MouseDownEvent,
    SharedString, Window,
};

use crate::components::MouseDownCallback;
use crate::icons::{ui_icon, IconSize, UiIcon};
use crate::theme::UiTheme;
use crate::tokens::{RowDensity, StyledRadiusExt, StyledTypographyExt};

/// Unified selectable list row shared across Command Palette, Sidebar, Context Menus,
/// Tab Overflow, Breadcrumb Popovers, and About Manual TOC.
///
/// Enforces one consistent visual contract everywhere:
/// - `RADIUS_SM (6px)` corners (concentric inside `RADIUS_MD (10px)` popovers & `RADIUS_LG (12px)` modals)
/// - Hover uses `interactive.hover_bg`; Active/Selected uses `interactive.selected_bg`
#[derive(IntoElement)]
pub struct ListItem {
    id: ElementId,
    label: SharedString,
    subtitle: Option<SharedString>,
    eyebrow: Option<SharedString>,
    density: RowDensity,
    selected: bool,
    selected_accent_text: bool,
    disabled: bool,
    italic: bool,
    bold_label: bool,
    muted_label: bool,
    accent_label: bool,
    indent_px: Option<f32>,
    leading_icon: Option<(UiIcon, IconSize)>,
    leading_element: Option<AnyElement>,
    trailing: Vec<AnyElement>,
    on_click: Option<MouseDownCallback>,
    on_right_click: Option<MouseDownCallback>,
}

impl ListItem {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            subtitle: None,
            eyebrow: None,
            density: RowDensity::Compact,
            selected: false,
            selected_accent_text: true,
            disabled: false,
            italic: false,
            bold_label: false,
            muted_label: false,
            accent_label: false,
            indent_px: None,
            leading_icon: None,
            leading_element: None,
            trailing: Vec::new(),
            on_click: None,
            on_right_click: None,
        }
    }

    pub fn density(mut self, density: RowDensity) -> Self {
        self.density = density;
        self
    }

    pub fn selected(mut self, selected: bool) -> Self {
        self.selected = selected;
        self
    }

    /// Controls whether `selected` tints the primary label with `accent` (`true` for sidebar/menus)
    /// or keeps `text.primary` (`false` for Command Palette search rows).
    pub fn selected_accent_text(mut self, accent_text: bool) -> Self {
        self.selected_accent_text = accent_text;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn italic(mut self, italic: bool) -> Self {
        self.italic = italic;
        self
    }

    pub fn bold_label(mut self, bold: bool) -> Self {
        self.bold_label = bold;
        self
    }

    pub fn muted_label(mut self, muted: bool) -> Self {
        self.muted_label = muted;
        self
    }

    pub fn accent_label(mut self, accent: bool) -> Self {
        self.accent_label = accent;
        self
    }

    pub fn indent_px(mut self, px_val: f32) -> Self {
        self.indent_px = Some(px_val);
        self
    }

    pub fn leading_icon(mut self, icon: UiIcon, size: IconSize) -> Self {
        self.leading_icon = Some((icon, size));
        self
    }

    pub fn leading_element(mut self, el: impl IntoElement) -> Self {
        self.leading_element = Some(el.into_any_element());
        self
    }

    /// Inline secondary metadata displayed beside the primary label (e.g. file path in Quick Open).
    pub fn subtitle(mut self, subtitle: impl Into<SharedString>) -> Self {
        let s = subtitle.into();
        if !s.is_empty() {
            self.subtitle = Some(s);
        }
        self
    }

    /// Optional stacked small label above the primary label (e.g. "Chapter 1" in About Manual TOC).
    pub fn eyebrow(mut self, eyebrow: impl Into<SharedString>) -> Self {
        let s = eyebrow.into();
        if !s.is_empty() {
            self.eyebrow = Some(s);
        }
        self
    }

    pub fn trailing(mut self, el: impl IntoElement) -> Self {
        self.trailing.push(el.into_any_element());
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }

    pub fn on_right_click(
        mut self,
        handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_right_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for ListItem {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = UiTheme::get(cx).colors;

        let label_color = if self.disabled {
            colors.text.disabled
        } else if self.accent_label || (self.selected && self.selected_accent_text) {
            colors.interactive.selected_fg
        } else if self.muted_label {
            colors.text.muted
        } else {
            colors.text.primary
        };

        let icon_color = if self.disabled {
            colors.text.disabled
        } else if self.selected {
            colors.interactive.selected_fg
        } else {
            colors.text.subtle
        };

        let label_weight = if self.bold_label || (self.selected && self.selected_accent_text) {
            FontWeight::SEMIBOLD
        } else if self.selected {
            FontWeight::MEDIUM
        } else {
            FontWeight::NORMAL
        };

        let is_comfortable = self.density == RowDensity::Comfortable;
        let has_eyebrow = self.eyebrow.is_some();

        let row = div()
            .id(self.id)
            .w_full()
            .when_some(self.indent_px, |el, left| el.pl(px(left)).pr_2())
            .when(self.indent_px.is_none(), |el| el.px_2p5())
            .when(is_comfortable, |el| el.py_1p5())
            .when(!is_comfortable, |el| el.py_1())
            .radius_sm()
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_2()
            .bg(if self.selected {
                colors.interactive.selected_bg
            } else {
                gpui::transparent_black()
            })
            .when(!self.disabled, |el| {
                el.cursor_pointer()
                    .hover(move |st| st.bg(colors.interactive.hover_bg))
            });

        let row = match self.on_click {
            Some(cb) if !self.disabled => row.on_mouse_down(MouseButton::Left, move |ev, w, cx| {
                cb(ev, w, cx);
            }),
            _ => row,
        };
        let row = match self.on_right_click {
            Some(cb) if !self.disabled => {
                row.on_mouse_down(MouseButton::Right, move |ev, w, cx| {
                    cb(ev, w, cx);
                })
            }
            _ => row,
        };

        let text_content = if let Some(eyebrow) = self.eyebrow {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_col()
                .gap_0p5()
                .child(
                    div()
                        .ui_micro()
                        .text_color(if self.selected {
                            colors.interactive.selected_fg
                        } else {
                            colors.text.muted
                        })
                        .child(eyebrow),
                )
                .child(
                    div()
                        .truncate()
                        .ui_caption()
                        .font_weight(label_weight)
                        .text_color(if self.selected {
                            colors.text.primary
                        } else {
                            colors.text.muted
                        })
                        .child(self.label),
                )
                .into_any_element()
        } else {
            div()
                .flex_1()
                .min_w_0()
                .flex()
                .flex_row()
                .items_baseline()
                .gap_2()
                .child(
                    div()
                        .truncate()
                        .when(is_comfortable, |el| el.ui_body())
                        .when(!is_comfortable, |el| el.ui_caption())
                        .when(self.italic, |el| el.italic())
                        .font_weight(label_weight)
                        .text_color(label_color)
                        .child(self.label),
                )
                .when_some(self.subtitle, |el, sub| {
                    el.child(
                        div()
                            .truncate()
                            .ui_caption()
                            .text_color(colors.text.muted)
                            .child(sub),
                    )
                })
                .into_any_element()
        };

        let leading_block = div()
            .flex_1()
            .min_w_0()
            .flex()
            .flex_row()
            .when(has_eyebrow, |el| el.items_start())
            .when(!has_eyebrow, |el| el.items_center())
            .gap_2()
            .when_some(self.leading_element, |el, lead| el.child(lead))
            .when_some(self.leading_icon, |el, (icon, sz)| {
                el.child(
                    div()
                        .flex_none()
                        .text_color(icon_color)
                        .child(ui_icon(icon, sz)),
                )
            })
            .child(text_content);

        let has_trailing = !self.trailing.is_empty();
        row.child(leading_block).when(has_trailing, |el| {
            el.child(
                div()
                    .flex_none()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_1p5()
                    .children(self.trailing),
            )
        })
    }
}
