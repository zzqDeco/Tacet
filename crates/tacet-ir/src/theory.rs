use num_rational::Ratio;
use serde::{Deserialize, Serialize};

use crate::duration::MusicalDuration;
use crate::pitch::{DiatonicStep, IrError, Pitch};

/// Supported staff clefs.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub enum Clef {
    Treble,
    Bass,
    Alto,
}

impl Clef {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Treble => "treble",
            Self::Bass => "bass",
            Self::Alto => "alto",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "treble" | "g" | "violin" => Some(Self::Treble),
            "bass" | "f" => Some(Self::Bass),
            "alto" | "c" | "viola" => Some(Self::Alto),
            _ => None,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Treble => Self::Bass,
            Self::Bass => Self::Alto,
            Self::Alto => Self::Treble,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Treble => Self::Alto,
            Self::Bass => Self::Treble,
            Self::Alto => Self::Bass,
        }
    }
}

/// Circle-of-fifths key signature (`-7` = Cb major .. `0` = C major .. `+7` = C# major).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Default, Serialize, Deserialize)]
pub struct KeySignature {
    pub fifths: i8,
}

impl KeySignature {
    pub const SHARP_ORDER: [DiatonicStep; 7] = [
        DiatonicStep::F,
        DiatonicStep::C,
        DiatonicStep::G,
        DiatonicStep::D,
        DiatonicStep::A,
        DiatonicStep::E,
        DiatonicStep::B,
    ];

    pub const FLAT_ORDER: [DiatonicStep; 7] = [
        DiatonicStep::B,
        DiatonicStep::E,
        DiatonicStep::A,
        DiatonicStep::D,
        DiatonicStep::G,
        DiatonicStep::C,
        DiatonicStep::F,
    ];

    pub fn new(fifths: i8) -> Self {
        Self {
            fifths: fifths.clamp(-7, 7),
        }
    }

    /// Default alteration (`-1`, `0`, `+1`) for a diatonic letter under this key signature.
    pub fn default_alter_for_step(self, step: DiatonicStep) -> i8 {
        if self.fifths > 0 {
            let count = self.fifths as usize;
            if Self::SHARP_ORDER[..count].contains(&step) {
                return 1;
            }
        } else if self.fifths < 0 {
            let count = (-self.fifths) as usize;
            if Self::FLAT_ORDER[..count].contains(&step) {
                return -1;
            }
        }
        0
    }

    /// Major tonic pitch class `(step, alter)` for movable-do scale degree mapping.
    pub fn major_tonic(self) -> (DiatonicStep, i8) {
        match self.fifths {
            -7 => (DiatonicStep::C, -1),
            -6 => (DiatonicStep::G, -1),
            -5 => (DiatonicStep::D, -1),
            -4 => (DiatonicStep::A, -1),
            -3 => (DiatonicStep::E, -1),
            -2 => (DiatonicStep::B, -1),
            -1 => (DiatonicStep::F, 0),
            0 => (DiatonicStep::C, 0),
            1 => (DiatonicStep::G, 0),
            2 => (DiatonicStep::D, 0),
            3 => (DiatonicStep::A, 0),
            4 => (DiatonicStep::E, 0),
            5 => (DiatonicStep::B, 0),
            6 => (DiatonicStep::F, 1),
            7 => (DiatonicStep::C, 1),
            _ => (DiatonicStep::C, 0),
        }
    }

    /// Reference octave for movable-do degree `1` so common melodies sit comfortably in Treble range.
    pub fn base_tonic_octave(self) -> i8 {
        let (step, _) = self.major_tonic();
        match step {
            DiatonicStep::A | DiatonicStep::B => 3,
            _ => 4,
        }
    }

    /// Converts movable-do scale degree (`1..=7`), octave offset (`0` = base tonic octave),
    /// and chromatic alteration (`-1`/`0`/`+1`) into a spelled `Pitch`.
    pub fn pitch_from_movable_do(
        self,
        degree_1_to_7: u8,
        octave_offset: i8,
        chromatic_alter: i8,
    ) -> Pitch {
        let (tonic_step, _) = self.major_tonic();
        let base_idx = 7 * (self.base_tonic_octave() as i32)
            + (tonic_step as i32)
            + (degree_1_to_7.clamp(1, 7) as i32 - 1)
            + 7 * (octave_offset as i32);
        let step = DiatonicStep::from_euclid(base_idx);
        let octave = base_idx.div_euclid(7).clamp(0, 8) as i8;
        let diatonic_alter = self.default_alter_for_step(step);
        let alter = (diatonic_alter + chromatic_alter).clamp(-2, 2);
        Pitch::new(step, alter, octave)
    }

