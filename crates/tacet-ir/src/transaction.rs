use std::collections::BTreeSet;

use crate::duration::{decompose_duration, duration_from_denom_and_dots, MusicalDuration};
use crate::model::{
    AnchoredChordSymbol, ArticulationSet, DynamicMark, EventId, EventKind, GraceNote,
    GuitarTechnique, LyricToken, MeasureAttributes, MeasureId, MeasureRepeat, NavigationMark,
    OrnamentSet, ScoreDocument, ScoreMetadata, ScoreSpanner, SlurRole, TimedEvent, Voice,
};
use crate::pitch::{IrError, Pitch};
use crate::theory::{transpose_chord_symbol, Clef, KeySignature};

/// Source subsystem that originated a transaction.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum EditOrigin {
    DialectBuffer,
    CanvasInteraction,
    ModalController,
    MidiInput,
    System,
}

/// Declarative patch entry for replacing/updating an event in a measure voice while
/// preserving unprojected metadata (`articulations`, `dynamic`, etc.) when `preserve_id` matches.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct VoiceEventSpec {
    pub preserve_id: Option<EventId>,
    pub duration: MusicalDuration,
    pub dots: u8,
    pub kind: EventKind,
    pub tie_to_next: Option<bool>,
    pub slur: Option<SlurRole>,
    pub articulations: Option<ArticulationSet>,
    pub ornaments: Option<OrnamentSet>,
    pub grace_notes: Option<Vec<GraceNote>>,
    pub dynamic: Option<Option<DynamicMark>>,
}

impl VoiceEventSpec {
    pub fn simple(
        preserve_id: Option<EventId>,
        duration: MusicalDuration,
        dots: u8,
        kind: EventKind,
    ) -> Self {
        Self {
            preserve_id,
            duration,
            dots,
            kind,
            tie_to_next: None,
            slur: None,
            articulations: None,
            ornaments: None,
            grace_notes: None,
            dynamic: None,
        }
    }
}

/// Atomic reversible score mutation operation.
#[derive(Debug, Clone)]
pub enum ScoreOp {
    PatchMeasureVoice {
        measure: MeasureId,
        voice_idx: usize,
        specs: Vec<VoiceEventSpec>,
    },
    PatchMeasureVoiceAt {
        part_idx: usize,
        measure_idx: usize,
        voice_idx: usize,
        specs: Vec<VoiceEventSpec>,
    },
    MutatePitch {
        measure: MeasureId,
        event: EventId,
        note_idx: usize,
        new_pitch: Pitch,
    },
    MutateEventKind {
        measure: MeasureId,
        event: EventId,
        new_kind: EventKind,
    },
    SetNoteGuitarTechnique {
        measure: MeasureId,
        event: EventId,
        note_idx: usize,
        technique: GuitarTechnique,
    },
    SetEventSlur {
        measure: MeasureId,
        event: EventId,
        slur: SlurRole,
    },
    SetPartGuitarConfig {
        part_idx: usize,
        string_tuning: Option<Vec<u8>>,
        capo_fret: u8,
        show_chord_diagrams: bool,
    },
    MutateDuration {
        measure: MeasureId,
        event: EventId,
        new_duration: MusicalDuration,
        dots: u8,
    },
    ToggleTie {
        measure: MeasureId,
        event: EventId,
    },
    ToggleNoteTie {
        measure: MeasureId,
        event: EventId,
        note_idx: usize,
    },
    ToggleDot {
        measure: MeasureId,
        event: EventId,
    },
    SetChordSymbols {
        measure: MeasureId,
        chords: Vec<AnchoredChordSymbol>,
    },
    SetLyrics {
        measure: MeasureId,
        lyrics: Vec<LyricToken>,
    },
    SetVerseLyrics {
        measure: MeasureId,
        verse: u8,
        lyrics: Vec<LyricToken>,
    },
    SetMeasurePickup {
        measure: MeasureId,
        is_pickup: bool,
    },
    ToggleMeasureNavigation {
        measure: MeasureId,
        mark: NavigationMark,
    },
    SetMeasureNavigation {
        measure: MeasureId,
        marks: Vec<NavigationMark>,
    },
    SetRehearsalMark {
        measure: MeasureId,
        mark: Option<String>,
    },
    ToggleOrnament {
        measure: MeasureId,
        event: EventId,
        flag: OrnamentSet,
    },
    SetGraceNotes {
        measure: MeasureId,
        event: EventId,
        grace_notes: Vec<GraceNote>,
    },
    AddSpanner(ScoreSpanner),
    RemoveSpanner {
        id: u64,
    },
    SetSpanners(Vec<ScoreSpanner>),
    TransposeRange {
        start_measure: usize,
        end_measure_exclusive: usize,
        semitones: i8,
        target_key: Option<KeySignature>,
        update_key_signature: bool,
    },
    InsertMeasureAt(usize),
    DeleteMeasureAt(usize),
    SetMeasureAttributes {
        measure: MeasureId,
        attributes: Option<MeasureAttributes>,
    },
    SetMeasureRepeat {
        measure: MeasureId,
        repeat: MeasureRepeat,
    },
    ToggleArticulation {
        measure: MeasureId,
        event: EventId,
        flag: ArticulationSet,
    },
    SetDynamic {
        measure: MeasureId,
        event: EventId,
        dynamic: Option<DynamicMark>,
    },
    SetPartClef {
        part_idx: usize,
        clef: Clef,
    },
    SetPartInstrument {
        part_idx: usize,
        midi_channel: Option<u8>,
        gm_program: Option<u8>,
    },
    SetPartTransposition {
        part_idx: usize,
        semitones: i8,
        /// When `true`, re-transposes written pitches & key signatures by `(old - new)` so
        /// sounding concert pitches stay invariant under the new instrument transposition.
        retranspose_written_notes: bool,
    },
    SetPartMixer {
        part_idx: usize,
        muted: bool,
        solo: bool,
        volume: u8,
        pan: u8,
    },
    RenamePart {
        part_idx: usize,
        name: String,
    },
    ReorderPart {
        from_idx: usize,
        to_idx: usize,
    },
    AddPart {
        id: String,
        name: String,
        clef: Clef,
    },
    RemovePart {
        part_idx: usize,
    },
    SetMetadata(ScoreMetadata),
    AppendEmptyMeasure,
    DeleteLastMeasure,
}

