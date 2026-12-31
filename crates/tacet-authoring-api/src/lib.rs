//! Pluggable authoring protocol traits (`TextDialect`, `ModalInputController`) and non-destructive lens patching.

use std::borrow::Cow;
use std::ops::Range;

use bitflags::bitflags;
use num_rational::Ratio;
use tacet_ir::{
    duration_to_quarters, split_duration_into_standard_atoms, AnchoredChordSymbol, ArticulationSet,
    Clef, DynamicMark, EditOrigin, EventId, EventKind, GraceNote, KeySignature, Measure,
    MeasureAttributes, MeasureId, MeasureRepeat, MusicalDuration, NavigationMark, OrnamentSet,
    Pitch, ScoreDocument, ScoreOp, ScoreTransaction, SlurRole, TimeSignature, VoiceEventSpec,
};
use thiserror::Error;

/// Protocol API revision.
pub const AUTHORING_PROTOCOL_VERSION: u32 = 1;

#[derive(Debug, Error)]
pub enum AuthoringError {
    #[error("dialect not found: {0}")]
    DialectNotFound(String),
    #[error("measure not found")]
    MeasureNotFound,
}

bitflags! {
    /// Musical aspects a dialect projects and modifies. Unset bits are preserved untouched on merge.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
    pub struct LensMask: u32 {
        const PITCH_AND_RHYTHM = 0b0000_0001;
        const TIES_AND_SLURS   = 0b0000_0010;
        const ARTICULATIONS    = 0b0000_0100;
        const DYNAMICS         = 0b0000_1000;
        const CHORD_SYMBOLS    = 0b0001_0000;
        const LYRICS           = 0b0010_0000;
        const ORNAMENTS        = 0b0100_0000;
    }
}

/// Metadata advertised by a `TextDialect`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DialectCapabilities {
    pub id: Cow<'static, str>,
    pub display_name: Cow<'static, str>,
    pub short_badge: Cow<'static, str>,
    pub target_lens: LensMask,
    pub supports_downstream_compensation: bool,
}

/// Contextual musical state supplied when projecting or parsing a measure.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct DialectContext {
    pub active_clef: Clef,
    pub active_key: KeySignature,
    pub active_time: TimeSignature,
    /// Last pitched note from preceding measures (used by relative-pitch dialects).
    pub prev_ending_pitch: Option<Pitch>,
    /// Enable automatic downstream octave compensation on mid-stream edits.
    pub downstream_compensation: bool,
    /// When `true`, the measure is an anacrusis (pickup bar) exempt from underflow warnings.
    pub is_pickup: bool,
}

impl DialectContext {
    pub fn from_document(
        doc: &ScoreDocument,
        part_idx: usize,
        measure_idx: usize,
        voice_idx: usize,
        downstream_compensation: bool,
    ) -> Self {
        let is_pickup = doc
            .parts
            .get(part_idx)
            .and_then(|p| p.measures.get(measure_idx))
            .map(|m| m.is_pickup)
            .unwrap_or(false);
        Self {
            active_clef: doc.effective_clef(part_idx, measure_idx),
            active_key: doc.effective_key(part_idx, measure_idx),
            active_time: doc.effective_time(part_idx, measure_idx),
            prev_ending_pitch: doc.previous_ending_pitch(part_idx, measure_idx, voice_idx),
            downstream_compensation,
            is_pickup,
        }
    }
}

/// Result of projecting a canonical measure into a dialect's textual syntax.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ProjectedText {
    pub text: String,
    /// Byte spans of each projected event token mapped to its source `EventId`.
    pub token_anchors: Vec<(Range<usize>, EventId)>,
}

/// Fault-tolerant draft event emitted by `TextDialect::parse_measure`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DraftEvent {
    pub duration: MusicalDuration,
    pub dots: u8,
    pub kind: EventKind,
    pub tie_to_next: bool,
    pub slur: SlurRole,
    pub articulations: Option<ArticulationSet>,
    pub ornaments: Option<OrnamentSet>,
    pub grace_notes: Option<Vec<GraceNote>>,
    pub dynamic: Option<DynamicMark>,
    /// Byte span in the dialect source buffer corresponding to this event.
    pub source_span: Range<usize>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum DiagnosticSeverity {
    Warning,
    Error,
}

/// Language-neutral semantic diagnostic code produced by authoring dialects.
/// Presentation layers (such as `tacet-i18n`) localize these variants into any UI language
/// without coupling parsers to natural-language strings.
#[derive(Debug, Clone, PartialEq)]
pub enum DiagnosticKind {
    OverfilledMeasure { filled: f64, expected: f64 },
    IncompleteMeasure { filled: f64, expected: f64 },
    UnclosedChord,
    EmptyChord,
    UnexpectedChordSuffix { suffix: String },
    EmptyNoteToken,
    UnrecognizedNote { ch: char },
    ExpectedOctaveAfterAt,
    InvalidDuration { token: String },
    UnsupportedDuration { denom: u32 },
    SustainDashWithoutNote,
    ExpectedJianpuDegree { token: String },
    InvalidJianpuDegree { ch: char },
    UnexpectedJianpuSuffix { suffix: String, token: String },
    UnclosedTuplet,
    EmptyTuplet,
    WasmPluginFuelExhausted { plugin: String },
    WasmPluginTrap { plugin: String, reason: String },
    Custom(String),
}

