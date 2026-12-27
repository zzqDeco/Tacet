use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::Arc;
use std::thread;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream};
use tacet_ir::ScoreDocument;

use crate::scheduler::{compile_score_timeline, CompiledTimeline};
use crate::synth::ActiveSynth;
use crate::DEFAULT_SAMPLE_RATE;

/// Atomic playback cursor snapshot polled at 120 FPS by the GPUI animation loop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaybackSnapshot {
    pub is_playing: bool,
    pub current_quarter_beat: f64,
}

enum AudioCommand {
    PreviewNote {
        midi: u8,
        velocity: u8,
        duration_sec: f32,
    },
    StartTimeline(CompiledTimeline),
    Stop,
    LoadSoundFont(Arc<Vec<u8>>),
    UseBuiltinPiano,
    Shutdown,
}

#[derive(Default)]
pub(crate) struct SharedClock {
    playing: AtomicBool,
    beat_bits: AtomicU64,
    pub(crate) metronome: AtomicBool,
}

impl SharedClock {
    fn set(&self, playing: bool, beat: f64) {
        self.beat_bits.store(beat.to_bits(), Ordering::Relaxed);
        self.playing.store(playing, Ordering::Release);
    }

    pub(crate) fn snapshot(&self) -> PlaybackSnapshot {
        let is_playing = self.playing.load(Ordering::Acquire);
        let current_quarter_beat = f64::from_bits(self.beat_bits.load(Ordering::Relaxed));
        PlaybackSnapshot {
            is_playing,
            current_quarter_beat,
        }
    }
}

#[derive(Default)]
struct ClickOsc {
    remaining: usize,
    phase: f32,
    freq: f32,
    total: usize,
}

impl ClickOsc {
    fn trigger(&mut self, sample_rate: u32, downbeat: bool) {
        self.freq = if downbeat { 1320.0 } else { 880.0 };
        self.total = ((sample_rate as f32) * 0.032) as usize;
        self.remaining = self.total;
        self.phase = 0.0;
    }

    fn mix_into(&mut self, left: &mut [f32], right: &mut [f32], sample_rate: u32) {
        if self.remaining == 0 {
            return;
        }
        let dt = 1.0 / (sample_rate.max(8_000) as f32);
        let tau = std::f32::consts::TAU;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            if self.remaining == 0 {
                break;
            }
            let env = (self.remaining as f32) / (self.total.max(1) as f32);
            let env = env * env * 0.28;
            let s = (self.phase * tau).sin() * env;
            self.phase = (self.phase + self.freq * dt) % 1.0;
            *l = (*l + s).clamp(-1.0, 1.0);
            *r = (*r + s).clamp(-1.0, 1.0);
            self.remaining -= 1;
        }
    }
}

pub(crate) struct AudioKernel {
    pub(crate) sample_rate: u32,
    pub(crate) synth: ActiveSynth,
    pub(crate) timeline: Option<CompiledTimeline>,
    next_event_idx: usize,
    current_beat: f64,
    last_click_key: Option<(usize, i64)>,
    click: ClickOsc,
    #[cfg(test)]
    pub(crate) click_events: Vec<(f64, bool)>,
    active_note_offs: Vec<(f64, u8)>,
    pub(crate) clock: Arc<SharedClock>,
    pub(crate) left_scratch: Vec<f32>,
    pub(crate) right_scratch: Vec<f32>,
}

impl AudioKernel {
    pub(crate) fn new(sample_rate: u32, clock: Arc<SharedClock>) -> Self {
        Self {
            sample_rate: sample_rate.max(8_000),
            synth: ActiveSynth::new_builtin(sample_rate),
            timeline: None,
            next_event_idx: 0,
            current_beat: 0.0,
            last_click_key: None,
            click: ClickOsc::default(),
            #[cfg(test)]
            click_events: Vec::new(),
            active_note_offs: Vec::with_capacity(64),
            clock,
            left_scratch: vec![0.0; 2048],
            right_scratch: vec![0.0; 2048],
        }
    }

