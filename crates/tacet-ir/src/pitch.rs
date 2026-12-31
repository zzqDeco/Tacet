use serde::{Deserialize, Serialize};
use thiserror::Error;

use crate::theory::{Clef, KeySignature};

/// Error returned when parsing or manipulating canonical pitch representations.
#[derive(Debug, Error, Clone, PartialEq, Eq)]
pub enum IrError {
    #[error("invalid pitch string: {0}")]
    InvalidPitch(String),
    #[error("invalid key signature: {0}")]
    InvalidKeySignature(String),
    #[error("invalid time signature: {0}")]
    InvalidTimeSignature(String),
    #[error("measure not found")]
    MeasureNotFound,
    #[error("event not found")]
    EventNotFound,
    #[error("voice index {0} out of bounds")]
    VoiceOutOfBounds(usize),
    #[error("part index {0} out of bounds")]
    PartOutOfBounds(usize),
}

/// Seven diatonic pitch letters (`C = 0` .. `B = 6`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[repr(u8)]
pub enum DiatonicStep {
    C = 0,
    D = 1,
    E = 2,
    F = 3,
    G = 4,
    A = 5,
    B = 6,
}

impl DiatonicStep {
    pub const ALL: [DiatonicStep; 7] = [
        Self::C,
        Self::D,
        Self::E,
        Self::F,
        Self::G,
        Self::A,
        Self::B,
    ];

    /// Converts a signed diatonic index modulo 7 into a `DiatonicStep`.
    pub fn from_euclid(index: i32) -> Self {
        match index.rem_euclid(7) {
            0 => Self::C,
            1 => Self::D,
            2 => Self::E,
            3 => Self::F,
            4 => Self::G,
            5 => Self::A,
            _ => Self::B,
        }
    }

    /// Parses an ASCII pitch letter (`a`..`g` / `A`..`G`).
    pub fn from_char(c: char) -> Option<Self> {
        match c.to_ascii_lowercase() {
            'c' => Some(Self::C),
            'd' => Some(Self::D),
            'e' => Some(Self::E),
            'f' => Some(Self::F),
            'g' => Some(Self::G),
            'a' => Some(Self::A),
            'b' => Some(Self::B),
            _ => None,
        }
    }

    pub fn as_lower_char(self) -> char {
        match self {
            Self::C => 'c',
            Self::D => 'd',
            Self::E => 'e',
            Self::F => 'f',
            Self::G => 'g',
            Self::A => 'a',
            Self::B => 'b',
        }
    }

    pub fn as_upper_char(self) -> char {
        self.as_lower_char().to_ascii_uppercase()
    }

    /// Semitone offset above C within an octave (`0, 2, 4, 5, 7, 9, 11`).
    pub fn semitone_offset(self) -> i8 {
        match self {
            Self::C => 0,
            Self::D => 2,
            Self::E => 4,
            Self::F => 5,
            Self::G => 7,
            Self::A => 9,
            Self::B => 11,
        }
    }
}

/// Spelled musical pitch distinguishing enharmonic equivalents (e.g., `C#4` vs `Db4`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct Pitch {
    pub step: DiatonicStep,
    /// Chromatic alteration in semitones: `-2` (double-flat) .. `+2` (double-sharp).
    pub alter: i8,
    /// Scientific pitch octave where middle C is `C4`.
    pub octave: i8,
}

impl Pitch {
    pub const fn new(step: DiatonicStep, alter: i8, octave: i8) -> Self {
        Self {
            step,
            alter,
            octave,
        }
    }

    /// Absolute diatonic step number (`7 * octave + step`), independent of accidentals.
    pub fn diatonic_index(self) -> i32 {
        7 * (self.octave as i32) + (self.step as i32)
    }

    /// Resolves a bare letter `step` to the nearest-fourth pitch (`delta in [-3, +3]`)
    /// relative to `prev`, plus optional explicit octave shift `octave_shift`.
    pub fn resolve_relative(prev: Pitch, step: DiatonicStep, alter: i8, octave_shift: i8) -> Pitch {
        let prev_idx = prev.diatonic_index();
        let target_mod = step as i32;
        let prev_mod = prev_idx.rem_euclid(7);
        let mut diff = target_mod - prev_mod;
        if diff > 3 {
            diff -= 7;
        } else if diff < -3 {
            diff += 7;
        }
        let resolved_idx = prev_idx + diff + 7 * (octave_shift as i32);
        let octave = resolved_idx.div_euclid(7).clamp(-1, 9) as i8;
        Pitch {
            step,
            alter: alter.clamp(-2, 2),
            octave,
        }
    }

