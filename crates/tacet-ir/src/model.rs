use std::collections::hash_map::DefaultHasher;
use std::hash::{Hash, Hasher};

use bitflags::bitflags;
use serde::{Deserialize, Serialize};
use slotmap::{new_key_type, SlotMap};

use crate::duration::{duration_from_denom_and_dots, MusicalDuration};
use crate::pitch::Pitch;
use crate::theory::{Clef, FretPosition, KeySignature, TimeSignature, STANDARD_GUITAR_TUNING_MIDI};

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

bitflags! {
    /// Ornament flags preserved non-destructively across simple dialect lenses.
    #[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default)]
    pub struct OrnamentSet: u8 {
        const TRILL     = 0b0000_0001;
        const MORDENT   = 0b0000_0010;
        const TURN      = 0b0000_0100;
        const ARPEGGIO  = 0b0000_1000;
        const TREMOLO_1 = 0b0001_0000;
        const TREMOLO_2 = 0b0010_0000;
        const TREMOLO_3 = 0b0100_0000;
        const GLISSANDO = 0b1000_0000;
    }
}

/// Zero-logical-duration grace note attached before a principal note or chord.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct GraceNote {
    pub pitch: Pitch,
    /// `true` = acciaccatura (slashed stem), `false` = appoggiatura (unslashed).
    pub slashed: bool,
}

impl GraceNote {
    pub const fn acciaccatura(pitch: Pitch) -> Self {
        Self {
            pitch,
            slashed: true,
        }
    }

    pub const fn appoggiatura(pitch: Pitch) -> Self {
        Self {
            pitch,
            slashed: false,
        }
    }
}

/// Structural navigation jump / sign marker attached to a measure.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum NavigationMark {
    Segno,
    Coda,
    Fine,
    DcAlFine,
    DcAlCoda,
    DsAlFine,
    DsAlCoda,
    ToCoda,
}

impl NavigationMark {
    pub const ALL: &'static [NavigationMark] = &[
        Self::Segno,
        Self::Coda,
        Self::Fine,
        Self::DcAlFine,
        Self::DcAlCoda,
        Self::DsAlFine,
        Self::DsAlCoda,
        Self::ToCoda,
    ];

    pub fn as_str(self) -> &'static str {
        match self {
            Self::Segno => "segno",
            Self::Coda => "coda",
            Self::Fine => "fine",
            Self::DcAlFine => "dc-al-fine",
            Self::DcAlCoda => "dc-al-coda",
            Self::DsAlFine => "ds-al-fine",
            Self::DsAlCoda => "ds-al-coda",
            Self::ToCoda => "to-coda",
        }
    }

    pub fn display_label(self) -> &'static str {
        match self {
            Self::Segno => "Segno",
            Self::Coda => "Coda",
            Self::Fine => "Fine",
            Self::DcAlFine => "D.C. al Fine",
            Self::DcAlCoda => "D.C. al Coda",
            Self::DsAlFine => "D.S. al Fine",
            Self::DsAlCoda => "D.S. al Coda",
            Self::ToCoda => "To Coda",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "segno" | "s" => Some(Self::Segno),
            "coda" => Some(Self::Coda),
            "fine" => Some(Self::Fine),
            "dc-al-fine" | "dc" | "d.c." | "d.c. al fine" => Some(Self::DcAlFine),
            "dc-al-coda" | "d.c. al coda" => Some(Self::DcAlCoda),
            "ds-al-fine" | "ds" | "d.s." | "d.s. al fine" => Some(Self::DsAlFine),
            "ds-al-coda" | "d.s. al coda" => Some(Self::DsAlCoda),
            "to-coda" | "tocoda" | "to coda" => Some(Self::ToCoda),
            _ => None,
        }
    }
}

/// Kind of cross-event / cross-measure spanner line.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum SpannerKind {
    HairpinCrescendo,
    HairpinDiminuendo,
    Pedal,
    OttavaUp,
    OttavaDown,
    Ritardando,
    Accelerando,
    PalmMute,
    LetRing,
}

impl SpannerKind {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::HairpinCrescendo => "cresc",
            Self::HairpinDiminuendo => "dim",
            Self::Pedal => "pedal",
            Self::OttavaUp => "8va",
            Self::OttavaDown => "8vb",
            Self::Ritardando => "rit",
            Self::Accelerando => "accel",
            Self::PalmMute => "palm-mute",
            Self::LetRing => "let-ring",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "cresc" | "crescendo" | "hairpincrescendo" => Some(Self::HairpinCrescendo),
            "dim" | "diminuendo" | "decresc" | "hairpindiminuendo" => Some(Self::HairpinDiminuendo),
            "pedal" | "ped" | "sustain" => Some(Self::Pedal),
            "8va" | "ottavaup" | "ottava-up" => Some(Self::OttavaUp),
            "8vb" | "ottavadown" | "ottava-down" => Some(Self::OttavaDown),
            "rit" | "rit." | "ritardando" | "rall" | "rall." => Some(Self::Ritardando),
            "accel" | "accel." | "accelerando" => Some(Self::Accelerando),
            "palm-mute" | "palmmute" | "pm" | "p.m." => Some(Self::PalmMute),
            "let-ring" | "letring" | "let ring" | "lr" => Some(Self::LetRing),
            _ => None,
        }
    }
}

/// Unified span-based notation primitive anchored by `(measure, beat_offset)` coordinates.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ScoreSpanner {
    pub id: u64,
    pub kind: SpannerKind,
    pub part_idx: usize,
    pub start_measure: MeasureId,
    pub start_beat: MusicalDuration,
    pub end_measure: MeasureId,
    pub end_beat: MusicalDuration,
    /// When `true` for `OttavaUp`/`OttavaDown`, stored note pitches are written pitch and audio
    /// transposes ±12 semitones. When `false` (MusicXML standard), stored pitches are sounding pitch
    /// and engraving displaces staff position ±7 diatonic steps.
    pub written_ottava: bool,
}

