//! Decoupled GPUI visual design system for Tacet:
//!
//! 1. **5-Dimensional Design Tokens** (`tokens`): Semantic color tiers, concentric corner radii
//!    (`R_outer = R_inner + Padding`), 2px/4px spacing & chrome metrics, 5-tier typography, and
//!    GPU vector icons.
//! 2. **Global Theme Context** (`UiTheme` / `ThemeVariant`): Installed once in GPUI `App` global
//!    state so stateless `RenderOnce` components read active colors without prop-drilling.
//! 3. **Stateless `RenderOnce` Primitives** (`components`): Pure data-driven workbench chrome
//!    components with zero dependency on `tacet-ir`, `tacet-engraving`, `tacet-dialects`,
//!    `tacet-audio`, or `TacetStudio`.

pub mod components;
pub mod icons;
pub mod theme;
pub mod tokens;

pub use components::{
    clamp_popover_origin, ActionChipButton, ActionChipVariant, BadgeTone, BannerStrip,
    ChromeDivider, ContextMenuItem, DotTone, IconButton, KbdBadge, ListItem, MenuDivider,
    ModalCard, MouseDownCallback, PillBadge, PopoverAnchor, PopoverSurface, SearchHeader,
    SectionHeader, SplitDivider, StatusBarShell, StatusDot, StatusItem, StatusTone,
};
pub use icons::{ui_icon, ui_icon_colored, IconSize, UiIcon};
pub use theme::{ThemeVariant, UiTheme};
pub use tokens::{
    apply_dragging_opacity, prefers_serif_latin, BorderTokens, ChromeMetrics, ColorTokens,
    ControlSize, InteractiveTokens, RadiusTokens, RowDensity, ScoreInkTokens, SemanticTokens,
    SpacingTokens, StyledRadiusExt, StyledTypographyExt, SurfaceTokens, TextTokens,
    TypographyTokens,
};

#[cfg(test)]
mod tests {
    use gpui::{point, px, size, Bounds, Hsla, Rgba};

    use super::*;
    use crate::icons::build_icon_paths;

    fn linearize_srgb(c: f32) -> f32 {
        if c <= 0.04045 {
            c / 12.92
        } else {
            ((c + 0.055) / 1.055).powf(2.4)
        }
    }

    fn relative_luminance(color: Hsla) -> f32 {
        let rgba: Rgba = color.into();
        0.2126 * linearize_srgb(rgba.r)
            + 0.7152 * linearize_srgb(rgba.g)
            + 0.0722 * linearize_srgb(rgba.b)
    }

    fn contrast_ratio(a: Hsla, b: Hsla) -> f32 {
        let la = relative_luminance(a);
        let lb = relative_luminance(b);
        let (hi, lo) = if la >= lb { (la, lb) } else { (lb, la) };
        (hi + 0.05) / (lo + 0.05)
    }

    #[test]
    fn concentric_radius_tokens_satisfy_nested_geometry_law() {
        assert_eq!(
            RadiusTokens::MD,
            RadiusTokens::SM + SpacingTokens::POPOVER_PAD,
            "Popover outer radius (10px) must equal inner row radius (6px) + popover padding (4px)"
        );
        assert_eq!(
            RadiusTokens::LG,
            RadiusTokens::SM + SpacingTokens::MODAL_LIST_PAD,
            "Modal outer radius (12px) must equal inner row radius (6px) + modal list padding (6px)"
        );
        assert_eq!(
            RadiusTokens::INNER_LG,
            RadiusTokens::LG - 1.0,
            "Inner modal rail radius must subtract the 1px outer card border"
        );
    }

    #[test]
    fn all_three_themes_satisfy_wcag_contrast_thresholds() {
        for &variant in ThemeVariant::ALL {
            let c = UiTheme::for_variant(variant).colors;

            let paper_cr = contrast_ratio(c.text.primary, c.surface.paper_bg);
            assert!(
                paper_cr >= 7.0,
                "{variant:?}: text.primary vs paper_bg contrast {paper_cr:.2} < 7.0 (WCAG AAA)"
            );

            let elevated_cr = contrast_ratio(c.text.primary, c.surface.elevated_bg);
            assert!(
                elevated_cr >= 7.0,
                "{variant:?}: text.primary vs elevated_bg contrast {elevated_cr:.2} < 7.0 (WCAG AAA)"
            );

            let chrome_cr = contrast_ratio(c.text.primary, c.surface.chrome_bg);
            assert!(
                chrome_cr >= 7.0,
                "{variant:?}: text.primary vs chrome_bg contrast {chrome_cr:.2} < 7.0 (WCAG AAA)"
            );

            let muted_cr = contrast_ratio(c.text.muted, c.surface.chrome_bg);
            assert!(
                muted_cr >= 4.5,
                "{variant:?}: text.muted vs chrome_bg contrast {muted_cr:.2} < 4.5 (WCAG AA)"
            );

            let on_accent_cr = contrast_ratio(c.text.on_accent, c.text.accent);
            assert!(
                on_accent_cr >= 4.5,
                "{variant:?}: text.on_accent vs text.accent contrast {on_accent_cr:.2} < 4.5 (WCAG AA)"
            );
        }
    }

    #[test]
    fn every_ui_icon_builds_valid_vector_paths_at_all_sizes() {
        for &sz in IconSize::ALL {
            let d = sz.px_size();
            let bounds = Bounds::new(point(px(0.0), px(0.0)), size(px(d), px(d)));
            for &icon in UiIcon::ALL {
                let paths = build_icon_paths(icon, bounds);
                assert!(
                    !paths.is_empty(),
                    "UiIcon::{icon:?} produced zero vector paths at {sz:?} ({d}px)"
                );
            }
        }
    }
}
