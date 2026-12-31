use gpui::{px, FontWeight, Styled};

/// Canonical font family names and 5-tier typographic scale for Tacet workbench chrome.
pub struct TypographyTokens;

impl TypographyTokens {
    pub const FONT_MONO: &'static str = "Menlo";
    pub const FONT_EDITORIAL_SERIF: &'static str = "Georgia";

    pub const MICRO_SIZE: f32 = 11.0;
    pub const MICRO_LH: f32 = 14.0;

    pub const CAPTION_SIZE: f32 = 12.0;
    pub const CAPTION_LH: f32 = 16.0;

    pub const TAB_SIZE: f32 = 12.5;
    pub const TAB_LH: f32 = 16.0;

    pub const BODY_SIZE: f32 = 13.0;
    pub const BODY_LH: f32 = 18.0;

    pub const META_SIZE: f32 = 14.0;
    pub const META_LH: f32 = 20.0;

    pub const HEADING_LG_SIZE: f32 = 18.0;
    pub const HEADING_LG_LH: f32 = 24.0;

    pub const HEADING_XL_SIZE: f32 = 20.0;
    pub const HEADING_XL_LH: f32 = 26.0;

    pub const EDITORIAL_TITLE_SIZE: f32 = 24.0;
    pub const EDITORIAL_TITLE_LH: f32 = 30.0;
}

/// Returns `true` when `text` uses Latin / Western European accented characters and music symbols
/// supported cleanly by `"Georgia"` serif (English, French, German), falling back to the native
/// OS system sans-serif for CJK, Kana, and Hangul scripts.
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

/// Fluent GPUI `Styled` extension applying canonical Tacet typographic tokens.
pub trait StyledTypographyExt: Styled + Sized {
    fn ui_micro(self) -> Self {
        self.text_size(px(TypographyTokens::MICRO_SIZE))
            .line_height(px(TypographyTokens::MICRO_LH))
            .font_weight(FontWeight::MEDIUM)
    }

    fn ui_caption(self) -> Self {
        self.text_size(px(TypographyTokens::CAPTION_SIZE))
            .line_height(px(TypographyTokens::CAPTION_LH))
    }

    fn ui_tab_label(self) -> Self {
        self.text_size(px(TypographyTokens::TAB_SIZE))
            .line_height(px(TypographyTokens::TAB_LH))
    }

    fn ui_body(self) -> Self {
        self.text_size(px(TypographyTokens::BODY_SIZE))
            .line_height(px(TypographyTokens::BODY_LH))
    }

    fn ui_prose(self) -> Self {
        self.text_size(px(TypographyTokens::CAPTION_SIZE))
            .line_height(px(20.0))
    }

    fn ui_heading_sm(self) -> Self {
        self.text_size(px(TypographyTokens::META_SIZE))
            .line_height(px(TypographyTokens::META_LH))
            .font_weight(FontWeight::BOLD)
    }

    fn ui_heading_lg(self) -> Self {
        self.text_size(px(TypographyTokens::HEADING_LG_SIZE))
            .line_height(px(TypographyTokens::HEADING_LG_LH))
            .font_weight(FontWeight::BOLD)
    }

    fn ui_heading_xl(self) -> Self {
        self.text_size(px(TypographyTokens::HEADING_XL_SIZE))
            .line_height(px(TypographyTokens::HEADING_XL_LH))
            .font_weight(FontWeight::BOLD)
    }

    fn ui_mono_caption(self) -> Self {
        self.font_family(TypographyTokens::FONT_MONO)
            .text_size(px(TypographyTokens::CAPTION_SIZE))
            .line_height(px(TypographyTokens::CAPTION_LH))
    }

    fn ui_mono_body(self) -> Self {
        self.font_family(TypographyTokens::FONT_MONO)
            .text_size(px(TypographyTokens::BODY_SIZE))
            .line_height(px(TypographyTokens::BODY_LH))
    }

    /// Monospace for Latin/ASCII code snippets; falls back to OS CJK font when ideographs appear.
    fn ui_code_line(self, sample: &str) -> Self {
        let base = self
            .text_size(px(TypographyTokens::CAPTION_SIZE))
            .line_height(px(19.0));
        if sample.chars().all(|c| (c as u32) < 0x2E80) {
            base.font_family(TypographyTokens::FONT_MONO)
        } else {
            base
        }
    }

    fn ui_editorial_title(self, text: &str) -> Self {
        let base = self
            .text_size(px(TypographyTokens::EDITORIAL_TITLE_SIZE))
            .line_height(px(TypographyTokens::EDITORIAL_TITLE_LH))
            .font_weight(FontWeight::BOLD);
        if prefers_serif_latin(text) {
            base.font_family(TypographyTokens::FONT_EDITORIAL_SERIF)
        } else {
            base
        }
    }

    fn ui_editorial_subtitle(self, text: &str) -> Self {
        let base = self
            .text_size(px(TypographyTokens::HEADING_XL_SIZE))
            .line_height(px(TypographyTokens::HEADING_XL_LH))
            .font_weight(FontWeight::BOLD);
        if prefers_serif_latin(text) {
            base.font_family(TypographyTokens::FONT_EDITORIAL_SERIF)
        } else {
            base
        }
    }

    fn ui_editorial_meta(self, text: &str) -> Self {
        let base = self
            .text_size(px(TypographyTokens::META_SIZE))
            .line_height(px(TypographyTokens::META_LH));
        if prefers_serif_latin(text) {
            base.font_family(TypographyTokens::FONT_EDITORIAL_SERIF)
                .italic()
        } else {
            base
        }
    }
}

impl<T: Styled> StyledTypographyExt for T {}