/// Musical dynamic marking attached to an event.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum DynamicMark {
    PPP,
    PP,
    P,
    MP,
    MF,
    F,
    FF,
    FFF,
    SF,
    SFZ,
    FP,
}

impl DynamicMark {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::PPP => "ppp",
            Self::PP => "pp",
            Self::P => "p",
            Self::MP => "mp",
            Self::MF => "mf",
            Self::F => "f",
            Self::FF => "ff",
            Self::FFF => "fff",
            Self::SF => "sf",
            Self::SFZ => "sfz",
            Self::FP => "fp",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "ppp" | "pppp" => Some(Self::PPP),
            "pp" => Some(Self::PP),
            "p" => Some(Self::P),
            "mp" => Some(Self::MP),
            "mf" => Some(Self::MF),
            "f" => Some(Self::F),
            "ff" => Some(Self::FF),
            "fff" | "ffff" => Some(Self::FFF),
            "sf" | "rf" | "rfz" => Some(Self::SF),
            "sfz" | "fz" | "sffz" => Some(Self::SFZ),
            "fp" | "sfp" => Some(Self::FP),
            _ => None,
        }
    }

    /// Returns `true` for sudden one-note attack accents (`sf`, `sfz`) that should NOT overwrite
    /// the sustained dynamic baseline of subsequent notes.
    pub fn is_sforzando(self) -> bool {
        matches!(self, Self::SF | Self::SFZ)
    }

    /// Returns the sustained dynamic velocity applied to subsequent notes after this event,
    /// or `None` for single-note sforzando accents (`sf`/`sfz`).
    pub fn sustained_velocity(self) -> Option<u8> {
        match self {
            Self::SF | Self::SFZ => None,
            Self::FP => Some(Self::P.default_velocity()),
            other => Some(other.default_velocity()),
        }
    }

    pub fn default_velocity(self) -> u8 {
        match self {
            Self::PPP => 28,
            Self::PP => 42,
            Self::P => 58,
            Self::MP => 74,
            Self::MF => 88,
            Self::F => 104,
            Self::FF => 118,
            Self::FFF => 126,
            Self::SF => 116,
            Self::SFZ => 122,
            Self::FP => 106,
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

/// Guitar / fretted-instrument slide gesture direction and style.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GuitarSlideKind {
    ShiftUp,
    ShiftDown,
    LegatoUp,
    LegatoDown,
}

impl GuitarSlideKind {
    pub const fn is_up(self) -> bool {
        matches!(self, Self::ShiftUp | Self::LegatoUp)
    }

    pub const fn is_legato(self) -> bool {
        matches!(self, Self::LegatoUp | Self::LegatoDown)
    }
}

/// Guitar harmonic articulation type.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GuitarHarmonicKind {
    Natural,
    Artificial,
}

/// Guitar chord strum / brush stroke direction.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum GuitarBrushDirection {
    /// Downstroke (low-pitched bass string to high-pitched treble string).
    Down,
    /// Upstroke (high-pitched treble string to low-pitched bass string).
    Up,
}

/// Per-note fretted-instrument expression flags preserved non-destructively in canonical IR.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct GuitarTechnique {
    /// Pitch bend amount in quarter-tones (`2` = 1/2 step, `4` = full step, `6` = 1½ steps, `8` = 2 steps).
    #[serde(default)]
    pub bend_quarter_tones: u8,
    /// When `true`, bend peaks and returns back down (bend + release).
    #[serde(default)]
    pub bend_release: bool,
    #[serde(default)]
    pub slide: Option<GuitarSlideKind>,
    #[serde(default)]
    pub harmonic: Option<GuitarHarmonicKind>,
    /// Muted / dead-string percussive hit (`✕` on TAB and `NoteheadXBlack` on 5-line staff).
    #[serde(default)]
    pub dead_note: bool,
    /// Hammer-on / pull-off badge (`H` when ascending, `P` when descending) on slur start.
    #[serde(default)]
    pub hammer_pull: bool,
    /// Single-note palm-mute articulation (synthesized into `P.M. - - -` spans when contiguous).
    #[serde(default)]
    pub palm_mute: bool,
    /// Vibrato wave (`~~~`) above the note or fret.
    #[serde(default)]
    pub vibrato: bool,
    /// Right-hand tapping (`T`) badge above the note or fret.
    #[serde(default)]
    pub tap: bool,
    /// Let-ring sustain (`let ring - - - ┐`).
    #[serde(default)]
    pub let_ring: bool,
    /// Soft parenthesized ghost note `(fret)` on TAB or `(note)` on 5-line / percussion staff.
    #[serde(default)]
    pub ghost_note: bool,
    /// Strum / brush arrow direction on guitar TAB chords (`↓` downstroke, `↑` upstroke).
    #[serde(default)]
    pub brush: Option<GuitarBrushDirection>,
}

impl GuitarTechnique {
    pub const EMPTY: Self = Self {
        bend_quarter_tones: 0,
        bend_release: false,
        slide: None,
        harmonic: None,
        dead_note: false,
        hammer_pull: false,
        palm_mute: false,
        vibrato: false,
        tap: false,
        let_ring: false,
        ghost_note: false,
        brush: None,
    };