    /// Converts spelled pitch to MIDI note number (`C4 = 60`), clamped to `0..=127`.
    pub fn to_midi(self) -> u8 {
        let midi = (self.octave as i32 + 1) * 12
            + (self.step.semitone_offset() as i32)
            + (self.alter as i32);
        midi.clamp(0, 127) as u8
    }

    /// Spells a MIDI note number musically according to the active `KeySignature`.
    pub fn from_midi_with_key(midi: u8, key: KeySignature) -> Self {
        let octave = (midi as i32 / 12) - 1;
        let pc = (midi % 12) as i8;

        // First check if a diatonic pitch of the active key matches exactly.
        for step in DiatonicStep::ALL {
            let alter = key.default_alter_for_step(step);
            let step_pc = (step.semitone_offset() + alter).rem_euclid(12);
            if step_pc == pc {
                let adjusted_oct = if step == DiatonicStep::C && alter == -1 {
                    octave + 1
                } else if step == DiatonicStep::B && alter == 1 {
                    octave - 1
                } else {
                    octave
                };
                return Pitch::new(step, alter, adjusted_oct as i8);
            }
        }

        // Chromatic pitch: prefer flats in flat keys, sharps otherwise.
        let use_flats = key.fifths < 0;
        let (step, alter) = match pc {
            0 => (DiatonicStep::C, 0),
            1 => {
                if use_flats {
                    (DiatonicStep::D, -1)
                } else {
                    (DiatonicStep::C, 1)
                }
            }
            2 => (DiatonicStep::D, 0),
            3 => {
                if use_flats {
                    (DiatonicStep::E, -1)
                } else {
                    (DiatonicStep::D, 1)
                }
            }
            4 => (DiatonicStep::E, 0),
            5 => (DiatonicStep::F, 0),
            6 => {
                if use_flats {
                    (DiatonicStep::G, -1)
                } else {
                    (DiatonicStep::F, 1)
                }
            }
            7 => (DiatonicStep::G, 0),
            8 => {
                if use_flats {
                    (DiatonicStep::A, -1)
                } else {
                    (DiatonicStep::G, 1)
                }
            }
            9 => (DiatonicStep::A, 0),
            10 => {
                if use_flats {
                    (DiatonicStep::B, -1)
                } else {
                    (DiatonicStep::A, 1)
                }
            }
            _ => (DiatonicStep::B, 0),
        };
        Pitch::new(step, alter, octave as i8)
    }

    /// Transposes diatonically by `steps` scale degrees, snapping alteration to `key`.
    pub fn transpose_diatonic(self, steps: i32, key: KeySignature) -> Self {
        let idx = (self.diatonic_index() + steps).clamp(0, 7 * 9 + 6);
        let step = DiatonicStep::from_euclid(idx);
        let octave = idx.div_euclid(7) as i8;
        let alter = key.default_alter_for_step(step);
        Pitch::new(step, alter, octave)
    }

    /// Transposes chromatically by `semitones`, spelling diatonic tones in `key` first and
    /// choosing sharps ascending / flats descending in neutral (`C` major) keys while honoring
    /// the sharp/flat preference of non-neutral keys.
    pub fn transpose_chromatic(self, semitones: i32, key: KeySignature) -> Self {
        if semitones == 0 {
            return self;
        }
        let target_midi = (self.to_midi() as i32 + semitones).clamp(12, 115) as u8;
        let octave = (target_midi as i32 / 12) - 1;
        let pc = (target_midi % 12) as i8;

        for step in DiatonicStep::ALL {
            let alter = key.default_alter_for_step(step);
            let step_pc = (step.semitone_offset() + alter).rem_euclid(12);
            if step_pc == pc {
                let adjusted_oct = if step == DiatonicStep::C && alter == -1 {
                    octave + 1
                } else if step == DiatonicStep::B && alter == 1 {
                    octave - 1
                } else {
                    octave
                };
                return Pitch::new(step, alter, adjusted_oct as i8);
            }
        }

        let use_flats = if key.fifths != 0 {
            key.fifths < 0
        } else {
            semitones < 0
        };
        let (step, alter) = match pc {
            0 => (DiatonicStep::C, 0),
            1 => {
                if use_flats {
                    (DiatonicStep::D, -1)
                } else {
                    (DiatonicStep::C, 1)
                }
            }
            2 => (DiatonicStep::D, 0),
            3 => {
                if use_flats {
                    (DiatonicStep::E, -1)
                } else {
                    (DiatonicStep::D, 1)
                }
            }
            4 => (DiatonicStep::E, 0),
            5 => (DiatonicStep::F, 0),
            6 => {
                if use_flats {
                    (DiatonicStep::G, -1)
                } else {
                    (DiatonicStep::F, 1)
                }
            }
            7 => (DiatonicStep::G, 0),
            8 => {
                if use_flats {
                    (DiatonicStep::A, -1)
                } else {
                    (DiatonicStep::G, 1)
                }
            }
            9 => (DiatonicStep::A, 0),
            10 => {
                if use_flats {
                    (DiatonicStep::B, -1)
                } else {
                    (DiatonicStep::A, 1)
                }
            }
            _ => (DiatonicStep::B, 0),
        };
        Pitch::new(step, alter, octave as i8)
    }

