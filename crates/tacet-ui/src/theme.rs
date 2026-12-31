use gpui::{hsla, rgb, rgba, App, Global, Hsla};

use crate::tokens::color::{
    BorderTokens, ColorTokens, InteractiveTokens, ScoreInkTokens, SemanticTokens, SurfaceTokens,
    TextTokens,
};

/// Three paper-and-ink visual themes for Tacet's workbench chrome and score canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ThemeVariant {
    #[default]
    ClassicEngraving,
    RealBookJazz,
    MidnightStudio,
}

impl ThemeVariant {
    pub const ALL: &'static [ThemeVariant] = &[
        Self::ClassicEngraving,
        Self::RealBookJazz,
        Self::MidnightStudio,
    ];

    pub fn next(self) -> Self {
        match self {
            Self::ClassicEngraving => Self::RealBookJazz,
            Self::RealBookJazz => Self::MidnightStudio,
            Self::MidnightStudio => Self::ClassicEngraving,
        }
    }

    pub fn pref_key(self) -> &'static str {
        match self {
            Self::ClassicEngraving => "classic",
            Self::RealBookJazz => "realbook",
            Self::MidnightStudio => "midnight",
        }
    }

    pub fn from_pref_key(key: &str) -> Self {
        match key {
            "realbook" => Self::RealBookJazz,
            "midnight" => Self::MidnightStudio,
            _ => Self::ClassicEngraving,
        }
    }

    pub fn tokens(self) -> UiTheme {
        UiTheme::for_variant(self)
    }
}

/// Active GPUI `Global` visual design theme read automatically by all `tacet-ui` primitives.
#[derive(Debug, Clone, Copy)]
pub struct UiTheme {
    pub variant: ThemeVariant,
    pub colors: ColorTokens,
}

impl Global for UiTheme {}

impl UiTheme {
    pub fn for_variant(variant: ThemeVariant) -> Self {
        let colors = match variant {
            ThemeVariant::ClassicEngraving => classic_engraving_colors(),
            ThemeVariant::RealBookJazz => real_book_jazz_colors(),
            ThemeVariant::MidnightStudio => midnight_studio_colors(),
        };
        Self { variant, colors }
    }

    /// Reads the currently installed GPUI `Global` theme (falling back safely in headless tests).
    pub fn get(cx: &App) -> Self {
        cx.try_global::<Self>()
            .copied()
            .unwrap_or_else(|| Self::for_variant(ThemeVariant::ClassicEngraving))
    }

    /// Installs this theme as the active GPUI `Global` context.
    pub fn install(self, cx: &mut App) {
        cx.set_global(self);
    }
}

