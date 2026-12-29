//! Per-tab document state with canonical content-hash dirty tracking for Tacet's multi-tab editor.

use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

use tacet_authoring_api::{InlineSessionState, ScoreSelection};
use tacet_engraving::{EngravedPage, EngravedScore, IncrementalEngraveCache, NotationViewMode};
use tacet_i18n::{bundle, Locale};
use tacet_ir::{DirtySummary, DocumentHistory, ScoreDocument, ScoreTransaction};

use crate::studio::{AuthoringMode, SamplePreset};
use crate::theme::StudioTheme;
use crate::workspace_fs::{DiskConflictKind, DiskFileStamp};

/// Computes a fast, zero-allocation deterministic content fingerprint for dirty-state detection.
/// Because this hashes canonical logical score content, undoing back to the saved state
/// automatically clears the tab's dirty indicator.
pub fn compute_doc_fingerprint(doc: &ScoreDocument) -> u64 {
    doc.content_fingerprint()
}

/// Cached engraving snapshot keyed by `(doc_revision, theme, quantized_width_sp, view_mode, focused_part_idx, concert_pitch)`.
pub type EngravedCacheEntry = (
    u64,
    StudioTheme,
    i32,
    NotationViewMode,
    Option<usize>,
    bool,
    Arc<EngravedScore>,
);

/// Cached A4 paginated snapshot keyed by `(doc_revision, theme, view_mode, focused_part_idx, concert_pitch)`.
pub type PaginatedCacheEntry = (
    u64,
    StudioTheme,
    NotationViewMode,
    Option<usize>,
    bool,
    Arc<Vec<EngravedPage>>,
);

/// Per-tab / per-pane independent view and authoring presentation settings.
#[derive(Debug, Clone, PartialEq)]
pub struct TabViewConfig {
    pub notation_view: NotationViewMode,
    pub page_view_mode: bool,
    pub source_view_mode: bool,
    pub concert_pitch_mode: bool,
    pub px_per_sp: f32,
    pub authoring_mode: AuthoringMode,
    pub lyrics_mode: bool,
    pub active_lyric_verse: u8,
}

impl Default for TabViewConfig {
    fn default() -> Self {
        Self {
            notation_view: NotationViewMode::Staff,
            page_view_mode: false,
            source_view_mode: false,
            concert_pitch_mode: false,
            px_per_sp: 11.5,
            authoring_mode: AuthoringMode::LilyRelative,
            lyrics_mode: false,
            active_lyric_verse: 1,
        }
    }
}