    /// Transposes by `delta` octaves while preserving letter and alteration.
    pub fn transpose_octaves(self, delta: i8) -> Self {
        let octave = (self.octave as i32 + delta as i32).clamp(0, 8) as i8;
        Pitch::new(self.step, self.alter, octave)
    }

    /// Half-space position relative to the bottom staff line (`0` = bottom line, `4` = middle line, `8` = top line).
    pub fn staff_position(self, clef: Clef) -> i32 {
        if clef == Clef::Percussion {
            return crate::theory::drum_notation_spec(self.to_midi()).staff_pos;
        }
        let bottom_line_diatonic = match clef {
            Clef::Treble => 7 * 4 + DiatonicStep::E as i32, // E4 = 30
            Clef::Bass => 7 * 2 + DiatonicStep::G as i32,   // G2 = 18
            Clef::Alto => 7 * 3 + DiatonicStep::F as i32,   // F3 = 24 (middle line = C4)
            Clef::Tab => 7 * 3 + DiatonicStep::E as i32, // E3 = 23 (guitar 8vb sounding reference)
            Clef::Percussion => unreachable!(),
        };
        self.diatonic_index() - bottom_line_diatonic
    }

    /// Inverse of `staff_position`: resolves a half-space staff position on `clef` into a spelled
    /// `Pitch` obeying the active `KeySignature`'s default accidentals.
    pub fn from_staff_position(staff_pos: i32, clef: Clef, key: KeySignature) -> Self {
        if clef == Clef::Percussion {
            return crate::theory::drum_pitch_for_staff_position(staff_pos);
        }
        let bottom_line_diatonic = match clef {
            Clef::Treble => 7 * 4 + DiatonicStep::E as i32,
            Clef::Bass => 7 * 2 + DiatonicStep::G as i32,
            Clef::Alto => 7 * 3 + DiatonicStep::F as i32,
            Clef::Tab => 7 * 3 + DiatonicStep::E as i32,
            Clef::Percussion => unreachable!(),
        };
        let idx = (bottom_line_diatonic + staff_pos).clamp(0, 7 * 8 + 6);
        let step = DiatonicStep::from_euclid(idx);
        let octave = idx.div_euclid(7) as i8;
        let alter = key.default_alter_for_step(step);
        Pitch::new(step, alter, octave)
    }

    /// Formats canonical explicit pitch such as `c4`, `f#4`, `bb3`.
    pub fn to_canonical_string(self) -> String {
        let acc = match self.alter {
            -2 => "bb",
            -1 => "b",
            0 => "",
            1 => "#",
            2 => "##",
            _ => "",
        };
        format!("{}{}{}", self.step.as_lower_char(), acc, self.octave)
    }

    /// Parses canonical explicit pitch string (`c4`, `f#4`, `bb3`, `C#5`, `eb4`).
    pub fn from_canonical_str(s: &str) -> Result<Self, IrError> {
        let s = s.trim();
        let mut chars = s.chars().peekable();
        let first = chars
            .next()
            .ok_or_else(|| IrError::InvalidPitch(s.to_owned()))?;
        let step =
            DiatonicStep::from_char(first).ok_or_else(|| IrError::InvalidPitch(s.to_owned()))?;

        let mut alter: i8 = 0;
        while let Some(&c) = chars.peek() {
            match c {
                '#' => {
                    alter += 1;
                    chars.next();
                }
                'b' => {
                    alter -= 1;
                    chars.next();
                }
                _ => break,
            }
        }
        if !(-2..=2).contains(&alter) {
            return Err(IrError::InvalidPitch(s.to_owned()));
        }
        let oct_str: String = chars.collect();
        let octave: i8 = oct_str
            .parse()
            .map_err(|_| IrError::InvalidPitch(s.to_owned()))?;
        if !(-1..=9).contains(&octave) {
            return Err(IrError::InvalidPitch(s.to_owned()));
        }
        Ok(Pitch::new(step, alter, octave))
    }
}

impl std::fmt::Display for Pitch {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.to_canonical_string())
    }
}
