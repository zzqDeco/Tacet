use bitflags::bitflags;
use serde::{Deserialize, Serialize};
use slotmap::{new_key_type, SlotMap};

use crate::duration::{duration_from_denom_and_dots, MusicalDuration};
use crate::pitch::Pitch;
use crate::theory::{Clef, KeySignature, TimeSignature};

new_key_type! {
    /// Stable cross-edit identity for a single timed event (note, chord, or rest).
    pub struct EventId;
    /// Stable identity for a measure inside a part.
    pub struct MeasureId;
}

bitflags! {
    /// Articulation flags preserved non-destructively across simple dialect lenses.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
    pub struct ArticulationSet: u8 {
        const STACCATO = 0b0001;
        const ACCENT   = 0b0010;
        const TENUTO   = 0b0100;
        const FERMATA  = 0b1000;
    }
}

/// Musical dynamic marking attached to an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DynamicMark {
    PP,
    P,
    MP,
    MF,
    F,
    FF,
}

impl DynamicMark {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PP => "pp",
            Self::P => "p",
            Self::MP => "mp",
            Self::MF => "mf",
            Self::F => "f",
            Self::FF => "ff",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "pp" => Some(Self::PP),
            "p" => Some(Self::P),
            "mp" => Some(Self::MP),
            "mf" => Some(Self::MF),
            "f" => Some(Self::F),
            "ff" => Some(Self::FF),
            _ => None,
        }
    }

    pub fn default_velocity(self) -> u8 {
        match self {
            Self::PP => 42,
            Self::P => 58,
            Self::MP => 74,
            Self::MF => 88,
            Self::F => 104,
            Self::FF => 120,
        }
    }
}

/// Slur boundary marker on a note or chord event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub enum SlurRole {
    #[default]
    None,
    Start,
    End,
    StartAndEnd,
}

/// Individual notehead data.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct NoteData {
    pub pitch: Pitch,
    /// Optional cautionary/forced accidental override (`Some(alter)`).
    pub accidental_override: Option<i8>,
    /// Per-note tie flag allowing partial chord ties (e.g., sustaining an inner voice).
    #[serde(default)]
    pub tie_to_next: bool,
}

impl NoteData {
    pub const fn new(pitch: Pitch) -> Self {
        Self {
            pitch,
            accidental_override: None,
            tie_to_next: false,
        }
    }

    pub const fn with_tie(pitch: Pitch, tie_to_next: bool) -> Self {
        Self {
            pitch,
            accidental_override: None,
            tie_to_next,
        }
    }
}

/// Payload of a timed rhythmic event.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub enum EventKind {
    Rest,
    Note(NoteData),
    Chord(Vec<NoteData>),
}

impl EventKind {
    pub fn primary_pitch(&self) -> Option<Pitch> {
        match self {
            Self::Rest => None,
            Self::Note(n) => Some(n.pitch),
            Self::Chord(notes) => notes.first().map(|n| n.pitch),
        }
    }

    pub fn pitches(&self) -> Vec<Pitch> {
        match self {
            Self::Rest => Vec::new(),
            Self::Note(n) => vec![n.pitch],
            Self::Chord(notes) => notes.iter().map(|n| n.pitch).collect(),
        }
    }
}

/// Canonical timed musical event stored in `ScoreDocument::events`.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct TimedEvent {
    pub duration: MusicalDuration,
    pub dots: u8,
    pub kind: EventKind,
    pub articulations: ArticulationSet,
    pub dynamic: Option<DynamicMark>,
    pub tie_to_next: bool,
    pub slur: SlurRole,
}

impl TimedEvent {
    pub fn note(pitch: Pitch, denom: u32, dots: u8) -> Self {
        Self {
            duration: duration_from_denom_and_dots(denom, dots),
            dots,
            kind: EventKind::Note(NoteData::new(pitch)),
            articulations: ArticulationSet::empty(),
            dynamic: None,
            tie_to_next: false,
            slur: SlurRole::None,
        }
    }

    pub fn rest(denom: u32, dots: u8) -> Self {
        Self {
            duration: duration_from_denom_and_dots(denom, dots),
            dots,
            kind: EventKind::Rest,
            articulations: ArticulationSet::empty(),
            dynamic: None,
            tie_to_next: false,
            slur: SlurRole::None,
        }
    }