    pub const fn is_empty(&self) -> bool {
        self.bend_quarter_tones == 0
            && !self.bend_release
            && self.slide.is_none()
            && self.harmonic.is_none()
            && !self.dead_note
            && !self.hammer_pull
            && !self.palm_mute
            && !self.vibrato
            && !self.tap
            && !self.let_ring
            && !self.ghost_note
            && self.brush.is_none()
    }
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
    /// Optional explicit guitar / fretted-instrument `(string 1..=8, fret 0..=29)` placement.
    #[serde(default)]
    pub fretted: Option<FretPosition>,
    /// Optional fretted-instrument technique metadata (bend, slide, harmonic, dead note, H/P, P.M., vibrato, tap, let ring, ghost, brush).
    #[serde(default)]
    pub technique: GuitarTechnique,
}

impl NoteData {
    pub const fn new(pitch: Pitch) -> Self {
        Self {
            pitch,
            accidental_override: None,
            tie_to_next: false,
            fretted: None,
            technique: GuitarTechnique::EMPTY,
        }
    }

    pub const fn with_tie(pitch: Pitch, tie_to_next: bool) -> Self {
        Self {
            pitch,
            accidental_override: None,
            tie_to_next,
            fretted: None,
            technique: GuitarTechnique::EMPTY,
        }
    }

    pub const fn with_fret(pitch: Pitch, string: u8, fret: u8, tie_to_next: bool) -> Self {
        Self {
            pitch,
            accidental_override: None,
            tie_to_next,
            fretted: Some(FretPosition::new(string, fret)),
            technique: GuitarTechnique::EMPTY,
        }
    }

    /// Reconciles any explicit `fretted` placement after `self.pitch` is transposed or mutated:
    /// shifts fret on the same string when playable (`0..=24`), otherwise clears to auto-solve.
    pub fn sync_fret_after_pitch_change(&mut self) {
        self.sync_fret_after_pitch_change_with_tuning(&STANDARD_GUITAR_TUNING_MIDI, 0);
    }

    /// Tuning- and capo-aware version of `sync_fret_after_pitch_change`.
    pub fn sync_fret_after_pitch_change_with_tuning(&mut self, open_tuning: &[u8], capo_fret: u8) {
        let tuning = if open_tuning.is_empty() {
            &STANDARD_GUITAR_TUNING_MIDI[..]
        } else {
            open_tuning
        };
        if let Some(fp) = self.fretted {
            let idx = (fp.string.saturating_sub(1) as usize).min(tuning.len() - 1);
            let open = tuning[idx].saturating_add(capo_fret);
            let midi = self.pitch.to_midi();
            if midi >= open && midi - open <= 24 {
                self.fretted = Some(FretPosition::new(fp.string, midi - open));
            } else {
                self.fretted = None;
            }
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
    pub ornaments: OrnamentSet,
    pub grace_notes: Vec<GraceNote>,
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
            ornaments: OrnamentSet::empty(),
            grace_notes: Vec::new(),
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
            ornaments: OrnamentSet::empty(),
            grace_notes: Vec::new(),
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

/// Fretboard chord voicing diagram (`string_frets` ordered LOW-to-HIGH, i.e. String N .. String 1,
/// matching standard visual chord box layout left-to-right: `-1` = muted `×`, `0` = open `○`,
/// `>= 1` = fret row offset relative to `first_fret`).
#[derive(Debug, Clone, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct ChordFretboard {
    pub first_fret: u8,
    pub string_frets: Vec<i8>,
}

impl ChordFretboard {
    pub fn new(first_fret: u8, string_frets: Vec<i8>) -> Self {
        Self {
            first_fret: first_fret.max(1),
            string_frets,
        }
    }
}

/// Built-in standard 6-string guitar chord voicing lookup for common lead-sheet & TAB symbols.
pub fn standard_guitar_chord_fretboard(symbol: &str) -> Option<ChordFretboard> {
    let base = symbol.trim().split('/').next()?.trim();
    let (first_fret, frets): (u8, [i8; 6]) = match base {
        "C" => (1, [-1, 3, 2, 0, 1, 0]),
        "Cm" => (3, [-1, 1, 3, 3, 2, 1]),
        "C7" => (1, [-1, 3, 2, 3, 1, 0]),
        "Cmaj7" => (1, [-1, 3, 2, 0, 0, 0]),
        "Cadd9" => (1, [-1, 3, 2, 0, 3, 0]),
        "D" => (1, [-1, -1, 0, 2, 3, 2]),
        "Dm" => (1, [-1, -1, 0, 2, 3, 1]),
        "D7" => (1, [-1, -1, 0, 2, 1, 2]),
        "Dmaj7" => (1, [-1, -1, 0, 2, 2, 2]),
        "Dm7" => (1, [-1, -1, 0, 2, 1, 1]),
        "Dsus4" => (1, [-1, -1, 0, 2, 3, 3]),
        "E" => (1, [0, 2, 2, 1, 0, 0]),
        "Em" => (1, [0, 2, 2, 0, 0, 0]),
        "E7" => (1, [0, 2, 0, 1, 0, 0]),
        "Em7" => (1, [0, 2, 2, 0, 3, 0]),
        "Esus4" => (1, [0, 2, 2, 2, 0, 0]),
        "F" => (1, [1, 3, 3, 2, 1, 1]),
        "Fm" => (1, [1, 3, 3, 1, 1, 1]),
        "Fmaj7" => (1, [-1, -1, 3, 2, 1, 0]),
        "F#m" => (2, [1, 3, 3, 1, 1, 1]),
        "G" => (1, [3, 2, 0, 0, 0, 3]),
        "Gm" => (3, [1, 3, 3, 1, 1, 1]),
        "G7" => (1, [3, 2, 0, 0, 0, 1]),
        "A" => (1, [-1, 0, 2, 2, 2, 0]),
        "Am" => (1, [-1, 0, 2, 2, 1, 0]),
        "A7" => (1, [-1, 0, 2, 0, 2, 0]),
        "Amaj7" => (1, [-1, 0, 2, 1, 2, 0]),
        "Am7" => (1, [-1, 0, 2, 0, 1, 0]),
        "Asus2" => (1, [-1, 0, 2, 2, 0, 0]),
        "Asus4" => (1, [-1, 0, 2, 2, 3, 0]),
        "B" => (2, [-1, 1, 3, 3, 3, 1]),
        "Bm" => (2, [-1, 1, 3, 3, 2, 1]),
        "B7" => (1, [-1, 2, 1, 2, 0, 2]),
        "Bm7" => (2, [-1, 1, 3, 1, 2, 1]),
        _ => return None,
    };
    Some(ChordFretboard::new(first_fret, frets.to_vec()))
}

/// Chord symbol anchored at a beat offset (in whole-note fractions from measure start).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct AnchoredChordSymbol {
    pub beat_offset: MusicalDuration,
    pub text: String,
    pub fretboard: Option<ChordFretboard>,
}

impl AnchoredChordSymbol {
    pub fn new(beat_offset: MusicalDuration, text: impl Into<String>) -> Self {
        Self {
            beat_offset,
            text: text.into(),
            fretboard: None,
        }
    }

