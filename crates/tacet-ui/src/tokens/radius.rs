use gpui::{px, Styled};

/// Concentric corner-radius hierarchy enforcing `R_outer = R_inner + Padding`.
///
/// - `XS (4px)`: keycaps, micro pills, inline tags, 18px tab close slot
/// - `SM (6px)`: all `ListItem`s, `IconButton`s, source rows, A4 sheet cards
/// - `MD (10px)`: compact popovers, context menus, find bar, measure ribbon (`6px + 4px pad`)
/// - `LG (12px)`: modal cards, command palette, manual dialog, continuous paper (`6px + 6px pad`)
pub struct RadiusTokens;

impl RadiusTokens {
    pub const XS: f32 = 4.0;
    pub const SM: f32 = 6.0;
    pub const MD: f32 = 10.0;
    pub const LG: f32 = 12.0;
    /// Inner corner radius for a flush rail seated inside a `1px`-bordered `RADIUS_LG` modal card.
    pub const INNER_LG: f32 = 11.0;
}

/// Fluent GPUI `Styled` extension applying canonical Tacet corner radii.
pub trait StyledRadiusExt: Styled + Sized {
    fn radius_xs(self) -> Self {
        self.rounded(px(RadiusTokens::XS))
    }

    fn radius_sm(self) -> Self {
        self.rounded(px(RadiusTokens::SM))
    }

    fn radius_md(self) -> Self {
        self.rounded(px(RadiusTokens::MD))
    }

    fn radius_lg(self) -> Self {
        self.rounded(px(RadiusTokens::LG))
    }

    fn radius_left_inner_lg(self) -> Self {
        self.rounded_l(px(RadiusTokens::INNER_LG))
    }
}

impl<T: Styled> StyledRadiusExt for T {}