    /// Returns whether the notehead at `note_idx` is tied to the next event.
    /// Falls back to `self.tie_to_next` for backward compatibility with legacy events.
    pub fn is_note_tied(&self, note_idx: usize) -> bool {
        match &self.kind {
            EventKind::Rest => false,
            EventKind::Note(n) => n.tie_to_next || self.tie_to_next,
            EventKind::Chord(notes) => {
                if let Some(n) = notes.get(note_idx) {
                    if notes.iter().any(|item| item.tie_to_next) {
                        n.tie_to_next
                    } else {
                        self.tie_to_next
                    }
                } else {
                    false
                }
            }
        }
    }

    /// Returns `true` if any notehead in this event carries a tie.
    pub fn has_any_tie(&self) -> bool {
        match &self.kind {
            EventKind::Rest => false,
            EventKind::Note(n) => n.tie_to_next || self.tie_to_next,
            EventKind::Chord(notes) => self.tie_to_next || notes.iter().any(|n| n.tie_to_next),
        }
    }

    /// Sets tie state on every notehead in this event and keeps `self.tie_to_next` synced.
    pub fn set_all_ties(&mut self, tied: bool) {
        self.tie_to_next = tied;
        match &mut self.kind {
            EventKind::Rest => {}
            EventKind::Note(n) => n.tie_to_next = tied,
            EventKind::Chord(notes) => {
                for n in notes {
                    n.tie_to_next = tied;
                }
            }
        }
    }
}

/// Chord symbol anchored at a beat offset (in whole-note fractions from measure start).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnchoredChordSymbol {
    pub beat_offset: MusicalDuration,
    pub text: String,
}

/// Lyric syllable associated with a Voice 0 event index inside a measure.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LyricToken {
    pub event_index: usize,
    pub text: String,
    pub hyphenated: bool,
}

/// Optional mid-score attribute change occurring at the start of a measure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MeasureAttributes {
    pub clef: Option<Clef>,
    pub key: Option<KeySignature>,
    pub time: Option<TimeSignature>,
    pub tempo_bpm: Option<u16>,
}

/// Ordered sequence of events belonging to one voice within a measure.
#[derive(Debug, Clone, Default, PartialEq, Eq)]
pub struct Voice {
    pub events: Vec<EventId>,
}

/// Optional repeat barlines and volta ending bracket on a measure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
pub struct MeasureRepeat {
    pub start: bool,
    pub end: bool,
    pub volta: Option<u8>,
}

impl MeasureRepeat {
    pub fn is_empty(self) -> bool {
        !self.start && !self.end && self.volta.is_none()
    }
}

/// Single measure within a part.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Measure {
    pub id: MeasureId,
    pub number: u32,
    pub attributes_change: Option<MeasureAttributes>,
    pub repeat: MeasureRepeat,
    pub voices: Vec<Voice>,
    pub chords: Vec<AnchoredChordSymbol>,
    pub lyrics: Vec<LyricToken>,
}

/// Instrumental or staff part (e.g., Melody Lead Sheet, Right Hand, Left Hand).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub id: String,
    pub name: String,
    pub initial_clef: Clef,
    pub measures: Vec<Measure>,
}

/// Top-level document metadata and initial musical context.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct ScoreMetadata {
    pub title: String,
    pub composer: String,
    pub initial_key: KeySignature,
    pub initial_time: TimeSignature,
    pub initial_tempo_bpm: u16,
}

impl Default for ScoreMetadata {
    fn default() -> Self {
        Self {
            title: "Untitled Score".to_owned(),
            composer: String::new(),
            initial_key: KeySignature::default(),
            initial_time: TimeSignature::default(),
            initial_tempo_bpm: 112,
        }
    }
}

/// Canonical, syntax-independent musical score IR.
#[derive(Debug, Clone)]
pub struct ScoreDocument {
    pub meta: ScoreMetadata,
    pub parts: Vec<Part>,
    pub events: SlotMap<EventId, TimedEvent>,
    pub(crate) measure_slots: SlotMap<MeasureId, ()>,
}

impl ScoreDocument {
    /// Creates an empty score with the given metadata and one empty part.
    pub fn new(meta: ScoreMetadata) -> Self {
        Self {
            meta,
            parts: Vec::new(),
            events: SlotMap::with_key(),
            measure_slots: SlotMap::with_key(),
        }
    }

    pub fn add_part(
        &mut self,
        id: impl Into<String>,
        name: impl Into<String>,
        clef: Clef,
    ) -> usize {
        self.parts.push(Part {
            id: id.into(),
            name: name.into(),
            initial_clef: clef,
            measures: Vec::new(),
        });
        self.parts.len() - 1
    }

