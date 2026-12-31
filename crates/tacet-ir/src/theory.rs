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
    Percussion,
    Tab,
}

impl Clef {
    pub fn as_str(self) -> &'static str {
        match self {
            Self::Treble => "treble",
            Self::Bass => "bass",
            Self::Alto => "alto",
            Self::Percussion => "percussion",
            Self::Tab => "tab",
        }
    }

    pub fn from_name(s: &str) -> Option<Self> {
        match s.trim().to_ascii_lowercase().as_str() {
            "treble" | "g" | "violin" => Some(Self::Treble),
            "bass" | "f" => Some(Self::Bass),
            "alto" | "c" | "viola" => Some(Self::Alto),
            "percussion" | "perc" | "drums" | "drum" | "neutral" => Some(Self::Percussion),
            "tab" | "tablature" | "guitar-tab" => Some(Self::Tab),
            _ => None,
        }
    }

    pub fn next(self) -> Self {
        match self {
            Self::Treble => Self::Bass,
            Self::Bass => Self::Alto,
            Self::Alto => Self::Percussion,
            Self::Percussion => Self::Tab,
            Self::Tab => Self::Treble,
        }
    }

    pub fn prev(self) -> Self {
        match self {
            Self::Treble => Self::Tab,
            Self::Bass => Self::Treble,
            Self::Alto => Self::Bass,
            Self::Percussion => Self::Alto,
            Self::Tab => Self::Percussion,
        }
    }

    pub const fn is_percussion(self) -> bool {
        matches!(self, Self::Percussion)
    }

    pub const fn is_tab(self) -> bool {
        matches!(self, Self::Tab)
    }

    pub const fn suppresses_key_and_accidentals(self) -> bool {
        matches!(self, Self::Percussion | Self::Tab)
    }

    pub const fn staff_line_count(self) -> usize {
        if self.is_tab() {
            6
        } else {
            5
        }
    }
}

/// Standard 6-string guitar open-string MIDI pitches (`String 1 = e4 (64)` .. `String 6 = E2 (40)`).
pub const STANDARD_GUITAR_TUNING_MIDI: [u8; 6] = [64, 59, 55, 50, 45, 40];
/// Drop-D 6-string guitar tuning (`e4 B3 G3 D3 A2 D2`).
pub const DROP_D_GUITAR_TUNING_MIDI: [u8; 6] = [64, 59, 55, 50, 45, 38];
/// DADGAD 6-string guitar tuning (`d4 A3 G3 D3 A2 D2`).
pub const DADGAD_GUITAR_TUNING_MIDI: [u8; 6] = [62, 57, 55, 50, 45, 38];
/// Half-step-down Eb Standard 6-string guitar tuning (`eb4 Bb3 Gb3 Db3 Ab2 Eb2`).
pub const EB_STANDARD_GUITAR_TUNING_MIDI: [u8; 6] = [63, 58, 54, 49, 44, 39];
/// Open-G 6-string guitar tuning (`d4 B3 G3 D3 G2 D2`).
pub const OPEN_G_GUITAR_TUNING_MIDI: [u8; 6] = [62, 59, 55, 50, 43, 38];
/// Standard 7-string guitar tuning (`e4 B3 G3 D3 A2 E2 B1`).
pub const SEVEN_STRING_GUITAR_TUNING_MIDI: [u8; 7] = [64, 59, 55, 50, 45, 40, 35];
/// Standard 4-string electric bass tuning (`G2 D2 A1 E1`).
pub const BASS_4_STRING_TUNING_MIDI: [u8; 4] = [43, 38, 33, 28];
/// Standard 5-string electric bass tuning (`G2 D2 A1 E1 B0`).
pub const BASS_5_STRING_TUNING_MIDI: [u8; 5] = [43, 38, 33, 28, 23];
/// Standard 4-string soprano/concert ukulele tuning (`A4 E4 C4 G4`).
pub const UKULELE_4_STRING_TUNING_MIDI: [u8; 4] = [69, 64, 60, 67];

/// Explicit guitar / fretted-instrument string (`1..=8`, 1 = highest string) and fret (`0..=29`).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
pub struct FretPosition {
    pub string: u8,
    pub fret: u8,
}