    /// Projects a spelled `Pitch` back into `(degree 1..=7, octave_offset, chromatic_alter)` in this key.
    pub fn movable_do_from_pitch(self, pitch: Pitch) -> (u8, i8, i8) {
        let (tonic_step, _) = self.major_tonic();
        let tonic_base = 7 * (self.base_tonic_octave() as i32) + (tonic_step as i32);
        let diff = pitch.diatonic_index() - tonic_base;
        let octave_offset = diff.div_euclid(7) as i8;
        let degree = (diff.rem_euclid(7) as u8) + 1;
        let diatonic_alter = self.default_alter_for_step(pitch.step);
        let chromatic_alter = (pitch.alter - diatonic_alter).clamp(-2, 2);
        (degree, octave_offset, chromatic_alter)
    }

    pub fn display_name(self) -> &'static str {
        match self.fifths {
            -7 => "Cb",
            -6 => "Gb",
            -5 => "Db",
            -4 => "Ab",
            -3 => "Eb",
            -2 => "Bb",
            -1 => "F",
            0 => "C",
            1 => "G",
            2 => "D",
            3 => "A",
            4 => "E",
            5 => "B",
            6 => "F#",
            7 => "C#",
            _ => "C",
        }
    }

    pub fn from_name(s: &str) -> Result<Self, IrError> {
        let trimmed = s.trim();
        if trimmed.is_empty() || trimmed.eq_ignore_ascii_case("none") {
            return Ok(Self { fifths: 0 });
        }
        if trimmed.eq_ignore_ascii_case("hp") {
            return Ok(Self { fifths: 2 });
        }
        let mut chars = trimmed.chars().peekable();
        let root_ch = chars
            .next()
            .ok_or_else(|| IrError::InvalidKeySignature(trimmed.to_owned()))?;
        let base_major_fifths: i8 = match root_ch.to_ascii_uppercase() {
            'C' => 0,
            'G' => 1,
            'D' => 2,
            'A' => 3,
            'E' => 4,
            'B' => 5,
            'F' => -1,
            _ => return Err(IrError::InvalidKeySignature(trimmed.to_owned())),
        };
        let mut acc_shift: i8 = 0;
        if let Some(&c) = chars.peek() {
            match c {
                '#' | '♯' => {
                    acc_shift = 7;
                    chars.next();
                }
                'b' | '♭' => {
                    acc_shift = -7;
                    chars.next();
                }
                _ => {}
            }
        }
        let mode_raw: String = chars.collect();
        let mode_lo = mode_raw.trim().to_ascii_lowercase();
        let mode_token = mode_lo.split_whitespace().next().unwrap_or("");
        let mode_shift: i8 = match mode_token {
            "" | "maj" | "major" | "ion" | "ionian" => 0,
            "m" | "min" | "minor" | "aeo" | "aeolian" => -3,
            "dor" | "dorian" => -2,
            "phr" | "phrygian" => -4,
            "lyd" | "lydian" => 1,
            "mix" | "mixolydian" => -1,
            "loc" | "locrian" => -5,
            _ => return Err(IrError::InvalidKeySignature(trimmed.to_owned())),
        };
        let fifths = base_major_fifths + acc_shift + mode_shift;
        if !(-7..=7).contains(&fifths) {
            return Err(IrError::InvalidKeySignature(trimmed.to_owned()));
        }
        Ok(Self { fifths })
    }

    /// Transposes this key signature by `semitones` around the circle of fifths,
    /// keeping the result cleanly in `-6..=6` (or `-7..=7`) preferring minimal accidentals.
    pub fn transpose_semitones(self, semitones: i8) -> Self {
        // Circle-of-fifths step: +1 semitone == +7 fifths mod 12 == -5 fifths mod 12.
        let delta_fifths = (semitones as i32 * 7).rem_euclid(12);
        let raw = (self.fifths as i32 + delta_fifths).rem_euclid(12);
        let signed = if raw > 6 { raw - 12 } else { raw };
        Self::new(signed as i8)
    }

    /// Transposes a spelled `Pitch` cleanly by `semitones` into `target_key`,
    /// preserving diatonic spelling when possible.
    pub fn spell_transposed_pitch(self, pitch: Pitch, semitones: i8) -> Pitch {
        let target_midi = (pitch.to_midi() as i32 + semitones as i32).clamp(0, 127) as u8;
        Pitch::from_midi_with_key(target_midi, self)
    }
}

