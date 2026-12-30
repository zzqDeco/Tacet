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
    fn note_off_ch(&mut self, frame_offset: u16, channel: u8, midi: u8);
    fn program_change(&mut self, frame_offset: u16, channel: u8, program: u8);
    fn control_change(&mut self, frame_offset: u16, channel: u8, controller: u8, value: u8);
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

    fn note_off_ch(&mut self, _frame_offset: u16, channel: u8, midi: u8) {
        BuiltinPianoSynth::note_off_ch(self, channel, midi);
    }

    fn program_change(&mut self, _frame_offset: u16, _channel: u8, _program: u8) {}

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
}
