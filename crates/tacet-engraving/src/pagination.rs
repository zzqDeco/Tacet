//! A4 / US Letter multi-page layout engine for print preview and publication-grade PDF export.

use std::sync::Arc;

use tacet_ir::ScoreDocument;

use crate::jianpu_layout::engrave_score_with_options;
use crate::types::{EngraveOptions, EngravedSystem, MusicFontTheme, NotationViewMode};

/// Standard printable sheet music paper dimensions in typographic points (`1 pt = 1/72 in`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum PageSize {
    #[default]
    A4,
    UsLetter,
}

impl PageSize {
    pub const fn dimensions_pt(self) -> (f32, f32) {
        match self {
            Self::A4 => (595.28, 841.89),
            Self::UsLetter => (612.0, 792.0),
        }
    }
}

/// Configuration controlling pagination scale and margins.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PageLayoutConfig {
    pub page_size: PageSize,
    pub pt_per_sp: f32,
    pub margin_pt: f32,
}

impl Default for PageLayoutConfig {
    fn default() -> Self {
        Self {
            page_size: PageSize::A4,
            pt_per_sp: 5.2,
            margin_pt: 42.0,
        }
    }
}

/// One paginated sheet containing positioned systems `(top_y_pt, EngravedSystem)`.
#[derive(Debug, Clone)]
pub struct EngravedPage {
    pub page_number: usize,
    pub total_pages: usize,
    pub title: String,
    pub composer: String,
    pub font_theme: MusicFontTheme,
    pub width_pt: f32,
    pub height_pt: f32,
    pub margin_pt: f32,
    pub pt_per_sp: f32,
    pub systems: Vec<(f32, Arc<EngravedSystem>)>,
}

/// Engraves and paginates `doc` into discrete A4 / US Letter pages with balanced vertical spacing.
pub fn paginate_score(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    cfg: PageLayoutConfig,
) -> Vec<EngravedPage> {
    paginate_score_with_view(doc, font_theme, cfg, NotationViewMode::Staff)
}

/// Engraves and paginates `doc` in the chosen `NotationViewMode` (`Staff`, `Jianpu`, or `Dual`).
pub fn paginate_score_with_view(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    cfg: PageLayoutConfig,
    view_mode: NotationViewMode,
) -> Vec<EngravedPage> {
    paginate_score_with_options(
        doc,
        font_theme,
        cfg,
        EngraveOptions {
            view_mode,
            collapse_multimeasure_rests: false,
        },
    )
}

/// Engraves and paginates `doc` using full `EngraveOptions` (including multi-measure rest collapsing).
pub fn paginate_score_with_options(
    doc: &ScoreDocument,
    font_theme: MusicFontTheme,
    cfg: PageLayoutConfig,
    opts: EngraveOptions,
) -> Vec<EngravedPage> {
    let (width_pt, height_pt) = cfg.page_size.dimensions_pt();
    let content_w_pt = (width_pt - 2.0 * cfg.margin_pt).max(200.0);
    let viewport_w_sp = content_w_pt / cfg.pt_per_sp.max(1.0);
    let engraved = engrave_score_with_options(doc, font_theme, viewport_w_sp, opts);

    let first_header_pt = 64.0f32;
    let cont_header_pt = 24.0f32;
    let footer_pt = 28.0f32;
    let sys_gap_pt = 16.0f32;

    let mut raw_pages: Vec<Vec<(f32, Arc<EngravedSystem>)>> = Vec::new();
    let mut cur_systems: Vec<(f32, Arc<EngravedSystem>)> = Vec::new();
    let mut cur_y = cfg.margin_pt + first_header_pt;
    let mut page_limit_y = height_pt - cfg.margin_pt - footer_pt;

    for sys in engraved.systems {
        let sys_h_pt = sys.height_sp * cfg.pt_per_sp;
        if !cur_systems.is_empty() && cur_y + sys_h_pt > page_limit_y {
            raw_pages.push(cur_systems);
            cur_systems = Vec::new();
            cur_y = cfg.margin_pt + cont_header_pt;
            page_limit_y = height_pt - cfg.margin_pt - footer_pt;
        }
        cur_systems.push((cur_y, sys));
        cur_y += sys_h_pt + sys_gap_pt;
    }

    if !cur_systems.is_empty() || raw_pages.is_empty() {
        raw_pages.push(cur_systems);
    }

    let total_pages = raw_pages.len();
    raw_pages
        .into_iter()
        .enumerate()
        .map(|(idx, systems)| EngravedPage {
            page_number: idx + 1,
            total_pages,
            title: doc.meta.title.clone(),
            composer: doc.meta.composer.clone(),
            font_theme,
            width_pt,
            height_pt,
            margin_pt: cfg.margin_pt,
            pt_per_sp: cfg.pt_per_sp,
            systems,
        })
        .collect()
}