impl DiagnosticKind {
    /// Neutral English fallback message for headless logs and non-localized callers.
    pub fn fallback_message(&self) -> String {
        match self {
            Self::OverfilledMeasure { filled, expected } => {
                format!("Overfilled measure: {filled:.2}/{expected:.0} beats")
            }
            Self::IncompleteMeasure { filled, expected } => {
                format!("Incomplete measure: {filled:.2}/{expected:.0} beats")
            }
            Self::UnclosedChord => "Unclosed chord '<...>'".to_owned(),
            Self::EmptyChord => "Empty chord '<>'".to_owned(),
            Self::UnexpectedChordSuffix { suffix } => {
                format!("Unexpected suffix in chord note: {suffix}")
            }
            Self::EmptyNoteToken => "Empty note token".to_owned(),
            Self::UnrecognizedNote { ch } => format!("Unrecognized note '{ch}'"),
            Self::ExpectedOctaveAfterAt => "Expected octave digit after '@'".to_owned(),
            Self::InvalidDuration { token } => format!("Invalid duration '{token}'"),
            Self::UnsupportedDuration { denom } => {
                format!("Unsupported duration denominator '{denom}'")
            }
            Self::SustainDashWithoutNote => "Sustain dash '-' must follow a note".to_owned(),
            Self::ExpectedJianpuDegree { token } => {
                format!("Expected Jianpu degree 0..7 in '{token}'")
            }
            Self::InvalidJianpuDegree { ch } => format!("Invalid Jianpu scale degree '{ch}'"),
            Self::UnexpectedJianpuSuffix { suffix, token } => {
                format!("Unexpected Jianpu suffix '{suffix}' in '{token}'")
            }
            Self::UnclosedTuplet => "Unclosed tuplet group '{...}'".to_owned(),
            Self::EmptyTuplet => "Empty tuplet group '{}'".to_owned(),
            Self::WasmPluginFuelExhausted { plugin } => {
                format!("WASM dialect plugin '{plugin}' exceeded execution fuel limit")
            }
            Self::WasmPluginTrap { plugin, reason } => {
                format!("WASM dialect plugin '{plugin}' trapped: {reason}")
            }
            Self::Custom(msg) => msg.clone(),
        }
    }
}

/// Non-blocking inline diagnostic displayed in the measure ribbon.
#[derive(Debug, Clone, PartialEq)]
pub struct DialectDiagnostic {
    pub span: Range<usize>,
    pub severity: DiagnosticSeverity,
    pub kind: DiagnosticKind,
    pub message: String,
}

impl DialectDiagnostic {
    pub fn new(span: Range<usize>, severity: DiagnosticSeverity, kind: DiagnosticKind) -> Self {
        let message = kind.fallback_message();
        Self {
            span,
            severity,
            kind,
            message,
        }
    }
}

/// Output produced by parsing a dialect measure buffer.
#[derive(Debug, Clone, Default)]
pub struct DialectParseOutput {
    pub events: Vec<DraftEvent>,
    pub chords: Option<Vec<AnchoredChordSymbol>>,
    pub repeat: Option<MeasureRepeat>,
    pub attributes_change: Option<MeasureAttributes>,
    pub is_pickup: Option<bool>,
    pub navigation: Option<Vec<NavigationMark>>,
    /// Maps source byte spans to indices in `events` for bidirectional canvas highlighting.
    pub span_map: Vec<(Range<usize>, usize)>,
    pub total_duration: MusicalDuration,
    pub diagnostics: Vec<DialectDiagnostic>,
}

impl DialectParseOutput {
    /// Finds the event index under or immediately before `cursor_byte`.
    pub fn event_index_for_cursor(&self, cursor_byte: usize) -> Option<usize> {
        for (span, idx) in &self.span_map {
            if cursor_byte >= span.start && cursor_byte <= span.end {
                return Some(*idx);
            }
        }
        // Fallback: closest preceding token.
        self.span_map
            .iter()
            .rev()
            .find(|(span, _)| span.start <= cursor_byte)
            .map(|(_, idx)| *idx)
    }

    /// Finds the byte span corresponding to an event index.
    pub fn span_for_event_index(&self, event_idx: usize) -> Option<Range<usize>> {
        self.span_map
            .iter()
            .find(|(_, idx)| *idx == event_idx)
            .map(|(span, _)| span.clone())
    }
}

/// Pluggable text-projection authoring dialect (IME-style frontend).
pub trait TextDialect: Send + Sync {
    fn capabilities(&self) -> DialectCapabilities;

    /// Projects a canonical measure voice into this dialect's text representation.
    fn project_measure(
        &self,
        ctx: &DialectContext,
        measure: &Measure,
        doc: &ScoreDocument,
        voice_idx: usize,
    ) -> ProjectedText;

    /// Fault-tolerantly parses user text into draft events, span map, and diagnostics.
    fn parse_measure(&self, ctx: &DialectContext, source: &str) -> DialectParseOutput;

