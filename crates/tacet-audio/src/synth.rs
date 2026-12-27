use std::io::Cursor;
use std::sync::Arc;

use rustysynth::{SoundFont, Synthesizer, SynthesizerSettings};

const MAX_VOICES: usize = 24;

#[derive(Debug, Clone, Copy)]
struct PianoVoice {
    active: bool,
    midi: u8,
    base_freq: f32,
    velocity_gain: f32,
    age_sec: f32,
    releasing: bool,
    release_sec: f32,
    /// Remaining auto-release countdown in seconds (used for scrubbing/preview notes).
    auto_release_after: f32,
    phases: [f32; 6],
}

impl Default for PianoVoice {
    fn default() -> Self {
        Self {
            active: false,
            midi: 60,
            base_freq: 261.63,
            velocity_gain: 0.0,
            age_sec: 0.0,
            releasing: false,
            release_sec: 0.0,
            auto_release_after: 0.0,
            phases: [0.0; 6],
        }
    }
}

/// Zero-dependency 24-voice polyphonic acoustic piano synthesizer using inharmonic partials
/// and physical hammer-strike / string-decay envelopes. Safe for real-time audio callbacks (zero allocations).
pub struct BuiltinPianoSynth {
    sample_rate: f32,
    voices: [PianoVoice; MAX_VOICES],
    next_steal: usize,
}

impl BuiltinPianoSynth {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate: sample_rate.max(8_000) as f32,
            voices: [PianoVoice::default(); MAX_VOICES],
            next_steal: 0,
        }
    }

    pub fn note_on(&mut self, midi: u8, velocity: u8, duration_sec: f32) {
        let slot = self
            .voices
            .iter()
            .position(|v| !v.active)
            .unwrap_or_else(|| {
                let idx = self.next_steal;
                self.next_steal = (self.next_steal + 1) % MAX_VOICES;
                idx
            });
        let freq = 440.0 * 2.0f32.powf((midi as f32 - 69.0) / 12.0);
        let vel = (velocity.clamp(1, 127) as f32) / 127.0;
        self.voices[slot] = PianoVoice {
            active: true,
            midi,
            base_freq: freq,
            velocity_gain: 0.24 * vel.powf(1.25),
            age_sec: 0.0,
            releasing: false,
            release_sec: 0.0,
            auto_release_after: duration_sec.max(0.05),
            phases: [0.0; 6],
        };
    }

    pub fn note_off(&mut self, midi: u8) {
        for v in &mut self.voices {
            if v.active && v.midi == midi && !v.releasing {
                v.releasing = true;
                v.release_sec = 0.0;
            }
        }
    }

    pub fn all_notes_off(&mut self) {
        for v in &mut self.voices {
            if v.active {
                v.releasing = true;
            }
        }
    }

    /// Renders stereo interleaved frames into `left` and `right` without any heap allocation.
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        const PARTIAL_AMPS: [f32; 6] = [1.0, 0.42, 0.20, 0.11, 0.055, 0.025];
        const INHARMONICITY: f32 = 0.00028;
        let dt = 1.0 / self.sample_rate;
        let two_pi = std::f32::consts::TAU;

        for (l_out, r_out) in left.iter_mut().zip(right.iter_mut()) {
            let mut sum_l = 0.0f32;
            let mut sum_r = 0.0f32;

            for v in &mut self.voices {
                if !v.active {
                    continue;
                }
                v.age_sec += dt;
                if !v.releasing && v.age_sec >= v.auto_release_after {
                    v.releasing = true;
                    v.release_sec = 0.0;
                }
                if v.releasing {
                    v.release_sec += dt;
                    if v.release_sec > 0.14 {
                        v.active = false;
                        continue;
                    }
                }

                // Fast 4ms hammer attack, register-dependent string decay, smooth damper release.
                let attack = (v.age_sec / 0.004).min(1.0);
                let decay_rate = 1.15 + (v.midi as f32 / 127.0) * 2.2;
                let decay = (-v.age_sec * decay_rate).exp();
                let release_env = if v.releasing {
                    (-v.release_sec * 28.0).exp()
                } else {
                    1.0
                };
                let env = attack * decay * release_env * v.velocity_gain;

                let mut sample = 0.0f32;
                for (idx, amp) in PARTIAL_AMPS.iter().enumerate() {
                    let n = (idx + 1) as f32;
                    let partial_freq = v.base_freq * n * (1.0 + INHARMONICITY * n * n).sqrt();
                    if partial_freq >= self.sample_rate * 0.45 {
                        continue;
                    }
                    // Higher partials decay faster like real piano strings.
                    let partial_damp = (-v.age_sec * (n - 1.0) * 2.6).exp();
                    v.phases[idx] = (v.phases[idx] + two_pi * partial_freq * dt) % two_pi;
                    sample += v.phases[idx].sin() * (*amp) * partial_damp;
                }

                // Subtle stereo spread across the keyboard register (bass slightly left, treble right).
                let pan = ((v.midi as f32 - 36.0) / 56.0).clamp(0.15, 0.85);
                let sig = sample * env;
                sum_l += sig * (1.0 - pan * 0.35);
                sum_r += sig * (0.65 + pan * 0.35);
            }

            // Soft tanh limiter prevents clipping under dense chords.
            *l_out = (sum_l * 1.15).tanh();
            *r_out = (sum_r * 1.15).tanh();
        }
    }
}