impl FretPosition {
    pub const fn new(string: u8, fret: u8) -> Self {
        let s = if string < 1 {
            1
        } else if string > 8 {
            8
        } else {
            string
        };
        let f = if fret > 29 { 29 } else { fret };
        Self { string: s, fret: f }
    }

    pub fn to_midi_standard(self) -> u8 {
        self.midi_pitch_with_tuning(&STANDARD_GUITAR_TUNING_MIDI, 0)
    }

    pub fn midi_pitch_with_tuning(self, open_tuning: &[u8], capo_fret: u8) -> u8 {
        let tuning = if open_tuning.is_empty() {
            &STANDARD_GUITAR_TUNING_MIDI[..]
        } else {
            open_tuning
        };
        let idx = (self.string.saturating_sub(1) as usize).min(tuning.len() - 1);
        tuning[idx]
            .saturating_add(capo_fret)
            .saturating_add(self.fret)
            .min(127)
    }

    pub fn pitch_in_key(self, key: KeySignature) -> Pitch {
        Pitch::from_midi_with_key(self.to_midi_standard(), key)
    }

    pub fn pitch_in_key_with_tuning(
        self,
        key: KeySignature,
        open_tuning: &[u8],
        capo_fret: u8,
    ) -> Pitch {
        Pitch::from_midi_with_key(self.midi_pitch_with_tuning(open_tuning, capo_fret), key)
    }
}

/// Chord-aware EADGBE string/fret solver guaranteeing distinct physical strings across simultaneous
/// notes while respecting explicit `NoteData::fretted` annotations whenever valid and non-colliding.
pub fn resolve_guitar_tab_frets(notes: &[crate::model::NoteData]) -> Vec<FretPosition> {
    resolve_guitar_tab_frets_for_tuning(notes, &STANDARD_GUITAR_TUNING_MIDI, 0)
}

/// Generalized `N`-string (`1..=8`) chord-aware string/fret solver supporting alternate tunings
/// and capos. Explicit `NoteData::fretted` annotations are preserved whenever their string index
/// is in bounds and non-colliding (or matches the sounding MIDI pitch under `open_tuning + capo`).
pub fn resolve_guitar_tab_frets_for_tuning(
    notes: &[crate::model::NoteData],
    open_tuning: &[u8],
    capo_fret: u8,
) -> Vec<FretPosition> {
    let tuning: &[u8] = if open_tuning.is_empty() {
        &STANDARD_GUITAR_TUNING_MIDI
    } else {
        &open_tuning[..open_tuning.len().min(8)]
    };
    let n_strings = tuning.len();
    let mut resolved: Vec<Option<FretPosition>> = vec![None; notes.len()];
    let mut used_strings = vec![false; n_strings];

    // Pass 1: Lock in valid, non-colliding explicit `(string, fret)` annotations.
    for (idx, note) in notes.iter().enumerate() {
        if let Some(fp) = note.fretted {
            if fp.string >= 1 && (fp.string as usize) <= n_strings {
                let s_idx = (fp.string - 1) as usize;
                let expected_midi = fp.midi_pitch_with_tuning(tuning, capo_fret);
                if !used_strings[s_idx]
                    && (expected_midi == note.pitch.to_midi() || note.technique.dead_note)
                {
                    used_strings[s_idx] = true;
                    resolved[idx] = Some(fp);
                }
            }
        }
    }

    let min_open = tuning
        .iter()
        .copied()
        .min()
        .unwrap_or(40)
        .saturating_add(capo_fret);
    let max_playable = tuning
        .iter()
        .copied()
        .max()
        .unwrap_or(64)
        .saturating_add(capo_fret)
        .saturating_add(24)
        .min(127);

    // Pass 2: Assign remaining notes (ordered low-to-high so bass strings stay in low register).
    let mut pending: Vec<(usize, u8)> = notes
        .iter()
        .enumerate()
        .filter_map(|(idx, n)| resolved[idx].is_none().then_some((idx, n.pitch.to_midi())))
        .collect();
    pending.sort_by_key(|&(_, m)| m);

    let mid_pitch = (min_open as u16 + tuning.iter().copied().max().unwrap_or(64) as u16) / 2;

    for (idx, raw_midi) in pending {
        let mut midi = raw_midi;
        while midi < min_open && midi.saturating_add(12) <= max_playable {
            midi = midi.saturating_add(12);
        }
        while midi > max_playable && midi >= min_open.saturating_add(12) {
            midi = midi.saturating_sub(12);
        }

        let mut best: Option<(i32, usize, u8)> = None;
        for (s_idx, &open_raw) in tuning.iter().enumerate() {
            if used_strings[s_idx] {
                continue;
            }
            let open = open_raw.saturating_add(capo_fret);
            if midi >= open && midi - open <= 24 {
                let fret = midi - open;
                let high_penalty = if fret <= 5 { 0 } else { (fret as i32 - 5) * 2 };
                let register_bias = if (midi as u16) < mid_pitch {
                    ((n_strings - 1) as i32 - s_idx as i32).max(0)
                } else {
                    s_idx as i32
                };
                let cost = (fret as i32) * 3 + high_penalty + register_bias;
                if best.is_none_or(|(bc, _, _)| cost < bc) {
                    best = Some((cost, s_idx, fret));
                }
            }
        }

        if let Some((_, s_idx, fret)) = best {
            used_strings[s_idx] = true;
            resolved[idx] = Some(FretPosition::new((s_idx + 1) as u8, fret));
        } else {
            let mut fb_best: Option<(i32, usize, u8)> = None;
            for (s_idx, &open_raw) in tuning.iter().enumerate() {
                let open = open_raw.saturating_add(capo_fret);
                let occupied_pen = if used_strings[s_idx] { 1000 } else { 0 };
                let diff = (midi as i32) - (open as i32);
                let fret = diff.clamp(0, 24) as u8;
                let dist = (diff - fret as i32).abs() * 12 + (fret as i32);
                let score = occupied_pen + dist;
                if fb_best.is_none_or(|(bc, _, _)| score < bc) {
                    fb_best = Some((score, s_idx, fret));
                }
            }
            if let Some((_, s_idx, fret)) = fb_best {
                used_strings[s_idx] = true;
                resolved[idx] = Some(FretPosition::new((s_idx + 1) as u8, fret));
            } else {
                resolved[idx] = Some(FretPosition::new(1, 0));
            }
        }
    }

    resolved
        .into_iter()
        .map(|opt| opt.unwrap_or(FretPosition::new(1, 0)))
        .collect()
}