    pub(crate) fn start_timeline(&mut self, tl: CompiledTimeline) {
        self.synth.all_notes_off();
        self.active_note_offs.clear();
        self.current_beat = 0.0;
        self.last_click_key = None;
        #[cfg(test)]
        self.click_events.clear();
        self.next_event_idx = 0;
        self.clock.set(true, tl.start_beat);
        self.timeline = Some(tl);
    }

    fn drain_commands(&mut self, rx: &Receiver<AudioCommand>) -> bool {
        while let Ok(cmd) = rx.try_recv() {
            match cmd {
                AudioCommand::PreviewNote {
                    midi,
                    velocity,
                    duration_sec,
                } => {
                    self.synth.note_on(midi, velocity, duration_sec);
                }
                AudioCommand::StartTimeline(tl) => {
                    self.start_timeline(tl);
                }
                AudioCommand::Stop => {
                    self.timeline = None;
                    self.active_note_offs.clear();
                    self.last_click_key = None;
                    self.synth.all_notes_off();
                    self.clock
                        .set(false, self.clock.snapshot().current_quarter_beat);
                }
                AudioCommand::LoadSoundFont(bytes) => {
                    if let Ok(sf_synth) =
                        ActiveSynth::from_soundfont_bytes(&bytes, self.sample_rate)
                    {
                        self.synth = sf_synth;
                    }
                }
                AudioCommand::UseBuiltinPiano => {
                    self.synth = ActiveSynth::new_builtin(self.sample_rate);
                }
                AudioCommand::Shutdown => return false,
            }
        }
        true
    }

    fn advance_timeline(&mut self, frames: usize) {
        let Some(tl) = &self.timeline else {
            return;
        };
        let (seg_idx, seg_bpm, seg_start, seg_beat_unit) = tl
            .segment_for_timeline_beat(self.current_beat)
            .map(|(idx, seg)| {
                (
                    idx,
                    seg.bpm.max(30.0),
                    seg.timeline_start_beat,
                    seg.beat_unit_quarters.max(0.125),
                )
            })
            .unwrap_or((0, tl.bpm.max(30.0), 0.0, 1.0));
        let beats_per_sec = seg_bpm / 60.0;
        let delta_beats = (frames as f64 / self.sample_rate as f64) * beats_per_sec;
        let next_beat = self.current_beat + delta_beats;

        // Trigger metronome woodblock click aligned to each segment's actual meter & beat unit.
        if self.clock.metronome.load(Ordering::Relaxed) && self.current_beat < tl.total_beats - 1e-6
        {
            let local_offset = (self.current_beat - seg_start).max(0.0);
            let local_click_idx = ((local_offset + 1e-6) / seg_beat_unit).floor() as i64;
            let key = (seg_idx, local_click_idx);
            if self.last_click_key != Some(key) {
                self.last_click_key = Some(key);
                let downbeat = local_click_idx == 0;
                self.click.trigger(self.sample_rate, downbeat);
                #[cfg(test)]
                self.click_events.push((self.current_beat, downbeat));
            }
        }

        // Release notes whose duration ended within this block.
        let mut idx = 0;
        while idx < self.active_note_offs.len() {
            if self.active_note_offs[idx].0 <= next_beat {
                let (_, midi) = self.active_note_offs.swap_remove(idx);
                self.synth.note_off(midi);
            } else {
                idx += 1;
            }
        }

        // Trigger scheduled notes starting within this block.
        while let Some(ev) = tl.events.get(self.next_event_idx) {
            if ev.start_beat <= next_beat {
                let ev_bpm = tl
                    .segment_for_timeline_beat(ev.start_beat)
                    .map(|(_, s)| s.bpm.max(30.0))
                    .unwrap_or(seg_bpm);
                let dur_sec = (ev.duration_beats / (ev_bpm / 60.0)) as f32;
                self.synth.note_on(ev.midi, ev.velocity, dur_sec);
                self.active_note_offs
                    .push((ev.start_beat + ev.duration_beats, ev.midi));
                self.next_event_idx += 1;
            } else {
                break;
            }
        }

        let tl_start = tl.start_beat;
        let tl_end = tl.total_beats + 0.15;
        let score_beat = tl.score_beat_for_timeline_beat(next_beat);
        self.current_beat = next_beat;
        if self.current_beat >= tl_end {
            self.timeline = None;
            self.active_note_offs.clear();
            self.last_click_key = None;
            self.synth.all_notes_off();
            self.clock.set(false, tl_start);
        } else {
            self.clock.set(true, score_beat);
        }
    }