    pub fn with_fretboard(
        beat_offset: MusicalDuration,
        text: impl Into<String>,
        fretboard: ChordFretboard,
    ) -> Self {
        Self {
            beat_offset,
            text: text.into(),
            fretboard: Some(fretboard),
        }
    }
}

fn default_verse_one() -> u8 {
    1
}

/// Lyric syllable associated with a Voice 0 event index and 1-indexed verse inside a measure.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct LyricToken {
    pub event_index: usize,
    pub text: String,
    pub hyphenated: bool,
    #[serde(default = "default_verse_one")]
    pub verse: u8,
}

impl LyricToken {
    pub fn new(event_index: usize, text: impl Into<String>, hyphenated: bool, verse: u8) -> Self {
        Self {
            event_index,
            text: text.into(),
            hyphenated,
            verse: verse.max(1),
        }
    }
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
    pub is_pickup: bool,
    pub attributes_change: Option<MeasureAttributes>,
    pub repeat: MeasureRepeat,
    pub navigation: Vec<NavigationMark>,
    pub rehearsal_mark: Option<String>,
    pub voices: Vec<Voice>,
    pub chords: Vec<AnchoredChordSymbol>,
    pub lyrics: Vec<LyricToken>,
}

/// Instrumental or staff part (e.g., Melody Lead Sheet, Right Hand, Left Hand, Bb Clarinet).
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Part {
    pub id: String,
    pub name: String,
    pub initial_clef: Clef,
    /// Optional explicit MIDI channel (`0..=15`). When `None`, assigns sequentially skipping percussion channel 9.
    pub midi_channel: Option<u8>,
    /// Optional General MIDI program number (`0..=127`). When `None`, defaults to Acoustic Grand Piano (`0`).
    pub gm_program: Option<u8>,
    /// Transposing instrument offset in semitones (`sounding_midi = written_midi + transposition_semitones`).
    /// `0` = Concert C, `-2` = Bb Clarinet/Trumpet, `-3` = A Clarinet, `-7` = F Horn, `-9` = Eb Alto Sax.
    pub transposition_semitones: i8,
    /// Playback mute flag (when no part is soloed, muted parts are silenced during playback).
    pub muted: bool,
    /// Playback solo flag (when any part is soloed, only soloed parts play).
    pub solo: bool,
    /// Per-part mixer volume (`0..=127`, default `100`).
    pub volume: u8,
    /// Per-part stereo pan (`0` = full left, `64` = center, `127` = full right).
    pub pan: u8,
    /// Optional fretted-instrument open-string MIDI pitches ordered String 1 (highest) .. String N (lowest).
    /// Supports 4..=8 strings (e.g., 4-string Bass `[43, 38, 33, 28]`, Drop D, DADGAD, 7-string).
    pub string_tuning: Option<Vec<u8>>,
    /// Capo fret position (`0` = open nut, `1..=12` = Capo I..XII).
    pub capo_fret: u8,
    /// When `true`, renders guitar fretboard chord box diagrams above chord symbols on this part.
    pub show_chord_diagrams: bool,
    /// Optional staff-line count override (e.g. `Some(1)` for 1-line percussion staves).
    pub staff_lines_override: Option<u8>,
    pub measures: Vec<Measure>,
}

impl Part {
    /// Returns the default 0-indexed MIDI channel for `part_idx`, skipping percussion channel 9.
    pub fn default_midi_channel(part_idx: usize) -> u8 {
        let ch = (part_idx % 15) as u8;
        if ch >= 9 {
            ch + 1
        } else {
            ch
        }
    }

    /// Returns the effective 0-indexed MIDI channel (`0..=15`), routing `Clef::Percussion` parts
    /// automatically to General MIDI Percussion channel `9` (10th channel) unless explicitly overridden.
    pub fn effective_midi_channel(&self, part_idx: usize) -> u8 {
        self.midi_channel.map(|c| c.min(15)).unwrap_or_else(|| {
            if self.initial_clef == Clef::Percussion {
                9
            } else {
                Self::default_midi_channel(part_idx)
            }
        })
    }

    /// Returns the effective General MIDI program (`0..=127`), defaulting `Clef::Tab` to Nylon Guitar (`24`).
    pub fn effective_gm_program(&self) -> u8 {
        self.gm_program.map(|p| p.min(127)).unwrap_or_else(|| {
            if self.initial_clef == Clef::Tab {
                24
            } else {
                0
            }
        })
    }