/// Bundled atomic transaction applied as one Undo/Redo unit.
#[derive(Debug, Clone)]
pub struct ScoreTransaction {
    pub label: String,
    pub origin: EditOrigin,
    pub ops: Vec<ScoreOp>,
}

impl ScoreTransaction {
    pub fn new(label: impl Into<String>, origin: EditOrigin, ops: Vec<ScoreOp>) -> Self {
        Self {
            label: label.into(),
            origin,
            ops,
        }
    }
}

/// Summary of invalidated measures returned after applying, undoing, or redoing a transaction.
#[derive(Debug, Clone, Default)]
pub struct DirtySummary {
    pub dirty_measure_indices: BTreeSet<usize>,
    pub structure_changed: bool,
    pub label: String,
}

#[derive(Debug, Clone)]
struct HistoryEntry {
    label: String,
    before: ScoreDocument,
    after: ScoreDocument,
    dirty: DirtySummary,
    coalesce_key: Option<u64>,
}

/// Bounded lossless Undo/Redo history stack preserving exact `EventId`/`MeasureId` keys.
#[derive(Debug, Clone)]
pub struct DocumentHistory {
    undo_stack: Vec<HistoryEntry>,
    redo_stack: Vec<HistoryEntry>,
    max_entries: usize,
}

impl Default for DocumentHistory {
    fn default() -> Self {
        Self::new(200)
    }
}

impl DocumentHistory {
    pub fn new(max_entries: usize) -> Self {
        Self {
            undo_stack: Vec::new(),
            redo_stack: Vec::new(),
            max_entries: max_entries.max(1),
        }
    }

    pub fn can_undo(&self) -> bool {
        !self.undo_stack.is_empty()
    }

    pub fn can_redo(&self) -> bool {
        !self.redo_stack.is_empty()
    }

    pub fn undo_len(&self) -> usize {
        self.undo_stack.len()
    }

    pub fn redo_len(&self) -> usize {
        self.redo_stack.len()
    }

    pub fn clear(&mut self) {
        self.undo_stack.clear();
        self.redo_stack.clear();
    }

    /// Prevents subsequent coalesced edits from merging into the current top Undo entry.
    pub fn break_coalescing(&mut self) {
        if let Some(top) = self.undo_stack.last_mut() {
            top.coalesce_key = None;
        }
    }

    /// Applies `tx` atomically to `doc`; if any operation fails, `doc` remains untouched.
    pub fn apply(
        &mut self,
        doc: &mut ScoreDocument,
        tx: ScoreTransaction,
    ) -> Result<DirtySummary, IrError> {
        self.apply_coalesced(doc, tx, None)
    }

    /// Applies `tx` atomically to `doc`, optionally coalescing consecutive edits that share the
    /// same `coalesce_key` (e.g., keystrokes typed inside a single measure ribbon) into one Undo step.
    pub fn apply_coalesced(
        &mut self,
        doc: &mut ScoreDocument,
        tx: ScoreTransaction,
        coalesce_key: Option<u64>,
    ) -> Result<DirtySummary, IrError> {
        let before = doc.clone();
        let mut dirty = DirtySummary {
            dirty_measure_indices: BTreeSet::new(),
            structure_changed: false,
            label: tx.label.clone(),
        };

        for op in tx.ops {
            if let Err(err) = apply_single_op(doc, op, &mut dirty) {
                *doc = before;
                return Err(err);
            }
        }

        let after = doc.clone();
        if let Some(key) = coalesce_key {
            if let Some(top) = self.undo_stack.last_mut() {
                if top.coalesce_key == Some(key) {
                    top.label = tx.label;
                    top.after = after;
                    top.dirty
                        .dirty_measure_indices
                        .extend(dirty.dirty_measure_indices.iter().copied());
                    top.dirty.structure_changed |= dirty.structure_changed;
                    self.redo_stack.clear();
                    return Ok(dirty);
                }
            }
        }

        self.undo_stack.push(HistoryEntry {
            label: tx.label,
            before,
            after,
            dirty: dirty.clone(),
            coalesce_key,
        });
        if self.undo_stack.len() > self.max_entries {
            self.undo_stack.remove(0);
        }
        self.redo_stack.clear();
        Ok(dirty)
    }

