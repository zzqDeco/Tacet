use gpui::{div, prelude::*, px, App, CursorStyle, ElementId, MouseButton, MouseDownEvent, Window};

use crate::components::MouseDownCallback;
use crate::theme::UiTheme;
use crate::tokens::ChromeMetrics;

/// Interactive `4px` pane resize handle separating horizontal or vertical split editor panes.
#[derive(IntoElement)]
pub struct SplitDivider {
    id: ElementId,
    horizontal: bool,
    dragging: bool,
    on_mouse_down: Option<MouseDownCallback>,
}

impl SplitDivider {
    pub fn new(id: impl Into<ElementId>, horizontal: bool, dragging: bool) -> Self {
        Self {
            id: id.into(),
            horizontal,
            dragging,
            on_mouse_down: None,
        }
    }

    pub fn on_mouse_down(
        mut self,
        handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_mouse_down = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for SplitDivider {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = UiTheme::get(cx).colors;
        let thick = ChromeMetrics::SPLITTER_SIZE;

        let el = div()
            .id(self.id)
            .flex_none()
            .when(self.horizontal, |d| {
                d.w(px(thick)).h_full().cursor(CursorStyle::ResizeLeftRight)
            })
            .when(!self.horizontal, |d| {
                d.h(px(thick)).w_full().cursor(CursorStyle::ResizeUpDown)
            })
            .bg(if self.dragging {
                colors.text.accent
            } else {
                colors.border.default
            })
            .hover(move |st| st.bg(colors.interactive.focus_ring));

        match self.on_mouse_down {
            Some(cb) => el.on_mouse_down(MouseButton::Left, move |ev, w, cx| cb(ev, w, cx)),
            None => el,
        }
    }
}
