use gpui::{
    div, prelude::*, px, AnyElement, App, ElementId, FontWeight, MouseButton, MouseDownEvent,
    SharedString, Window,
};

use crate::components::MouseDownCallback;
use crate::theme::UiTheme;
use crate::tokens::{ChromeMetrics, StyledRadiusExt, StyledTypographyExt};

/// Semantic foreground tone for `StatusItem` segments inside the bottom status bar.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StatusTone {
    #[default]
    Muted,
    Primary,
    Accent,
    Warning,
    Danger,
    Playback,
}

/// Thin `1px` vertical visual divider used inside chrome bars (`StatusBarShell`, `FindBar`).
#[derive(IntoElement)]
pub struct ChromeDivider {
    height_px: f32,
}

impl ChromeDivider {
    pub fn vertical(height_px: f32) -> Self {
        Self { height_px }
    }
}

impl RenderOnce for ChromeDivider {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = UiTheme::get(cx).colors;
        div()
            .flex_none()
            .w(px(1.0))
            .h(px(self.height_px))
            .bg(colors.border.default)
    }
}

/// Whisper-quiet `24px` workbench status footer shell with left and right content zones.
#[derive(IntoElement, Default)]
pub struct StatusBarShell {
    left: Vec<AnyElement>,
    right: Vec<AnyElement>,
}

impl StatusBarShell {
    pub fn new() -> Self {
        Self::default()
    }

    pub fn left(mut self, el: impl IntoElement) -> Self {
        self.left.push(el.into_any_element());
        self
    }

    pub fn right(mut self, el: impl IntoElement) -> Self {
        self.right.push(el.into_any_element());
        self
    }
}

impl RenderOnce for StatusBarShell {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = UiTheme::get(cx).colors;
        div()
            .w_full()
            .h(px(ChromeMetrics::STATUSBAR_HEIGHT))
            .px_3()
            .bg(colors.surface.chrome_bg)
            .border_t_1()
            .border_color(colors.border.default)
            .flex()
            .flex_row()
            .items_center()
            .justify_between()
            .gap_3()
            .ui_caption()
            .text_color(colors.text.muted)
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_2()
                    .children(self.left),
            )
            .child(
                div()
                    .flex()
                    .flex_row()
                    .items_center()
                    .gap_3()
                    .children(self.right),
            )
    }
}

/// Clickable or passive status bar segment with uniform padding, hover surface, and tone.
#[derive(IntoElement)]
pub struct StatusItem {
    id: ElementId,
    label: SharedString,
    tone: StatusTone,
    weight: FontWeight,
    leading: Option<AnyElement>,
    on_click: Option<MouseDownCallback>,
    on_right_click: Option<MouseDownCallback>,
}

impl StatusItem {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            tone: StatusTone::Muted,
            weight: FontWeight::NORMAL,
            leading: None,
            on_click: None,
            on_right_click: None,
        }
    }

    pub fn tone(mut self, tone: StatusTone) -> Self {
        self.tone = tone;
        self
    }

    pub fn font_weight(mut self, weight: FontWeight) -> Self {
        self.weight = weight;
        self
    }

    pub fn leading(mut self, el: impl IntoElement) -> Self {
        self.leading = Some(el.into_any_element());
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

impl RenderOnce for StatusItem {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = UiTheme::get(cx).colors;
        let fg = match self.tone {
            StatusTone::Muted => colors.text.muted,
            StatusTone::Primary => colors.text.primary,
            StatusTone::Accent => colors.text.accent,
            StatusTone::Warning => colors.semantic.warn_fg,
            StatusTone::Danger => colors.semantic.rec_fg,
            StatusTone::Playback => colors.score.playback_cursor,
        };
        let interactive = self.on_click.is_some() || self.on_right_click.is_some();

        let el = div()
            .id(self.id)
            .px_1p5()
            .py_0p5()
            .radius_xs()
            .flex()
            .flex_row()
            .items_center()
            .gap_1p5()
            .ui_caption()
            .font_weight(self.weight)
            .text_color(fg)
            .when(interactive, |d| {
                d.cursor_pointer().hover(move |st| {
                    st.bg(colors.interactive.hover_bg)
                        .text_color(colors.text.primary)
                })
            });

        let el = match self.on_click {
            Some(cb) => el.on_mouse_down(MouseButton::Left, move |ev, w, cx| cb(ev, w, cx)),
            None => el,
        };
        let el = match self.on_right_click {
            Some(cb) => el.on_mouse_down(MouseButton::Right, move |ev, w, cx| cb(ev, w, cx)),
            None => el,
        };

        el.when_some(self.leading, |d, lead| d.child(lead))
            .when(!self.label.is_empty(), |d| d.child(self.label))
    }
}