fn classic_engraving_colors() -> ColorTokens {
    let accent: Hsla = rgb(0x2563EB).into();
    let text_primary: Hsla = rgb(0x1C1B18).into();
    let text_muted: Hsla = rgb(0x625D54).into();
    let border: Hsla = rgb(0xDDD7CA).into();
    let elevated: Hsla = rgb(0xFDFCF9).into();
    let pill: Hsla = rgb(0xE8E3D9).into();
    let ok_fg: Hsla = rgb(0x15803D).into();
    let warn_fg: Hsla = rgb(0xB45309).into();
    let err_fg: Hsla = rgb(0xB91C1C).into();

    ColorTokens {
        surface: SurfaceTokens {
            desktop_bg: rgb(0xE8E4DB).into(),
            paper_bg: rgb(0xFCFBF8).into(),
            tab_bar_bg: rgb(0xEAE6DD).into(),
            chrome_bg: rgb(0xF7F5F0).into(),
            sidebar_bg: rgb(0xEFECE4).into(),
            elevated_bg: elevated,
            elevated_translucent_bg: elevated.opacity(0.95),
            input_bg: rgb(0xFFFFFF).into(),
            pill_bg: pill,
            pill_subtle_bg: pill.opacity(0.78),
            scrim_bg: rgba(0x14131078).into(),
        },
        interactive: InteractiveTokens {
            hover_bg: rgba(0x1C1B180F).into(),
            active_bg: rgba(0x1C1B181A).into(),
            selected_bg: rgba(0x2563EB18).into(),
            selected_fg: accent,
            focus_ring: accent.opacity(0.60),
        },
        border: BorderTokens {
            default: border,
            subtle: border.opacity(0.65),
            strong: rgb(0xC7BFAF).into(),
            focus: accent.opacity(0.65),
            unfocused_tab_accent: text_muted.opacity(0.45),
        },
        text: TextTokens {
            primary: text_primary,
            secondary: text_primary.opacity(0.90),
            muted: text_muted,
            subtle: text_muted.opacity(0.72),
            disabled: text_muted.opacity(0.45),
            accent,
            on_accent: rgb(0xFFFFFF).into(),
        },
        semantic: SemanticTokens {
            ok_fg,
            ok_bg: ok_fg.opacity(0.12),
            warn_fg,
            warn_bg: warn_fg.opacity(0.14),
            warn_border: warn_fg.opacity(0.45),
            err_fg,
            err_bg: err_fg.opacity(0.12),
            err_border: err_fg.opacity(0.70),
            rec_fg: hsla(0.0, 0.78, 0.50, 1.0),
        },
        score: ScoreInkTokens {
            staff_line: rgb(0x44403C).into(),
            ink: rgb(0x1C1B18).into(),
            chord: rgb(0x1D4ED8).into(),
            lyric: rgb(0x334155).into(),
            dynamic: rgb(0x9A3412).into(),
            measure_num: rgb(0x78716C).into(),
            subtle_guide: hsla(0.0, 0.0, 0.5, 0.5),
            spotlight_bg: rgba(0x2563EB18).into(),
            spotlight_border: accent.opacity(0.32),
            spotlight_range_border: accent.opacity(0.35),
            note_halo_bg: rgba(0x3B82F632).into(),
            note_halo_border: accent.opacity(0.75),
            playback_cursor: rgb(0xE11D48).into(),
        },
    }
}

fn real_book_jazz_colors() -> ColorTokens {
    let accent: Hsla = rgb(0xB45309).into();
    let text_primary: Hsla = rgb(0x2A2117).into();
    let text_muted: Hsla = rgb(0x6B5A44).into();
    let border: Hsla = rgb(0xD3C4A4).into();
    let elevated: Hsla = rgb(0xFCF7EB).into();
    let pill: Hsla = rgb(0xE4D7B9).into();
    let ok_fg: Hsla = rgb(0x166534).into();
    let warn_fg: Hsla = rgb(0x92400E).into();
    let err_fg: Hsla = rgb(0x991B1B).into();

    ColorTokens {
        surface: SurfaceTokens {
            desktop_bg: rgb(0xE4D8BE).into(),
            paper_bg: rgb(0xFAF4E6).into(),
            tab_bar_bg: rgb(0xE2D6BC).into(),
            chrome_bg: rgb(0xF3EAD6).into(),
            sidebar_bg: rgb(0xE9DEC6).into(),
            elevated_bg: elevated,
            elevated_translucent_bg: elevated.opacity(0.95),
            input_bg: rgb(0xFCF8EE).into(),
            pill_bg: pill,
            pill_subtle_bg: pill.opacity(0.78),
            scrim_bg: rgba(0x221A1082).into(),
        },
        interactive: InteractiveTokens {
            hover_bg: rgba(0x2A211712).into(),
            active_bg: rgba(0x2A21171E).into(),
            selected_bg: rgba(0xD977061C).into(),
            selected_fg: accent,
            focus_ring: accent.opacity(0.60),
        },
        border: BorderTokens {
            default: border,
            subtle: border.opacity(0.65),
            strong: rgb(0xBFA980).into(),
            focus: accent.opacity(0.65),
            unfocused_tab_accent: text_muted.opacity(0.45),
        },
        text: TextTokens {
            primary: text_primary,
            secondary: text_primary.opacity(0.90),
            muted: text_muted,
            subtle: text_muted.opacity(0.72),
            disabled: text_muted.opacity(0.45),
            accent,
            on_accent: rgb(0xFFFFFF).into(),
        },
        semantic: SemanticTokens {
            ok_fg,
            ok_bg: ok_fg.opacity(0.12),
            warn_fg,
            warn_bg: warn_fg.opacity(0.14),
            warn_border: warn_fg.opacity(0.45),
            err_fg,
            err_bg: err_fg.opacity(0.12),
            err_border: err_fg.opacity(0.70),
            rec_fg: hsla(0.0, 0.78, 0.48, 1.0),
        },
        score: ScoreInkTokens {
            staff_line: rgb(0x524434).into(),
            ink: rgb(0x231B12).into(),
            chord: rgb(0x9A3412).into(),
            lyric: rgb(0x4A3C2C).into(),
            dynamic: rgb(0x7C2D12).into(),
            measure_num: rgb(0x8A785F).into(),
            subtle_guide: hsla(0.0, 0.0, 0.5, 0.5),
            spotlight_bg: rgba(0xD977061C).into(),
            spotlight_border: accent.opacity(0.32),
            spotlight_range_border: accent.opacity(0.35),
            note_halo_bg: rgba(0xD9770638).into(),
            note_halo_border: accent.opacity(0.75),
            playback_cursor: rgb(0xDC2626).into(),
        },
    }
}