    /// Returns the effective open-string tuning slice (String 1 highest .. String N lowest).
    pub fn effective_string_tuning(&self) -> &[u8] {
        match self.string_tuning.as_deref() {
            Some(t) if !t.is_empty() && t.len() <= 8 => t,
            _ => &STANDARD_GUITAR_TUNING_MIDI,
        }
    }

    /// Returns the effective TAB string count (`4..=8`, defaulting to `6`).
    pub fn effective_string_count(&self) -> usize {
        self.effective_string_tuning().len().clamp(4, 8)
    }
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
    pub spanners: Vec<ScoreSpanner>,
    pub(crate) next_spanner_id: u64,
    pub(crate) measure_slots: SlotMap<MeasureId, ()>,
}

impl ScoreDocument {
    /// Creates an empty score with the given metadata and one empty part.
    pub fn new(meta: ScoreMetadata) -> Self {
        Self {
            meta,
            parts: Vec::new(),
            events: SlotMap::with_key(),
            spanners: Vec::new(),
            next_spanner_id: 1,
            measure_slots: SlotMap::with_key(),
        }
    }

    /// Allocates and appends a new `ScoreSpanner`, returning its stable id.
    #[allow(clippy::too_many_arguments)]
    pub fn add_spanner(
        &mut self,
        kind: SpannerKind,
        part_idx: usize,
        start_measure: MeasureId,
        start_beat: MusicalDuration,
        end_measure: MeasureId,
        end_beat: MusicalDuration,
        written_ottava: bool,
    ) -> u64 {
        let id = self.next_spanner_id;
        self.next_spanner_id = self.next_spanner_id.saturating_add(1);
        self.spanners.push(ScoreSpanner {
            id,
            kind,
            part_idx,
            start_measure,
            start_beat,
            end_measure,
            end_beat,
            written_ottava,
        });
        id
    }

    /// Renumbers all measures across parts, assigning `number = 0` to pickup (anacrusis) bars
    /// and sequential `1..=N` numbers to regular measures.
    pub fn renumber_measures(&mut self) {
        for part in &mut self.parts {
            let mut n = 1u32;
            for m in &mut part.measures {
                if m.is_pickup {
                    m.number = 0;
                } else {
                    m.number = n;
                    n += 1;
                }
            }
        }
    }

    /// Returns the active sounding-pitch semitone shift (`+12` for `8va`, `-12` for `8vb`)
    /// if a `written_ottava` spanner covers `(part_idx, measure_idx, beat)`.
    /// Also returns the visual staff-position displacement (`-7` for sounding `8va`, `+7` for sounding `8vb`).
    pub fn ottava_displacement_at(
        &self,
        part_idx: usize,
        measure_idx: usize,
        beat: MusicalDuration,
    ) -> (i32, i8) {
        let mut visual_steps = 0i32;
        let mut audio_semitones = 0i8;
        for sp in &self.spanners {
            if sp.part_idx != part_idx
                || !matches!(sp.kind, SpannerKind::OttavaUp | SpannerKind::OttavaDown)
            {
                continue;
            }
            let (Some((_, sm)), Some((_, em))) = (
                self.locate_measure(sp.start_measure),
                self.locate_measure(sp.end_measure),
            ) else {
                continue;
            };
            let inside = if sm == em {
                measure_idx == sm && beat >= sp.start_beat && beat <= sp.end_beat
            } else if measure_idx == sm {
                beat >= sp.start_beat
            } else if measure_idx == em {
                beat <= sp.end_beat
            } else {
                measure_idx > sm && measure_idx < em
            };
            if inside {
                match (sp.kind, sp.written_ottava) {
                    (SpannerKind::OttavaUp, false) => visual_steps -= 7,
                    (SpannerKind::OttavaDown, false) => visual_steps += 7,
                    (SpannerKind::OttavaUp, true) => audio_semitones += 12,
                    (SpannerKind::OttavaDown, true) => audio_semitones -= 12,
                    _ => {}
                }
            }
        }
        (visual_steps, audio_semitones)
    }

    /// Returns the effective musical duration of `measure_idx`: for pickup / incomplete
    /// measures (`is_pickup == true`), returns the actual spanned voice duration across all
    /// parts when strictly between `0` and the nominal time-signature bar length; otherwise
    /// returns the nominal time-signature bar duration.
    pub fn effective_measure_duration(&self, measure_idx: usize) -> MusicalDuration {
        let nominal = self.effective_time(0, measure_idx).measure_duration();
        let is_pickup = self
            .parts
            .first()
            .and_then(|p| p.measures.get(measure_idx))
            .is_some_and(|m| m.is_pickup);
        if is_pickup {
            let mut max_actual = MusicalDuration::new(0, 1);
            for (p_idx, part) in self.parts.iter().enumerate() {
                if let Some(m) = part.measures.get(measure_idx) {
                    for v_idx in 0..m.voices.len() {
                        let d = self.measure_voice_duration(p_idx, measure_idx, v_idx);
                        if d > max_actual {
                            max_actual = d;
                        }
                    }
                }
            }
            if max_actual > MusicalDuration::new(0, 1) && max_actual < nominal {
                return max_actual;
            }
        }
        nominal
    }