/// Active synthesizer backend inside the real-time audio thread.
pub enum ActiveSynth {
    Builtin(Box<BuiltinPianoSynth>),
    SoundFont(Box<Synthesizer>),
}

impl ActiveSynth {
    pub fn new_builtin(sample_rate: u32) -> Self {
        Self::Builtin(Box::new(BuiltinPianoSynth::new(sample_rate)))
    }

    /// Loads an `.sf2` SoundFont buffer into `rustysynth::Synthesizer`.
    pub fn from_soundfont_bytes(sf2_bytes: &[u8], sample_rate: u32) -> anyhow::Result<Self> {
        let mut cursor = Cursor::new(sf2_bytes);
        let sf = Arc::new(SoundFont::new(&mut cursor)?);
        let settings = SynthesizerSettings::new(sample_rate as i32);
        let synth = Synthesizer::new(&sf, &settings)?;
        Ok(Self::SoundFont(Box::new(synth)))
    }

    pub fn note_on(&mut self, midi: u8, velocity: u8, duration_sec: f32) {
        self.note_on_ch(0, midi, velocity, duration_sec);
    }

    pub fn note_on_ch(&mut self, channel: u8, midi: u8, velocity: u8, duration_sec: f32) {
        match self {
            Self::Builtin(p) => p.note_on(midi, velocity, duration_sec),
            Self::SoundFont(s) => s.note_on(channel.min(15) as i32, midi as i32, velocity as i32),
        }
    }

    pub fn note_off(&mut self, midi: u8) {
        self.note_off_ch(0, midi);
    }

    pub fn note_off_ch(&mut self, channel: u8, midi: u8) {
        match self {
            Self::Builtin(p) => p.note_off(midi),
            Self::SoundFont(s) => s.note_off(channel.min(15) as i32, midi as i32),
        }
    }

    pub fn program_change(&mut self, channel: u8, program: u8) {
        if let Self::SoundFont(s) = self {
            s.process_midi_message(channel.min(15) as i32, 0xC0, program.min(127) as i32, 0);
        }
    }

    pub fn control_change(&mut self, channel: u8, controller: u8, value: u8) {
        if let Self::SoundFont(s) = self {
            s.process_midi_message(
                channel.min(15) as i32,
                0xB0,
                controller.min(127) as i32,
                value.min(127) as i32,
            );
        }
    }

    pub fn all_notes_off(&mut self) {
        match self {
            Self::Builtin(p) => p.all_notes_off(),
            Self::SoundFont(s) => s.note_off_all(false),
        }
    }

    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        match self {
            Self::Builtin(p) => p.render(left, right),
            Self::SoundFont(s) => s.render(left, right),
        }
    }
}
