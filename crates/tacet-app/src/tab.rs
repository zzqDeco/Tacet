//! Per-tab document state with canonical content-hash dirty tracking for Tacet's multi-tab editor.

use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};
use std::path::PathBuf;
use std::sync::Arc;

use tacet_authoring_api::{InlineSessionState, ScoreSelection};
use tacet_engraving::{EngravedScore, IncrementalEngraveCache, NotationViewMode};
use tacet_format::to_tacet_string;
use tacet_i18n::{bundle, Locale};
use tacet_ir::{DocumentHistory, ScoreDocument};

use crate::studio::SamplePreset;
use crate::theme::StudioTheme;

/// Computes a fast, deterministic content fingerprint for dirty-state detection.
/// Because this hashes canonical `.tacet` serialization, undoing back to the saved state
/// automatically clears the tab's dirty indicator.
pub fn compute_doc_fingerprint(doc: &ScoreDocument) -> u64 {
    let serialized = to_tacet_string(doc).unwrap_or_default();
    let mut hasher = DefaultHasher::new();
    serialized.hash(&mut hasher);
    hasher.finish()
}

/// Cached engraving snapshot keyed by `(doc_revision, theme, quantized_width_sp, view_mode, focused_part_idx)`.
pub type EngravedCacheEntry = (
    u64,
    StudioTheme,
    i32,
    NotationViewMode,
    Option<usize>,
    Arc<EngravedScore>,
);

/// Self-contained document tab inside `TacetStudio`.
pub struct EditorTab {
    pub id: u64,
    pub document: ScoreDocument,
    pub doc_revision: u64,
    pub saved_fingerprint: u64,
    pub current_fingerprint: u64,
    pub history: DocumentHistory,
    pub file_path: Option<PathBuf>,
    pub untitled_num: Option<u32>,
    pub selection: ScoreSelection,
    pub range_anchor: Option<usize>,
    pub inline_session: Option<InlineSessionState>,
    pub inline_cursor_byte: usize,
    pub engraved_cache: Option<EngravedCacheEntry>,
    pub incremental_cache: IncrementalEngraveCache,
    pub dirty_measures: std::collections::HashSet<usize>,
    pub focused_part_idx: Option<usize>,
    pub active_preset: Option<SamplePreset>,
}

impl EditorTab {
    /// Creates a fresh clean blank lead-sheet tab localized to `locale`.
    pub fn new_blank(id: u64, untitled_num: u32, locale: Locale) -> Self {
        let b = bundle(locale);
        let mut doc = ScoreDocument::sample_blank_lead_sheet();
        doc.meta.title = b.untitled_title(untitled_num);
        doc.meta.composer = b.sidebar.untitled_composer.clone();
        let fp = compute_doc_fingerprint(&doc);
        Self {
            id,
            document: doc,
            doc_revision: 1,
            saved_fingerprint: fp,
            current_fingerprint: fp,
            history: DocumentHistory::default(),
            file_path: None,
            untitled_num: Some(untitled_num),
            selection: ScoreSelection::default(),
            range_anchor: None,
            inline_session: None,
            inline_cursor_byte: 0,
            engraved_cache: None,
            incremental_cache: IncrementalEngraveCache::default(),
            dirty_measures: std::collections::HashSet::new(),
            focused_part_idx: None,
            active_preset: Some(SamplePreset::BlankScore),
        }
    }

    /// Creates a clean tab from an existing `ScoreDocument` (opened from disk or a starter template).
    pub fn from_document(
        id: u64,
        document: ScoreDocument,
        file_path: Option<PathBuf>,
        preset: Option<SamplePreset>,
    ) -> Self {
        let fp = compute_doc_fingerprint(&document);
        Self {
            id,
            document,
            doc_revision: 1,
            saved_fingerprint: fp,
            current_fingerprint: fp,
            history: DocumentHistory::default(),
            file_path,
            untitled_num: None,
            selection: ScoreSelection::default(),
            range_anchor: None,
            inline_session: None,
            inline_cursor_byte: 0,
            engraved_cache: None,
            incremental_cache: IncrementalEngraveCache::default(),
            dirty_measures: std::collections::HashSet::new(),
            focused_part_idx: None,
            active_preset: preset,
        }
    }

