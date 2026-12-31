use gpui::{div, prelude::*, px, App, ElementId, MouseDownEvent, SharedString, Window};

use crate::components::badge::KbdBadge;
use crate::components::list_item::ListItem;
use crate::components::MouseDownCallback;
use crate::theme::UiTheme;
use crate::tokens::{RowDensity, SpacingTokens};

/// Declarative context menu row built atop `ListItem` and `KbdBadge`.
#[derive(IntoElement)]
pub struct ContextMenuItem {
    id: ElementId,
    label: SharedString,
    shortcut: Option<SharedString>,
    disabled: bool,
    on_click: Option<MouseDownCallback>,
}

impl ContextMenuItem {
    pub fn new(id: impl Into<ElementId>, label: impl Into<SharedString>) -> Self {
        Self {
            id: id.into(),
            label: label.into(),
            shortcut: None,
            disabled: false,
            on_click: None,
        }
    }

    pub fn shortcut(mut self, shortcut: impl Into<SharedString>) -> Self {
        let s = shortcut.into();
        if !s.is_empty() {
            self.shortcut = Some(s);
        }
        self
    }

    pub fn disabled(mut self, disabled: bool) -> Self {
        self.disabled = disabled;
        self
    }

    pub fn on_click(
        mut self,
        handler: impl Fn(&MouseDownEvent, &mut Window, &mut App) + 'static,
    ) -> Self {
        self.on_click = Some(Box::new(handler));
        self
    }
}

impl RenderOnce for ContextMenuItem {
    fn render(self, _window: &mut Window, _cx: &mut App) -> impl IntoElement {
        let mut item = ListItem::new(self.id, self.label)
            .density(RowDensity::Compact)
            .disabled(self.disabled);
        if let Some(sc) = self.shortcut {
            item = item.trailing(KbdBadge::new(sc));
        }
        if let Some(cb) = self.on_click {
            item = item.on_click(move |ev, w, cx| cb(ev, w, cx));
        }
        item
    }
}

/// Subtle `1px` horizontal separator inside `PopoverSurface` menus and lists.
#[derive(IntoElement, Default)]
pub struct MenuDivider;

impl MenuDivider {
    pub fn new() -> Self {
        Self
    }
}

impl RenderOnce for MenuDivider {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = UiTheme::get(cx).colors;
        div()
            .w_full()
            .h(px(1.0))
            .my(px(SpacingTokens::SPACE_4))
            .bg(colors.border.subtle)
    }
}
