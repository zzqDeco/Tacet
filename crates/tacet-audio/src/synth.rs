use std::io::Cursor;
use std::sync::Arc;

use rustysynth::{SoundFont, Synthesizer, SynthesizerSettings};

const MAX_VOICES: usize = 48;
const SOUNDBOARD_LEN_L: usize = 1597;
const SOUNDBOARD_LEN_R: usize = 2111;

#[derive(Debug, Clone, Copy)]
struct PianoVoice {
    active: bool,
    channel: u8,
    midi: u8,
    base_freq: f32,
    velocity_norm: f32,
    velocity_gain: f32,
    age_sec: f32,
    releasing: bool,
    release_sec: f32,
    pedal_held: bool,
    restrike_damping: bool,
    restrike_sec: f32,
    /// Remaining auto-release countdown in seconds (used for scrubbing/preview notes).
    auto_release_after: f32,
    phases: [f32; 8],
    unison_phases: [f32; 2],
    hammer_rng: u32,
    declick_offset: f32,
    last_mono_out: f32,
}

impl Default for PianoVoice {
    fn default() -> Self {
        Self {
            active: false,
            channel: 0,
            midi: 60,
            base_freq: 261.63,
            velocity_norm: 0.7,
            velocity_gain: 0.0,
            age_sec: 0.0,
            releasing: false,
            release_sec: 0.0,
            pedal_held: false,
            restrike_damping: false,
            restrike_sec: 0.0,
            auto_release_after: 0.0,
            phases: [0.0; 8],
            unison_phases: [0.0; 2],
            hammer_rng: 1,
            declick_offset: 0.0,
            last_mono_out: 0.0,
        }
    }
}

/// Zero-dependency 48-voice polyphonic acoustic piano synthesizer with per-channel sustain &
/// damper isolation, same-pitch re-strike damping, click-free voice stealing, bichord unison
/// string detuning, felt-hammer strike transient, and a fixed-size stereo soundboard resonator.
/// Safe for real-time audio callbacks (zero heap allocations, zero locks).
pub struct BuiltinPianoSynth {
    sample_rate: f32,
    voices: [PianoVoice; MAX_VOICES],
    pedal_down: [bool; 16],
    sb_buf_l: [f32; SOUNDBOARD_LEN_L],
    sb_buf_r: [f32; SOUNDBOARD_LEN_R],
    sb_idx_l: usize,
    sb_idx_r: usize,
    sb_lp_l: f32,
    sb_lp_r: f32,
}

impl BuiltinPianoSynth {
    pub fn new(sample_rate: u32) -> Self {
        Self {
            sample_rate: sample_rate.max(8_000) as f32,
            voices: [PianoVoice::default(); MAX_VOICES],
            pedal_down: [false; 16],
            sb_buf_l: [0.0; SOUNDBOARD_LEN_L],
            sb_buf_r: [0.0; SOUNDBOARD_LEN_R],
            sb_idx_l: 0,
            sb_idx_r: 0,
            sb_lp_l: 0.0,
            sb_lp_r: 0.0,
        }
    }

    pub fn note_on(&mut self, midi: u8, velocity: u8, duration_sec: f32) {
        self.note_on_ch(0, midi, velocity, duration_sec);
    }

    pub fn note_on_ch(&mut self, channel: u8, midi: u8, velocity: u8, duration_sec: f32) {
        let ch = channel.min(15);

        // Same-pitch re-strike damping: smoothly crossfade any existing vibration on this key
        // over 14 ms instead of stacking out-of-phase duplicate oscillators under sustain pedal.
        for v in &mut self.voices {
            if v.active && v.midi == midi && !v.restrike_damping {
                v.restrike_damping = true;
                v.restrike_sec = 0.0;
                v.pedal_held = false;
            }
        }

        // Prefer an inactive slot; otherwise steal the quietest / oldest releasing voice.
        let slot = self
            .voices
            .iter()
            .position(|v| !v.active)
            .unwrap_or_else(|| {
                let mut best_idx = 0usize;
                let mut best_score = f32::MAX;
                for (idx, v) in self.voices.iter().enumerate() {
                    let release_weight = if v.releasing || v.restrike_damping {
                        0.2
                    } else {
                        1.0
                    };
                    let score = v.last_mono_out.abs() * release_weight / (1.0 + v.age_sec);
                    if score < best_score {
                        best_score = score;
                        best_idx = idx;
                    }
                }
                best_idx
            });

        let declick_offset = if self.voices[slot].active {
            self.voices[slot].last_mono_out
        } else {
            0.0
        };
        let freq = 440.0 * 2.0f32.powf((midi as f32 - 69.0) / 12.0);
        let vel = (velocity.clamp(1, 127) as f32) / 127.0;
        let seed = (midi as u32)
            .wrapping_mul(747_796_405)
            .wrapping_add((velocity as u32).wrapping_mul(2_891_336_453))
            .wrapping_add((ch as u32).wrapping_mul(277_803_737))
            | 1;

        self.voices[slot] = PianoVoice {
            active: true,
            channel: ch,
            midi,
            base_freq: freq,
            velocity_norm: vel,
            velocity_gain: 0.22 * vel.powf(1.22),
            age_sec: 0.0,
            releasing: false,
            release_sec: 0.0,
            pedal_held: false,
            restrike_damping: false,
            restrike_sec: 0.0,
            auto_release_after: duration_sec.max(0.05),
            phases: [0.0; 8],
            unison_phases: [0.0; 2],
            hammer_rng: seed,
            declick_offset,
            last_mono_out: declick_offset,
        };
    }