fn midnight_studio_colors() -> ColorTokens {
    let accent: Hsla = rgb(0x60A5FA).into();
    let text_primary: Hsla = rgb(0xEAECEF).into();
    let text_muted: Hsla = rgb(0x94A0B8).into();
    let border: Hsla = rgb(0x262E3D).into();
    let elevated: Hsla = rgb(0x1C2230).into();
    let pill: Hsla = rgb(0x222836).into();
    let ok_fg: Hsla = rgb(0x4ADE80).into();
    let warn_fg: Hsla = rgb(0xFBBF24).into();
    let err_fg: Hsla = rgb(0xF87171).into();

    ColorTokens {
        surface: SurfaceTokens {
            desktop_bg: rgb(0x0E1118).into(),
            paper_bg: rgb(0x181D27).into(),
            tab_bar_bg: rgb(0x0C0F15).into(),
            chrome_bg: rgb(0x161B24).into(),
            sidebar_bg: rgb(0x10141C).into(),
            elevated_bg: elevated,
            elevated_translucent_bg: elevated.opacity(0.95),
            input_bg: rgb(0x1D222E).into(),
            pill_bg: pill,
            pill_subtle_bg: pill.opacity(0.78),
            scrim_bg: rgba(0x04060AA8).into(),
        },
        interactive: InteractiveTokens {
            hover_bg: rgba(0xFFFFFF12).into(),
            active_bg: rgba(0xFFFFFF1E).into(),
            selected_bg: rgba(0x60A5FA20).into(),
            selected_fg: accent,
            focus_ring: accent.opacity(0.60),
        },
        border: BorderTokens {
            default: border,
            subtle: border.opacity(0.72),
            strong: rgb(0x364156).into(),
            focus: accent.opacity(0.65),
            unfocused_tab_accent: text_muted.opacity(0.45),
        },
        text: TextTokens {
            primary: text_primary,
            secondary: text_primary.opacity(0.90),
            muted: text_muted,
            subtle: text_muted.opacity(0.72),
            disabled: text_muted.opacity(0.45),
            accent,
            on_accent: rgb(0x0B0F17).into(),
        },
        semantic: SemanticTokens {
            ok_fg,
            ok_bg: ok_fg.opacity(0.14),
            warn_fg,
            warn_bg: warn_fg.opacity(0.14),
            warn_border: warn_fg.opacity(0.45),
            err_fg,
            err_bg: err_fg.opacity(0.14),
            err_border: err_fg.opacity(0.70),
            rec_fg: rgb(0xF87171).into(),
        },
        score: ScoreInkTokens {
            staff_line: rgb(0x8D97AB).into(),
            ink: rgb(0xF1F4F9).into(),
            chord: rgb(0x7DD3FC).into(),
            lyric: rgb(0xCBD5E1).into(),
            dynamic: rgb(0xFDBA74).into(),
            measure_num: rgb(0x64748B).into(),
            subtle_guide: hsla(0.0, 0.0, 0.5, 0.5),
            spotlight_bg: rgba(0x60A5FA20).into(),
            spotlight_border: accent.opacity(0.32),
            spotlight_range_border: accent.opacity(0.35),
            note_halo_bg: rgba(0x60A5FA40).into(),
            note_halo_border: accent.opacity(0.75),
            playback_cursor: rgb(0xFB7185).into(),
        },
    }
}