    /// Optional mid-stream smart rewrite hook (e.g., automatic downstream octave compensation).
    /// Returns `Some((rewritten_source, adjusted_cursor_byte))` when a compensation rewrite occurred.
    fn on_midstream_edit(
        &self,
        _ctx: &DialectContext,
        _old_source: &str,
        _new_source: &str,
        _cursor_byte: usize,
        _prev_parsed: &DialectParseOutput,
    ) -> Option<(String, usize)> {
        None
    }
}

/// Active cursor selection on the score canvas.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct ScoreSelection {
    pub part_idx: usize,
    pub measure_idx: usize,
    pub voice_idx: usize,
    pub event_idx: Option<usize>,
}

impl Default for ScoreSelection {
    fn default() -> Self {
        Self {
            part_idx: 0,
            measure_idx: 0,
            voice_idx: 0,
            event_idx: Some(0),
        }
    }
}

/// Normalized keyboard event delivered to `ModalInputController`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct KeystrokeInput {
    pub key: String,
    pub shift: bool,
    pub alt: bool,
    pub cmd_or_ctrl: bool,
}

/// Outcome returned by a modal keyboard/MIDI controller.
#[derive(Debug, Clone)]
pub struct ModalOutcome {
    pub handled: bool,
    pub transaction: Option<ScoreTransaction>,
    pub preview_midi: Option<u8>,
    pub status_hint: Option<String>,
}

impl ModalOutcome {
    pub fn ignored() -> Self {
        Self {
            handled: false,
            transaction: None,
            preview_midi: None,
            status_hint: None,
        }
    }

    pub fn moved(hint: Option<String>) -> Self {
        Self {
            handled: true,
            transaction: None,
            preview_midi: None,
            status_hint: hint,
        }
    }

    pub fn mutated(tx: ScoreTransaction, preview_midi: Option<u8>, hint: Option<String>) -> Self {
        Self {
            handled: true,
            transaction: Some(tx),
            preview_midi,
            status_hint: hint,
        }
    }
}

/// Pluggable modal/step-time authoring controller (e.g., Vim mode, Dorico/MIDI step entry).
pub trait ModalInputController: Send {
    fn id(&self) -> &'static str;
    fn display_name(&self) -> &'static str;
    fn status_badge(&self) -> String;

    fn handle_key(
        &mut self,
        input: &KeystrokeInput,
        selection: &mut ScoreSelection,
        doc: &ScoreDocument,
    ) -> ModalOutcome;

    fn handle_midi_note_on(
        &mut self,
        midi_pitch: u8,
        velocity: u8,
        selection: &mut ScoreSelection,
        doc: &ScoreDocument,
    ) -> ModalOutcome;
}

/// Non-destructively compiles a `DialectParseOutput` into a `ScoreTransaction` against `measure`,
/// honoring `caps.target_lens` so unprojected articulations, dynamics, lyrics, and secondary voices remain intact.
pub fn build_measure_patch_transaction(
    caps: DialectCapabilities,
    measure: &Measure,
    voice_idx: usize,
    parsed: &DialectParseOutput,
) -> ScoreTransaction {
    build_measure_patch_transaction_with_time(
        caps,
        measure,
        voice_idx,
        parsed,
        TimeSignature::default(),
    )
}

