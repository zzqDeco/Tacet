use gpui::{div, prelude::*, px, AnyElement, App, ElementId, MouseButton, MouseDownEvent, Window};

use crate::components::MouseDownCallback;
use crate::theme::UiTheme;
use crate::tokens::StyledRadiusExt;

/// Modal overlay container with translucent `scrim_bg` backdrop and concentric `RADIUS_LG (12px)`
/// elevated surface (`Command Palette`, `Quick Open`, and `About Tacet & User Manual`).
#[derive(IntoElement)]
pub struct ModalCard {
    id: ElementId,
    width: Option<f32>,
    max_width: Option<f32>,
    height: Option<f32>,
    top_offset: Option<f32>,
    row_layout: bool,
    paper_surface: bool,
    children: Vec<AnyElement>,
    on_dismiss: Option<MouseDownCallback>,
}

impl ModalCard {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            width: None,
            max_width: None,
            height: None,
            top_offset: None,
            row_layout: false,
            paper_surface: false,
            children: Vec::new(),
            on_dismiss: None,
        }
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = Some(width);
        self
    }

    pub fn max_width(mut self, max_width: f32) -> Self {
        self.max_width = Some(max_width);
        self
    }

    pub fn height(mut self, height: f32) -> Self {
        self.height = Some(height);
        self
    }

    /// Positions the modal at `top_offset` from the top edge (e.g. Command Palette); when omitted,
    /// centers the modal vertically and horizontally (e.g. About & User Manual).
    pub fn top_offset(mut self, offset: f32) -> Self {
        self.top_offset = Some(offset);
        self
    }

    pub fn row_layout(mut self, row: bool) -> Self {
        self.row_layout = row;
        self
    }

    pub fn paper_surface(mut self, paper: bool) -> Self {
        self.paper_surface = paper;
        self
    }

    pub fn child(mut self, child: impl IntoElement) -> Self {
        self.children.push(child.into_any_element());
        self
    }

    pub fn children(mut self, items: impl IntoIterator<Item = impl IntoElement>) -> Self {
        self.children
            .extend(items.into_iter().map(IntoElement::into_any_element));
        self
    }

    pub fn on_dismiss(
        mut self,
        handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_dismiss = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for ModalCard {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = UiTheme::get(cx).colors;
        let bg = if self.paper_surface {
            colors.surface.paper_bg
        } else {
            colors.surface.elevated_bg
        };

        let card = div()
            .id(self.id.clone())
            .when_some(self.width, |el, w| el.w(px(w)).max_w_full())
            .when_some(self.max_width, |el, mw| el.w_full().max_w(px(mw)))
            .when_some(self.height, |el, h| el.h(px(h)))
            .radius_lg()
            .bg(bg)
            .border_1()
            .border_color(colors.border.default)
            .shadow_xl()
            .overflow_hidden()
            .flex()
            .when(self.row_layout, |el| el.flex_row())
            .when(!self.row_layout, |el| el.flex_col())
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            })
            .children(self.children);

        let backdrop = div()
            .id((self.id, "backdrop"))
            .absolute()
            .inset_0()
            .occlude()
            .bg(colors.surface.scrim_bg)
            .flex()
            .when_some(self.top_offset, |el, top| {
                el.flex_col().items_center().pt(px(top))
            })
            .when(self.top_offset.is_none(), |el| {
                el.items_center().justify_center().p_6()
            });

        let backdrop = match self.on_dismiss {
            Some(cb) => backdrop.on_mouse_down(MouseButton::Left, move |ev, w, cx| cb(ev, w, cx)),
            None => backdrop,
        };

        backdrop.child(card)
    }
}