    pub fn note_off(&mut self, midi: u8) {
        self.note_off_ch(0, midi);
    }

    pub fn note_off_ch(&mut self, channel: u8, midi: u8) {
        let ch = channel.min(15);
        let pedal_active = self.pedal_down[ch as usize];
        for v in &mut self.voices {
            if v.active && v.channel == ch && v.midi == midi && !v.releasing {
                if pedal_active {
                    v.pedal_held = true;
                } else {
                    v.releasing = true;
                    v.release_sec = 0.0;
                }
            }
        }
    }

    pub fn control_change(&mut self, channel: u8, controller: u8, value: u8) {
        if controller != 64 {
            return;
        }
        let ch = channel.min(15) as usize;
        let down = value >= 64;
        self.pedal_down[ch] = down;
        if !down {
            for v in &mut self.voices {
                if v.active && v.channel as usize == ch && v.pedal_held && !v.releasing {
                    v.pedal_held = false;
                    v.releasing = true;
                    v.release_sec = 0.0;
                }
            }
        }
    }

    pub fn all_notes_off(&mut self) {
        self.pedal_down = [false; 16];
        for v in &mut self.voices {
            if v.active {
                v.pedal_held = false;
                if !v.releasing {
                    v.releasing = true;
                    v.release_sec = 0.0;
                }
            }
        }
    }

    /// Renders stereo interleaved frames into `left` and `right` without any heap allocation.
    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        const PARTIAL_AMPS: [f32; 8] = [1.0, 0.50, 0.27, 0.15, 0.09, 0.052, 0.030, 0.017];
        let dt = 1.0 / self.sample_rate;
        let two_pi = std::f32::consts::TAU;
        let nyquist_guard = self.sample_rate * 0.45;

