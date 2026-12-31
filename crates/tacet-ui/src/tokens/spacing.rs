use gpui::Styled;

/// Canonical 2px / 4px spacing scale used across all workbench layouts and overlays.
pub struct SpacingTokens;

impl SpacingTokens {
    pub const SPACE_2: f32 = 2.0;
    pub const SPACE_4: f32 = 4.0;
    pub const SPACE_6: f32 = 6.0;
    pub const SPACE_8: f32 = 8.0;
    pub const SPACE_10: f32 = 10.0;
    pub const SPACE_12: f32 = 12.0;
    pub const SPACE_16: f32 = 16.0;
    pub const SPACE_24: f32 = 24.0;

    /// Inner padding of compact popovers (`RADIUS_MD (10) = RADIUS_SM (6) + POPOVER_PAD (4)`).
    pub const POPOVER_PAD: f32 = 4.0;
    /// Inner padding of modal list containers (`RADIUS_LG (12) = RADIUS_SM (6) + MODAL_LIST_PAD (6)`).
    pub const MODAL_LIST_PAD: f32 = 6.0;
}

/// Canonical workbench chrome dimensions and layout invariants.
pub struct ChromeMetrics;

impl ChromeMetrics {
    pub const TITLEBAR_HEIGHT: f32 = 36.0;
    pub const BREADCRUMB_HEIGHT: f32 = 26.0;
    pub const BANNER_HEIGHT: f32 = 26.0;
    pub const STATUSBAR_HEIGHT: f32 = 24.0;
    pub const FOCUS_DRAG_STRIP_H: f32 = 28.0;

    pub const SIDEBAR_WIDTH: f32 = 224.0;
    pub const MACOS_TRAFFIC_LIGHT_SPACER_W: f32 = 76.0;
    pub const MACOS_TRAFFIC_LIGHT_INSET: f32 = 78.0;
    pub const SPLITTER_SIZE: f32 = 4.0;

    pub const TAB_PINNED_MIN_W: f32 = 72.0;
    pub const TAB_PINNED_MAX_W: f32 = 148.0;
    pub const TAB_MIN_W: f32 = 112.0;
    pub const TAB_MAX_W: f32 = 216.0;
    pub const TAB_CLOSE_SLOT: f32 = 18.0;
    pub const TAB_ACTIVE_BAR_H: f32 = 2.0;
    pub const DRAGGING_TAB_OPACITY: f32 = 0.68;

    pub const PALETTE_MODAL_W: f32 = 560.0;
    pub const PALETTE_HEADER_H: f32 = 44.0;
    pub const PALETTE_LIST_MAX_H: f32 = 360.0;
    pub const PALETTE_TOP_OFFSET: f32 = 84.0;

    pub const FIND_BAR_W: f32 = 388.0;
    pub const FIND_BAR_ROW_H: f32 = 36.0;
    pub const FIND_SUMMARY_H: f32 = 24.0;
    pub const FIND_BAR_TOP_NORMAL: f32 = 68.0;
    pub const FIND_BAR_TOP_FOCUS: f32 = 16.0;

    pub const CONTEXT_MENU_W: f32 = 232.0;
    pub const OVERFLOW_POPOVER_W: f32 = 276.0;
    pub const BREADCRUMB_POPOVER_W: f32 = 252.0;
    pub const POPOVER_MAX_H: f32 = 360.0;

    pub const MANUAL_MODAL_MAX_W: f32 = 880.0;
    pub const MANUAL_MODAL_H: f32 = 620.0;
    pub const MANUAL_TOC_W: f32 = 244.0;

    pub const SCORE_PAPER_MAX_W: f32 = 1160.0;
    pub const SOURCE_PAPER_MAX_W: f32 = 920.0;
}

/// Standardized interactive icon-button footprints (replacing ad-hoc 20/24/26px sizes).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum ControlSize {
    /// Compact `22 × 22px` footprint for floating search bars and sidebar section actions.
    Sm,
    /// Standard `26 × 26px` footprint for integrated titlebar and modal chrome controls.
    #[default]
    Md,
}

impl ControlSize {
    pub const fn px_size(self) -> f32 {
        match self {
            Self::Sm => 22.0,
            Self::Md => 26.0,
        }
    }
}

/// Vertical density for unified `ListItem` rows across menus, sidebars, and modals.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum RowDensity {
    /// Compact `26px` row for sidebar trees, context menus, overflow & breadcrumb popovers.
    #[default]
    Compact,
    /// Comfortable `34px` row for Quick Open / Command Palette and two-line manual TOC entries.
    Comfortable,
}

/// Applies the canonical dragged-tab dim opacity when `dragging` is active.
pub fn apply_dragging_opacity<E: Styled>(el: E, dragging: bool) -> E {
    if dragging {
        el.opacity(ChromeMetrics::DRAGGING_TAB_OPACITY)
    } else {
        el
    }
}
