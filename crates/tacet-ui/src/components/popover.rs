use gpui::{
    div, prelude::*, px, AnyElement, App, ElementId, MouseButton, MouseDownEvent, Pixels, Point,
    Size, Window,
};

use crate::components::MouseDownCallback;
use crate::theme::UiTheme;
use crate::tokens::{SpacingTokens, StyledRadiusExt};

/// Clamps a floating popover's `(left, top)` origin inside `viewport` with `8px` edge margin.
pub fn clamp_popover_origin(
    pos: Point<Pixels>,
    menu_w: f32,
    menu_h: f32,
    viewport: Size<Pixels>,
) -> (f32, f32) {
    let left = f32::from(pos.x).clamp(8.0, (f32::from(viewport.width) - menu_w - 8.0).max(8.0));
    let top = f32::from(pos.y).clamp(8.0, (f32::from(viewport.height) - menu_h - 8.0).max(8.0));
    (left, top)
}

/// Anchoring mode for `PopoverSurface`.
#[derive(Debug, Clone, Copy)]
pub enum PopoverAnchor {
    TopLeft { top: f32, left: f32 },
    TopRight { top: f32, right: f32 },
}

/// Elevated floating popover container with transparent click-away backdrop, concentric
/// `RADIUS_MD (10px)` shell + `4px` inner padding (pairing cleanly with `6px` `ListItem` rows).
#[derive(IntoElement)]
pub struct PopoverSurface {
    id: ElementId,
    anchor: PopoverAnchor,
    width: f32,
    max_height: Option<f32>,
    scrollable: bool,
    header: Option<AnyElement>,
    footer: Option<AnyElement>,
    children: Vec<AnyElement>,
    on_dismiss: Option<MouseDownCallback>,
}

impl PopoverSurface {
    pub fn new(id: impl Into<ElementId>) -> Self {
        Self {
            id: id.into(),
            anchor: PopoverAnchor::TopLeft {
                top: 40.0,
                left: 8.0,
            },
            width: 248.0,
            max_height: None,
            scrollable: false,
            header: None,
            footer: None,
            children: Vec::new(),
            on_dismiss: None,
        }
    }

    pub fn anchor_top_left(mut self, top: f32, left: f32) -> Self {
        self.anchor = PopoverAnchor::TopLeft { top, left };
        self
    }

    pub fn anchor_top_right(mut self, top: f32, right: f32) -> Self {
        self.anchor = PopoverAnchor::TopRight { top, right };
        self
    }

    pub fn width(mut self, width: f32) -> Self {
        self.width = width;
        self
    }

    pub fn max_height(mut self, max_height: f32) -> Self {
        self.max_height = Some(max_height);
        self.scrollable = true;
        self
    }

    pub fn header(mut self, header: impl IntoElement) -> Self {
        self.header = Some(header.into_any_element());
        self
    }

    pub fn footer(mut self, footer: impl IntoElement) -> Self {
        self.footer = Some(footer.into_any_element());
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

impl RenderOnce for PopoverSurface {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = UiTheme::get(cx).colors;

        let mut card = div()
            .id(self.id.clone())
            .absolute()
            .w(px(self.width))
            .when_some(self.max_height, |el, mh| el.max_h(px(mh)))
            .p(px(SpacingTokens::POPOVER_PAD))
            .radius_md()
            .bg(colors.surface.elevated_bg)
            .border_1()
            .border_color(colors.border.default)
            .shadow_lg()
            .flex()
            .flex_col()
            .gap_0p5()
            .on_mouse_down(MouseButton::Left, |_, _, cx| {
                cx.stop_propagation();
            });

        card = match self.anchor {
            PopoverAnchor::TopLeft { top, left } => card.top(px(top)).left(px(left)),
            PopoverAnchor::TopRight { top, right } => card.top(px(top)).right(px(right)),
        };

        if let Some(header) = self.header {
            card = card.child(header);
        }

        if self.scrollable {
            card = card.child(
                div()
                    .id((self.id.clone(), "scroll"))
                    .flex_1()
                    .min_h_0()
                    .overflow_y_scroll()
                    .flex()
                    .flex_col()
                    .gap_0p5()
                    .children(self.children),
            );
        } else {
            card = card.children(self.children);
        }

        if let Some(footer) = self.footer {
            card = card.child(footer);
        }

        let backdrop = div().id((self.id, "backdrop")).absolute().inset_0();
        let backdrop = match self.on_dismiss {
            Some(cb) => {
                let cb = std::rc::Rc::new(cb);
                let cb_right = cb.clone();
                backdrop
                    .on_mouse_down(MouseButton::Left, move |ev, w, cx| cb(ev, w, cx))
                    .on_mouse_down(MouseButton::Right, move |ev, w, cx| cb_right(ev, w, cx))
            }
            None => backdrop,
        };

        backdrop.child(card)
    }
}
