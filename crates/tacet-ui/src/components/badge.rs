use gpui::{div, prelude::*, px, App, FontWeight, SharedString, Window};

use crate::theme::UiTheme;
use crate::tokens::{StyledRadiusExt, StyledTypographyExt};

/// Semantic color tone for `PillBadge`.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum BadgeTone {
    #[default]
    Neutral,
    Accent,
    Success,
    Warning,
    Danger,
}

/// Semantic color tone for geometric `StatusDot` indicators.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum DotTone {
    #[default]
    Accent,
    Warning,
    Recording,
}

/// Refined keyboard shortcut keycap pill (`⌘P`, `Esc`, `⇧⌘T`).
#[derive(IntoElement)]
pub struct KbdBadge {
    shortcut: SharedString,
}

impl KbdBadge {
    pub fn new(shortcut: impl Into<SharedString>) -> Self {
        Self {
            shortcut: shortcut.into(),
        }
    }
}

impl RenderOnce for KbdBadge {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = UiTheme::get(cx).colors;
        div()
            .flex_none()
            .h(px(20.0))
            .px_1p5()
            .radius_xs()
            .bg(colors.surface.pill_subtle_bg)
            .border_1()
            .border_color(colors.border.default)
            .flex()
            .items_center()
            .justify_center()
            .ui_micro()
            .text_color(colors.text.muted)
            .whitespace_nowrap()
            .child(self.shortcut)
    }
}

/// Compact semantic badge pill (`M1`, `4/4`, `3 / 12`, `LOOP`, `COUNT-IN`, `:`, `@`).
#[derive(IntoElement)]
pub struct PillBadge {
    label: SharedString,
    tone: BadgeTone,
    mono: bool,
    tall: bool,
}

impl PillBadge {
    pub fn new(label: impl Into<SharedString>) -> Self {
        Self {
            label: label.into(),
            tone: BadgeTone::Neutral,
            mono: false,
            tall: false,
        }
    }

    pub fn tone(mut self, tone: BadgeTone) -> Self {
        self.tone = tone;
        self
    }

    pub fn mono(mut self, mono: bool) -> Self {
        self.mono = mono;
        self
    }

    pub fn tall(mut self, tall: bool) -> Self {
        self.tall = tall;
        self
    }
}

impl RenderOnce for PillBadge {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = UiTheme::get(cx).colors;
        let (bg, fg) = match self.tone {
            BadgeTone::Neutral => (colors.surface.pill_subtle_bg, colors.text.muted),
            BadgeTone::Accent => (
                colors.interactive.selected_bg,
                colors.interactive.selected_fg,
            ),
            BadgeTone::Success => (colors.surface.pill_subtle_bg, colors.semantic.ok_fg),
            BadgeTone::Warning => (colors.semantic.warn_bg, colors.semantic.warn_fg),
            BadgeTone::Danger => (colors.semantic.err_bg, colors.semantic.err_fg),
        };
        let height = if self.tall { 22.0 } else { 20.0 };

        div()
            .flex_none()
            .h(px(height))
            .px_1p5()
            .radius_xs()
            .bg(bg)
            .flex()
            .items_center()
            .justify_center()
            .when(self.mono, |el| {
                el.ui_mono_caption().font_weight(FontWeight::MEDIUM)
            })
            .when(!self.mono, |el| el.ui_micro())
            .text_color(fg)
            .whitespace_nowrap()
            .child(self.label)
    }
}

/// Crisp geometric circular indicator dot (unsaved tab dot, dirty footer dot, live recording dot).
#[derive(IntoElement)]
pub struct StatusDot {
    tone: DotTone,
    size_px: f32,
}

impl StatusDot {
    pub fn new(tone: DotTone) -> Self {
        Self { tone, size_px: 6.5 }
    }

    pub fn size(mut self, size_px: f32) -> Self {
        self.size_px = size_px;
        self
    }
}

impl RenderOnce for StatusDot {
    fn render(self, _window: &mut Window, cx: &mut App) -> impl IntoElement {
        let colors = UiTheme::get(cx).colors;
        let color = match self.tone {
            DotTone::Accent => colors.text.accent,
            DotTone::Warning => colors.semantic.warn_fg,
            DotTone::Recording => colors.semantic.rec_fg,
        };
        div()
            .flex_none()
            .w(px(self.size_px))
            .h(px(self.size_px))
            .rounded_full()
            .bg(color)
    }
}