/// Transposes a chord symbol string (including slash bass chords like `Cmaj7/G` -> `Bbmaj7/F`).
pub fn transpose_chord_symbol(text: &str, semitones: i8, prefer_flats: bool) -> String {
    let shift = semitones.rem_euclid(12);
    if shift == 0 || text.trim().is_empty() {
        return text.to_owned();
    }
    if let Some((main, bass)) = text.split_once('/') {
        let new_main = transpose_chord_root_prefix(main, semitones, prefer_flats);
        let new_bass = transpose_chord_root_prefix(bass, semitones, prefer_flats);
        format!("{new_main}/{new_bass}")
    } else {
        transpose_chord_root_prefix(text, semitones, prefer_flats)
    }
}

fn transpose_chord_root_prefix(s: &str, semitones: i8, prefer_flats: bool) -> String {
    let mut chars = s.chars();
    let Some(first) = chars.next() else {
        return String::new();
    };
    let Some(step) = DiatonicStep::from_char(first) else {
        return s.to_owned();
    };
    let mut rest = chars.as_str();
    let mut alter: i8 = 0;
    if let Some(r) = rest.strip_prefix('#').or_else(|| rest.strip_prefix('♯')) {
        alter = 1;
        rest = r;
    } else if let Some(r) = rest.strip_prefix('b').or_else(|| rest.strip_prefix('♭')) {
        alter = -1;
        rest = r;
    }
    let pc = (step.semitone_offset() as i32 + alter as i32 + semitones as i32).rem_euclid(12);
    const SHARP_NAMES: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    const FLAT_NAMES: [&str; 12] = [
        "C", "Db", "D", "Eb", "E", "F", "Gb", "G", "Ab", "A", "Bb", "B",
    ];
    let name = if prefer_flats {
        FLAT_NAMES[pc as usize]
    } else {
        SHARP_NAMES[pc as usize]
    };
    format!("{name}{rest}")
}

/// Meter signature (`num / den`, e.g., `4/4`, `3/4`, `6/8`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct TimeSignature {
    pub num: u8,
    pub den: u8,
}

impl Default for TimeSignature {
    fn default() -> Self {
        Self { num: 4, den: 4 }
    }
}

impl TimeSignature {
    pub const fn new(num: u8, den: u8) -> Self {
        Self { num, den }
    }

    pub fn measure_duration(self) -> MusicalDuration {
        Ratio::new(self.num.max(1) as u32, self.den.max(1) as u32)
    }

    pub fn beats_per_measure_f64(self) -> f64 {
        self.num as f64
    }

    pub fn beat_unit(self) -> MusicalDuration {
        Ratio::new(1, self.den.max(1) as u32)
    }

    pub fn from_str_meter(s: &str) -> Result<Self, IrError> {
        let s = s.trim();
        if s == "C" || s.eq_ignore_ascii_case("none") {
            return Ok(Self::new(4, 4));
        }
        if s == "C|" {
            return Ok(Self::new(2, 2));
        }
        let (n_s, d_s) = s
            .split_once('/')
            .ok_or_else(|| IrError::InvalidTimeSignature(s.to_owned()))?;
        let num: u8 = n_s
            .trim()
            .parse()
            .map_err(|_| IrError::InvalidTimeSignature(s.to_owned()))?;
        let den: u8 = d_s
            .trim()
            .parse()
            .map_err(|_| IrError::InvalidTimeSignature(s.to_owned()))?;
        if num == 0 || !matches!(den, 1 | 2 | 4 | 8 | 16 | 32 | 64) {
            return Err(IrError::InvalidTimeSignature(s.to_owned()));
        }
        Ok(Self { num, den })
    }
}

impl std::fmt::Display for TimeSignature {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        write!(f, "{}/{}", self.num, self.den)
    }
}