/// Self-contained document tab inside `TacetStudio`.
pub struct EditorTab {
    pub id: u64,
    pub document: ScoreDocument,
    pub doc_revision: u64,
    pub saved_fingerprint: u64,
    pub current_fingerprint: u64,
    pub(crate) history: DocumentHistory,
    pub file_path: Option<PathBuf>,
    pub untitled_num: Option<u32>,
    pub is_pinned: bool,
    pub is_preview: bool,
    pub pane_idx: usize,
    pub buffer_group_id: u64,
    pub view: TabViewConfig,
    pub selection: ScoreSelection,
    pub range_anchor: Option<usize>,
    pub inline_session: Option<InlineSessionState>,
    pub inline_cursor_byte: usize,
    pub engraved_cache: Option<EngravedCacheEntry>,
    pub paginated_cache: Option<PaginatedCacheEntry>,
    pub incremental_cache: IncrementalEngraveCache,
    pub dirty_measures: std::collections::HashSet<usize>,
    pub focused_part_idx: Option<usize>,
    pub active_preset: Option<SamplePreset>,
    pub scroll_offset_y: f32,
    pub last_snapshotted_fingerprint: Option<u64>,
    pub disk_stamp: Option<DiskFileStamp>,
    pub disk_conflict: Option<DiskConflictKind>,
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
            is_pinned: false,
            is_preview: false,
            pane_idx: 0,
            buffer_group_id: id,
            view: TabViewConfig::default(),
            selection: ScoreSelection::default(),
            range_anchor: None,
            inline_session: None,
            inline_cursor_byte: 0,
            engraved_cache: None,
            paginated_cache: None,
            incremental_cache: IncrementalEngraveCache::default(),
            dirty_measures: std::collections::HashSet::new(),
            focused_part_idx: None,
            active_preset: Some(SamplePreset::BlankScore),
            scroll_offset_y: 0.0,
            last_snapshotted_fingerprint: None,
            disk_stamp: None,
            disk_conflict: None,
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
        let disk_stamp = file_path.as_deref().and_then(DiskFileStamp::capture);
        Self {
            id,
            document,
            doc_revision: 1,
            saved_fingerprint: fp,
            current_fingerprint: fp,
            history: DocumentHistory::default(),
            file_path,
            untitled_num: None,
            is_pinned: false,
            is_preview: false,
            pane_idx: 0,
            buffer_group_id: id,
            view: TabViewConfig::default(),
            selection: ScoreSelection::default(),
            range_anchor: None,
            inline_session: None,
            inline_cursor_byte: 0,
            engraved_cache: None,
            paginated_cache: None,
            incremental_cache: IncrementalEngraveCache::default(),
            dirty_measures: std::collections::HashSet::new(),
            focused_part_idx: None,
            active_preset: preset,
            scroll_offset_y: 0.0,
            last_snapshotted_fingerprint: None,
            disk_stamp,
            disk_conflict: None,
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

    /// Applies `DirtySummary` invalidations to the incremental engraving cache and advances revision.
    pub fn record_dirty_summary(&mut self, summary: &DirtySummary) {
        if summary.structure_changed {
            self.incremental_cache.invalidate();
            self.dirty_measures.clear();
        } else {
            self.dirty_measures
                .extend(summary.dirty_measure_indices.iter().copied());
        }
        self.bump_revision();
    }

    /// Atomically applies `tx` to this tab's document, updating dirty measure tracking,
    /// incremental cache invalidation, revision counter, and dirty fingerprint in one place.
    pub fn apply_transaction(&mut self, tx: ScoreTransaction) -> bool {
        self.apply_transaction_coalesced(tx, None)
    }

    /// Atomically applies `tx`, coalescing consecutive edits with the same `coalesce_key`
    /// into a single Undo step while keeping incremental engraving invalidation exact.
    pub fn apply_transaction_coalesced(
        &mut self,
        tx: ScoreTransaction,
        coalesce_key: Option<u64>,
    ) -> bool {
        if let Ok(summary) = self
            .history
            .apply_coalesced(&mut self.document, tx, coalesce_key)
        {
            self.is_preview = false;
            self.record_dirty_summary(&summary);
            true
        } else {
            false
        }
    }

    /// Undoes the top transaction on this tab and propagates dirty/structural invalidation.
    pub fn undo_transaction(&mut self) -> Option<DirtySummary> {
        let summary = self.history.undo(&mut self.document)?;
        self.record_dirty_summary(&summary);
        Some(summary)
    }

    /// Redoes the last undone transaction on this tab and propagates dirty/structural invalidation.
    pub fn redo_transaction(&mut self) -> Option<DirtySummary> {
        let summary = self.history.redo(&mut self.document)?;
        self.record_dirty_summary(&summary);
        Some(summary)
    }

    /// Ends any active Undo-coalescing run (e.g. when moving to another measure or voice).
    pub fn break_history_coalescing(&mut self) {
        self.history.break_coalescing();
    }

    #[allow(dead_code)]
    pub fn can_undo(&self) -> bool {
        self.history.can_undo()
    }

    #[allow(dead_code)]
    pub fn can_redo(&self) -> bool {
        self.history.can_redo()
    }

    /// Marks the tab as cleanly saved (optionally binding a new on-disk `path`).
    pub fn mark_saved(&mut self, path: Option<PathBuf>) {
        if let Some(p) = path {
            self.file_path = Some(p);
            self.untitled_num = None;
            self.active_preset = None;
        }
        self.is_preview = false;
        self.disk_conflict = None;
        self.disk_stamp = self.file_path.as_deref().and_then(DiskFileStamp::capture);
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

/// Computes display titles for `tabs`, automatically appending minimal distinguishing parent
/// directory suffixes when two or more file-backed tabs share the exact same filename
/// (e.g. `etude.tacet — draft` vs `etude.tacet — final`).
pub fn compute_disambiguated_tab_titles(tabs: &[EditorTab], locale: Locale) -> Vec<String> {
    let base_titles: Vec<String> = tabs.iter().map(|t| t.tab_title(locale)).collect();
    let mut by_title: HashMap<&str, Vec<usize>> = HashMap::new();
    for (idx, tab) in tabs.iter().enumerate() {
        if tab.file_path.is_some() {
            by_title
                .entry(base_titles[idx].as_str())
                .or_default()
                .push(idx);
        }
    }

    let mut out = base_titles.clone();
    for indices in by_title.values() {
        // Deduplicate identical canonical/path strings (e.g. split views of the same file)
        // so splitting one file into two panes does not needlessly disambiguate against itself.
        let mut distinct_paths: Vec<&PathBuf> = Vec::new();
        for &idx in indices {
            if let Some(p) = tabs[idx].file_path.as_ref() {
                if !distinct_paths.contains(&p) {
                    distinct_paths.push(p);
                }
            }
        }
        if distinct_paths.len() < 2 {
            continue;
        }

        let mut chosen_depth = 1usize;
        for depth in 1..=3 {
            let mut seen = std::collections::HashSet::new();
            let mut all_unique = true;
            for path in &distinct_paths {
                let suffix = ancestor_suffix(path, depth);
                if !seen.insert(suffix) {
                    all_unique = false;
                    break;
                }
            }
            chosen_depth = depth;
            if all_unique {
                break;
            }
        }

        for &idx in indices {
            if let Some(path) = tabs[idx].file_path.as_ref() {
                let suffix = ancestor_suffix(path, chosen_depth);
                if !suffix.is_empty() {
                    out[idx] = format!("{} — {suffix}", base_titles[idx]);
                }
            }
        }
    }
    out
}

fn ancestor_suffix(path: &std::path::Path, depth: usize) -> String {
    let mut parts: Vec<String> = Vec::new();
    let mut cur = path.parent();
    while parts.len() < depth {
        let Some(dir) = cur else {
            break;
        };
        if let Some(name) = dir.file_name().and_then(|s| s.to_str()) {
            if !name.is_empty() {
                parts.push(name.to_owned());
            }
        }
        cur = dir.parent();
    }
    parts.reverse();
    parts.join("/")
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
        assert!(tab.apply_transaction(tx));
        assert!(tab.is_dirty());

        // Undoing back to the original snapshot clears the dirty indicator automatically!
        assert!(tab.undo_transaction().is_some());
        assert!(!tab.is_dirty());

        // Redoing marks it dirty again until saved.
        assert!(tab.redo_transaction().is_some());
        assert!(tab.is_dirty());

        tab.mark_saved(Some(PathBuf::from("/tmp/my-etude.tacet")));
        assert!(!tab.is_dirty());
        assert_eq!(tab.tab_title(Locale::ZhCn), "my-etude.tacet");
    }

    #[test]
    fn editor_tab_mutations_coalesce_propagate_dirty_measures_and_match_full_engraving() {
        use tacet_engraving::{
            engrave_score, engrave_score_incremental, visual_digest, MusicFontTheme,
        };
        use tacet_ir::{DiatonicStep, EventKind, KeySignature, NoteData, Pitch, VoiceEventSpec};

        let mut tab =
            EditorTab::from_document(2, ScoreDocument::sample_autumn_leaves_etude(), None, None);
        let baseline_eng = engrave_score_incremental(
            &tab.document,
            MusicFontTheme::Bravura,
            92.0,
            false,
            &tab.dirty_measures,
            &mut tab.incremental_cache,
        );
        let baseline_digest = visual_digest(&baseline_eng);

        // Coalesced ribbon typing inside M1 updates dirty_measures and collapses into 1 Undo step.
        let m0 = tab.document.parts[0].measures[0].id;
        let coalesce_key = Some(0u64);
        assert!(tab.apply_transaction_coalesced(
            ScoreTransaction::new(
                "Type C4",
                EditOrigin::DialectBuffer,
                vec![ScoreOp::PatchMeasureVoice {
                    measure: m0,
                    voice_idx: 0,
                    specs: vec![VoiceEventSpec::simple(
                        None,
                        tacet_ir::whole(),
                        0,
                        EventKind::Note(NoteData::new(Pitch::new(DiatonicStep::C, 0, 4))),
                    )],
                }],
            ),
            coalesce_key,
        ));
        assert!(tab.dirty_measures.contains(&0));
        assert!(tab.apply_transaction_coalesced(
            ScoreTransaction::new(
                "Type G4",
                EditOrigin::DialectBuffer,
                vec![ScoreOp::PatchMeasureVoice {
                    measure: m0,
                    voice_idx: 0,
                    specs: vec![VoiceEventSpec::simple(
                        None,
                        tacet_ir::whole(),
                        0,
                        EventKind::Note(NoteData::new(Pitch::new(DiatonicStep::G, 0, 4))),
                    )],
                }],
            ),
            coalesce_key,
        ));

        let dirty = std::mem::take(&mut tab.dirty_measures);
        let inc_after_type = engrave_score_incremental(
            &tab.document,
            MusicFontTheme::Bravura,
            92.0,
            false,
            &dirty,
            &mut tab.incremental_cache,
        );
        let full_after_type = engrave_score(&tab.document, MusicFontTheme::Bravura, 92.0);
        assert_ne!(visual_digest(&inc_after_type), baseline_digest);
        assert_eq!(
            visual_digest(&inc_after_type),
            visual_digest(&full_after_type)
        );

        // Structural change (SetMetadata) invalidates cache and stays 100% identical to full rebuild.
        tab.break_history_coalescing();
        let mut next_meta = tab.document.meta.clone();
        next_meta.initial_key = KeySignature::new(-2);
        assert!(tab.apply_transaction(ScoreTransaction::new(
            "Change key to Bb",
            EditOrigin::CanvasInteraction,
            vec![ScoreOp::SetMetadata(next_meta)],
        )));
        let dirty_struct = std::mem::take(&mut tab.dirty_measures);
        let inc_key = engrave_score_incremental(
            &tab.document,
            MusicFontTheme::Bravura,
            92.0,
            false,
            &dirty_struct,
            &mut tab.incremental_cache,
        );
        assert_eq!(
            visual_digest(&inc_key),
            visual_digest(&engrave_score(&tab.document, MusicFontTheme::Bravura, 92.0))
        );

        // Two Undos (1: key change, 2: coalesced typing run) restore exact baseline digest & clean state.
        assert!(tab.undo_transaction().is_some());
        assert!(tab.undo_transaction().is_some());
        assert!(!tab.is_dirty());
        let dirty_undo = std::mem::take(&mut tab.dirty_measures);
        let inc_restored = engrave_score_incremental(
            &tab.document,
            MusicFontTheme::Bravura,
            92.0,
            false,
            &dirty_undo,
            &mut tab.incremental_cache,
        );
        assert_eq!(visual_digest(&inc_restored), baseline_digest);
    }

    #[test]
    fn disambiguates_duplicate_filenames_and_promotes_preview_on_edit() {
        let mut t1 = EditorTab::from_document(
            1,
            ScoreDocument::sample_ode_to_joy(),
            Some(PathBuf::from("/scores/draft/etude.tacet")),
            None,
        );
        t1.is_preview = true;
        let t2 = EditorTab::from_document(
            2,
            ScoreDocument::sample_ode_to_joy(),
            Some(PathBuf::from("/scores/final/etude.tacet")),
            None,
        );
        let t3 = EditorTab::from_document(
            3,
            ScoreDocument::sample_ode_to_joy(),
            Some(PathBuf::from("/scores/unique.tacet")),
            None,
        );

        let titles = compute_disambiguated_tab_titles(&[t1, t2, t3], Locale::EnUs);
        assert_eq!(titles[0], "etude.tacet — draft");
        assert_eq!(titles[1], "etude.tacet — final");
        assert_eq!(titles[2], "unique.tacet");

        // Deeper ancestor collision resolves cleanly at depth 2.
        let d1 = EditorTab::from_document(
            4,
            ScoreDocument::sample_ode_to_joy(),
            Some(PathBuf::from("/work/v1/piano/score.tacet")),
            None,
        );
        let d2 = EditorTab::from_document(
            5,
            ScoreDocument::sample_ode_to_joy(),
            Some(PathBuf::from("/work/v2/piano/score.tacet")),
            None,
        );
        let deep = compute_disambiguated_tab_titles(&[d1, d2], Locale::EnUs);
        assert_eq!(deep[0], "score.tacet — v1/piano");
        assert_eq!(deep[1], "score.tacet — v2/piano");

        // Preview tab promotes automatically on first edit transaction.
        let mut preview_tab = EditorTab::from_document(
            6,
            ScoreDocument::sample_ode_to_joy(),
            Some(PathBuf::from("/scores/preview.tacet")),
            None,
        );
        preview_tab.is_preview = true;
        assert!(preview_tab.apply_transaction(ScoreTransaction::new(
            "Append bar",
            EditOrigin::CanvasInteraction,
            vec![ScoreOp::AppendEmptyMeasure],
        )));
        assert!(!preview_tab.is_preview);
    }
}