/// SMuFL drum-kit notehead glyph family for unpitched percussion engraving.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub enum DrumHeadStyle {
    /// Standard solid/half/whole oval notehead (kick, snare, toms).
    Normal,
    /// Cross `×` notehead (`NoteheadXBlack` / `Half` / `Whole`) — hi-hat, crash, ride, side-stick.
    Cross,
    /// Circled cross `⊗` (`NoteheadCircleX` / `Half` / `Whole`) — open hi-hat (`oh`).
    CircleCross,
    /// Diamond notehead (`NoteheadDiamondBlack` / `Half` / `Whole`) — ride bell / cowbell.
    Diamond,
}

/// Canonical 5-line PAS/Berklee drum-set placement and MusicXML `<unpitched>` display coordinates.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash)]
pub struct DrumNotationSpec {
    /// Half-space staff position (`0` = bottom line `E4`, `4` = middle line `B4`, `8` = top line `F5`, `10` = ledger above `A5`).
    pub staff_pos: i32,
    pub head_style: DrumHeadStyle,
    pub display_step: DiatonicStep,
    pub display_octave: i8,
}

/// Maps a General MIDI Percussion note number (`0..=127`) onto canonical 5-line drum-kit notation.
pub fn drum_notation_spec(midi: u8) -> DrumNotationSpec {
    let (staff_pos, head_style, display_step, display_octave) = match midi {
        35 | 36 => (1, DrumHeadStyle::Normal, DiatonicStep::F, 4), // Acoustic/Bass Drum 1 (`bd`)
        37 => (5, DrumHeadStyle::Cross, DiatonicStep::C, 5),       // Side Stick
        38 | 40 => (5, DrumHeadStyle::Normal, DiatonicStep::C, 5), // Acoustic/Electric Snare (`sn`)
        41 | 43 => (3, DrumHeadStyle::Normal, DiatonicStep::A, 4), // Low/High Floor Tom (`lt`)
        42 => (9, DrumHeadStyle::Cross, DiatonicStep::G, 5),       // Closed Hi-Hat (`hh`)
        44 => (-1, DrumHeadStyle::Cross, DiatonicStep::D, 4),      // Pedal Hi-Hat
        45 | 47 => (6, DrumHeadStyle::Normal, DiatonicStep::D, 5), // Low/Low-Mid Tom (`mt`)
        46 => (9, DrumHeadStyle::CircleCross, DiatonicStep::G, 5), // Open Hi-Hat (`oh`)
        48 | 50 => (7, DrumHeadStyle::Normal, DiatonicStep::E, 5), // Hi-Mid/High Tom (`ht`)
        49 | 55 | 57 => (10, DrumHeadStyle::Cross, DiatonicStep::A, 5), // Crash/Splash Cymbal (`cr`)
        51 | 52 | 59 => (8, DrumHeadStyle::Cross, DiatonicStep::F, 5),  // Ride/China Cymbal (`rd`)
        53 | 54 | 56 => (8, DrumHeadStyle::Diamond, DiatonicStep::F, 5), // Ride Bell / Cowbell
        other => {
            let pos = (other as i32 - 35).rem_euclid(10);
            let idx = (7 * 4 + DiatonicStep::E as i32) + pos;
            (
                pos,
                DrumHeadStyle::Normal,
                DiatonicStep::from_euclid(idx),
                idx.div_euclid(7) as i8,
            )
        }
    };
    DrumNotationSpec {
        staff_pos,
        head_style,
        display_step,
        display_octave,
    }
}