    pub fn undo(&mut self, doc: &mut ScoreDocument) -> Option<DirtySummary> {
        let entry = self.undo_stack.pop()?;
        *doc = entry.before.clone();
        let mut summary = entry.dirty.clone();
        summary.label = format!("Undo: {}", entry.label);
        self.redo_stack.push(entry);
        Some(summary)
    }

    pub fn redo(&mut self, doc: &mut ScoreDocument) -> Option<DirtySummary> {
        let entry = self.redo_stack.pop()?;
        *doc = entry.after.clone();
        let mut summary = entry.dirty.clone();
        summary.label = format!("Redo: {}", entry.label);
        self.undo_stack.push(entry);
        Some(summary)
    }
}

fn patch_measure_voice_at_indices(
    doc: &mut ScoreDocument,
    p_idx: usize,
    m_idx: usize,
    voice_idx: usize,
    specs: Vec<VoiceEventSpec>,
    dirty: &mut DirtySummary,
) {
    dirty.dirty_measure_indices.insert(m_idx);

    let old_ids: Vec<EventId> = doc.parts[p_idx].measures[m_idx]
        .voices
        .get(voice_idx)
        .map(|v| v.events.clone())
        .unwrap_or_default();

    let mut new_ids = Vec::with_capacity(specs.len());
    let mut retained = BTreeSet::new();

    for spec in specs {
        if let Some(existing_id) = spec.preserve_id {
            if old_ids.contains(&existing_id) && !retained.contains(&existing_id) {
                if let Some(ev) = doc.events.get_mut(existing_id) {
                    ev.duration = spec.duration;
                    ev.dots = spec.dots;
                    ev.kind = spec.kind;
                    if let Some(tie) = spec.tie_to_next {
                        let has_partial_chord_tie = !tie
                            && matches!(&ev.kind, EventKind::Chord(notes) if notes.iter().any(|n| n.tie_to_next));
                        if has_partial_chord_tie {
                            ev.tie_to_next = false;
                        } else {
                            ev.set_all_ties(tie);
                        }
                    }
                    if let Some(slur) = spec.slur {
                        ev.slur = slur;
                    }
                    if let Some(art) = spec.articulations {
                        ev.articulations = art;
                    }
                    if let Some(orn) = spec.ornaments {
                        ev.ornaments = orn;
                    }
                    if let Some(gr) = spec.grace_notes {
                        ev.grace_notes = gr;
                    }
                    if let Some(dyn_mark) = spec.dynamic {
                        ev.dynamic = dyn_mark;
                    }
                    retained.insert(existing_id);
                    new_ids.push(existing_id);
                    continue;
                }
            }
        }
        let mut created = TimedEvent {
            duration: spec.duration,
            dots: spec.dots,
            kind: spec.kind,
            articulations: spec.articulations.unwrap_or_default(),
            ornaments: spec.ornaments.unwrap_or_default(),
            grace_notes: spec.grace_notes.unwrap_or_default(),
            dynamic: spec.dynamic.flatten(),
            tie_to_next: false,
            slur: spec.slur.unwrap_or_default(),
        };
        if let Some(tie) = spec.tie_to_next {
            let has_partial_chord_tie = !tie
                && matches!(&created.kind, EventKind::Chord(notes) if notes.iter().any(|n| n.tie_to_next));
            if has_partial_chord_tie {
                created.tie_to_next = false;
            } else {
                created.set_all_ties(tie);
            }
        }
        let new_id = doc.events.insert(created);
        new_ids.push(new_id);
    }

    // Clean up unreferenced old events from this voice.
    for old_id in old_ids {
        if !retained.contains(&old_id) {
            doc.events.remove(old_id);
        }
    }

    let m = &mut doc.parts[p_idx].measures[m_idx];
    while m.voices.len() <= voice_idx {
        m.voices.push(Voice::default());
    }
    m.voices[voice_idx].events = new_ids;
}