    pub fn alloc_measure(&mut self, part_idx: usize) -> MeasureId {
        let id = self.measure_slots.insert(());
        let number = (self.parts[part_idx].measures.len() as u32) + 1;
        self.parts[part_idx].measures.push(Measure {
            id,
            number,
            attributes_change: None,
            repeat: MeasureRepeat::default(),
            voices: vec![Voice::default()],
            chords: Vec::new(),
            lyrics: Vec::new(),
        });
        id
    }

    pub fn insert_event(&mut self, event: TimedEvent) -> EventId {
        self.events.insert(event)
    }

    pub fn push_event(
        &mut self,
        part_idx: usize,
        measure_idx: usize,
        voice_idx: usize,
        event: TimedEvent,
    ) -> EventId {
        let id = self.events.insert(event);
        let measure = &mut self.parts[part_idx].measures[measure_idx];
        while measure.voices.len() <= voice_idx {
            measure.voices.push(Voice::default());
        }
        measure.voices[voice_idx].events.push(id);
        id
    }

    pub fn locate_measure(&self, id: MeasureId) -> Option<(usize, usize)> {
        for (p_idx, part) in self.parts.iter().enumerate() {
            for (m_idx, measure) in part.measures.iter().enumerate() {
                if measure.id == id {
                    return Some((p_idx, m_idx));
                }
            }
        }
        None
    }

    pub fn measure_count(&self) -> usize {
        self.parts
            .iter()
            .map(|p| p.measures.len())
            .max()
            .unwrap_or(0)
    }

    pub fn effective_clef(&self, part_idx: usize, measure_idx: usize) -> Clef {
        let Some(part) = self.parts.get(part_idx) else {
            return Clef::Treble;
        };
        let mut clef = part.initial_clef;
        for m in part.measures.iter().take(measure_idx + 1) {
            if let Some(c) = m.attributes_change.and_then(|a| a.clef) {
                clef = c;
            }
        }
        clef
    }

    pub fn effective_key(&self, part_idx: usize, measure_idx: usize) -> KeySignature {
        let mut key = self.meta.initial_key;
        if let Some(part) = self.parts.get(part_idx) {
            for m in part.measures.iter().take(measure_idx + 1) {
                if let Some(k) = m.attributes_change.and_then(|a| a.key) {
                    key = k;
                }
            }
        }
        key
    }

    pub fn effective_time(&self, part_idx: usize, measure_idx: usize) -> TimeSignature {
        let mut time = self.meta.initial_time;
        if let Some(part) = self.parts.get(part_idx) {
            for m in part.measures.iter().take(measure_idx + 1) {
                if let Some(t) = m.attributes_change.and_then(|a| a.time) {
                    time = t;
                }
            }
        }
        time
    }

    pub fn effective_tempo(&self, part_idx: usize, measure_idx: usize) -> u16 {
        let mut tempo = self.meta.initial_tempo_bpm;
        if let Some(part) = self.parts.get(part_idx) {
            for m in part.measures.iter().take(measure_idx + 1) {
                if let Some(t) = m.attributes_change.and_then(|a| a.tempo_bpm) {
                    tempo = t;
                }
            }
        }
        tempo
    }

    /// Finds the last pitched note preceding `(part_idx, measure_idx, voice_idx)` to seed relative-pitch dialects.
    pub fn previous_ending_pitch(
        &self,
        part_idx: usize,
        measure_idx: usize,
        voice_idx: usize,
    ) -> Option<Pitch> {
        let part = self.parts.get(part_idx)?;
        for m in part.measures[..measure_idx].iter().rev() {
            if let Some(voice) = m.voices.get(voice_idx) {
                for &ev_id in voice.events.iter().rev() {
                    if let Some(ev) = self.events.get(ev_id) {
                        if let Some(pitch) = ev.kind.primary_pitch() {
                            return Some(pitch);
                        }
                    }
                }
            }
        }
        None
    }

    /// Computes total duration of a voice inside a measure.
    pub fn measure_voice_duration(
        &self,
        part_idx: usize,
        measure_idx: usize,
        voice_idx: usize,
    ) -> MusicalDuration {
        let Some(voice) = self
            .parts
            .get(part_idx)
            .and_then(|p| p.measures.get(measure_idx))
            .and_then(|m| m.voices.get(voice_idx))
        else {
            return MusicalDuration::from_integer(0);
        };
        voice
            .events
            .iter()
            .filter_map(|id| self.events.get(*id))
            .map(|e| e.duration)
            .sum()
    }
}