/// Same as `build_measure_patch_transaction`, additionally supplying `active_time` so clearing
/// voice 0 to an empty buffer restores a clean full-measure rest instead of a 0-event voice.
pub fn build_measure_patch_transaction_with_time(
    caps: DialectCapabilities,
    measure: &Measure,
    voice_idx: usize,
    parsed: &DialectParseOutput,
    active_time: TimeSignature,
) -> ScoreTransaction {
    let existing_ids: Vec<EventId> = measure
        .voices
        .get(voice_idx)
        .map(|v| v.events.clone())
        .unwrap_or_default();

    let mut specs = Vec::with_capacity(parsed.events.len().max(1));
    if parsed.events.is_empty() && voice_idx == 0 {
        specs.push(VoiceEventSpec::simple(
            existing_ids.first().copied(),
            active_time.measure_duration(),
            0,
            EventKind::Rest,
        ));
    }
    for (idx, draft) in parsed.events.iter().enumerate() {
        let preserve_id = existing_ids.get(idx).copied();
        let mut spec =
            VoiceEventSpec::simple(preserve_id, draft.duration, draft.dots, draft.kind.clone());
        if caps.target_lens.contains(LensMask::TIES_AND_SLURS) {
            spec.tie_to_next = Some(draft.tie_to_next);
            spec.slur = Some(draft.slur);
        }
        if caps.target_lens.contains(LensMask::ARTICULATIONS) {
            spec.articulations = Some(draft.articulations.unwrap_or_default());
        } else if draft.articulations.is_some() {
            spec.articulations = draft.articulations;
        }
        if caps.target_lens.contains(LensMask::ORNAMENTS) {
            spec.ornaments = Some(draft.ornaments.unwrap_or_default());
            if draft.grace_notes.is_some() {
                spec.grace_notes = draft.grace_notes.clone();
            }
        } else {
            if draft.ornaments.is_some() {
                spec.ornaments = draft.ornaments;
            }
            if draft.grace_notes.is_some() {
                spec.grace_notes = draft.grace_notes.clone();
            }
        }
        if caps.target_lens.contains(LensMask::DYNAMICS) {
            spec.dynamic = Some(draft.dynamic);
        } else if draft.dynamic.is_some() {
            spec.dynamic = draft.dynamic.map(Some);
        }
        // Notice: `articulations` and `dynamic` remain `None` unless explicitly provided in source,
        // so `ScoreOp::PatchMeasureVoice` preserves existing EventId annotations non-destructively!
        specs.push(spec);
    }

    let mut ops = vec![ScoreOp::PatchMeasureVoice {
        measure: measure.id,
        voice_idx,
        specs,
    }];

    if caps.target_lens.contains(LensMask::CHORD_SYMBOLS) {
        if let Some(chords) = &parsed.chords {
            // Non-destructive lens merge: preserve existing ChordFretboard diagrams on matching
            // chord symbols when a text dialect projects/parses plain `[Am]` chord labels.
            let merged_chords: Vec<AnchoredChordSymbol> = chords
                .iter()
                .map(|c| {
                    if c.fretboard.is_some() {
                        return c.clone();
                    }
                    let preserved_fb = measure
                        .chords
                        .iter()
                        .find(|old| old.beat_offset == c.beat_offset && old.text == c.text)
                        .or_else(|| measure.chords.iter().find(|old| old.text == c.text))
                        .and_then(|old| old.fretboard.clone());
                    AnchoredChordSymbol {
                        beat_offset: c.beat_offset,
                        text: c.text.clone(),
                        fretboard: preserved_fb,
                    }
                })
                .collect();
            ops.push(ScoreOp::SetChordSymbols {
                measure: measure.id,
                chords: merged_chords,
            });
        }
    }

    if let Some(repeat) = parsed.repeat {
        ops.push(ScoreOp::SetMeasureRepeat {
            measure: measure.id,
            repeat,
        });
    }

    if let Some(attrs) = parsed.attributes_change {
        ops.push(ScoreOp::SetMeasureAttributes {
            measure: measure.id,
            attributes: Some(attrs),
        });
    }

    if let Some(pickup) = parsed.is_pickup {
        ops.push(ScoreOp::SetMeasurePickup {
            measure: measure.id,
            is_pickup: pickup,
        });
    }

    if let Some(nav) = &parsed.navigation {
        ops.push(ScoreOp::SetMeasureNavigation {
            measure: measure.id,
            marks: nav.clone(),
        });
    }

    ScoreTransaction::new(
        format!("Edit M{} ({})", measure.number, caps.short_badge),
        EditOrigin::DialectBuffer,
        ops,
    )
}

/// Splits `source` on standalone `|` barline separators while preserving repeat tokens (`|:`, `:|`)
/// and `[...]` chord brackets intact.
pub fn split_unquoted_barlines(source: &str) -> Vec<&str> {
    let bytes = source.as_bytes();
    let mut parts = Vec::new();
    let mut seg_start = 0usize;
    let mut in_brackets = false;
    let mut i = 0usize;
    while i < bytes.len() {
        match bytes[i] {
            b'[' => in_brackets = true,
            b']' => in_brackets = false,
            b'|' if !in_brackets => {
                let prev = i.checked_sub(1).and_then(|p| bytes.get(p).copied());
                let next = bytes.get(i + 1).copied();
                if prev != Some(b':') && next != Some(b':') {
                    parts.push(&source[seg_start..i]);
                    seg_start = i + 1;
                }
            }
            _ => {}
        }
        i += 1;
    }
    parts.push(&source[seg_start..]);
    parts
}

/// Manages buffer ownership for the active Zero-Layout-Shift inline measure ribbon.
/// While focused and typing, the dialect owns `raw_buffer` and streams parsed output upward
/// without ever clobbering the user's cursor with `IR -> Text` round-tripping.
#[derive(Debug, Clone)]
pub struct InlineSessionState {
    pub part_idx: usize,
    pub measure_id: MeasureId,
    pub measure_idx: usize,
    pub voice_idx: usize,
    pub raw_buffer: String,
    pub parsed: DialectParseOutput,
    pub compensation_applied_count: usize,
}

impl InlineSessionState {
    /// Opens an inline session on `(part_idx, measure_idx, voice_idx)` by projecting IR into the dialect.
    pub fn open(
        dialect: &dyn TextDialect,
        doc: &ScoreDocument,
        part_idx: usize,
        measure_idx: usize,
        voice_idx: usize,
        downstream_compensation: bool,
    ) -> Option<Self> {
        let measure = doc.parts.get(part_idx)?.measures.get(measure_idx)?;
        let ctx = DialectContext::from_document(
            doc,
            part_idx,
            measure_idx,
            voice_idx,
            downstream_compensation,
        );
        let (raw_buffer, parsed) =
            if doc.is_untouched_placeholder_rest_measure(part_idx, measure_idx, voice_idx) {
                let parsed = dialect.parse_measure(&ctx, "");
                (String::new(), parsed)
            } else {
                let projected = dialect.project_measure(&ctx, measure, doc, voice_idx);
                let parsed = dialect.parse_measure(&ctx, &projected.text);
                (projected.text, parsed)
            };
        Some(Self {
            part_idx,
            measure_id: measure.id,
            measure_idx,
            voice_idx,
            raw_buffer,
            parsed,
            compensation_applied_count: 0,
        })
    }

