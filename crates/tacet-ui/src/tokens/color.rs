use gpui::Hsla;

/// Surface elevation hierarchy from desktop backdrop up to elevated popovers and scrims.
#[derive(Debug, Clone, Copy)]
pub struct SurfaceTokens {
    pub desktop_bg: Hsla,
    pub paper_bg: Hsla,
    pub tab_bar_bg: Hsla,
    pub chrome_bg: Hsla,
    pub sidebar_bg: Hsla,
    pub elevated_bg: Hsla,
    pub elevated_translucent_bg: Hsla,
    pub input_bg: Hsla,
    pub pill_bg: Hsla,
    pub pill_subtle_bg: Hsla,
    pub scrim_bg: Hsla,
}

/// Unified hover, pressed, selection, and focus visual feedback tokens.
#[derive(Debug, Clone, Copy)]
pub struct InteractiveTokens {
    pub hover_bg: Hsla,
    pub active_bg: Hsla,
    pub selected_bg: Hsla,
    pub selected_fg: Hsla,
    pub focus_ring: Hsla,
}

/// Border and divider visual weight hierarchy.
#[derive(Debug, Clone, Copy)]
pub struct BorderTokens {
    pub default: Hsla,
    pub subtle: Hsla,
    pub strong: Hsla,
    pub focus: Hsla,
    pub unfocused_tab_accent: Hsla,
}

/// Foreground text hierarchy across light and dark surfaces.
#[derive(Debug, Clone, Copy)]
pub struct TextTokens {
    pub primary: Hsla,
    pub secondary: Hsla,
    pub muted: Hsla,
    pub subtle: Hsla,
    pub disabled: Hsla,
    pub accent: Hsla,
    pub on_accent: Hsla,
}

/// Semantic status feedback colors (beat meter, disk conflicts, diagnostics, live recording).
#[derive(Debug, Clone, Copy)]
pub struct SemanticTokens {
    pub ok_fg: Hsla,
    pub ok_bg: Hsla,
    pub warn_fg: Hsla,
    pub warn_bg: Hsla,
    pub warn_border: Hsla,
    pub err_fg: Hsla,
    pub err_bg: Hsla,
    pub err_border: Hsla,
    pub rec_fg: Hsla,
}

/// Dedicated engraving-canvas ink and cursor colors bridged to `tacet-engraving::ColorRole`.
#[derive(Debug, Clone, Copy)]
pub struct ScoreInkTokens {
    pub staff_line: Hsla,
    pub ink: Hsla,
    pub chord: Hsla,
    pub lyric: Hsla,
    pub dynamic: Hsla,
    pub measure_num: Hsla,
    pub subtle_guide: Hsla,
    pub spotlight_bg: Hsla,
    pub spotlight_border: Hsla,
    pub spotlight_range_border: Hsla,
    pub note_halo_bg: Hsla,
    pub note_halo_border: Hsla,
    pub playback_cursor: Hsla,
}

/// Complete semantic color token bundle for a `UiTheme`.
#[derive(Debug, Clone, Copy)]
pub struct ColorTokens {
    pub surface: SurfaceTokens,
    pub interactive: InteractiveTokens,
    pub border: BorderTokens,
    pub text: TextTokens,
    pub semantic: SemanticTokens,
    pub score: ScoreInkTokens,
}