    pub(crate) fn render_block(&mut self, frames: usize) -> (&[f32], &[f32]) {
        let n = frames.min(self.left_scratch.len());
        self.advance_timeline(n);
        self.synth
            .render(&mut self.left_scratch[..n], &mut self.right_scratch[..n]);
        self.click.mix_into(
            &mut self.left_scratch[..n],
            &mut self.right_scratch[..n],
            self.sample_rate,
        );
        (&self.left_scratch[..n], &self.right_scratch[..n])
    }
}

/// Real-time audio playback & note-scrubbing engine.
/// Automatically degrades to a headless silent-clock fallback on CI runners without audio devices.
pub struct AudioEngine {
    tx: Sender<AudioCommand>,
    clock: Arc<SharedClock>,
    _stream: Option<Stream>,
    pub backend_label: String,
}

impl AudioEngine {
    /// Initializes hardware audio output via `cpal`, or falls back gracefully to a headless silent clock.
    pub fn new() -> Self {
        Self::new_with_hardware_preference(true)
    }

    /// Initializes the headless silent-clock mode directly (useful for deterministic CI tests).
    pub fn new_headless() -> Self {
        Self::new_with_hardware_preference(false)
    }

    fn new_with_hardware_preference(try_hardware: bool) -> Self {
        let clock = Arc::new(SharedClock::default());

        if try_hardware {
            if let Some((stream, tx, label)) = try_open_cpal_stream(clock.clone()) {
                return Self {
                    tx,
                    clock,
                    _stream: Some(stream),
                    backend_label: label,
                };
            }
        }

        // Graceful headless fallback: lightweight clock thread drives timeline state without panicking.
        let (tx, rx) = mpsc::channel();
        let fallback_clock = clock.clone();
        thread::spawn(move || {
            let mut kernel = AudioKernel::new(DEFAULT_SAMPLE_RATE, fallback_clock);
            let mut last = Instant::now();
            loop {
                if !kernel.drain_commands(&rx) {
                    break;
                }
                let now = Instant::now();
                let elapsed = now.saturating_duration_since(last).as_secs_f64();
                last = now;
                let frames = ((elapsed * DEFAULT_SAMPLE_RATE as f64) as usize).clamp(1, 2048);
                kernel.advance_timeline(frames);
                thread::sleep(Duration::from_millis(12));
            }
        });

        Self {
            tx,
            clock,
            _stream: None,
            backend_label: "Headless Silent Clock".to_owned(),
        }
    }

    /// Immediately plays a brief piano preview tone when typing or selecting a note.
    pub fn preview_note(&self, midi: u8) {
        let _ = self.tx.send(AudioCommand::PreviewNote {
            midi,
            velocity: 92,
            duration_sec: 0.32,
        });
    }

    /// Compiles and starts playback of `doc` from `start_measure_idx`.
    pub fn play_score(&self, doc: &ScoreDocument, start_measure_idx: usize) {
        let timeline = compile_score_timeline(doc, start_measure_idx);
        self.clock.set(true, timeline.start_beat);
        let _ = self.tx.send(AudioCommand::StartTimeline(timeline));
    }

    /// Stops active score playback and releases all voices.
    pub fn stop(&self) {
        let beat = self.clock.snapshot().current_quarter_beat;
        self.clock.set(false, beat);
        let _ = self.tx.send(AudioCommand::Stop);
    }

    /// Hot-swaps the synthesizer backend to a custom `.sf2` SoundFont buffer via `rustysynth`.
    pub fn load_soundfont(&self, sf2_bytes: Vec<u8>) {
        let _ = self
            .tx
            .send(AudioCommand::LoadSoundFont(Arc::new(sf2_bytes)));
    }

    /// Reverts back to the built-in 24-voice acoustic piano synthesizer.
    pub fn reset_builtin_piano(&self) {
        let _ = self.tx.send(AudioCommand::UseBuiltinPiano);
    }