    /// Processes a user keystroke edit on the raw buffer, invoking `on_midstream_edit` for
    /// smart compensation and returning `(updated_text, cursor_byte, optional_commit_tx, newly_typed_midi)`.
    pub fn apply_user_edit(
        &mut self,
        dialect: &dyn TextDialect,
        doc: &ScoreDocument,
        new_text: String,
        cursor_byte: usize,
        downstream_compensation: bool,
    ) -> (String, usize, Option<ScoreTransaction>, Option<u8>) {
        let ctx = DialectContext::from_document(
            doc,
            self.part_idx,
            self.measure_idx,
            self.voice_idx,
            downstream_compensation,
        );

        let prev_parsed = self.parsed.clone();
        let (final_text, final_cursor) = if downstream_compensation {
            if let Some((compensated, adj_cursor)) = dialect.on_midstream_edit(
                &ctx,
                &self.raw_buffer,
                &new_text,
                cursor_byte,
                &prev_parsed,
            ) {
                self.compensation_applied_count += 1;
                (compensated, adj_cursor)
            } else {
                (new_text, cursor_byte)
            }
        } else {
            (new_text, cursor_byte)
        };

        let next_parsed = dialect.parse_measure(&ctx, &final_text);

        // Determine if the active token under the cursor changed pitch for live piano scrubbing.
        let preview_midi = next_parsed
            .event_index_for_cursor(final_cursor)
            .and_then(|idx| {
                let new_pitch = next_parsed.events.get(idx)?.kind.primary_pitch()?;
                let old_pitch = prev_parsed
                    .events
                    .get(idx)
                    .and_then(|e| e.kind.primary_pitch());
                if Some(new_pitch) != old_pitch
                    || next_parsed.events.len() != prev_parsed.events.len()
                {
                    Some(new_pitch.to_midi())
                } else {
                    None
                }
            });

        self.raw_buffer = final_text.clone();
        self.parsed = next_parsed;

        let tx = doc
            .parts
            .get(self.part_idx)
            .and_then(|p| p.measures.get(self.measure_idx))
            .map(|m| {
                build_measure_patch_transaction_with_time(
                    dialect.capabilities(),
                    m,
                    self.voice_idx,
                    &self.parsed,
                    ctx.active_time,
                )
            });

        (final_text, final_cursor, tx, preview_midi)
    }

    /// Re-projects the buffer after an external IR mutation (e.g., canvas drag transpose or Undo/Redo).
    pub fn sync_from_external_ir(
        &mut self,
        dialect: &dyn TextDialect,
        doc: &ScoreDocument,
        downstream_compensation: bool,
    ) {
        if let Some(measure) = doc
            .parts
            .get(self.part_idx)
            .and_then(|p| p.measures.get(self.measure_idx))
        {
            let ctx = DialectContext::from_document(
                doc,
                self.part_idx,
                self.measure_idx,
                self.voice_idx,
                downstream_compensation,
            );
            if doc.is_untouched_placeholder_rest_measure(
                self.part_idx,
                self.measure_idx,
                self.voice_idx,
            ) {
                self.parsed = dialect.parse_measure(&ctx, "");
                self.raw_buffer.clear();
            } else {
                let projected = dialect.project_measure(&ctx, measure, doc, self.voice_idx);
                self.parsed = dialect.parse_measure(&ctx, &projected.text);
                self.raw_buffer = projected.text;
            }
        }
    }

    /// Returns `(filled_beats, expected_beats, is_exact)` in terms of the measure's time-signature beat unit.
    pub fn beat_meter(&self, time: TimeSignature) -> (f64, f64, bool) {
        let filled = duration_to_quarters(self.parsed.total_duration) * (time.den as f64 / 4.0);
        let expected = time.num as f64;
        let exact = self.parsed.total_duration == time.measure_duration();
        (filled, expected, exact)
    }
}

/// Computes beat-sum diagnostic if a parsed measure overflows or underfills the time signature.
pub fn compute_meter_diagnostic(
    total: MusicalDuration,
    time: TimeSignature,
    source_len: usize,
) -> Option<DialectDiagnostic> {
    compute_meter_diagnostic_with_pickup(total, time, source_len, false)
}

/// Same as `compute_meter_diagnostic`, but exempts pickup (anacrusis) bars from `IncompleteMeasure`.
pub fn compute_meter_diagnostic_with_pickup(
    total: MusicalDuration,
    time: TimeSignature,
    source_len: usize,
    is_pickup: bool,
) -> Option<DialectDiagnostic> {
    let target = time.measure_duration();
    if total == target || total == Ratio::new(0, 1) || (is_pickup && total < target) {
        return None;
    }
    let scale = time.den as f64 / 4.0;
    let filled = duration_to_quarters(total) * scale;
    let expected = time.num as f64;
    let kind = if total > target {
        DiagnosticKind::OverfilledMeasure { filled, expected }
    } else {
        DiagnosticKind::IncompleteMeasure { filled, expected }
    };
    Some(DialectDiagnostic::new(
        0..source_len,
        DiagnosticSeverity::Warning,
        kind,
    ))
}