    /// Returns the inclusive measure range selected on this tab (`min..=max`).
    pub fn selected_measure_range(&self) -> std::ops::RangeInclusive<usize> {
        let cur = self.selection.measure_idx;
        match self.range_anchor {
            Some(a) => a.min(cur)..=a.max(cur),
            None => cur..=cur,
        }
    }

    /// Returns `true` whenever the current score differs from the last saved/opened snapshot.
    pub fn is_dirty(&self) -> bool {
        self.current_fingerprint != self.saved_fingerprint
    }

    /// Advances the engraving cache revision and recomputes the dirty-tracking fingerprint.
    pub fn bump_revision(&mut self) {
        self.doc_revision = self.doc_revision.wrapping_add(1);
        self.current_fingerprint = compute_doc_fingerprint(&self.document);
    }

    /// Marks the tab as cleanly saved (optionally binding a new on-disk `path`).
    pub fn mark_saved(&mut self, path: Option<PathBuf>) {
        if let Some(p) = path {
            self.file_path = Some(p);
            self.untitled_num = None;
            self.active_preset = None;
        }
        self.current_fingerprint = compute_doc_fingerprint(&self.document);
        self.saved_fingerprint = self.current_fingerprint;
    }

    /// Display label rendered on the document tab pill and window title.
    pub fn tab_title(&self, locale: Locale) -> String {
        if let Some(name) = self
            .file_path
            .as_ref()
            .and_then(|p| p.file_name())
            .and_then(|s| s.to_str())
        {
            return name.to_owned();
        }
        let meta_title = self.document.meta.title.trim();
        if !meta_title.is_empty() {
            return meta_title.to_owned();
        }
        bundle(locale).untitled_title(self.untitled_num.unwrap_or(1))
    }

    /// Suggested filename when opening the native Save As dialog.
    pub fn suggested_filename(&self, ext: &str) -> String {
        if let Some(stem) = self
            .file_path
            .as_ref()
            .and_then(|p| p.file_stem())
            .and_then(|s| s.to_str())
            .filter(|s| !s.trim().is_empty())
        {
            return format!("{stem}.{ext}");
        }
        let slug: String = self
            .document
            .meta
            .title
            .trim()
            .chars()
            .map(|c| {
                if c.is_alphanumeric() || c == '-' || c == '_' {
                    c
                } else {
                    '-'
                }
            })
            .collect();
        let trimmed = slug.trim_matches('-');
        if trimmed.is_empty() {
            format!("untitled.{ext}")
        } else {
            format!("{trimmed}.{ext}")
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tacet_ir::{EditOrigin, ScoreOp, ScoreTransaction};

    #[test]
    fn dirty_fingerprint_tracks_edits_undo_to_clean_and_save() {
        let mut tab = EditorTab::new_blank(1, 1, Locale::ZhCn);
        assert!(!tab.is_dirty());
        assert_eq!(tab.tab_title(Locale::ZhCn), "未命名乐谱 1");

        let tx = ScoreTransaction::new(
            "Append measure",
            EditOrigin::CanvasInteraction,
            vec![ScoreOp::AppendEmptyMeasure],
        );
        tab.history.apply(&mut tab.document, tx).unwrap();
        tab.bump_revision();
        assert!(tab.is_dirty());

        // Undoing back to the original snapshot clears the dirty indicator automatically!
        tab.history.undo(&mut tab.document).unwrap();
        tab.bump_revision();
        assert!(!tab.is_dirty());

        // Redoing marks it dirty again until saved.
        tab.history.redo(&mut tab.document).unwrap();
        tab.bump_revision();
        assert!(tab.is_dirty());

        tab.mark_saved(Some(PathBuf::from("/tmp/my-etude.tacet")));
        assert!(!tab.is_dirty());
        assert_eq!(tab.tab_title(Locale::ZhCn), "my-etude.tacet");
    }
}
