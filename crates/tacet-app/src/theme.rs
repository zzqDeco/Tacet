use gpui::{hsla, rgb, rgba, Hsla};
use tacet_engraving::{ColorRole, MusicFontTheme};
use tacet_i18n::{bundle, Locale};

/// Returns `true` when `text` uses Latin / Western European accented characters and music symbols
/// supported cleanly by `"Georgia"` serif (English, French, German), falling back to the native
/// macOS system font for CJK, Kana, and Hangul scripts.
pub fn prefers_serif_latin(s: &str) -> bool {
    s.chars().all(|c| {
        (c as u32) < 0x0250
            || matches!(
                c,
                '♩' | '♪'
                    | '♯'
                    | '♭'
                    | '♮'
                    | '·'
                    | '—'
                    | '–'
                    | '“'
                    | '”'
                    | '‘'
                    | '’'
                    | '«'
                    | '»'
                    | '…'
                    | '„'
            )
    })
}

/// Three paper-and-ink visual themes coupling engraving palettes with SMuFL music fonts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum StudioTheme {
    #[default]
    ClassicEngraving,
    RealBookJazz,
    MidnightStudio,
}

impl StudioTheme {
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

    pub fn localized_name(self, locale: Locale) -> &'static str {
        let m = &bundle(locale).modes;
        match self {
            Self::ClassicEngraving => m.theme_classic.as_str(),
            Self::RealBookJazz => m.theme_realbook.as_str(),
            Self::MidnightStudio => m.theme_midnight.as_str(),
        }
    }

    pub fn music_font_theme(self) -> MusicFontTheme {
        match self {
            Self::ClassicEngraving | Self::MidnightStudio => MusicFontTheme::Bravura,
            Self::RealBookJazz => MusicFontTheme::Petaluma,
        }
    }

    pub fn palette(self) -> ThemePalette {
        match self {
            Self::ClassicEngraving => ThemePalette {
                window_bg: rgb(0xE8E4DB).into(),
                page_bg: rgb(0xFCFBF8).into(),
                popover_bg: rgb(0xFDFCF9).into(),
                chrome_bg: rgb(0xF7F5F0).into(),
                tab_bar_bg: rgb(0xEAE6DD).into(),
                sidebar_bg: rgb(0xEFECE4).into(),
                hover_bg: rgba(0x1C1B180F).into(),
                active_bg: rgba(0x1C1B181A).into(),
                modal_backdrop: rgba(0x14131078).into(),
                border: rgb(0xDDD7CA).into(),
                ribbon_bg: rgb(0xFFFFFF).into(),
                ribbon_border: rgb(0x2563EB).into(),
                text_primary: rgb(0x1C1B18).into(),
                text_muted: rgb(0x6B665D).into(),
                staff_line: rgb(0x44403C).into(),
                ink: rgb(0x1C1B18).into(),
                chord: rgb(0x1D4ED8).into(),
                lyric: rgb(0x334155).into(),
                dynamic: rgb(0x9A3412).into(),
                measure_num: rgb(0x78716C).into(),
                accent: rgb(0x2563EB).into(),
                accent_soft: rgba(0x2563EB18).into(),
                note_highlight: rgba(0x3B82F632).into(),
                playback_cursor: rgb(0xE11D48).into(),
                pill_bg: rgb(0xE8E3D9).into(),
                ok_fg: rgb(0x15803D).into(),
                warn_fg: rgb(0xB45309).into(),
                err_fg: rgb(0xB91C1C).into(),
            },
            Self::RealBookJazz => ThemePalette {
                window_bg: rgb(0xE4D8BE).into(),
                page_bg: rgb(0xFAF4E6).into(),
                popover_bg: rgb(0xFCF7EB).into(),
                chrome_bg: rgb(0xF3EAD6).into(),
                tab_bar_bg: rgb(0xE2D6BC).into(),
                sidebar_bg: rgb(0xE9DEC6).into(),
                hover_bg: rgba(0x2A211712).into(),
                active_bg: rgba(0x2A21171E).into(),
                modal_backdrop: rgba(0x221A1082).into(),
                border: rgb(0xD3C4A4).into(),
                ribbon_bg: rgb(0xFCF8EE).into(),
                ribbon_border: rgb(0xB45309).into(),
                text_primary: rgb(0x2A2117).into(),
                text_muted: rgb(0x75634C).into(),
                staff_line: rgb(0x524434).into(),
                ink: rgb(0x231B12).into(),
                chord: rgb(0x9A3412).into(),
                lyric: rgb(0x4A3C2C).into(),
                dynamic: rgb(0x7C2D12).into(),
                measure_num: rgb(0x8A785F).into(),
                accent: rgb(0xB45309).into(),
                accent_soft: rgba(0xD977061C).into(),
                note_highlight: rgba(0xD9770638).into(),
                playback_cursor: rgb(0xDC2626).into(),
                pill_bg: rgb(0xE4D7B9).into(),
                ok_fg: rgb(0x166534).into(),
                warn_fg: rgb(0x92400E).into(),
                err_fg: rgb(0x991B1B).into(),
            },
            Self::MidnightStudio => ThemePalette {
                window_bg: rgb(0x0E1118).into(),
                page_bg: rgb(0x181D27).into(),
                popover_bg: rgb(0x1C2230).into(),
                chrome_bg: rgb(0x161B24).into(),
                tab_bar_bg: rgb(0x0C0F15).into(),
                sidebar_bg: rgb(0x10141C).into(),
                hover_bg: rgba(0xFFFFFF12).into(),
                active_bg: rgba(0xFFFFFF1E).into(),
                modal_backdrop: rgba(0x04060AA8).into(),
                border: rgb(0x262E3D).into(),
                ribbon_bg: rgb(0x1D222E).into(),
                ribbon_border: rgb(0x60A5FA).into(),
                text_primary: rgb(0xEAECEF).into(),
                text_muted: rgb(0x94A0B8).into(),
                staff_line: rgb(0x8D97AB).into(),
                ink: rgb(0xF1F4F9).into(),
                chord: rgb(0x7DD3FC).into(),
                lyric: rgb(0xCBD5E1).into(),
                dynamic: rgb(0xFDBA74).into(),
                measure_num: rgb(0x64748B).into(),
                accent: rgb(0x60A5FA).into(),
                accent_soft: rgba(0x60A5FA20).into(),
                note_highlight: rgba(0x60A5FA40).into(),
                playback_cursor: rgb(0xFB7185).into(),
                pill_bg: rgb(0x222836).into(),
                ok_fg: rgb(0x4ADE80).into(),
                warn_fg: rgb(0xFBBF24).into(),
                err_fg: rgb(0xF87171).into(),
            },
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub struct ThemePalette {
    pub window_bg: Hsla,
    pub page_bg: Hsla,
    pub popover_bg: Hsla,
    pub chrome_bg: Hsla,
    pub tab_bar_bg: Hsla,
    pub sidebar_bg: Hsla,
    pub hover_bg: Hsla,
    pub active_bg: Hsla,
    pub modal_backdrop: Hsla,
    pub border: Hsla,
    pub ribbon_bg: Hsla,
    pub ribbon_border: Hsla,
    pub text_primary: Hsla,
    pub text_muted: Hsla,
    pub staff_line: Hsla,
    pub ink: Hsla,
    pub chord: Hsla,
    pub lyric: Hsla,
    pub dynamic: Hsla,
    pub measure_num: Hsla,
    pub accent: Hsla,
    pub accent_soft: Hsla,
    pub note_highlight: Hsla,
    pub playback_cursor: Hsla,
    pub pill_bg: Hsla,
    pub ok_fg: Hsla,
    pub warn_fg: Hsla,
    pub err_fg: Hsla,
}

impl ThemePalette {
    pub fn color_for_role(&self, role: ColorRole) -> Hsla {
        match role {
            ColorRole::StaffLine => self.staff_line,
            ColorRole::Ink => self.ink,
            ColorRole::ChordSymbol => self.chord,
            ColorRole::Lyric => self.lyric,
            ColorRole::Dynamic => self.dynamic,
            ColorRole::MeasureNumber => self.measure_num,
            ColorRole::Subtle => hsla(0.0, 0.0, 0.5, 0.5),
        }
    }
}