        for (l_out, r_out) in left.iter_mut().zip(right.iter_mut()) {
            let mut sum_l = 0.0f32;
            let mut sum_r = 0.0f32;

            for v in &mut self.voices {
                if !v.active {
                    continue;
                }
                v.age_sec += dt;
                if !v.releasing && !v.restrike_damping && v.age_sec >= v.auto_release_after {
                    if self.pedal_down[v.channel as usize] {
                        v.pedal_held = true;
                    } else {
                        v.releasing = true;
                        v.release_sec = 0.0;
                    }
                }
                let mut restrike_env = 1.0f32;
                if v.restrike_damping {
                    v.restrike_sec += dt;
                    if v.restrike_sec >= 0.014 {
                        v.active = false;
                        v.last_mono_out = 0.0;
                        continue;
                    }
                    restrike_env = (1.0 - v.restrike_sec / 0.014).max(0.0);
                }
                let release_env = if v.releasing {
                    v.release_sec += dt;
                    if v.release_sec > 0.16 {
                        v.active = false;
                        v.last_mono_out = 0.0;
                        continue;
                    }
                    (-v.release_sec * 30.0).exp()
                } else {
                    1.0
                };

                // Fast 3.5ms hammer attack + two-stage string decay (prompt transfer + singing aftersound).
                let midi_norm = ((v.midi as f32 - 21.0) / 87.0).clamp(0.0, 1.0);
                let attack = (v.age_sec / 0.0035).min(1.0);
                let fast_decay = (-v.age_sec * (2.4 + midi_norm * 3.0)).exp();
                let slow_decay = (-v.age_sec * (0.45 + midi_norm * 0.95)).exp();
                let decay = 0.38 * fast_decay + 0.62 * slow_decay;
                let env = attack * decay * release_env * restrike_env * v.velocity_gain;

                let inharmonicity = 0.00026 + midi_norm * 0.00022;
                let vel_bright = 0.48 + 0.52 * v.velocity_norm;
                let mut sample = 0.0f32;
                for (idx, amp) in PARTIAL_AMPS.iter().enumerate() {
                    let n = (idx + 1) as f32;
                    let partial_freq = v.base_freq * n * (1.0 + inharmonicity * n * n).sqrt();
                    if partial_freq >= nyquist_guard {
                        continue;
                    }
                    let partial_damp = (-v.age_sec * (n - 1.0) * (1.55 + midi_norm * 1.15)).exp();
                    let bright = vel_bright.powi((idx / 2) as i32);
                    v.phases[idx] = (v.phases[idx] + two_pi * partial_freq * dt) % two_pi;
                    let main_sin = v.phases[idx].sin();
                    let tone = if idx < 2 && v.midi >= 45 {
                        let unison_freq = partial_freq * 1.00048; // ~+0.83 cents bichord warmth
                        v.unison_phases[idx] =
                            (v.unison_phases[idx] + two_pi * unison_freq * dt) % two_pi;
                        0.72 * main_sin + 0.28 * v.unison_phases[idx].sin()
                    } else {
                        main_sin
                    };
                    sample += tone * (*amp) * bright * partial_damp;
                }

                // Soft felt-hammer strike transient (first 8ms, scaled by velocity^1.5).
                if v.age_sec < 0.008 {
                    let mut x = v.hammer_rng;
                    x ^= x << 13;
                    x ^= x >> 17;
                    x ^= x << 5;
                    v.hammer_rng = x;
                    let white = ((x as i32) as f32) / (i32::MAX as f32);
                    let hammer_env = (1.0 - v.age_sec / 0.008).powi(2);
                    let reg_scale = 1.0 - midi_norm * 0.45;
                    sample += white * hammer_env * 0.08 * v.velocity_norm.powf(1.5) * reg_scale;
                }

                let declick = if v.age_sec < 0.004 {
                    v.declick_offset * (1.0 - v.age_sec / 0.004)
                } else {
                    0.0
                };
                let sig = sample * env + declick;
                v.last_mono_out = sig;

                // Subtle stereo spread across the keyboard register (bass slightly left, treble right).
                let pan = ((v.midi as f32 - 36.0) / 56.0).clamp(0.15, 0.85);
                sum_l += sig * (1.0 - pan * 0.35);
                sum_r += sig * (0.65 + pan * 0.35);
            }

            // Short warm stereo soundboard body resonator (zero-allocation fixed comb/lowpass).
            let delayed_l = self.sb_buf_l[self.sb_idx_l];
            let delayed_r = self.sb_buf_r[self.sb_idx_r];
            self.sb_lp_l = 0.55 * delayed_l + 0.45 * self.sb_lp_l;
            self.sb_lp_r = 0.55 * delayed_r + 0.45 * self.sb_lp_r;
            self.sb_buf_l[self.sb_idx_l] = sum_l + self.sb_lp_r * 0.24;
            self.sb_buf_r[self.sb_idx_r] = sum_r + self.sb_lp_l * 0.24;
            self.sb_idx_l = (self.sb_idx_l + 1) % SOUNDBOARD_LEN_L;
            self.sb_idx_r = (self.sb_idx_r + 1) % SOUNDBOARD_LEN_R;

            let out_l = sum_l + self.sb_lp_l * 0.12;
            let out_r = sum_r + self.sb_lp_r * 0.12;

            // Soft tanh limiter prevents clipping under dense chords.
            *l_out = (out_l * 1.12).tanh();
            *r_out = (out_r * 1.12).tanh();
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
            Self::Builtin(p) => p.note_on_ch(channel, midi, velocity, duration_sec),
            Self::SoundFont(s) => s.note_on(channel.min(15) as i32, midi as i32, velocity as i32),
        }
    }

    pub fn note_off(&mut self, midi: u8) {
        self.note_off_ch(0, midi);
    }

    pub fn note_off_ch(&mut self, channel: u8, midi: u8) {
        match self {
            Self::Builtin(p) => p.note_off_ch(channel, midi),
            Self::SoundFont(s) => s.note_off(channel.min(15) as i32, midi as i32),
        }
    }

    pub fn program_change(&mut self, channel: u8, program: u8) {
        if let Self::SoundFont(s) = self {
            s.process_midi_message(channel.min(15) as i32, 0xC0, program.min(127) as i32, 0);
        }
    }

    pub fn control_change(&mut self, channel: u8, controller: u8, value: u8) {
        match self {
            Self::Builtin(p) => p.control_change(channel, controller, value),
            Self::SoundFont(s) => s.process_midi_message(
                channel.min(15) as i32,
                0xB0,
                controller.min(127) as i32,
                value.min(127) as i32,
            ),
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