fn apply_single_op(
    doc: &mut ScoreDocument,
    op: ScoreOp,
    dirty: &mut DirtySummary,
) -> Result<(), IrError> {
    match op {
        ScoreOp::PatchMeasureVoice {
            measure,
            voice_idx,
            specs,
        } => {
            let (p_idx, m_idx) = doc
                .locate_measure(measure)
                .ok_or(IrError::MeasureNotFound)?;
            patch_measure_voice_at_indices(doc, p_idx, m_idx, voice_idx, specs, dirty);
        }
        ScoreOp::PatchMeasureVoiceAt {
            part_idx,
            measure_idx,
            voice_idx,
            specs,
        } => {
            if part_idx >= doc.parts.len() {
                return Err(IrError::PartOutOfBounds(part_idx));
            }
            if measure_idx >= doc.parts[part_idx].measures.len() {
                return Err(IrError::MeasureNotFound);
            }
            patch_measure_voice_at_indices(doc, part_idx, measure_idx, voice_idx, specs, dirty);
        }
        ScoreOp::MutatePitch {
            measure,
            event,
            note_idx,
            new_pitch,
        } => {
            let (p_idx, m_idx) = doc
                .locate_measure(measure)
                .ok_or(IrError::MeasureNotFound)?;
            dirty.dirty_measure_indices.insert(m_idx);
            let tuning = doc.parts[p_idx].effective_string_tuning().to_vec();
            let capo = doc.parts[p_idx].capo_fret;
            let ev = doc.events.get_mut(event).ok_or(IrError::EventNotFound)?;
            match &mut ev.kind {
                EventKind::Note(note) => {
                    note.pitch = new_pitch;
                    note.accidental_override = None;
                    note.sync_fret_after_pitch_change_with_tuning(&tuning, capo);
                }
                EventKind::Chord(notes) => {
                    if let Some(note) = notes.get_mut(note_idx) {
                        note.pitch = new_pitch;
                        note.accidental_override = None;
                        note.sync_fret_after_pitch_change_with_tuning(&tuning, capo);
                    }
                }
                EventKind::Rest => {
                    ev.kind = EventKind::Note(crate::model::NoteData::new(new_pitch));
                }
            }
        }
        ScoreOp::MutateEventKind {
            measure,
            event,
            new_kind,
        } => {
            let (_, m_idx) = doc
                .locate_measure(measure)
                .ok_or(IrError::MeasureNotFound)?;
            dirty.dirty_measure_indices.insert(m_idx);
            let ev = doc.events.get_mut(event).ok_or(IrError::EventNotFound)?;
            ev.kind = new_kind;
            ev.tie_to_next = match &ev.kind {
                EventKind::Rest => false,
                EventKind::Note(n) => n.tie_to_next,
                EventKind::Chord(notes) => notes.iter().any(|n| n.tie_to_next),
            };
        }
        ScoreOp::SetNoteGuitarTechnique {
            measure,
            event,
            note_idx,
            technique,
        } => {
            let (_, m_idx) = doc
                .locate_measure(measure)
                .ok_or(IrError::MeasureNotFound)?;
            dirty.dirty_measure_indices.insert(m_idx);
            let ev = doc.events.get_mut(event).ok_or(IrError::EventNotFound)?;
            match &mut ev.kind {
                EventKind::Note(note) => {
                    note.technique = technique;
                }
                EventKind::Chord(notes) => {
                    if let Some(note) = notes.get_mut(note_idx) {
                        note.technique = technique;
                    }
                }
                EventKind::Rest => {}
            }
        }
        ScoreOp::SetEventSlur {
            measure,
            event,
            slur,
        } => {
            let (_, m_idx) = doc
                .locate_measure(measure)
                .ok_or(IrError::MeasureNotFound)?;
            dirty.dirty_measure_indices.insert(m_idx);
            let ev = doc.events.get_mut(event).ok_or(IrError::EventNotFound)?;
            ev.slur = slur;
        }
        ScoreOp::SetPartGuitarConfig {
            part_idx,
            string_tuning,
            capo_fret,
            show_chord_diagrams,
        } => {
            let part = doc
                .parts
                .get_mut(part_idx)
                .ok_or(IrError::PartOutOfBounds(part_idx))?;
            part.string_tuning = string_tuning.filter(|t| !t.is_empty() && t.len() <= 8);
            part.capo_fret = capo_fret.min(12);
            part.show_chord_diagrams = show_chord_diagrams;
            dirty.structure_changed = true;
        }
        ScoreOp::MutateDuration {
            measure,
            event,
            new_duration,
            dots,
        } => {
            let (_, m_idx) = doc
                .locate_measure(measure)
                .ok_or(IrError::MeasureNotFound)?;
            dirty.dirty_measure_indices.insert(m_idx);
            let ev = doc.events.get_mut(event).ok_or(IrError::EventNotFound)?;
            ev.duration = new_duration;
            ev.dots = dots;
        }
        ScoreOp::ToggleTie { measure, event } => {
            let (_, m_idx) = doc
                .locate_measure(measure)
                .ok_or(IrError::MeasureNotFound)?;
            dirty.dirty_measure_indices.insert(m_idx);
            let ev = doc.events.get_mut(event).ok_or(IrError::EventNotFound)?;
            let next = !ev.has_any_tie();
            ev.set_all_ties(next);
        }
        ScoreOp::ToggleNoteTie {
            measure,
            event,
            note_idx,
        } => {
            let (_, m_idx) = doc
                .locate_measure(measure)
                .ok_or(IrError::MeasureNotFound)?;
            dirty.dirty_measure_indices.insert(m_idx);
            let ev = doc.events.get_mut(event).ok_or(IrError::EventNotFound)?;
            match &mut ev.kind {
                EventKind::Rest => {}
                EventKind::Note(n) => {
                    let next = !(n.tie_to_next || ev.tie_to_next);
                    n.tie_to_next = next;
                    ev.tie_to_next = next;
                }
                EventKind::Chord(notes) => {
                    // Normalize legacy event-level tie into individual note flags before toggling one.
                    if ev.tie_to_next && !notes.iter().any(|n| n.tie_to_next) {
                        for n in notes.iter_mut() {
                            n.tie_to_next = true;
                        }
                    }
                    if let Some(target) = notes.get_mut(note_idx) {
                        target.tie_to_next = !target.tie_to_next;
                    }
                    ev.tie_to_next = notes.iter().any(|n| n.tie_to_next);
                }
            }
        }
        ScoreOp::ToggleDot { measure, event } => {
            let (_, m_idx) = doc
                .locate_measure(measure)
                .ok_or(IrError::MeasureNotFound)?;
            dirty.dirty_measure_indices.insert(m_idx);
            let ev = doc.events.get_mut(event).ok_or(IrError::EventNotFound)?;
            if let Some((denom, dots)) = decompose_duration(ev.duration) {
                let next_dots = if dots == 0 { 1 } else { 0 };
                ev.duration = duration_from_denom_and_dots(denom, next_dots);
                ev.dots = next_dots;
            }
        }
        ScoreOp::SetChordSymbols { measure, chords } => {
            let (p_idx, m_idx) = doc
                .locate_measure(measure)
                .ok_or(IrError::MeasureNotFound)?;
            dirty.dirty_measure_indices.insert(m_idx);
            doc.parts[p_idx].measures[m_idx].chords = chords;
        }
        ScoreOp::SetLyrics { measure, lyrics } => {
            let (p_idx, m_idx) = doc
                .locate_measure(measure)
                .ok_or(IrError::MeasureNotFound)?;
            dirty.dirty_measure_indices.insert(m_idx);
            doc.parts[p_idx].measures[m_idx].lyrics = lyrics;
        }
        ScoreOp::SetVerseLyrics {
            measure,
            verse,
            lyrics,
        } => {
            let (p_idx, m_idx) = doc
                .locate_measure(measure)
                .ok_or(IrError::MeasureNotFound)?;
            dirty.dirty_measure_indices.insert(m_idx);
            let target_v = verse.max(1);
            let m_lyrics = &mut doc.parts[p_idx].measures[m_idx].lyrics;
            m_lyrics.retain(|l| l.verse.max(1) != target_v);
            for mut l in lyrics {
                l.verse = target_v;
                m_lyrics.push(l);
            }
            m_lyrics.sort_by_key(|l| (l.verse, l.event_index));
        }
        ScoreOp::SetMeasurePickup { measure, is_pickup } => {
            let (_, m_idx) = doc
                .locate_measure(measure)
                .ok_or(IrError::MeasureNotFound)?;
            for part in &mut doc.parts {
                if let Some(m) = part.measures.get_mut(m_idx) {
                    m.is_pickup = is_pickup;
                }
            }
            doc.renumber_measures();
            dirty.dirty_measure_indices.insert(m_idx);
            dirty.structure_changed = true;
        }
        ScoreOp::ToggleMeasureNavigation { measure, mark } => {
            let (_, m_idx) = doc
                .locate_measure(measure)
                .ok_or(IrError::MeasureNotFound)?;
            for part in &mut doc.parts {
                if let Some(m) = part.measures.get_mut(m_idx) {
                    if let Some(pos) = m.navigation.iter().position(|n| *n == mark) {
                        m.navigation.remove(pos);
                    } else {
                        m.navigation.push(mark);
                    }
                }
            }
            dirty.dirty_measure_indices.insert(m_idx);
            dirty.structure_changed = true;
        }
        ScoreOp::SetMeasureNavigation { measure, marks } => {
            let (_, m_idx) = doc
                .locate_measure(measure)
                .ok_or(IrError::MeasureNotFound)?;
            for part in &mut doc.parts {
                if let Some(m) = part.measures.get_mut(m_idx) {
                    m.navigation = marks.clone();
                }
            }
            dirty.dirty_measure_indices.insert(m_idx);
            dirty.structure_changed = true;
        }
        ScoreOp::SetRehearsalMark { measure, mark } => {
            let (_, m_idx) = doc
                .locate_measure(measure)
                .ok_or(IrError::MeasureNotFound)?;
            let cleaned = mark.and_then(|s| {
                let t = s.trim();
                (!t.is_empty()).then(|| t.to_owned())
            });
            for part in &mut doc.parts {
                if let Some(m) = part.measures.get_mut(m_idx) {
                    m.rehearsal_mark = cleaned.clone();
                }
            }
            dirty.dirty_measure_indices.insert(m_idx);
            dirty.structure_changed = true;
        }
        ScoreOp::ToggleOrnament {
            measure,
            event,
            flag,
        } => {
            let (_, m_idx) = doc
                .locate_measure(measure)
                .ok_or(IrError::MeasureNotFound)?;
            dirty.dirty_measure_indices.insert(m_idx);
            let ev = doc.events.get_mut(event).ok_or(IrError::EventNotFound)?;
            ev.ornaments.toggle(flag);
        }
        ScoreOp::SetGraceNotes {
            measure,
            event,
            grace_notes,
        } => {
            let (_, m_idx) = doc
                .locate_measure(measure)
                .ok_or(IrError::MeasureNotFound)?;
            dirty.dirty_measure_indices.insert(m_idx);
            let ev = doc.events.get_mut(event).ok_or(IrError::EventNotFound)?;
            ev.grace_notes = grace_notes;
        }
        ScoreOp::AddSpanner(mut sp) => {
            if sp.id == 0 {
                sp.id = doc.next_spanner_id;
                doc.next_spanner_id = doc.next_spanner_id.saturating_add(1);
            } else if sp.id >= doc.next_spanner_id {
                doc.next_spanner_id = sp.id.saturating_add(1);
            }
            doc.spanners.push(sp);
            dirty.structure_changed = true;
        }
        ScoreOp::RemoveSpanner { id } => {
            doc.spanners.retain(|s| s.id != id);
            dirty.structure_changed = true;
        }
        ScoreOp::SetSpanners(spanners) => {
            doc.next_spanner_id = spanners
                .iter()
                .map(|s| s.id)
                .max()
                .unwrap_or(0)
                .saturating_add(1);
            doc.spanners = spanners;
            dirty.structure_changed = true;
        }
        ScoreOp::TransposeRange {
            start_measure,
            end_measure_exclusive,
            semitones,
            target_key,
            update_key_signature,
        } => {
            let m_count = doc.measure_count();
            let start = start_measure.min(m_count);
            let end = end_measure_exclusive.min(m_count);
            if start >= end {
                return Ok(());
            }
            let whole_score = start == 0 && end == m_count;
            let base_key = doc.effective_key(0, start);
            let new_key = target_key.unwrap_or_else(|| base_key.transpose_semitones(semitones));
            let prefer_flats = new_key.fifths < 0;

            if update_key_signature {
                if whole_score {
                    doc.meta.initial_key = new_key;
                    for part in &mut doc.parts {
                        for m in &mut part.measures {
                            if let Some(attrs) = &mut m.attributes_change {
                                if let Some(k) = attrs.key {
                                    attrs.key = Some(k.transpose_semitones(semitones));
                                }
                            }
                        }
                    }
                } else {
                    for part in &mut doc.parts {
                        if let Some(m) = part.measures.get_mut(start) {
                            let mut attrs = m.attributes_change.unwrap_or_default();
                            attrs.key = Some(new_key);
                            m.attributes_change = Some(attrs);
                        }
                    }
                }
            }

            for m_idx in start..end {
                dirty.dirty_measure_indices.insert(m_idx);
                let active_k = doc.effective_key(0, m_idx);
                for p_idx in 0..doc.parts.len() {
                    if doc.parts[p_idx].initial_clef == Clef::Percussion
                        || doc.parts[p_idx].effective_midi_channel(p_idx) == 9
                    {
                        continue;
                    }
                    let ev_ids: Vec<EventId> = doc.parts[p_idx]
                        .measures
                        .get(m_idx)
                        .map(|m| {
                            m.voices
                                .iter()
                                .flat_map(|v| v.events.iter().copied())
                                .collect()
                        })
                        .unwrap_or_default();
                    for ev_id in ev_ids {
                        if let Some(ev) = doc.events.get_mut(ev_id) {
                            match &mut ev.kind {
                                EventKind::Rest => {}
                                EventKind::Note(n) => {
                                    n.pitch = active_k.spell_transposed_pitch(n.pitch, semitones);
                                    n.accidental_override = None;
                                    n.sync_fret_after_pitch_change();
                                }
                                EventKind::Chord(notes) => {
                                    for n in notes {
                                        n.pitch =
                                            active_k.spell_transposed_pitch(n.pitch, semitones);
                                        n.accidental_override = None;
                                        n.sync_fret_after_pitch_change();
                                    }
                                }
                            }
                            for gr in &mut ev.grace_notes {
                                gr.pitch = active_k.spell_transposed_pitch(gr.pitch, semitones);
                            }
                        }
                    }
                    if let Some(m) = doc.parts[p_idx].measures.get_mut(m_idx) {
                        for ch in &mut m.chords {
                            ch.text = transpose_chord_symbol(&ch.text, semitones, prefer_flats);
                        }
                    }
                }
            }
            dirty.structure_changed = true;
        }
        ScoreOp::InsertMeasureAt(insert_idx) => {
            let count = doc.measure_count();
            let at = insert_idx.min(count);
            let part_count = doc.parts.len();
            for p_idx in 0..part_count {
                let time = doc.effective_time(p_idx, at.saturating_sub(1));
                let m_id = doc.measure_slots.insert(());
                let rest = TimedEvent::rest(1, 0);
                let mut rest_ev = rest;
                rest_ev.duration = time.measure_duration();
                let ev_id = doc.events.insert(rest_ev);
                doc.parts[p_idx].measures.insert(
                    at,
                    crate::model::Measure {
                        id: m_id,
                        number: (at + 1) as u32,
                        is_pickup: false,
                        attributes_change: None,
                        repeat: MeasureRepeat::default(),
                        navigation: Vec::new(),
                        rehearsal_mark: None,
                        voices: vec![Voice {
                            events: vec![ev_id],
                        }],
                        chords: Vec::new(),
                        lyrics: Vec::new(),
                    },
                );
            }
            doc.renumber_measures();
            dirty.dirty_measure_indices.insert(at);
            dirty.structure_changed = true;
        }
        ScoreOp::DeleteMeasureAt(del_idx) => {
            if doc.measure_count() <= 1 || del_idx >= doc.measure_count() {
                return Ok(());
            }
            let mut removed_ids = Vec::new();
            for part in &mut doc.parts {
                if del_idx < part.measures.len() {
                    let m = part.measures.remove(del_idx);
                    removed_ids.push(m.id);
                    for voice in m.voices {
                        for ev_id in voice.events {
                            doc.events.remove(ev_id);
                        }
                    }
                    doc.measure_slots.remove(m.id);
                }
            }
            doc.spanners.retain(|sp| {
                !removed_ids.contains(&sp.start_measure) && !removed_ids.contains(&sp.end_measure)
            });
            doc.renumber_measures();
            dirty.structure_changed = true;
        }
        ScoreOp::SetMeasureAttributes {
            measure,
            attributes,
        } => {
            let (p_idx, m_idx) = doc
                .locate_measure(measure)
                .ok_or(IrError::MeasureNotFound)?;
            dirty.dirty_measure_indices.insert(m_idx);
            dirty.structure_changed = true;
            doc.parts[p_idx].measures[m_idx].attributes_change = attributes;
        }
        ScoreOp::SetMeasureRepeat { measure, repeat } => {
            let (_, m_idx) = doc
                .locate_measure(measure)
                .ok_or(IrError::MeasureNotFound)?;
            dirty.dirty_measure_indices.insert(m_idx);
            dirty.structure_changed = true;
            for part in &mut doc.parts {
                if let Some(m) = part.measures.get_mut(m_idx) {
                    m.repeat = repeat;
                }
            }
        }
        ScoreOp::ToggleArticulation {
            measure,
            event,
            flag,
        } => {
            let (_, m_idx) = doc
                .locate_measure(measure)
                .ok_or(IrError::MeasureNotFound)?;
            dirty.dirty_measure_indices.insert(m_idx);
            let ev = doc.events.get_mut(event).ok_or(IrError::EventNotFound)?;
            ev.articulations.toggle(flag);
        }
        ScoreOp::SetDynamic {
            measure,
            event,
            dynamic,
        } => {
            let (_, m_idx) = doc
                .locate_measure(measure)
                .ok_or(IrError::MeasureNotFound)?;
            dirty.dirty_measure_indices.insert(m_idx);
            let ev = doc.events.get_mut(event).ok_or(IrError::EventNotFound)?;
            ev.dynamic = dynamic;
        }
        ScoreOp::SetPartClef { part_idx, clef } => {
            let part = doc
                .parts
                .get_mut(part_idx)
                .ok_or(IrError::PartOutOfBounds(part_idx))?;
            part.initial_clef = clef;
            if let Some(first_m) = part.measures.first_mut() {
                if let Some(attrs) = &mut first_m.attributes_change {
                    attrs.clef = None;
                }
            }
            dirty.structure_changed = true;
        }
        ScoreOp::SetPartInstrument {
            part_idx,
            midi_channel,
            gm_program,
        } => {
            let part = doc
                .parts
                .get_mut(part_idx)
                .ok_or(IrError::PartOutOfBounds(part_idx))?;
            part.midi_channel = midi_channel.map(|c| c.min(15));
            part.gm_program = gm_program.map(|p| p.min(127));
            dirty.structure_changed = true;
        }
        ScoreOp::SetPartMixer {
            part_idx,
            muted,
            solo,
            volume,
            pan,
        } => {
            let part = doc
                .parts
                .get_mut(part_idx)
                .ok_or(IrError::PartOutOfBounds(part_idx))?;
            part.muted = muted;
            part.solo = solo;
            part.volume = volume.min(127);
            part.pan = pan.min(127);
        }
        ScoreOp::SetPartTransposition {
            part_idx,
            semitones,
            retranspose_written_notes,
        } => {
            if part_idx >= doc.parts.len() {
                return Err(IrError::PartOutOfBounds(part_idx));
            }
            let clamped = semitones.clamp(-36, 36);
            let old = doc.parts[part_idx].transposition_semitones;
            doc.parts[part_idx].transposition_semitones = clamped;
            let is_perc = doc.parts[part_idx].initial_clef == Clef::Percussion
                || doc.parts[part_idx].effective_midi_channel(part_idx) == 9;
            if retranspose_written_notes && old != clamped && !is_perc {
                let delta = old.saturating_sub(clamped);
                let m_count = doc.parts[part_idx].measures.len();
                for m_idx in 0..m_count {
                    dirty.dirty_measure_indices.insert(m_idx);
                    let cur_key = doc.effective_key(part_idx, m_idx);
                    let new_key = cur_key.transpose_semitones(delta);
                    let had_key = doc.parts[part_idx].measures[m_idx]
                        .attributes_change
                        .and_then(|a| a.key)
                        .is_some();
                    if m_idx == 0 || had_key {
                        let mut attrs = doc.parts[part_idx].measures[m_idx]
                            .attributes_change
                            .unwrap_or_default();
                        attrs.key = Some(new_key);
                        doc.parts[part_idx].measures[m_idx].attributes_change = Some(attrs);
                    }
                    let prefer_flats = new_key.fifths < 0;
                    let ev_ids: Vec<EventId> = doc.parts[part_idx].measures[m_idx]
                        .voices
                        .iter()
                        .flat_map(|v| v.events.iter().copied())
                        .collect();
                    for ev_id in ev_ids {
                        if let Some(ev) = doc.events.get_mut(ev_id) {
                            match &mut ev.kind {
                                EventKind::Rest => {}
                                EventKind::Note(n) => {
                                    n.pitch = new_key.spell_transposed_pitch(n.pitch, delta);
                                    n.accidental_override = None;
                                    n.sync_fret_after_pitch_change();
                                }
                                EventKind::Chord(notes) => {
                                    for n in notes {
                                        n.pitch = new_key.spell_transposed_pitch(n.pitch, delta);
                                        n.accidental_override = None;
                                        n.sync_fret_after_pitch_change();
                                    }
                                }
                            }
                            for gr in &mut ev.grace_notes {
                                gr.pitch = new_key.spell_transposed_pitch(gr.pitch, delta);
                            }
                        }
                    }
                    for ch in &mut doc.parts[part_idx].measures[m_idx].chords {
                        ch.text = transpose_chord_symbol(&ch.text, delta, prefer_flats);
                    }
                }
            }
            dirty.structure_changed = true;
        }
        ScoreOp::RenamePart { part_idx, name } => {
            let part = doc
                .parts
                .get_mut(part_idx)
                .ok_or(IrError::PartOutOfBounds(part_idx))?;
            let trimmed = name.trim();
            if !trimmed.is_empty() {
                part.name = trimmed.to_owned();
            }
            dirty.structure_changed = true;
        }
        ScoreOp::ReorderPart { from_idx, to_idx } => {
            let len = doc.parts.len();
            if from_idx >= len {
                return Err(IrError::PartOutOfBounds(from_idx));
            }
            let dest = to_idx.min(len.saturating_sub(1));
            if from_idx != dest {
                let part = doc.parts.remove(from_idx);
                doc.parts.insert(dest, part);
                for sp in &mut doc.spanners {
                    if sp.part_idx == from_idx {
                        sp.part_idx = dest;
                    } else if from_idx < dest && sp.part_idx > from_idx && sp.part_idx <= dest {
                        sp.part_idx -= 1;
                    } else if dest < from_idx && sp.part_idx >= dest && sp.part_idx < from_idx {
                        sp.part_idx += 1;
                    }
                }
                dirty.structure_changed = true;
            }
        }
        ScoreOp::AddPart { id, name, clef } => {
            let count = doc.measure_count().max(1);
            let p_idx = doc.add_part(id, name, clef);
            for m_idx in 0..count {
                let _ = doc.alloc_measure(p_idx);
                if let Some(rep) = doc.parts[0].measures.get(m_idx).map(|m| m.repeat) {
                    doc.parts[p_idx].measures[m_idx].repeat = rep;
                }
                let time = doc.effective_time(0, m_idx);
                let rest = TimedEvent {
                    duration: time.measure_duration(),
                    dots: 0,
                    kind: EventKind::Rest,
                    articulations: ArticulationSet::empty(),
                    ornaments: OrnamentSet::empty(),
                    grace_notes: Vec::new(),
                    dynamic: None,
                    tie_to_next: false,
                    slur: SlurRole::None,
                };
                doc.push_event(p_idx, m_idx, 0, rest);
                dirty.dirty_measure_indices.insert(m_idx);
            }
            dirty.structure_changed = true;
        }
        ScoreOp::RemovePart { part_idx } => {
            if doc.parts.len() <= 1 {
                return Ok(());
            }
            if part_idx >= doc.parts.len() {
                return Err(IrError::PartOutOfBounds(part_idx));
            }
            let removed = doc.parts.remove(part_idx);
            let mut removed_ids = Vec::new();
            for m in removed.measures {
                removed_ids.push(m.id);
                for voice in m.voices {
                    for ev_id in voice.events {
                        doc.events.remove(ev_id);
                    }
                }
                doc.measure_slots.remove(m.id);
            }
            doc.spanners.retain_mut(|sp| {
                if sp.part_idx == part_idx
                    || removed_ids.contains(&sp.start_measure)
                    || removed_ids.contains(&sp.end_measure)
                {
                    false
                } else {
                    if sp.part_idx > part_idx {
                        sp.part_idx -= 1;
                    }
                    true
                }
            });
            dirty.structure_changed = true;
        }
        ScoreOp::SetMetadata(meta) => {
            doc.meta = meta;
            dirty.structure_changed = true;
        }
        ScoreOp::AppendEmptyMeasure => {
            let part_count = doc.parts.len();
            for p_idx in 0..part_count {
                let _m_id = doc.alloc_measure(p_idx);
                let m_idx = doc.parts[p_idx].measures.len() - 1;
                let time = doc.effective_time(p_idx, m_idx);
                let rest = TimedEvent {
                    duration: time.measure_duration(),
                    dots: 0,
                    kind: EventKind::Rest,
                    articulations: ArticulationSet::empty(),
                    ornaments: OrnamentSet::empty(),
                    grace_notes: Vec::new(),
                    dynamic: None,
                    tie_to_next: false,
                    slur: SlurRole::None,
                };
                doc.push_event(p_idx, m_idx, 0, rest);
                dirty.dirty_measure_indices.insert(m_idx);
            }
            dirty.structure_changed = true;
        }
        ScoreOp::DeleteLastMeasure => {
            if doc.measure_count() <= 1 {
                return Ok(());
            }
            let mut removed_ids = Vec::new();
            for part in &mut doc.parts {
                if let Some(m) = part.measures.pop() {
                    removed_ids.push(m.id);
                    for voice in m.voices {
                        for ev_id in voice.events {
                            doc.events.remove(ev_id);
                        }
                    }
                    doc.measure_slots.remove(m.id);
                }
            }
            doc.spanners.retain(|sp| {
                !removed_ids.contains(&sp.start_measure) && !removed_ids.contains(&sp.end_measure)
            });
            dirty.structure_changed = true;
        }
    }
    Ok(())
}