    /// Returns the partner part index if `part_idx` belongs to a coupled keyboard Grand Staff
    /// pair (`Treble` upper staff + `Bass` lower staff, or split multi-staff `<id>` + `<id>-s2`,
    /// sharing the same piano/keyboard GM program `0..=7`). Scans greedily from part `0` so
    /// multi-instrument scores (e.g. Voice + Piano, Two Pianos, or Violin + Cello) pair
    /// accurately without cross-instrument leakage.
    pub fn piano_grand_staff_partner(&self, part_idx: usize) -> Option<usize> {
        let mut p = 0usize;
        while p + 1 < self.parts.len() {
            let pa = &self.parts[p];
            let pb = &self.parts[p + 1];
            let prog_a = pa.effective_gm_program();
            let same_split_grand = pb.id == format!("{}-s2", pa.id);
            let clef_grand = pa.initial_clef == Clef::Treble && pb.initial_clef == Clef::Bass;
            if (clef_grand || same_split_grand)
                && prog_a <= 7
                && pb.effective_gm_program() == prog_a
            {
                if part_idx == p {
                    return Some(p + 1);
                }
                if part_idx == p + 1 {
                    return Some(p);
                }
                p += 2;
            } else {
                p += 1;
            }
        }
        None
    }

    /// Returns `true` when a `SpannerKind::Pedal` authored on `spanner_part_idx` should sustain
    /// notes on `target_part_idx` (same part or coupled keyboard Grand Staff partner).
    pub fn parts_share_piano_pedal(&self, spanner_part_idx: usize, target_part_idx: usize) -> bool {
        spanner_part_idx == target_part_idx
            || self.piano_grand_staff_partner(spanner_part_idx) == Some(target_part_idx)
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
            midi_channel: None,
            gm_program: None,
            transposition_semitones: 0,
            muted: false,
            solo: false,
            volume: 100,
            pan: 64,
            string_tuning: None,
            capo_fret: 0,
            show_chord_diagrams: false,
            staff_lines_override: None,
            measures: Vec::new(),
        });
        self.parts.len() - 1
    }

    /// Projects a score containing transposing instruments (`part.transposition_semitones != 0`)
    /// into a non-destructive **Concert Pitch** view where every staff displays sounding pitches
    /// and concert key signatures. Returns a direct clone when all parts are already in C.
    pub fn to_concert_pitch_view(&self) -> ScoreDocument {
        if self.parts.iter().all(|p| p.transposition_semitones == 0) {
            return self.clone();
        }
        let mut out = self.clone();
        for p_idx in 0..out.parts.len() {
            let semi = out.parts[p_idx].transposition_semitones;
            if semi == 0
                || out.parts[p_idx].initial_clef == Clef::Percussion
                || out.parts[p_idx].effective_midi_channel(p_idx) == 9
            {
                continue;
            }
            let m_count = out.parts[p_idx].measures.len();
            // Shift per-measure key signatures into concert pitch.
            for m_idx in 0..m_count {
                let written_key = self.effective_key(p_idx, m_idx);
                let concert_key = written_key.transpose_semitones(semi);
                let had_explicit_key = out.parts[p_idx].measures[m_idx]
                    .attributes_change
                    .and_then(|a| a.key)
                    .is_some();
                if m_idx == 0 || had_explicit_key {
                    let mut attrs = out.parts[p_idx].measures[m_idx]
                        .attributes_change
                        .unwrap_or_default();
                    attrs.key = Some(concert_key);
                    out.parts[p_idx].measures[m_idx].attributes_change = Some(attrs);
                }
                let prefer_flats = concert_key.fifths < 0;
                let ev_ids: Vec<EventId> = out.parts[p_idx].measures[m_idx]
                    .voices
                    .iter()
                    .flat_map(|v| v.events.iter().copied())
                    .collect();
                for ev_id in ev_ids {
                    if let Some(ev) = out.events.get_mut(ev_id) {
                        match &mut ev.kind {
                            EventKind::Rest => {}
                            EventKind::Note(n) => {
                                n.pitch = concert_key.spell_transposed_pitch(n.pitch, semi);
                                n.accidental_override = None;
                                n.sync_fret_after_pitch_change();
                            }
                            EventKind::Chord(notes) => {
                                for n in notes {
                                    n.pitch = concert_key.spell_transposed_pitch(n.pitch, semi);
                                    n.accidental_override = None;
                                    n.sync_fret_after_pitch_change();
                                }
                            }
                        }
                        for gr in &mut ev.grace_notes {
                            gr.pitch = concert_key.spell_transposed_pitch(gr.pitch, semi);
                        }
                    }
                }
                for ch in &mut out.parts[p_idx].measures[m_idx].chords {
                    ch.text = crate::theory::transpose_chord_symbol(&ch.text, semi, prefer_flats);
                }
            }
            out.parts[p_idx].transposition_semitones = 0;
        }
        if let Some(p0_k) = out
            .parts
            .first()
            .and_then(|p| p.measures.first())
            .and_then(|m| m.attributes_change)
            .and_then(|a| a.key)
        {
            out.meta.initial_key = p0_k;
        }
        out
    }

    /// Extracts a single instrumental part into a standalone `ScoreDocument` for part view or PDF export.
    /// Copies shared structural markers (tempo, meter, key, repeat, navigation, rehearsal, pickup)
    /// from Part 0 when absent on `part_idx`, and re-indexes targeted spanners to `part_idx = 0`.
    pub fn extract_part(&self, part_idx: usize) -> Option<ScoreDocument> {
        let src_part = self.parts.get(part_idx)?;
        let mut out = ScoreDocument::new(ScoreMetadata {
            title: if self.parts.len() > 1 {
                format!("{} — {}", self.meta.title, src_part.name)
            } else {
                self.meta.title.clone()
            },
            composer: self.meta.composer.clone(),
            initial_key: self.meta.initial_key,
            initial_time: self.meta.initial_time,
            initial_tempo_bpm: self.meta.initial_tempo_bpm,
        });
        let dst_p = out.add_part(
            src_part.id.clone(),
            src_part.name.clone(),
            src_part.initial_clef,
        );
        out.parts[dst_p].midi_channel = src_part.midi_channel;
        out.parts[dst_p].gm_program = src_part.gm_program;
        out.parts[dst_p].transposition_semitones = src_part.transposition_semitones;
        out.parts[dst_p].volume = src_part.volume;
        out.parts[dst_p].pan = src_part.pan;
        out.parts[dst_p].string_tuning = src_part.string_tuning.clone();
        out.parts[dst_p].capo_fret = src_part.capo_fret;
        out.parts[dst_p].show_chord_diagrams = src_part.show_chord_diagrams;
        out.parts[dst_p].staff_lines_override = src_part.staff_lines_override;

        let mut measure_map = std::collections::HashMap::new();
        for (m_idx, src_m) in src_part.measures.iter().enumerate() {
            let new_m_id = out.alloc_measure(dst_p);
            measure_map.insert(src_m.id, new_m_id);
            let p0_m = self.parts.first().and_then(|p| p.measures.get(m_idx));
            let dst_m = &mut out.parts[dst_p].measures[m_idx];
            dst_m.number = src_m.number;
            dst_m.is_pickup = src_m.is_pickup || p0_m.map(|m| m.is_pickup).unwrap_or(false);
            let mut attrs = src_m.attributes_change.unwrap_or_default();
            if let Some(p0a) = p0_m.and_then(|m| m.attributes_change) {
                if attrs.key.is_none() {
                    attrs.key = p0a.key;
                }
                if attrs.time.is_none() {
                    attrs.time = p0a.time;
                }
                if attrs.tempo_bpm.is_none() {
                    attrs.tempo_bpm = p0a.tempo_bpm;
                }
            }
            if attrs.clef.is_some()
                || attrs.key.is_some()
                || attrs.time.is_some()
                || attrs.tempo_bpm.is_some()
            {
                dst_m.attributes_change = Some(attrs);
            }
            dst_m.repeat = if src_m.repeat.is_empty() {
                p0_m.map(|m| m.repeat).unwrap_or_default()
            } else {
                src_m.repeat
            };
            dst_m.navigation = if src_m.navigation.is_empty() {
                p0_m.map(|m| m.navigation.clone()).unwrap_or_default()
            } else {
                src_m.navigation.clone()
            };
            dst_m.rehearsal_mark = src_m
                .rehearsal_mark
                .clone()
                .or_else(|| p0_m.and_then(|m| m.rehearsal_mark.clone()));
            dst_m.chords = src_m.chords.clone();
            dst_m.lyrics = src_m.lyrics.clone();

            for (v_idx, src_v) in src_m.voices.iter().enumerate() {
                for &ev_id in &src_v.events {
                    if let Some(ev) = self.events.get(ev_id) {
                        out.push_event(dst_p, m_idx, v_idx, ev.clone());
                    }
                }
            }
        }

        for sp in &self.spanners {
            if sp.part_idx != part_idx {
                continue;
            }
            if let (Some(&sm), Some(&em)) = (
                measure_map.get(&sp.start_measure),
                measure_map.get(&sp.end_measure),
            ) {
                out.add_spanner(
                    sp.kind,
                    0,
                    sm,
                    sp.start_beat,
                    em,
                    sp.end_beat,
                    sp.written_ottava,
                );
            }
        }
        out.renumber_measures();
        Some(out)
    }

    pub fn alloc_measure(&mut self, part_idx: usize) -> MeasureId {
        let id = self.measure_slots.insert(());
        let number = (self.parts[part_idx].measures.len() as u32) + 1;
        self.parts[part_idx].measures.push(Measure {
            id,
            number,
            is_pickup: false,
            attributes_change: None,
            repeat: MeasureRepeat::default(),
            navigation: Vec::new(),
            rehearsal_mark: None,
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

    /// Returns `true` when `(part_idx, measure_idx, voice_idx)` is an untouched placeholder
    /// full-measure rest with no measure-level annotations or event modifiers.
    pub fn is_untouched_placeholder_rest_measure(
        &self,
        part_idx: usize,
        measure_idx: usize,
        voice_idx: usize,
    ) -> bool {
        let Some(measure) = self
            .parts
            .get(part_idx)
            .and_then(|p| p.measures.get(measure_idx))
        else {
            return false;
        };
        if measure.is_pickup
            || !measure.chords.is_empty()
            || !measure.lyrics.is_empty()
            || !measure.navigation.is_empty()
            || measure.rehearsal_mark.is_some()
            || measure.attributes_change.is_some()
            || !measure.repeat.is_empty()
        {
            return false;
        }
        let Some(voice) = measure.voices.get(voice_idx) else {
            return false;
        };
        if voice.events.len() != 1 {
            return false;
        }
        let Some(ev) = self.events.get(voice.events[0]) else {
            return false;
        };
        matches!(ev.kind, EventKind::Rest)
            && ev.duration
                == self
                    .effective_time(part_idx, measure_idx)
                    .measure_duration()
            && !ev.tie_to_next
            && ev.slur == SlurRole::None
            && ev.articulations.is_empty()
            && ev.ornaments.is_empty()
            && ev.grace_notes.is_empty()
            && ev.dynamic.is_none()
    }

    /// Computes a deterministic, zero-allocation content fingerprint over all logical musical
    /// data in the score (excluding transient `SlotMap` generational keys).
    pub fn content_fingerprint(&self) -> u64 {
        let mut h = DefaultHasher::new();
        self.meta.title.hash(&mut h);
        self.meta.composer.hash(&mut h);
        self.meta.initial_key.fifths.hash(&mut h);
        self.meta.initial_time.num.hash(&mut h);
        self.meta.initial_time.den.hash(&mut h);
        self.meta.initial_tempo_bpm.hash(&mut h);

        self.parts.len().hash(&mut h);
        for part in &self.parts {
            part.id.hash(&mut h);
            part.name.hash(&mut h);
            part.initial_clef.hash(&mut h);
            part.midi_channel.hash(&mut h);
            part.gm_program.hash(&mut h);
            part.transposition_semitones.hash(&mut h);
            part.muted.hash(&mut h);
            part.solo.hash(&mut h);
            part.volume.hash(&mut h);
            part.pan.hash(&mut h);
            part.string_tuning.hash(&mut h);
            part.capo_fret.hash(&mut h);
            part.show_chord_diagrams.hash(&mut h);
            part.staff_lines_override.hash(&mut h);
            part.measures.len().hash(&mut h);
            for m in &part.measures {
                hash_measure_structure(m, &mut h);
                hash_measure_content(m, &self.events, &mut h);
            }
        }

        self.hash_spanners(&mut h);
        h.finish()
    }

    /// Computes a zero-allocation digest of layout-affecting structural score state
    /// (global key/time, part count/names/clefs, per-measure attributes/repeats/nav/rehearsal/pickup,
    /// and cross-measure spanners). Used by incremental engraving caches to detect global invalidation.
    pub fn structural_layout_digest(&self) -> u64 {
        let mut h = DefaultHasher::new();
        self.meta.initial_key.fifths.hash(&mut h);
        self.meta.initial_time.num.hash(&mut h);
        self.meta.initial_time.den.hash(&mut h);
        self.meta.initial_tempo_bpm.hash(&mut h);
        self.parts.len().hash(&mut h);
        for part in &self.parts {
            part.name.hash(&mut h);
            part.initial_clef.hash(&mut h);
            part.transposition_semitones.hash(&mut h);
            part.string_tuning.hash(&mut h);
            part.capo_fret.hash(&mut h);
            part.show_chord_diagrams.hash(&mut h);
            part.staff_lines_override.hash(&mut h);
            part.measures.len().hash(&mut h);
            for m in &part.measures {
                hash_measure_structure(m, &mut h);
            }
        }
        self.hash_spanners(&mut h);
        h.finish()
    }

    /// Computes a zero-allocation digest of the musical contents (notes, chords, lyrics) at
    /// column `m_idx` across all parts. Used by incremental engraving caches to detect dirty bars.
    pub fn measure_content_digest(&self, m_idx: usize) -> u64 {
        let mut h = DefaultHasher::new();
        for part in &self.parts {
            if let Some(m) = part.measures.get(m_idx) {
                true.hash(&mut h);
                hash_measure_content(m, &self.events, &mut h);
            } else {
                false.hash(&mut h);
            }
        }
        h.finish()
    }

    fn hash_spanners(&self, h: &mut impl Hasher) {
        self.spanners.len().hash(h);
        for sp in &self.spanners {
            sp.kind.hash(h);
            sp.part_idx.hash(h);
            self.locate_measure(sp.start_measure)
                .map(|(_, i)| i)
                .hash(h);
            sp.start_beat.numer().hash(h);
            sp.start_beat.denom().hash(h);
            self.locate_measure(sp.end_measure).map(|(_, i)| i).hash(h);
            sp.end_beat.numer().hash(h);
            sp.end_beat.denom().hash(h);
            sp.written_ottava.hash(h);
        }
    }
}

fn hash_measure_structure(m: &Measure, h: &mut impl Hasher) {
    m.number.hash(h);
    m.is_pickup.hash(h);
    if let Some(attrs) = m.attributes_change {
        true.hash(h);
        attrs.clef.hash(h);
        attrs.key.map(|k| k.fifths).hash(h);
        attrs.time.map(|t| (t.num, t.den)).hash(h);
        attrs.tempo_bpm.hash(h);
    } else {
        false.hash(h);
    }
    m.repeat.start.hash(h);
    m.repeat.end.hash(h);
    m.repeat.volta.hash(h);
    m.navigation.hash(h);
    m.rehearsal_mark.hash(h);
}

fn hash_measure_content(m: &Measure, events: &SlotMap<EventId, TimedEvent>, h: &mut impl Hasher) {
    m.chords.len().hash(h);
    for ch in &m.chords {
        ch.beat_offset.numer().hash(h);
        ch.beat_offset.denom().hash(h);
        ch.text.hash(h);
        ch.fretboard.hash(h);
    }
    m.lyrics.len().hash(h);
    for lyr in &m.lyrics {
        lyr.event_index.hash(h);
        lyr.text.hash(h);
        lyr.hyphenated.hash(h);
        lyr.verse.hash(h);
    }
    m.voices.len().hash(h);
    for voice in &m.voices {
        voice.events.len().hash(h);
        for &eid in &voice.events {
            if let Some(ev) = events.get(eid) {
                true.hash(h);
                ev.duration.numer().hash(h);
                ev.duration.denom().hash(h);
                ev.dots.hash(h);
                match &ev.kind {
                    EventKind::Rest => 0u8.hash(h),
                    EventKind::Note(n) => {
                        1u8.hash(h);
                        n.hash(h);
                    }
                    EventKind::Chord(notes) => {
                        2u8.hash(h);
                        notes.hash(h);
                    }
                }
                ev.articulations.bits().hash(h);
                ev.ornaments.bits().hash(h);
                ev.grace_notes.hash(h);
                ev.dynamic.hash(h);
                ev.tie_to_next.hash(h);
                ev.slur.hash(h);
            } else {
                false.hash(h);
            }
        }
    }
}
