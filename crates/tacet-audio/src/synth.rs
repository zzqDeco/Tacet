use std::collections::VecDeque;
use std::path::PathBuf;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::Arc;
use std::thread::{self, JoinHandle, Thread};
use std::time::Duration;

use tacet_synth_protocol::{
    TspAdapterSession, TspMidiEvent, TSP_EV_ALL_NOTES_OFF, TSP_MAX_EVENTS, TSP_MAX_FRAMES,
};

use crate::spsc::{spsc_ring, SpscConsumer, SpscProducer};

const MAX_VOICES: usize = 48;
const SOUNDBOARD_LEN_L: usize = 1597;
const SOUNDBOARD_LEN_R: usize = 2111;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
enum VoiceTimbre {
    #[default]
    Piano,
    NylonGuitar,
    SteelGuitar,
    CleanElectricGuitar,
    OverdriveGuitar,
    ElectricBass,
}

impl VoiceTimbre {
    const fn from_gm_program(program: u8) -> Self {
        match program {
            24 => Self::NylonGuitar,
            25 => Self::SteelGuitar,
            26..=28 => Self::CleanElectricGuitar,
            29..=31 => Self::OverdriveGuitar,
            32..=39 => Self::ElectricBass,
            _ => Self::Piano,
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct PianoVoice {
    active: bool,
    channel: u8,
    midi: u8,
    timbre: VoiceTimbre,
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
    /// Real-time guitar pitch bend / slide glide parameters (Copy POD, zero allocation).
    glide_semitones: f32,
    glide_release: bool,
    glide_delay_sec: f32,
    glide_duration_sec: f32,
    palm_muted: bool,
    harmonic_pure: bool,
    vibrato: bool,
    phases: [f32; 8],
    unison_phases: [f32; 2],
    cab_lp1: f32,
    cab_lp2: f32,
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
            timbre: VoiceTimbre::Piano,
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
            glide_semitones: 0.0,
            glide_release: false,
            glide_delay_sec: 0.0,
            glide_duration_sec: 0.1,
            palm_muted: false,
            harmonic_pure: false,
            vibrato: false,
            phases: [0.0; 8],
            unison_phases: [0.0; 2],
            cab_lp1: 0.0,
            cab_lp2: 0.0,
            hammer_rng: 1,
            declick_offset: 0.0,
            last_mono_out: 0.0,
        }
    }
}

fn drum_lifetime_sec(midi: u8) -> f32 {
    match midi {
        35 | 36 => 0.28,                     // Kick
        37 => 0.09,                          // Side Stick / Rim
        38 | 40 => 0.22,                     // Snare
        42 | 44 => 0.08,                     // Closed / Pedal Hi-Hat
        46 => 0.44,                          // Open Hi-Hat
        41 | 43 | 45 | 47 | 48 | 50 => 0.34, // Toms
        49 | 55 | 57 => 1.05,                // Crash / Splash Cymbal
        51 | 52 | 53 | 59 => 0.68,           // Ride Cymbal / Bell
        _ => 0.18,
    }
}

/// Real-time zero-allocation procedural General MIDI percussion voice renderer for channel 9.
/// Reuses `PianoVoice`'s inline fixed arrays (`phases[0..8]`, `unison_phases[0..2]`, `hammer_rng`).
/// Returns `(mono_sample, pan_0_to_1)`.
#[inline]
fn render_drum_voice_sample(v: &mut PianoVoice, dt: f32, two_pi: f32) -> (f32, f32) {
    // Advance deterministic xorshift32 white noise + simple 1-pole high-pass filter.
    let mut x = v.hammer_rng;
    x ^= x << 13;
    x ^= x >> 17;
    x ^= x << 5;
    v.hammer_rng = x;
    let white = ((x as i32) as f32) / (i32::MAX as f32);
    let lp = 0.84 * v.unison_phases[0] + 0.16 * white;
    v.unison_phases[0] = lp;
    let hp_noise = white - lp;
    let t = v.age_sec;
    let attack = (t / 0.0012).min(1.0);

    match v.midi {
        // Acoustic Bass Drum (35) / Bass Drum 1 (36)
        35 | 36 => {
            let base = if v.midi == 35 { 44.0 } else { 49.0 };
            let freq = base + 122.0 * (-t * 68.0).exp();
            v.phases[0] = (v.phases[0] + two_pi * freq * dt) % two_pi;
            v.phases[1] = (v.phases[1] + two_pi * freq * 2.0 * dt) % two_pi;
            let body = (v.phases[0].sin() + 0.24 * v.phases[1].sin()) * (-t * 13.5).exp();
            let beater = if t < 0.005 {
                white * (1.0 - t / 0.005).powi(2) * 0.45
            } else {
                0.0
            };
            ((body + beater) * attack * 1.45, 0.50)
        }
        // Side Stick / Rimshot (37)
        37 => {
            v.phases[0] = (v.phases[0] + two_pi * 435.0 * dt) % two_pi;
            v.phases[1] = (v.phases[1] + two_pi * 910.0 * dt) % two_pi;
            let wood = (0.65 * v.phases[0].sin() + 0.35 * v.phases[1].sin()) * (-t * 48.0).exp();
            let snap = if t < 0.004 {
                hp_noise * (1.0 - t / 0.004) * 0.55
            } else {
                0.0
            };
            ((wood + snap) * attack * 1.15, 0.46)
        }
        // Acoustic Snare (38) / Electric Snare (40)
        38 | 40 => {
            let f1 = (if v.midi == 40 { 196.0 } else { 182.0 }) * (1.0 + 0.22 * (-t * 55.0).exp());
            let f2 = f1 * 1.82;
            v.phases[0] = (v.phases[0] + two_pi * f1 * dt) % two_pi;
            v.phases[1] = (v.phases[1] + two_pi * f2 * dt) % two_pi;
            let head = (0.70 * v.phases[0].sin() + 0.30 * v.phases[1].sin()) * (-t * 24.0).exp();
            let wires = hp_noise * (-t * 16.5).exp() * 0.85;
            ((head * 0.72 + wires) * attack * 1.15, 0.45)
        }
        // Toms: Low Floor (41), High Floor (43), Low (45), Low-Mid (47), Hi-Mid (48), High (50)
        41 | 43 | 45 | 47 | 48 | 50 => {
            let (f0, pan) = match v.midi {
                41 => (86.0, 0.68),
                43 => (102.0, 0.64),
                45 => (124.0, 0.56),
                47 => (145.0, 0.50),
                48 => (172.0, 0.42),
                _ => (198.0, 0.36),
            };
            let freq = f0 * (1.0 + 0.36 * (-t * 42.0).exp());
            v.phases[0] = (v.phases[0] + two_pi * freq * dt) % two_pi;
            v.phases[1] = (v.phases[1] + two_pi * freq * 1.58 * dt) % two_pi;
            let body = (0.82 * v.phases[0].sin() + 0.18 * v.phases[1].sin()) * (-t * 9.5).exp();
            let stick = if t < 0.006 {
                hp_noise * (1.0 - t / 0.006).powi(2) * 0.30
            } else {
                0.0
            };
            ((body + stick) * attack * 1.25, pan)
        }
        // Closed Hi-Hat (42), Pedal Hi-Hat (44), Open Hi-Hat (46)
        42 | 44 | 46 => {
            const HH_FREQS: [f32; 6] = [205.3, 304.4, 369.6, 522.7, 540.0, 800.0];
            let mut metal = 0.0f32;
            for (i, &f) in HH_FREQS.iter().enumerate() {
                v.phases[i] = (v.phases[i] + two_pi * f * 4.5 * dt) % two_pi;
                metal += if v.phases[i].sin() >= 0.0 { 1.0 } else { -1.0 };
            }
            metal *= 1.0 / 6.0;
            // High-pass metallic blend so hi-hat stays crisp and airy.
            let m_lp = 0.72 * v.unison_phases[1] + 0.28 * metal;
            v.unison_phases[1] = m_lp;
            let m_hp = metal - m_lp;
            let decay_rate = if v.midi == 46 { 7.2 } else { 52.0 };
            let env = (-t * decay_rate).exp();
            let sig = (0.48 * m_hp + 0.52 * hp_noise) * env * attack * 0.82;
            (sig, 0.34)
        }
        // Crash / Splash Cymbal (49, 55, 57)
        49 | 55 | 57 => {
            const CRASH_FREQS: [f32; 6] = [242.0, 359.0, 478.0, 628.0, 795.0, 1045.0];
            let detune = if v.midi == 57 { 1.09 } else { 1.0 };
            let mut metal = 0.0f32;
            for (i, &f) in CRASH_FREQS.iter().enumerate() {
                v.phases[i] = (v.phases[i] + two_pi * f * 3.2 * detune * dt) % two_pi;
                metal += v.phases[i].sin() * (0.28 + 0.72 * ((i % 2) as f32));
            }
            metal *= 0.24;
            let wash = (0.44 * metal + 0.56 * hp_noise) * (-t * 3.4).exp();
            let pan = if v.midi == 57 { 0.68 } else { 0.32 };
            (wash * attack * 0.92, pan)
        }
        // Ride Cymbal / Ride Bell (51, 52, 53, 59)
        51 | 52 | 53 | 59 => {
            let bell_boost = if v.midi == 53 { 0.78 } else { 0.42 };
            let f1 = if v.midi == 59 { 940.0 } else { 885.0 };
            let f2 = f1 * 1.52;
            let f3 = f1 * 2.38;
            v.phases[0] = (v.phases[0] + two_pi * f1 * dt) % two_pi;
            v.phases[1] = (v.phases[1] + two_pi * f2 * dt) % two_pi;
            v.phases[2] = (v.phases[2] + two_pi * f3 * dt) % two_pi;
            let bell =
                (0.55 * v.phases[0].sin() + 0.30 * v.phases[1].sin() + 0.15 * v.phases[2].sin())
                    * (-t * 6.5).exp()
                    * bell_boost;
            let shimmer = hp_noise * (-t * 5.2).exp() * 0.36;
            ((bell + shimmer) * attack * 0.95, 0.66)
        }
        // General GM Percussion fallback (claves, conga, cowbell, hand percussion)
        other => {
            let freq = 110.0 * 2.0f32.powf(((other as f32 - 36.0).clamp(-12.0, 48.0)) / 24.0);
            v.phases[0] = (v.phases[0] + two_pi * freq * dt) % two_pi;
            let tone = v.phases[0].sin() * (-t * 22.0).exp();
            let click = if t < 0.005 {
                hp_noise * (1.0 - t / 0.005) * 0.35
            } else {
                0.0
            };
            ((tone + click) * attack * 0.95, 0.50)
        }
    }
}

/// Zero-dependency 48-voice polyphonic acoustic piano + GM channel-9 drum kit synthesizer with
/// per-channel sustain & damper isolation, same-pitch re-strike damping, hi-hat pedal choke,
/// click-free voice stealing, bichord unison string detuning, felt-hammer strike transient,
/// and a fixed-size stereo soundboard resonator.
/// Safe for real-time audio callbacks (zero heap allocations, zero locks).
pub struct BuiltinPianoSynth {
    sample_rate: f32,
    voices: [PianoVoice; MAX_VOICES],
    pedal_down: [bool; 16],
    program_per_ch: [u8; 16],
    ch_volume: [u8; 16],
    ch_pan: [u8; 16],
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
            program_per_ch: [0; 16],
            ch_volume: [100; 16],
            ch_pan: [64; 16],
            sb_buf_l: [0.0; SOUNDBOARD_LEN_L],
            sb_buf_r: [0.0; SOUNDBOARD_LEN_R],
            sb_idx_l: 0,
            sb_idx_r: 0,
            sb_lp_l: 0.0,
            sb_lp_r: 0.0,
        }
    }

    pub fn program_change(&mut self, channel: u8, program: u8) {
        self.program_per_ch[channel.min(15) as usize] = program.min(127);
    }

    pub fn note_on(&mut self, midi: u8, velocity: u8, duration_sec: f32) {
        self.note_on_ch(0, midi, velocity, duration_sec);
    }

    pub fn note_on_ch(&mut self, channel: u8, midi: u8, velocity: u8, duration_sec: f32) {
        self.note_on_articulated(
            channel,
            midi,
            velocity,
            duration_sec,
            0.0,
            false,
            0.0,
            false,
            false,
            false,
        );
    }

    #[allow(clippy::too_many_arguments)]
    pub fn note_on_articulated(
        &mut self,
        channel: u8,
        midi: u8,
        velocity: u8,
        duration_sec: f32,
        glide_semitones: f32,
        glide_release: bool,
        glide_delay_ratio: f32,
        palm_muted: bool,
        harmonic_pure: bool,
        vibrato: bool,
    ) {
        let ch = channel.min(15);

        // Same-pitch re-strike damping: smoothly crossfade any existing vibration on this key
        // over 14 ms instead of stacking out-of-phase duplicate oscillators under sustain pedal.
        // On GM percussion channel 9, closed/pedal hi-hat (42/44) also chokes ringing open hi-hat (46).
        let is_hh_choke = ch == 9 && matches!(midi, 42 | 44);
        for v in &mut self.voices {
            if v.active
                && v.channel == ch
                && (v.midi == midi || (is_hh_choke && v.midi == 46))
                && !v.restrike_damping
            {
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

        let auto_release = if ch == 9 {
            drum_lifetime_sec(midi)
        } else {
            duration_sec.max(0.05)
        };
        let velocity_gain = if ch == 9 {
            0.34 * vel.powf(1.15)
        } else {
            0.22 * vel.powf(1.22)
        };

        let delay_sec = (auto_release * glide_delay_ratio.clamp(0.0, 0.85)).max(0.0);
        let glide_dur = if glide_release {
            (auto_release * 0.80).max(0.06)
        } else {
            (auto_release * (0.85 - glide_delay_ratio.clamp(0.0, 0.70))).max(0.04)
        };

        let timbre = if ch == 9 {
            VoiceTimbre::Piano
        } else {
            VoiceTimbre::from_gm_program(self.program_per_ch[ch as usize])
        };

        self.voices[slot] = PianoVoice {
            active: true,
            channel: ch,
            midi,
            timbre,
            base_freq: freq,
            velocity_norm: vel,
            velocity_gain,
            age_sec: 0.0,
            releasing: false,
            release_sec: 0.0,
            pedal_held: false,
            restrike_damping: false,
            restrike_sec: 0.0,
            auto_release_after: auto_release,
            glide_semitones,
            glide_release,
            glide_delay_sec: delay_sec,
            glide_duration_sec: glide_dur,
            palm_muted,
            harmonic_pure,
            vibrato,
            phases: [0.0; 8],
            unison_phases: [0.0; 2],
            cab_lp1: 0.0,
            cab_lp2: 0.0,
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
        // GM percussion channel 9 uses natural one-shot drum envelopes (choked only by restrike/hi-hat pedal).
        if ch == 9 {
            return;
        }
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
        let ch = channel.min(15) as usize;
        let val = value.min(127);
        match controller {
            7 => {
                self.ch_volume[ch] = val;
            }
            10 => {
                self.ch_pan[ch] = val;
            }
            64 => {
                let down = val >= 64;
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
            _ => {}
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
        const PIANO_PARTIALS: [f32; 8] = [1.0, 0.50, 0.27, 0.15, 0.09, 0.052, 0.030, 0.017];
        const NYLON_PARTIALS: [f32; 8] = [1.0, 0.52, 0.24, 0.11, 0.045, 0.018, 0.008, 0.003];
        const STEEL_PARTIALS: [f32; 8] = [1.0, 0.64, 0.42, 0.28, 0.18, 0.12, 0.075, 0.045];
        const CLEAN_ELEC_PARTIALS: [f32; 8] = [1.0, 0.72, 0.56, 0.34, 0.26, 0.14, 0.08, 0.04];
        const OVERDRIVE_PARTIALS: [f32; 8] = [1.0, 0.82, 0.68, 0.52, 0.38, 0.26, 0.18, 0.12];
        const BASS_PARTIALS: [f32; 8] = [1.0, 0.46, 0.18, 0.065, 0.022, 0.008, 0.0, 0.0];
        let dt = 1.0 / self.sample_rate;
        let two_pi = std::f32::consts::TAU;
        let nyquist_guard = self.sample_rate * 0.45;
        let cab_alpha = (two_pi * 4200.0 * dt).clamp(0.05, 0.72);

        for (l_out, r_out) in left.iter_mut().zip(right.iter_mut()) {
            let mut sum_l = 0.0f32;
            let mut sum_r = 0.0f32;

            for v in &mut self.voices {
                if !v.active {
                    continue;
                }
                v.age_sec += dt;
                if !v.releasing && !v.restrike_damping && v.age_sec >= v.auto_release_after {
                    if v.channel != 9 && self.pedal_down[v.channel as usize] {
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

                let ch_idx = v.channel as usize;
                let ch_vol = (self.ch_volume[ch_idx] as f32) / 100.0;
                let ch_pan_raw = self.ch_pan[ch_idx];

                if v.channel == 9 {
                    let (drum_raw, natural_pan) = render_drum_voice_sample(v, dt, two_pi);
                    let declick = if v.age_sec < 0.004 {
                        v.declick_offset * (1.0 - v.age_sec / 0.004)
                    } else {
                        0.0
                    };
                    let sig = (drum_raw * release_env * restrike_env * v.velocity_gain + declick)
                        * ch_vol;
                    v.last_mono_out = sig;
                    if ch_pan_raw == 64 {
                        sum_l += sig * (1.0 - natural_pan * 0.45);
                        sum_r += sig * (0.55 + natural_pan * 0.45);
                    } else {
                        let p = (ch_pan_raw as f32 / 127.0).clamp(0.0, 1.0);
                        let angle = p * std::f32::consts::FRAC_PI_2;
                        sum_l += sig * angle.cos() * 1.25;
                        sum_r += sig * angle.sin() * 1.25;
                    }
                    continue;
                }

                // Timbre-specific attack, decay, partial spectrum, and pluck/hammer transient.
                let midi_norm = ((v.midi as f32 - 21.0) / 87.0).clamp(0.0, 1.0);
                let (
                    partials,
                    attack_sec,
                    fast_rate,
                    slow_rate,
                    damp_scale,
                    transient_sec,
                    transient_amt,
                ) = match v.timbre {
                    VoiceTimbre::Piano => (
                        &PIANO_PARTIALS,
                        0.0035,
                        2.4 + midi_norm * 3.0,
                        0.45 + midi_norm * 0.95,
                        1.55 + midi_norm * 1.15,
                        0.008,
                        0.08,
                    ),
                    VoiceTimbre::NylonGuitar => (
                        &NYLON_PARTIALS,
                        0.0050,
                        3.1 + midi_norm * 2.6,
                        0.72 + midi_norm * 0.85,
                        2.35 + midi_norm * 1.35,
                        0.006,
                        0.07,
                    ),
                    VoiceTimbre::SteelGuitar => (
                        &STEEL_PARTIALS,
                        0.0022,
                        2.2 + midi_norm * 2.5,
                        0.50 + midi_norm * 0.72,
                        1.40 + midi_norm * 1.05,
                        0.005,
                        0.14,
                    ),
                    VoiceTimbre::CleanElectricGuitar => (
                        &CLEAN_ELEC_PARTIALS,
                        0.0020,
                        1.9 + midi_norm * 2.1,
                        0.36 + midi_norm * 0.55,
                        1.18 + midi_norm * 0.85,
                        0.0045,
                        0.13,
                    ),
                    VoiceTimbre::OverdriveGuitar => (
                        &OVERDRIVE_PARTIALS,
                        0.0018,
                        1.5 + midi_norm * 1.8,
                        0.28 + midi_norm * 0.45,
                        0.95 + midi_norm * 0.75,
                        0.004,
                        0.16,
                    ),
                    VoiceTimbre::ElectricBass => (
                        &BASS_PARTIALS,
                        0.0042,
                        3.0 + midi_norm * 1.8,
                        0.65 + midi_norm * 0.75,
                        2.60 + midi_norm * 1.20,
                        0.007,
                        0.11,
                    ),
                };

                let attack = (v.age_sec / attack_sec).min(1.0);
                let pm_decay_mult = if v.palm_muted { 2.8 } else { 1.0 };
                let fast_decay = (-v.age_sec * fast_rate * pm_decay_mult).exp();
                let slow_decay = (-v.age_sec * slow_rate * pm_decay_mult).exp();
                let decay = 0.38 * fast_decay + 0.62 * slow_decay;
                let env = attack * decay * release_env * restrike_env * v.velocity_gain;

                // Zero-allocation real-time guitar pitch-bend / slide glide + 5.6 Hz vibrato LFO.
                let mut total_semi = 0.0f32;
                if v.glide_semitones.abs() > 1e-4 && v.age_sec >= v.glide_delay_sec {
                    let u = ((v.age_sec - v.glide_delay_sec) / v.glide_duration_sec.max(0.02))
                        .clamp(0.0, 1.0);
                    let shape = if v.glide_release {
                        let s = if u < 0.5 { u * 2.0 } else { (1.0 - u) * 2.0 };
                        s * s * (3.0 - 2.0 * s)
                    } else {
                        u * u * (3.0 - 2.0 * u)
                    };
                    total_semi += v.glide_semitones * shape;
                }
                if v.vibrato && v.age_sec > 0.06 {
                    let vib_fade = ((v.age_sec - 0.06) / 0.14).min(1.0);
                    total_semi += 0.24 * vib_fade * (two_pi * 5.6 * v.age_sec).sin();
                }
                let eff_base_freq = if total_semi.abs() > 1e-5 {
                    v.base_freq * 2.0f32.powf(total_semi / 12.0)
                } else {
                    v.base_freq
                };

                let inharmonicity = match v.timbre {
                    VoiceTimbre::Piano => 0.00026 + midi_norm * 0.00022,
                    VoiceTimbre::ElectricBass => 0.00008,
                    _ => 0.00012 + midi_norm * 0.00010,
                };
                let vel_bright = 0.48 + 0.52 * v.velocity_norm;
                let mut sample = 0.0f32;
                for (idx, amp) in partials.iter().enumerate() {
                    if *amp <= 1e-6 {
                        continue;
                    }
                    let n = (idx + 1) as f32;
                    let partial_freq = eff_base_freq * n * (1.0 + inharmonicity * n * n).sqrt();
                    if partial_freq >= nyquist_guard {
                        continue;
                    }
                    let mut partial_damp = (-v.age_sec * (n - 1.0) * damp_scale).exp();
                    if v.palm_muted && idx > 0 {
                        partial_damp *= (-v.age_sec * n * 10.0).exp() * 0.45;
                    }
                    let harmonic_wt = if v.harmonic_pure && idx >= 2 {
                        0.14
                    } else {
                        1.0
                    };
                    let bright = vel_bright.powi((idx / 2) as i32);
                    v.phases[idx] = (v.phases[idx] + two_pi * partial_freq * dt) % two_pi;
                    let main_sin = v.phases[idx].sin();
                    let tone = if v.timbre == VoiceTimbre::Piano
                        && idx < 2
                        && v.midi >= 45
                        && !v.harmonic_pure
                    {
                        let unison_freq = partial_freq * 1.00048; // ~+0.83 cents bichord warmth
                        v.unison_phases[idx] =
                            (v.unison_phases[idx] + two_pi * unison_freq * dt) % two_pi;
                        0.72 * main_sin + 0.28 * v.unison_phases[idx].sin()
                    } else {
                        main_sin
                    };
                    sample += tone * (*amp) * harmonic_wt * bright * partial_damp;
                }

                // Pluck / felt-hammer strike transient (zero allocation).
                if v.age_sec < transient_sec {
                    let mut x = v.hammer_rng;
                    x ^= x << 13;
                    x ^= x >> 17;
                    x ^= x << 5;
                    v.hammer_rng = x;
                    let white = ((x as i32) as f32) / (i32::MAX as f32);
                    let strike_env = (1.0 - v.age_sec / transient_sec).powi(2);
                    let reg_scale = 1.0 - midi_norm * 0.45;
                    let burst = if v.timbre == VoiceTimbre::ElectricBass {
                        // Warm low-passed finger thump
                        v.unison_phases[0] = 0.78 * v.unison_phases[0] + 0.22 * white;
                        v.unison_phases[0]
                    } else {
                        white
                    };
                    sample +=
                        burst * strike_env * transient_amt * v.velocity_norm.powf(1.4) * reg_scale;
                }

                let mut raw_voiced = sample * env;
                if v.timbre == VoiceTimbre::OverdriveGuitar {
                    // Asymmetric tube overdrive waveshaper + 2-pole ~4.2 kHz guitar cabinet LPF.
                    let drive = 4.2 + 3.2 * v.velocity_norm;
                    let pre = raw_voiced * drive;
                    let driven = (pre + 0.20 * pre * pre.abs()).tanh() - 0.10 * (pre * 0.45).tanh();
                    v.cab_lp1 += cab_alpha * (driven - v.cab_lp1);
                    v.cab_lp2 += cab_alpha * (v.cab_lp1 - v.cab_lp2);
                    raw_voiced = v.cab_lp2 * 0.42;
                } else if v.timbre == VoiceTimbre::ElectricBass {
                    raw_voiced *= 1.28;
                }

                let declick = if v.age_sec < 0.004 {
                    v.declick_offset * (1.0 - v.age_sec / 0.004)
                } else {
                    0.0
                };
                let sig = (raw_voiced + declick) * ch_vol;
                v.last_mono_out = sig;

                if ch_pan_raw == 64 {
                    let pan = ((v.midi as f32 - 36.0) / 56.0).clamp(0.15, 0.85);
                    sum_l += sig * (1.0 - pan * 0.35);
                    sum_r += sig * (0.65 + pan * 0.35);
                } else {
                    let p = (ch_pan_raw as f32 / 127.0).clamp(0.0, 1.0);
                    let angle = p * std::f32::consts::FRAC_PI_2;
                    sum_l += sig * angle.cos() * 1.25;
                    sum_r += sig * angle.sin() * 1.25;
                }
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

/// Unified real-time safe synthesizer backend trait implemented by both the compiled-in
/// fallback [`BuiltinPianoSynth`] and out-of-process `TSP v1` external adapter bridges.
pub trait SynthBackend: Send + 'static {
    fn note_on_ch(
        &mut self,
        frame_offset: u16,
        channel: u8,
        midi: u8,
        velocity: u8,
        duration_sec: f32,
    );
    #[allow(clippy::too_many_arguments)]
    fn note_on_articulated(
        &mut self,
        frame_offset: u16,
        channel: u8,
        midi: u8,
        velocity: u8,
        duration_sec: f32,
        _glide_semitones: f32,
        _glide_release: bool,
        _glide_delay_ratio: f32,
        _palm_muted: bool,
        _harmonic_pure: bool,
        _vibrato: bool,
    ) {
        self.note_on_ch(frame_offset, channel, midi, velocity, duration_sec);
    }
    fn note_off_ch(&mut self, frame_offset: u16, channel: u8, midi: u8);
    fn program_change(&mut self, frame_offset: u16, channel: u8, program: u8);
    fn control_change(&mut self, frame_offset: u16, channel: u8, controller: u8, value: u8);
    /// 14-bit MIDI Pitch Bend (`0..=16383`, center `8192`) for external TSP adapters.
    fn pitch_bend(&mut self, _frame_offset: u16, _channel: u8, _value_14bit: u16) {}
    fn all_notes_off(&mut self);
    fn render(&mut self, left: &mut [f32], right: &mut [f32]);

    /// Returns `true` if an external adapter process crashed or timed out so `AudioKernel`
    /// can atomically fall back to its pre-allocated built-in piano without allocating.
    fn is_faulted(&self) -> bool {
        false
    }
}

impl SynthBackend for BuiltinPianoSynth {
    fn note_on_ch(
        &mut self,
        _frame_offset: u16,
        channel: u8,
        midi: u8,
        velocity: u8,
        duration_sec: f32,
    ) {
        BuiltinPianoSynth::note_on_ch(self, channel, midi, velocity, duration_sec);
    }

    fn note_on_articulated(
        &mut self,
        _frame_offset: u16,
        channel: u8,
        midi: u8,
        velocity: u8,
        duration_sec: f32,
        glide_semitones: f32,
        glide_release: bool,
        glide_delay_ratio: f32,
        palm_muted: bool,
        harmonic_pure: bool,
        vibrato: bool,
    ) {
        BuiltinPianoSynth::note_on_articulated(
            self,
            channel,
            midi,
            velocity,
            duration_sec,
            glide_semitones,
            glide_release,
            glide_delay_ratio,
            palm_muted,
            harmonic_pure,
            vibrato,
        );
    }

    fn note_off_ch(&mut self, _frame_offset: u16, channel: u8, midi: u8) {
        BuiltinPianoSynth::note_off_ch(self, channel, midi);
    }

    fn program_change(&mut self, _frame_offset: u16, channel: u8, program: u8) {
        BuiltinPianoSynth::program_change(self, channel, program);
    }

    fn control_change(&mut self, _frame_offset: u16, channel: u8, controller: u8, value: u8) {
        BuiltinPianoSynth::control_change(self, channel, controller, value);
    }

    fn all_notes_off(&mut self) {
        BuiltinPianoSynth::all_notes_off(self);
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        BuiltinPianoSynth::render(self, left, right);
    }
}

/// Identifies an external out-of-process `TSP v1` synthesizer adapter executable and target.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct ExternalSynthSpec {
    pub executable: PathBuf,
    pub adapter_id: String,
    pub target: Option<String>,
}

#[derive(Debug, Clone, Copy)]
struct QueuedTspEvent {
    target_frame: u64,
    ev: TspMidiEvent,
}

const REALTIME_TSP_CHUNK_FRAMES: usize = 256;
const REALTIME_TSP_HIGH_WATER_FRAMES: usize = 1536;
const REALTIME_TSP_LOOKAHEAD_FRAMES: u64 = REALTIME_TSP_HIGH_WATER_FRAMES as u64;
const REALTIME_TSP_PCM_RING_FRAMES: usize = 8192;

fn collect_tsp_chunk_events(
    pending: &mut VecDeque<QueuedTspEvent>,
    chunk_start_frame: u64,
    chunk_frames: usize,
    out: &mut Vec<TspMidiEvent>,
) {
    out.clear();
    let chunk_end = chunk_start_frame + chunk_frames as u64;
    let max_offset = chunk_frames.saturating_sub(1) as u64;
    let mut i = 0;
    while i < pending.len() && out.len() < TSP_MAX_EVENTS {
        if pending[i].target_frame < chunk_end {
            if let Some(item) = pending.remove(i) {
                let mut ev = item.ev;
                ev.frame_offset = item
                    .target_frame
                    .saturating_sub(chunk_start_frame)
                    .min(max_offset) as u16;
                out.push(ev);
            }
        } else {
            i += 1;
        }
    }
}

/// Lock-free, non-blocking real-time bridge to an external `TSP v1` adapter process.
///
/// The `cpal` real-time callback thread only pushes `16`-byte timestamped [`QueuedTspEvent`]
/// values into a pre-allocated SPSC ring, pops rendered stereo frames from a pre-allocated PCM
/// SPSC ring, and wakes the pump thread via wait-free [`Thread::unpark`].
/// A dedicated background pump thread preserves exact intra-block and cross-block sample offsets
/// across `ProcessBlock` IPC chunks with the child adapter.
pub struct RealtimeExternalSynthBackend {
    ev_tx: SpscProducer<QueuedTspEvent>,
    pcm_rx: SpscConsumer<(f32, f32)>,
    audio_clock_frames: Arc<AtomicU64>,
    faulted: Arc<AtomicBool>,
    shutdown: Arc<AtomicBool>,
    pump_thread_handle: Thread,
    pump_thread: Option<JoinHandle<()>>,
}

impl RealtimeExternalSynthBackend {
    pub fn spawn(spec: &ExternalSynthSpec, sample_rate: u32) -> anyhow::Result<(Self, String)> {
        Self::spawn_with_env(spec, sample_rate, &[])
    }

    pub fn spawn_with_env(
        spec: &ExternalSynthSpec,
        sample_rate: u32,
        extra_env: &[(&str, &str)],
    ) -> anyhow::Result<(Self, String)> {
        let mut session = TspAdapterSession::spawn_with_env(
            &spec.executable,
            sample_rate,
            spec.target.as_deref(),
            extra_env,
        )?;
        let display_name = session.target_display_name.clone();

        let (ev_tx, ev_rx) = spsc_ring::<QueuedTspEvent>(1024);
        let (pcm_tx, pcm_rx) = spsc_ring::<(f32, f32)>(REALTIME_TSP_PCM_RING_FRAMES);
        let audio_clock_frames = Arc::new(AtomicU64::new(0));
        let faulted = Arc::new(AtomicBool::new(false));
        let shutdown = Arc::new(AtomicBool::new(false));

        // Pre-prime the exact `HIGH_WATER_FRAMES` cushion off-RT so startup callbacks never
        // underrun and `pump_clock_frames - audio_clock_frames == buffered_pcm_frames` from frame 0.
        let mut prime_l = [0.0f32; REALTIME_TSP_CHUNK_FRAMES];
        let mut prime_r = [0.0f32; REALTIME_TSP_CHUNK_FRAMES];
        let prime_chunks = REALTIME_TSP_HIGH_WATER_FRAMES / REALTIME_TSP_CHUNK_FRAMES;
        for _ in 0..prime_chunks {
            if session
                .process_block(
                    &[],
                    REALTIME_TSP_CHUNK_FRAMES,
                    false,
                    &mut prime_l,
                    &mut prime_r,
                )
                .is_ok()
            {
                for i in 0..REALTIME_TSP_CHUNK_FRAMES {
                    let _ = pcm_tx.try_push((prime_l[i], prime_r[i]));
                }
            } else {
                for _ in 0..REALTIME_TSP_CHUNK_FRAMES {
                    let _ = pcm_tx.try_push((0.0, 0.0));
                }
            }
        }

        let pump_faulted = Arc::clone(&faulted);
        let pump_shutdown = Arc::clone(&shutdown);
        let pump_thread = thread::Builder::new()
            .name("tacet-tsp-pump".to_owned())
            .spawn(move || {
                let mut pump_clock_frames: u64 = REALTIME_TSP_HIGH_WATER_FRAMES as u64;
                let mut pending: VecDeque<QueuedTspEvent> =
                    VecDeque::with_capacity(TSP_MAX_EVENTS * 2);
                let mut ev_buf: Vec<TspMidiEvent> = Vec::with_capacity(TSP_MAX_EVENTS);
                let mut l_buf = [0.0f32; REALTIME_TSP_CHUNK_FRAMES];
                let mut r_buf = [0.0f32; REALTIME_TSP_CHUNK_FRAMES];
                while !pump_shutdown.load(Ordering::Acquire) {
                    while let Some(mut q) = ev_rx.try_pop() {
                        if q.ev.kind == TSP_EV_ALL_NOTES_OFF {
                            pending.clear();
                            q.target_frame = pump_clock_frames;
                        }
                        if pending.len() < TSP_MAX_EVENTS * 4 {
                            pending.push_back(q);
                        }
                    }
                    if pcm_tx.len() < REALTIME_TSP_HIGH_WATER_FRAMES
                        && pcm_tx.free() >= REALTIME_TSP_CHUNK_FRAMES
                    {
                        collect_tsp_chunk_events(
                            &mut pending,
                            pump_clock_frames,
                            REALTIME_TSP_CHUNK_FRAMES,
                            &mut ev_buf,
                        );
                        match session.process_block(
                            &ev_buf,
                            REALTIME_TSP_CHUNK_FRAMES,
                            false,
                            &mut l_buf,
                            &mut r_buf,
                        ) {
                            Ok(()) => {
                                for i in 0..REALTIME_TSP_CHUNK_FRAMES {
                                    let _ = pcm_tx.try_push((l_buf[i], r_buf[i]));
                                }
                                pump_clock_frames += REALTIME_TSP_CHUNK_FRAMES as u64;
                            }
                            Err(_) => {
                                pump_faulted.store(true, Ordering::Release);
                                break;
                            }
                        }
                    } else {
                        thread::park_timeout(Duration::from_millis(10));
                    }
                }
            })?;
        let pump_thread_handle = pump_thread.thread().clone();

        Ok((
            Self {
                ev_tx,
                pcm_rx,
                audio_clock_frames,
                faulted,
                shutdown,
                pump_thread_handle,
                pump_thread: Some(pump_thread),
            },
            display_name,
        ))
    }

    fn push_event(&mut self, ev: TspMidiEvent) {
        let target_frame = if ev.kind == TSP_EV_ALL_NOTES_OFF {
            0
        } else {
            self.audio_clock_frames.load(Ordering::Relaxed)
                + ev.frame_offset as u64
                + REALTIME_TSP_LOOKAHEAD_FRAMES
        };
        let _ = self.ev_tx.try_push(QueuedTspEvent { target_frame, ev });
        self.pump_thread_handle.unpark();
    }
}

impl Drop for RealtimeExternalSynthBackend {
    fn drop(&mut self) {
        self.shutdown.store(true, Ordering::Release);
        self.pump_thread_handle.unpark();
        if let Some(handle) = self.pump_thread.take() {
            let _ = handle.join();
        }
    }
}

impl SynthBackend for RealtimeExternalSynthBackend {
    fn note_on_ch(
        &mut self,
        frame_offset: u16,
        channel: u8,
        midi: u8,
        velocity: u8,
        _duration_sec: f32,
    ) {
        self.push_event(TspMidiEvent::note_on(frame_offset, channel, midi, velocity));
    }

    fn note_off_ch(&mut self, frame_offset: u16, channel: u8, midi: u8) {
        self.push_event(TspMidiEvent::note_off(frame_offset, channel, midi));
    }

    fn program_change(&mut self, frame_offset: u16, channel: u8, program: u8) {
        self.push_event(TspMidiEvent::program_change(frame_offset, channel, program));
    }

    fn control_change(&mut self, frame_offset: u16, channel: u8, controller: u8, value: u8) {
        self.push_event(TspMidiEvent::control_change(
            frame_offset,
            channel,
            controller,
            value,
        ));
    }

    fn pitch_bend(&mut self, frame_offset: u16, channel: u8, value_14bit: u16) {
        self.push_event(TspMidiEvent::pitch_bend(frame_offset, channel, value_14bit));
    }

    fn all_notes_off(&mut self) {
        self.push_event(TspMidiEvent::all_notes_off(0));
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let mut popped = 0u64;
        for (l_out, r_out) in left.iter_mut().zip(right.iter_mut()) {
            if let Some((l, r)) = self.pcm_rx.try_pop() {
                *l_out = l;
                *r_out = r;
                popped += 1;
            } else {
                *l_out = 0.0;
                *r_out = 0.0;
            }
        }
        if popped > 0 {
            self.audio_clock_frames.fetch_add(popped, Ordering::Relaxed);
        }
        self.pump_thread_handle.unpark();
    }

    fn is_faulted(&self) -> bool {
        self.faulted.load(Ordering::Acquire)
    }
}

/// Deterministic, lock-step synchronous external `TSP v1` backend used for offline WAV export.
pub struct OfflineExternalSynthBackend {
    session: TspAdapterSession,
    pending_events: Vec<TspMidiEvent>,
    faulted: bool,
}

impl OfflineExternalSynthBackend {
    pub fn spawn(spec: &ExternalSynthSpec, sample_rate: u32) -> anyhow::Result<Self> {
        Self::spawn_with_env(spec, sample_rate, &[])
    }

    pub fn spawn_with_env(
        spec: &ExternalSynthSpec,
        sample_rate: u32,
        extra_env: &[(&str, &str)],
    ) -> anyhow::Result<Self> {
        let session = TspAdapterSession::spawn_with_env(
            &spec.executable,
            sample_rate,
            spec.target.as_deref(),
            extra_env,
        )?;
        Ok(Self {
            session,
            pending_events: Vec::with_capacity(TSP_MAX_EVENTS),
            faulted: false,
        })
    }
}

impl SynthBackend for OfflineExternalSynthBackend {
    fn note_on_ch(
        &mut self,
        frame_offset: u16,
        channel: u8,
        midi: u8,
        velocity: u8,
        _duration_sec: f32,
    ) {
        if self.pending_events.len() < TSP_MAX_EVENTS {
            self.pending_events
                .push(TspMidiEvent::note_on(frame_offset, channel, midi, velocity));
        }
    }

    fn note_off_ch(&mut self, frame_offset: u16, channel: u8, midi: u8) {
        if self.pending_events.len() < TSP_MAX_EVENTS {
            self.pending_events
                .push(TspMidiEvent::note_off(frame_offset, channel, midi));
        }
    }

    fn program_change(&mut self, frame_offset: u16, channel: u8, program: u8) {
        if self.pending_events.len() < TSP_MAX_EVENTS {
            self.pending_events
                .push(TspMidiEvent::program_change(frame_offset, channel, program));
        }
    }

    fn control_change(&mut self, frame_offset: u16, channel: u8, controller: u8, value: u8) {
        if self.pending_events.len() < TSP_MAX_EVENTS {
            self.pending_events.push(TspMidiEvent::control_change(
                frame_offset,
                channel,
                controller,
                value,
            ));
        }
    }

    fn pitch_bend(&mut self, frame_offset: u16, channel: u8, value_14bit: u16) {
        if self.pending_events.len() < TSP_MAX_EVENTS {
            self.pending_events
                .push(TspMidiEvent::pitch_bend(frame_offset, channel, value_14bit));
        }
    }

    fn all_notes_off(&mut self) {
        if self.pending_events.len() < TSP_MAX_EVENTS {
            self.pending_events.push(TspMidiEvent::all_notes_off(0));
        }
    }

    fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        let total = left.len().min(right.len());
        if total == 0 || self.faulted {
            left.fill(0.0);
            right.fill(0.0);
            self.pending_events.clear();
            return;
        }
        let mut offset = 0usize;
        let mut first = true;
        while offset < total {
            let chunk = (total - offset).min(TSP_MAX_FRAMES);
            let evs: &[TspMidiEvent] = if first {
                first = false;
                &self.pending_events
            } else {
                &[]
            };
            if self
                .session
                .process_block(
                    evs,
                    chunk,
                    true,
                    &mut left[offset..offset + chunk],
                    &mut right[offset..offset + chunk],
                )
                .is_err()
            {
                self.faulted = true;
                left[offset..].fill(0.0);
                right[offset..].fill(0.0);
                break;
            }
            offset += chunk;
        }
        self.pending_events.clear();
    }

    fn is_faulted(&self) -> bool {
        self.faulted
    }
}

/// Active synthesizer backend hosted inside the real-time audio kernel.
pub struct ActiveSynth(Box<dyn SynthBackend>);

impl ActiveSynth {
    pub fn new_builtin(sample_rate: u32) -> Self {
        Self(Box::new(BuiltinPianoSynth::new(sample_rate)))
    }

    pub fn from_custom(backend: Box<dyn SynthBackend>) -> Self {
        Self(backend)
    }

    /// Spawns an out-of-process `TSP v1` external adapter wrapped in a lock-free real-time ring.
    pub fn from_realtime_external(
        spec: &ExternalSynthSpec,
        sample_rate: u32,
    ) -> anyhow::Result<(Self, String)> {
        let (backend, name) = RealtimeExternalSynthBackend::spawn(spec, sample_rate)?;
        Ok((Self(Box::new(backend)), name))
    }

    /// Same as [`Self::from_realtime_external`], passing extra environment variables to the child.
    pub fn from_realtime_external_with_env(
        spec: &ExternalSynthSpec,
        sample_rate: u32,
        extra_env: &[(&str, &str)],
    ) -> anyhow::Result<(Self, String)> {
        let (backend, name) =
            RealtimeExternalSynthBackend::spawn_with_env(spec, sample_rate, extra_env)?;
        Ok((Self(Box::new(backend)), name))
    }

    /// Spawns an out-of-process `TSP v1` external adapter for deterministic offline WAV export.
    pub fn from_offline_external(
        spec: &ExternalSynthSpec,
        sample_rate: u32,
    ) -> anyhow::Result<Self> {
        let backend = OfflineExternalSynthBackend::spawn(spec, sample_rate)?;
        Ok(Self(Box::new(backend)))
    }

    /// Same as [`Self::from_offline_external`], passing extra environment variables to the child.
    pub fn from_offline_external_with_env(
        spec: &ExternalSynthSpec,
        sample_rate: u32,
        extra_env: &[(&str, &str)],
    ) -> anyhow::Result<Self> {
        let backend = OfflineExternalSynthBackend::spawn_with_env(spec, sample_rate, extra_env)?;
        Ok(Self(Box::new(backend)))
    }

    pub fn note_on(&mut self, midi: u8, velocity: u8, duration_sec: f32) {
        self.note_on_ch(0, midi, velocity, duration_sec);
    }

    pub fn note_on_ch(&mut self, channel: u8, midi: u8, velocity: u8, duration_sec: f32) {
        self.note_on_at(0, channel, midi, velocity, duration_sec);
    }

    pub fn note_on_at(
        &mut self,
        frame_offset: u16,
        channel: u8,
        midi: u8,
        velocity: u8,
        duration_sec: f32,
    ) {
        self.0
            .note_on_ch(frame_offset, channel, midi, velocity, duration_sec);
    }

    #[allow(clippy::too_many_arguments)]
    pub fn note_on_articulated_at(
        &mut self,
        frame_offset: u16,
        channel: u8,
        midi: u8,
        velocity: u8,
        duration_sec: f32,
        glide_semitones: f32,
        glide_release: bool,
        glide_delay_ratio: f32,
        palm_muted: bool,
        harmonic_pure: bool,
        vibrato: bool,
    ) {
        self.0.note_on_articulated(
            frame_offset,
            channel,
            midi,
            velocity,
            duration_sec,
            glide_semitones,
            glide_release,
            glide_delay_ratio,
            palm_muted,
            harmonic_pure,
            vibrato,
        );
    }

    pub fn pitch_bend_at(&mut self, frame_offset: u16, channel: u8, value_14bit: u16) {
        self.0.pitch_bend(frame_offset, channel, value_14bit);
    }

    pub fn note_off(&mut self, midi: u8) {
        self.note_off_ch(0, midi);
    }

    pub fn note_off_ch(&mut self, channel: u8, midi: u8) {
        self.note_off_at(0, channel, midi);
    }

    pub fn note_off_at(&mut self, frame_offset: u16, channel: u8, midi: u8) {
        self.0.note_off_ch(frame_offset, channel, midi);
    }

    pub fn program_change(&mut self, channel: u8, program: u8) {
        self.program_change_at(0, channel, program);
    }

    pub fn program_change_at(&mut self, frame_offset: u16, channel: u8, program: u8) {
        self.0.program_change(frame_offset, channel, program);
    }

    pub fn control_change(&mut self, channel: u8, controller: u8, value: u8) {
        self.control_change_at(0, channel, controller, value);
    }

    pub fn control_change_at(&mut self, frame_offset: u16, channel: u8, controller: u8, value: u8) {
        self.0
            .control_change(frame_offset, channel, controller, value);
    }

    pub fn all_notes_off(&mut self) {
        self.0.all_notes_off();
    }

    pub fn is_faulted(&self) -> bool {
        self.0.is_faulted()
    }

    pub fn render(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.0.render(left, right);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn realtime_external_synth_preserves_sub_block_frame_offsets() {
        // Simulate a 512-frame audio callback pushing a NoteOff + NoteOn at offset 30 and a
        // second NoteOn at offset 310 (280 samples later, spanning across two 256-frame TSP chunks).
        let base_audio_clock = 0u64;
        let mut pending = VecDeque::new();
        pending.push_back(QueuedTspEvent {
            target_frame: base_audio_clock + 30 + REALTIME_TSP_LOOKAHEAD_FRAMES,
            ev: TspMidiEvent::note_off(30, 0, 76),
        });
        pending.push_back(QueuedTspEvent {
            target_frame: base_audio_clock + 30 + REALTIME_TSP_LOOKAHEAD_FRAMES,
            ev: TspMidiEvent::note_on(30, 0, 76, 100),
        });
        pending.push_back(QueuedTspEvent {
            target_frame: base_audio_clock + 310 + REALTIME_TSP_LOOKAHEAD_FRAMES,
            ev: TspMidiEvent::note_on(310, 0, 79, 96),
        });

        let mut chunk_events = Vec::new();
        let chunk0_start = REALTIME_TSP_LOOKAHEAD_FRAMES;
        collect_tsp_chunk_events(
            &mut pending,
            chunk0_start,
            REALTIME_TSP_CHUNK_FRAMES,
            &mut chunk_events,
        );
        assert_eq!(chunk_events.len(), 2);
        assert_eq!(chunk_events[0].frame_offset, 30);
        assert_eq!(chunk_events[0].kind, tacet_synth_protocol::TSP_EV_NOTE_OFF);
        assert_eq!(chunk_events[1].frame_offset, 30);
        assert_eq!(chunk_events[1].kind, tacet_synth_protocol::TSP_EV_NOTE_ON);
        assert_eq!(pending.len(), 1);

        let chunk1_start = chunk0_start + REALTIME_TSP_CHUNK_FRAMES as u64;
        collect_tsp_chunk_events(
            &mut pending,
            chunk1_start,
            REALTIME_TSP_CHUNK_FRAMES,
            &mut chunk_events,
        );
        assert_eq!(chunk_events.len(), 1);
        assert_eq!(chunk_events[0].frame_offset, 54);
        assert_eq!(chunk_events[0].data1, 79);
        assert!(pending.is_empty());

        // Exact sample spacing across chunk boundary must match original 310 - 30 = 280 samples.
        let abs_ev1 = chunk0_start + 30;
        let abs_ev2 = chunk1_start + chunk_events[0].frame_offset as u64;
        assert_eq!(abs_ev2 - abs_ev1, 280);
    }

    #[test]
    fn builtin_synth_renders_distinct_channel_9_drums_and_hihat_choke() {
        let sr = 44_100u32;
        let rms_of = |midi: u8| -> f32 {
            let mut synth = BuiltinPianoSynth::new(sr);
            synth.note_on_ch(9, midi, 110, 0.25);
            let mut l = vec![0.0f32; 4096];
            let mut r = vec![0.0f32; 4096];
            synth.render(&mut l, &mut r);
            let sum_sq: f32 = l.iter().zip(&r).map(|(a, b)| a * a + b * b).sum();
            (sum_sq / (2.0 * l.len() as f32)).sqrt()
        };
        for midi in [36u8, 38, 41, 42, 45, 46, 48, 49, 51] {
            let rms = rms_of(midi);
            assert!(
                rms > 0.01,
                "GM drum MIDI {midi} on channel 9 must produce audible non-zero RMS (got {rms})"
            );
        }

        // Open hi-hat (46) followed 30ms later by closed hi-hat (42) must choke the ringing tail.
        let mut s_open = BuiltinPianoSynth::new(sr);
        let mut s_choked = BuiltinPianoSynth::new(sr);
        s_open.note_on_ch(9, 46, 110, 0.5);
        s_choked.note_on_ch(9, 46, 110, 0.5);
        let mut l1 = vec![0.0f32; 1323]; // 30ms
        let mut r1 = vec![0.0f32; 1323];
        s_open.render(&mut l1, &mut r1);
        s_choked.render(&mut l1, &mut r1);
        s_choked.note_on_ch(9, 42, 100, 0.1);
        // Advance 120ms so closed hi-hat has decayed and open hi-hat tail differs clearly.
        let mut l_tail_open = vec![0.0f32; 5292];
        let mut r_tail_open = vec![0.0f32; 5292];
        let mut l_tail_choked = vec![0.0f32; 5292];
        let mut r_tail_choked = vec![0.0f32; 5292];
        s_open.render(&mut l_tail_open, &mut r_tail_open);
        s_choked.render(&mut l_tail_choked, &mut r_tail_choked);
        let tail_rms = |buf: &[f32]| -> f32 {
            let slice = &buf[3500..];
            (slice.iter().map(|v| v * v).sum::<f32>() / slice.len() as f32).sqrt()
        };
        assert!(
            tail_rms(&l_tail_open) > tail_rms(&l_tail_choked) * 3.0,
            "closed hi-hat must choke open hi-hat tail (open={} vs choked={})",
            tail_rms(&l_tail_open),
            tail_rms(&l_tail_choked)
        );

        // Compile drum sample score timeline and confirm all events target MIDI channel 9.
        let drum_doc = tacet_ir::ScoreDocument::sample_drum_kit_groove();
        let tl = crate::scheduler::compile_score_timeline(&drum_doc, 0);
        assert!(!tl.events.is_empty());
        assert!(
            tl.events.iter().all(|e| e.channel == 9),
            "every event in sample_drum_kit_groove must route to GM percussion channel 9"
        );
    }
}
