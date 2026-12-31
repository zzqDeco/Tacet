use gpui::{
    div, prelude::*, px, App, ElementId, FontWeight, MouseButton, MouseDownEvent, SharedString,
    Window,
};

use crate::components::MouseDownCallback;
use crate::icons::{ui_icon, IconSize, UiIcon};
use crate::theme::UiTheme;
use crate::tokens::{ControlSize, StyledRadiusExt, StyledTypographyExt};

/// Standardized workbench chrome icon button (`26×26` Md or `22×22` Sm) with concentric `6px`
/// corners, active accent state, optional leading count label, and left/right click handlers.
#[derive(IntoElement)]
pub struct IconButton {
    id: ElementId,
    icon: UiIcon,
    size: ControlSize,
    icon_size: Option<IconSize>,
    active: bool,
    disabled: bool,
    leading_label: Option<SharedString>,
    on_click: Option<MouseDownCallback>,
    on_right_click: Option<MouseDownCallback>,
}

impl IconButton {
    pub fn new(id: impl Into<ElementId>, icon: UiIcon) -> Self {
        Self {
            id: id.into(),
            icon,
            size: ControlSize::Md,
            icon_size: None,
            active: false,
            disabled: false,
            leading_label: None,
            on_click: None,
            on_right_click: None,
        }
    }

    pub fn size(mut self, size: ControlSize) -> Self {
        self.size = size;
        self
    }

    pub fn icon_size(mut self, size: IconSize) -> Self {
        self.icon_size = Some(size);
        self
    }

    pub fn active(mut self, active: bool) -> Self {
        self.active = active;
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn leading_label(mut self, label: impl Into<SharedString>) -> Self {
        self.leading_label = Some(label.into());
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

impl RenderOnce for IconButton {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = UiTheme::get(cx).colors;
        let dim = self.size.px_size();
        let icon_sz = self.icon_size.unwrap_or(match self.size {
            ControlSize::Sm => IconSize::Sm,
            ControlSize::Md => IconSize::Md,
        });
        let has_label = self.leading_label.is_some();

        let base = div()
            .id(self.id)
            .flex_none()
            .h(px(dim))
            .when(has_label, |el| el.min_w(px(dim)).px_1p5())
            .when(!has_label, |el| el.w(px(dim)))
            .radius_sm()
            .flex()
            .flex_row()
            .items_center()
            .justify_center()
            .gap_1()
            .bg(if self.active {
                colors.interactive.selected_bg
            } else {
                gpui::transparent_black()
            })
            .text_color(if self.disabled {
                colors.text.disabled
            } else if self.active {
                colors.interactive.selected_fg
            } else {
                colors.text.muted
            })
            .when(!self.disabled, |el| {
                el.cursor_pointer().hover(move |st| {
                    st.bg(colors.interactive.hover_bg)
                        .text_color(colors.text.primary)
                })
            });

        let base = match self.on_click {
            Some(cb) if !self.disabled => {
                base.on_mouse_down(MouseButton::Left, move |ev, w, cx| {
                    cb(ev, w, cx);
                })
            }
            _ => base,
        };
        let base = match self.on_right_click {
            Some(cb) if !self.disabled => {
                base.on_mouse_down(MouseButton::Right, move |ev, w, cx| {
                    cb(ev, w, cx);
                })
            }
            _ => base,
        };

        base.when_some(self.leading_label, |el, lbl| {
            el.child(div().ui_micro().child(lbl))
        })
        .child(ui_icon(self.icon, icon_sz))
    }
}

/// Visual priority for compact chrome banner action buttons (e.g. Disk Conflict Reload / Keep).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ActionChipVariant {
    Primary,
    #[default]
    Secondary,
}

/// Compact text action chip used strictly inside non-editing chrome banners (never score editing).
#[derive(IntoElement)]
pub struct ActionChipButton {
    id: ElementId,
    label: SharedString,
    variant: ActionChipVariant,
    on_click: Option<MouseDownCallback>,
}

impl ActionChipButton {
    pub fn primary(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            variant: ActionChipVariant::Primary,
            on_click: None,
        }
    }

    pub fn secondary(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            variant: ActionChipVariant::Secondary,
            on_click: None,
        }
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for ActionChipButton {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = UiTheme::get(cx).colors;
        let base = div()
            .id(self.id)
            .flex_none()
            .px_2()
            .py_0p5()
            .radius_xs()
            .cursor_pointer()
            .ui_micro()
            .when(self.variant == ActionChipVariant::Primary, |el| {
                el.bg(colors.text.accent)
                    .text_color(colors.text.on_accent)
                    .font_weight(FontWeight::SEMIBOLD)
            })
            .when(self.variant == ActionChipVariant::Secondary, |el| {
                el.border_1()
                    .border_color(colors.border.default)
                    .text_color(colors.text.primary)
                    .hover(move |st| st.bg(colors.interactive.hover_bg))
            });

        let base = match self.on_click {
            Some(cb) => base.on_mouse_down(MouseButton::Left, move |ev, w, cx| cb(ev, w, cx)),
            None => base,
        };

        base.child(self.label)
    }
}