/// Maps a clicked 5-line Percussion staff position back to its canonical General MIDI drum `Pitch`.
pub fn drum_pitch_for_staff_position(staff_pos: i32) -> Pitch {
    match staff_pos {
        i32::MIN..=-1 => Pitch::new(DiatonicStep::G, 1, 2), // MIDI 44 Pedal Hi-Hat
        0..=2 => Pitch::new(DiatonicStep::C, 0, 2),         // MIDI 36 Bass Drum (`bd`)
        3..=4 => Pitch::new(DiatonicStep::F, 0, 2),         // MIDI 41 Low Floor Tom (`lt`)
        5 => Pitch::new(DiatonicStep::D, 0, 2),             // MIDI 38 Snare (`sn`)
        6 => Pitch::new(DiatonicStep::A, 0, 2),             // MIDI 45 Mid Tom (`mt`)
        7 => Pitch::new(DiatonicStep::C, 0, 3),             // MIDI 48 High Tom (`ht`)
        8 => Pitch::new(DiatonicStep::D, 1, 3),             // MIDI 51 Ride Cymbal (`rd`)
        9 => Pitch::new(DiatonicStep::F, 1, 2),             // MIDI 42 Closed Hi-Hat (`hh`)
        _ => Pitch::new(DiatonicStep::C, 1, 3),             // MIDI 49 Crash Cymbal (`cr`)
    }
}

/// Maps MusicXML `<unpitched><display-step>/<display-octave>` plus optional `<notehead>` text back
/// to the canonical General MIDI drum `Pitch`.
pub fn drum_pitch_from_unpitched_display(
    step: DiatonicStep,
    octave: i8,
    notehead_hint: Option<&str>,
) -> Pitch {
    let pos = (7 * (octave as i32) + step as i32) - (7 * 4 + DiatonicStep::E as i32);
    if pos == 9 && notehead_hint.is_some_and(|h| h.trim().eq_ignore_ascii_case("circle-x")) {
        return Pitch::new(DiatonicStep::B, -1, 2); // MIDI 46 Open Hi-Hat (`oh`)
    }
    if pos == 5 && notehead_hint.is_some_and(|h| h.trim().eq_ignore_ascii_case("x")) {
        return Pitch::new(DiatonicStep::C, 1, 2); // MIDI 37 Side Stick
    }
    if pos == 8 && notehead_hint.is_some_and(|h| h.trim().to_ascii_lowercase().contains("diamond"))
    {
        return Pitch::new(DiatonicStep::F, 0, 3); // MIDI 53 Ride Bell
    }
    drum_pitch_for_staff_position(pos)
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

    /// Primary rhythmic beaming group unit: dotted quarter (`3/8`) for compound meters
    /// (`6/8`, `9/8`, `12/8`, ...) and `beat_unit()` for simple meters.
    pub fn beam_group_unit(self) -> MusicalDuration {
        if self.den == 8 && self.num >= 6 && self.num.is_multiple_of(3) {
            Ratio::new(3, 8)
        } else {
            self.beat_unit()
        }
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