    /// Enables or disables the zero-allocation woodblock metronome click during playback.
    pub fn set_metronome(&self, enabled: bool) {
        self.clock.metronome.store(enabled, Ordering::Relaxed);
    }

    pub fn metronome_enabled(&self) -> bool {
        self.clock.metronome.load(Ordering::Relaxed)
    }

    /// Lock-free atomic read of playback status and current beat position.
    pub fn playback_snapshot(&self) -> PlaybackSnapshot {
        self.clock.snapshot()
    }
}

impl Default for AudioEngine {
    fn default() -> Self {
        Self::new()
    }
}

impl Drop for AudioEngine {
    fn drop(&mut self) {
        let _ = self.tx.send(AudioCommand::Shutdown);
    }
}

fn try_open_cpal_stream(clock: Arc<SharedClock>) -> Option<(Stream, Sender<AudioCommand>, String)> {
    let host = cpal::default_host();
    let device = host.default_output_device()?;
    let supported = device.default_output_config().ok()?;
    let sample_rate = supported.sample_rate();
    let channels = supported.channels() as usize;
    let sample_format = supported.sample_format();
    let config: cpal::StreamConfig = supported.into();

    let (tx, rx) = mpsc::channel();
    let mut kernel = AudioKernel::new(sample_rate, clock);

    let err_fn = |_err| {};
    let stream = match sample_format {
        SampleFormat::F32 => device.build_output_stream(
            config,
            move |data: &mut [f32], _| {
                kernel.drain_commands(&rx);
                let total_frames = data.len() / channels.max(1);
                let mut frame_offset = 0;
                while frame_offset < total_frames {
                    let chunk = (total_frames - frame_offset).min(2048);
                    let (left, right) = kernel.render_block(chunk);
                    for i in 0..chunk {
                        let base = (frame_offset + i) * channels;
                        if channels >= 2 {
                            data[base] = left[i];
                            data[base + 1] = right[i];
                            for ch in 2..channels {
                                data[base + ch] = 0.0;
                            }
                        } else if channels == 1 {
                            data[base] = (left[i] + right[i]) * 0.5;
                        }
                    }
                    frame_offset += chunk;
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::I16 => device.build_output_stream(
            config,
            move |data: &mut [i16], _| {
                kernel.drain_commands(&rx);
                let total_frames = data.len() / channels.max(1);
                let mut frame_offset = 0;
                while frame_offset < total_frames {
                    let chunk = (total_frames - frame_offset).min(2048);
                    let (left, right) = kernel.render_block(chunk);
                    for i in 0..chunk {
                        let base = (frame_offset + i) * channels;
                        let l_i16 = (left[i].clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                        let r_i16 = (right[i].clamp(-1.0, 1.0) * i16::MAX as f32) as i16;
                        if channels >= 2 {
                            data[base] = l_i16;
                            data[base + 1] = r_i16;
                        } else if channels == 1 {
                            data[base] = ((l_i16 as i32 + r_i16 as i32) / 2) as i16;
                        }
                    }
                    frame_offset += chunk;
                }
            },
            err_fn,
            None,
        ),
        SampleFormat::U16 => device.build_output_stream(
            config,
            move |data: &mut [u16], _| {
                kernel.drain_commands(&rx);
                let total_frames = data.len() / channels.max(1);
                let mut frame_offset = 0;
                while frame_offset < total_frames {
                    let chunk = (total_frames - frame_offset).min(2048);
                    let (left, right) = kernel.render_block(chunk);
                    for i in 0..chunk {
                        let base = (frame_offset + i) * channels;
                        let to_u16 = |s: f32| -> u16 {
                            ((s.clamp(-1.0, 1.0) * 0.5 + 0.5) * u16::MAX as f32) as u16
                        };
                        if channels >= 2 {
                            data[base] = to_u16(left[i]);
                            data[base + 1] = to_u16(right[i]);
                        } else if channels == 1 {
                            data[base] = to_u16((left[i] + right[i]) * 0.5);
                        }
                    }
                    frame_offset += chunk;
                }
            },
            err_fn,
            None,
        ),
        _ => return None,
    }
    .ok()?;

    stream.play().ok()?;
    let label = format!("Built-in Piano ({sample_rate}Hz)");
    Some((stream, tx, label))
}