/// Builds a single atomic `ScoreTransaction` that splits any duration overflowing
/// `(part_idx, measure_idx, voice_idx)` across the barline, tying pitched remainders into
/// `measure_idx + 1` and appending a new measure inside the same transaction when at the end of
/// the score so Undo reverts both the split and any appended bar in one step.
pub fn build_overflow_split_transaction(
    doc: &ScoreDocument,
    part_idx: usize,
    measure_idx: usize,
    voice_idx: usize,
) -> Option<ScoreTransaction> {
    let time = doc.effective_time(part_idx, measure_idx);
    let target_dur = time.measure_duration();
    let total = doc.measure_voice_duration(part_idx, measure_idx, voice_idx);
    if total <= target_dur {
        return None;
    }

    let m_cur = doc.parts.get(part_idx)?.measures.get(measure_idx)?;
    let voice = m_cur.voices.get(voice_idx)?;
    let m_cur_id = m_cur.id;

    let mut cursor = Ratio::new(0, 1);
    let mut keep_specs = Vec::new();
    let mut carry_specs = Vec::new();

    for &ev_id in &voice.events {
        let Some(ev) = doc.events.get(ev_id).cloned() else {
            continue;
        };
        if cursor >= target_dur {
            carry_specs.push(VoiceEventSpec {
                preserve_id: None,
                duration: ev.duration,
                dots: ev.dots,
                kind: ev.kind,
                tie_to_next: Some(ev.tie_to_next),
                slur: Some(ev.slur),
                articulations: Some(ev.articulations),
                ornaments: Some(ev.ornaments),
                grace_notes: Some(ev.grace_notes),
                dynamic: Some(ev.dynamic),
            });
        } else if cursor + ev.duration <= target_dur {
            keep_specs.push(VoiceEventSpec {
                preserve_id: Some(ev_id),
                duration: ev.duration,
                dots: ev.dots,
                kind: ev.kind,
                tie_to_next: Some(ev.tie_to_next),
                slur: Some(ev.slur),
                articulations: Some(ev.articulations),
                ornaments: Some(ev.ornaments),
                grace_notes: Some(ev.grace_notes),
                dynamic: Some(ev.dynamic),
            });
        } else {
            // Split straddling note or rest cleanly right on the barline.
            let fit = target_dur - cursor;
            let spill = ev.duration - fit;
            let is_pitched = ev.kind.primary_pitch().is_some();
            let fit_atoms = split_duration_into_standard_atoms(fit);
            for (i, (atom, dots)) in fit_atoms.iter().enumerate() {
                keep_specs.push(VoiceEventSpec {
                    preserve_id: (i == 0).then_some(ev_id),
                    duration: *atom,
                    dots: *dots,
                    kind: ev.kind.clone(),
                    tie_to_next: Some(is_pitched),
                    slur: Some(ev.slur),
                    articulations: Some(ev.articulations),
                    ornaments: Some(ev.ornaments),
                    grace_notes: Some(ev.grace_notes.clone()),
                    dynamic: Some(ev.dynamic),
                });
            }
            let spill_atoms = split_duration_into_standard_atoms(spill);
            for (i, (atom, dots)) in spill_atoms.iter().enumerate() {
                let is_last = i + 1 == spill_atoms.len();
                carry_specs.push(VoiceEventSpec {
                    preserve_id: None,
                    duration: *atom,
                    dots: *dots,
                    kind: ev.kind.clone(),
                    tie_to_next: Some(if is_last { ev.tie_to_next } else { is_pitched }),
                    slur: Some(ev.slur),
                    articulations: None,
                    ornaments: None,
                    grace_notes: None,
                    dynamic: None,
                });
            }
        }
        cursor += ev.duration;
    }

    if carry_specs.is_empty() {
        return None;
    }

    let mut ops = vec![ScoreOp::PatchMeasureVoice {
        measure: m_cur_id,
        voice_idx,
        specs: keep_specs,
    }];
    if measure_idx + 1 >= doc.measure_count() {
        ops.push(ScoreOp::AppendEmptyMeasure);
    }
    ops.push(ScoreOp::PatchMeasureVoiceAt {
        part_idx,
        measure_idx: measure_idx + 1,
        voice_idx,
        specs: carry_specs,
    });

    Some(ScoreTransaction::new(
        "Auto-split & tie across barline",
        EditOrigin::DialectBuffer,
        ops,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use tacet_ir::{
        DiatonicStep, DocumentHistory, LyricToken, NoteData, ScoreMetadata, TimedEvent,
    };

    #[test]
    fn lens_mask_non_destructive_merge_preserves_unprojected_metadata_and_voice_two() {
        let mut doc = ScoreDocument::new(ScoreMetadata::default());
        let p = doc.add_part("p1", "Lead", Clef::Treble);
        let m_id = doc.alloc_measure(p);
        let mut ev0 = TimedEvent::note(Pitch::new(DiatonicStep::C, 0, 4), 4, 0);
        ev0.articulations = ArticulationSet::STACCATO | ArticulationSet::ACCENT;
        ev0.ornaments = OrnamentSet::TRILL;
        ev0.grace_notes = vec![GraceNote::acciaccatura(Pitch::new(DiatonicStep::D, 0, 4))];
        ev0.dynamic = Some(DynamicMark::MF);
        let id0 = doc.push_event(p, 0, 0, ev0);
        let v2_id = doc.push_event(
            p,
            0,
            1,
            TimedEvent::note(Pitch::new(DiatonicStep::E, 0, 3), 2, 0),
        );
        doc.parts[p].measures[0]
            .chords
            .push(AnchoredChordSymbol::new(Ratio::new(0, 1), "Cmaj7"));
        doc.parts[p].measures[0]
            .lyrics
            .push(LyricToken::new(0, "La", false, 1));

        // Pitch-and-rhythm-only dialect (unprojected articulations, ornaments, dynamics, chords, lyrics).
        let caps = DialectCapabilities {
            id: Cow::Borrowed("pitch-only"),
            display_name: Cow::Borrowed("Pitch Only"),
            short_badge: Cow::Borrowed("PITCH"),
            target_lens: LensMask::PITCH_AND_RHYTHM,
            supports_downstream_compensation: false,
        };
        let parsed = DialectParseOutput {
            events: vec![DraftEvent {
                duration: Ratio::new(1, 4),
                dots: 0,
                kind: EventKind::Note(NoteData::new(Pitch::new(DiatonicStep::G, 0, 4))),
                tie_to_next: false,
                slur: SlurRole::None,
                articulations: None,
                ornaments: None,
                grace_notes: None,
                dynamic: None,
                source_span: 0..2,
            }],
            chords: Some(Vec::new()), // Must be ignored because CHORD_SYMBOLS is not in target_lens!
            ..Default::default()
        };

        let tx = build_measure_patch_transaction(caps, &doc.parts[p].measures[0], 0, &parsed);
        let mut history = DocumentHistory::default();
        history.apply(&mut doc, tx).unwrap();

        assert_eq!(doc.parts[p].measures[0].id, m_id);
        assert_eq!(doc.parts[p].measures[0].voices[0].events, vec![id0]);
        let patched = &doc.events[id0];
        assert_eq!(
            patched.kind.primary_pitch(),
            Some(Pitch::new(DiatonicStep::G, 0, 4))
        );
        assert_eq!(
            patched.articulations,
            ArticulationSet::STACCATO | ArticulationSet::ACCENT
        );
        assert_eq!(patched.ornaments, OrnamentSet::TRILL);
        assert_eq!(patched.grace_notes.len(), 1);
        assert_eq!(patched.dynamic, Some(DynamicMark::MF));
        assert_eq!(doc.parts[p].measures[0].chords.len(), 1);
        assert_eq!(doc.parts[p].measures[0].lyrics.len(), 1);
        assert_eq!(doc.parts[p].measures[0].voices[1].events, vec![v2_id]);
    }

    #[test]
    fn overflow_split_ties_straddling_note_appends_bar_and_reverts_in_single_undo() {
        let mut doc = ScoreDocument::new(ScoreMetadata::default());
        let p = doc.add_part("p1", "Lead", Clef::Treble);
        doc.alloc_measure(p);
        // 4/4 bar filled with 3 quarters + a half note = 5 beats (straddles barline at beat 4!).
        doc.push_event(
            p,
            0,
            0,
            TimedEvent::note(Pitch::new(DiatonicStep::C, 0, 4), 4, 0),
        );
        doc.push_event(
            p,
            0,
            0,
            TimedEvent::note(Pitch::new(DiatonicStep::D, 0, 4), 4, 0),
        );
        doc.push_event(
            p,
            0,
            0,
            TimedEvent::note(Pitch::new(DiatonicStep::E, 0, 4), 4, 0),
        );
        doc.push_event(
            p,
            0,
            0,
            TimedEvent::note(Pitch::new(DiatonicStep::F, 0, 4), 2, 0),
        );
        assert_eq!(doc.measure_count(), 1);

        let tx = build_overflow_split_transaction(&doc, p, 0, 0).expect("overflow split tx");
        let mut history = DocumentHistory::default();
        history.apply(&mut doc, tx).unwrap();

        assert_eq!(doc.measure_count(), 2);
        assert_eq!(doc.measure_voice_duration(p, 0, 0), Ratio::new(1, 1));
        assert_eq!(doc.measure_voice_duration(p, 1, 0), Ratio::new(1, 4));
        let last_m0 = *doc.parts[p].measures[0].voices[0].events.last().unwrap();
        assert!(doc.events[last_m0].has_any_tie());
        let first_m1 = doc.parts[p].measures[1].voices[0].events[0];
        assert_eq!(
            doc.events[first_m1].kind.primary_pitch(),
            Some(Pitch::new(DiatonicStep::F, 0, 4))
        );
        assert!(!doc.events[first_m1].has_any_tie());

        // Single Undo must revert BOTH the tie split and the auto-appended measure 2!
        assert_eq!(history.undo_len(), 1);
        history.undo(&mut doc).unwrap();
        assert_eq!(doc.measure_count(), 1);
        assert_eq!(doc.measure_voice_duration(p, 0, 0), Ratio::new(5, 4));
    }

    #[test]
    fn overflow_split_does_not_tie_straddling_rest() {
        let mut doc = ScoreDocument::new(ScoreMetadata::default());
        let p = doc.add_part("p1", "Lead", Clef::Treble);
        doc.alloc_measure(p);
        doc.push_event(
            p,
            0,
            0,
            TimedEvent::note(Pitch::new(DiatonicStep::C, 0, 4), 2, 0),
        );
        doc.push_event(p, 0, 0, TimedEvent::rest(2, 1)); // dotted half rest -> 5 beats total

        let tx = build_overflow_split_transaction(&doc, p, 0, 0).expect("rest overflow tx");
        let mut history = DocumentHistory::default();
        history.apply(&mut doc, tx).unwrap();

        assert_eq!(doc.measure_count(), 2);
        assert_eq!(doc.measure_voice_duration(p, 0, 0), Ratio::new(1, 1));
        let last_m0 = *doc.parts[p].measures[0].voices[0].events.last().unwrap();
        assert!(!doc.events[last_m0].has_any_tie());
        assert_eq!(doc.measure_voice_duration(p, 1, 0), Ratio::new(1, 4));
    }

    #[test]
    fn split_unquoted_barlines_preserves_repeats_and_chords() {
        assert_eq!(
            split_unquoted_barlines("c4 d e f | g4 a b c'"),
            vec!["c4 d e f ", " g4 a b c'"]
        );
        assert_eq!(
            split_unquoted_barlines("|: c4 d e f | g4 a b c' :|"),
            vec!["|: c4 d e f ", " g4 a b c' :|"]
        );
        assert_eq!(
            split_unquoted_barlines("[C|G] c4 d e f"),
            vec!["[C|G] c4 d e f"]
        );
    }

    #[test]
    fn placeholder_rest_opens_empty_and_empty_commit_restores_clean_bar_rest() {
        struct StubDialect;
        impl TextDialect for StubDialect {
            fn capabilities(&self) -> DialectCapabilities {
                DialectCapabilities {
                    id: Cow::Borrowed("stub"),
                    display_name: Cow::Borrowed("Stub"),
                    short_badge: Cow::Borrowed("STUB"),
                    target_lens: LensMask::PITCH_AND_RHYTHM,
                    supports_downstream_compensation: false,
                }
            }
            fn project_measure(
                &self,
                _ctx: &DialectContext,
                _measure: &Measure,
                _doc: &ScoreDocument,
                _voice_idx: usize,
            ) -> ProjectedText {
                ProjectedText {
                    text: "r1".to_owned(),
                    token_anchors: Vec::new(),
                }
            }
            fn parse_measure(&self, _ctx: &DialectContext, source: &str) -> DialectParseOutput {
                let mut out = DialectParseOutput::default();
                if source.trim() == "c4" {
                    out.events.push(DraftEvent {
                        duration: Ratio::new(1, 4),
                        dots: 0,
                        kind: EventKind::Note(NoteData::new(Pitch::new(DiatonicStep::C, 0, 4))),
                        tie_to_next: false,
                        slur: SlurRole::None,
                        articulations: None,
                        ornaments: None,
                        grace_notes: None,
                        dynamic: None,
                        source_span: 0..2,
                    });
                    out.span_map.push((0..2, 0));
                    out.total_duration = Ratio::new(1, 4);
                }
                out
            }
        }

        let mut doc = ScoreDocument::sample_blank_lead_sheet();
        let dialect = StubDialect;
        let mut sess = InlineSessionState::open(&dialect, &doc, 0, 0, 0, true).unwrap();
        assert!(
            sess.raw_buffer.is_empty(),
            "untouched placeholder rest bar must open with empty buffer instead of r1"
        );
        assert_eq!(doc.measure_voice_duration(0, 0, 0), Ratio::new(1, 1));

        // Typing a note commits it; clearing back to empty restores a full-measure rest.
        let (_, _, tx1, _) = sess.apply_user_edit(&dialect, &doc, "c4".to_owned(), 2, true);
        let mut hist = DocumentHistory::default();
        hist.apply(&mut doc, tx1.unwrap()).unwrap();
        assert_eq!(doc.measure_voice_duration(0, 0, 0), Ratio::new(1, 4));
        assert!(!doc.is_untouched_placeholder_rest_measure(0, 0, 0));

        let (_, _, tx2, _) = sess.apply_user_edit(&dialect, &doc, String::new(), 0, true);
        hist.apply(&mut doc, tx2.unwrap()).unwrap();
        assert_eq!(doc.measure_voice_duration(0, 0, 0), Ratio::new(1, 1));
        assert!(doc.is_untouched_placeholder_rest_measure(0, 0, 0));
    }
}
