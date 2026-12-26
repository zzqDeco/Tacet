use gpui::{hsla, rgb, rgba, Hsla};
use tacet_engraving::{ColorRole, MusicFontTheme};

/// Three Typora-inspired visual themes coupling paper/ink palettes with SMuFL music fonts.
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

    pub fn display_name(self) -> &'static str {
        match self {
            Self::ClassicEngraving => "Classic (Bravura)",
            Self::RealBookJazz => "Real Book (Petaluma)",
            Self::MidnightStudio => "Midnight Studio",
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
                window_bg: rgb(0xEFECE6).into(),
                page_bg: rgb(0xFAF8F5).into(),
                chrome_bg: rgb(0xF4F1EB).into(),
                border: rgb(0xDDD7CC).into(),
                ribbon_bg: rgb(0xFFFFFF).into(),
                ribbon_border: rgb(0x3B82F6).into(),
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
                pill_active_bg: rgb(0x1C1B18).into(),
                pill_active_fg: rgb(0xFAF8F5).into(),
                ok_fg: rgb(0x15803D).into(),
                warn_fg: rgb(0xB45309).into(),
                err_fg: rgb(0xB91C1C).into(),
            },
            Self::RealBookJazz => ThemePalette {
                window_bg: rgb(0xE7DEC9).into(),
                page_bg: rgb(0xF6EFE0).into(),
                chrome_bg: rgb(0xEFE5CE).into(),
                border: rgb(0xD4C5A3).into(),
                ribbon_bg: rgb(0xFBF6EA).into(),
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
                pill_active_bg: rgb(0x3E2F1E).into(),
                pill_active_fg: rgb(0xFBF6EA).into(),
                ok_fg: rgb(0x166534).into(),
                warn_fg: rgb(0x92400E).into(),
                err_fg: rgb(0x991B1B).into(),
            },
            Self::MidnightStudio => ThemePalette {
                window_bg: rgb(0x0F1115).into(),
                page_bg: rgb(0x171A21).into(),
                chrome_bg: rgb(0x13161C).into(),
                border: rgb(0x2A303D).into(),
                ribbon_bg: rgb(0x1E232E).into(),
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
                pill_bg: rgb(0x232936).into(),
                pill_active_bg: rgb(0x60A5FA).into(),
                pill_active_fg: rgb(0x0F1115).into(),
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
    pub chrome_bg: Hsla,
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
    pub pill_active_bg: Hsla,
    pub pill_active_fg: Hsla,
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
