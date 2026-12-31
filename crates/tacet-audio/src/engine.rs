use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::mpsc::{self, Sender, SyncSender};
use std::sync::{Arc, Mutex};
use std::thread;
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use cpal::{SampleFormat, Stream};
use tacet_ir::ScoreDocument;

use crate::midi::MidiOutputBridge;
use crate::scheduler::{
    compile_score_timeline, compile_score_timeline_with_options, CompiledTimeline, PlaybackOptions,
};
use crate::spsc::{spsc_ring, SpscConsumer, SpscProducer};
use crate::synth::{ActiveSynth, ExternalSynthSpec};
use crate::DEFAULT_SAMPLE_RATE;

/// Lock-free MIDI output message dispatched from the real-time audio kernel to a dedicated MIDI thread.
#[derive(Debug, Clone, Copy)]
pub(crate) enum MidiOutMsg {
    NoteOn {
        ch: u8,
        midi: u8,
        vel: u8,
        auto_off_ms: u16,
    },
    NoteOff {
        ch: u8,
        midi: u8,
    },
    ProgramChange {
        ch: u8,
        program: u8,
    },
    ControlChange {
        ch: u8,
        cc: u8,
        val: u8,
    },
    PitchBend {
        ch: u8,
        value_14bit: u16,
    },
    AllNotesOff,
}

enum MidiOutControl {
    Connect(Option<String>),
    Shutdown,
}

/// Atomic playback cursor snapshot polled at 120 FPS by the GPUI animation loop.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct PlaybackSnapshot {
    pub is_playing: bool,
    pub current_quarter_beat: f64,
}

enum AudioCommand {
    PreviewNote {
        channel: u8,
        program: u8,
        midi: u8,
        velocity: u8,
        duration_sec: f32,
    },
    StartTimeline(u64, Box<CompiledTimeline>),
    HotSwapTimeline(Box<CompiledTimeline>),
    Stop(u64),
    SwapSynth(ActiveSynth),
    Shutdown,
}

/// Heap-owning audio state retired from the real-time callback and dropped safely off the RT thread.
#[allow(dead_code)]
pub(crate) enum RetiredAudioPayload {
    Synth(ActiveSynth),
    Timeline(Box<CompiledTimeline>),
}

pub(crate) struct SharedClock {
    playing: AtomicBool,
    beat_bits: AtomicU64,
    epoch: AtomicU64,
    pub(crate) metronome: AtomicBool,
    pub(crate) loop_enabled: AtomicBool,
    speed_bits: AtomicU64,
    stream_error: AtomicBool,
    adapter_fault: AtomicBool,
}

impl Default for SharedClock {
    fn default() -> Self {
        Self {
            playing: AtomicBool::new(false),
            beat_bits: AtomicU64::new(0.0_f64.to_bits()),
            epoch: AtomicU64::new(0),
            metronome: AtomicBool::new(false),
            loop_enabled: AtomicBool::new(false),
            speed_bits: AtomicU64::new(1.0_f64.to_bits()),
            stream_error: AtomicBool::new(false),
            adapter_fault: AtomicBool::new(false),
        }
    }
}

impl SharedClock {
    pub(crate) fn set_playback_speed(&self, ratio: f64) {
        let clamped = if ratio.is_finite() {
            ratio.clamp(0.25, 2.0)
        } else {
            1.0
        };
        self.speed_bits.store(clamped.to_bits(), Ordering::Relaxed);
    }

    pub(crate) fn playback_speed(&self) -> f64 {
        let v = f64::from_bits(self.speed_bits.load(Ordering::Relaxed));
        if v.is_finite() && (0.25..=2.0).contains(&v) {
            v
        } else {
            1.0
        }
    }
    fn next_epoch(&self) -> u64 {
        self.epoch.fetch_add(1, Ordering::AcqRel) + 1
    }

    fn current_epoch(&self) -> u64 {
        self.epoch.load(Ordering::Acquire)
    }

    fn set(&self, playing: bool, beat: f64) {
        self.beat_bits.store(beat.to_bits(), Ordering::Relaxed);
        self.playing.store(playing, Ordering::Release);
    }

    fn set_if_epoch(&self, expected_epoch: u64, playing: bool, beat: f64) {
        if self.epoch.load(Ordering::Acquire) == expected_epoch {
            self.beat_bits.store(beat.to_bits(), Ordering::Relaxed);
            if self.epoch.load(Ordering::Acquire) == expected_epoch {
                self.playing.store(playing, Ordering::Release);
            }
        }
    }

    pub(crate) fn mark_stream_error(&self) -> bool {
        self.stream_error.swap(true, Ordering::Relaxed)
    }

    pub(crate) fn has_stream_error(&self) -> bool {
        self.stream_error.load(Ordering::Relaxed)
    }

    pub(crate) fn mark_adapter_fault(&self) {
        self.adapter_fault.store(true, Ordering::Release);
    }

    pub(crate) fn take_adapter_fault(&self) -> bool {
        self.adapter_fault.swap(false, Ordering::AcqRel)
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

#[derive(Debug, Clone, Copy)]
struct ActivePitchGlide {
    active: bool,
    start_beat: f64,
    duration_beats: f64,
    delay_ratio: f32,
    semitones: f32,
    release: bool,
    range_semitones: f32,
    last_sent_14bit: u16,
}

impl Default for ActivePitchGlide {
    fn default() -> Self {
        Self {
            active: false,
            start_beat: 0.0,
            duration_beats: 0.0,
            delay_ratio: 0.0,
            semitones: 0.0,
            release: false,
            range_semitones: 2.0,
            last_sent_14bit: 8192,
        }
    }
}

pub(crate) struct AudioKernel {
    pub(crate) sample_rate: u32,
    pub(crate) synth: ActiveSynth,
    /// Pre-allocated zero-dependency fallback piano swapped in atomically (zero RT allocation)
    /// whenever an external TSP adapter process crashes or times out mid-playback.
    fallback_builtin: Option<ActiveSynth>,
    pub(crate) timeline: Option<Box<CompiledTimeline>>,
    timeline_epoch: u64,
    next_event_idx: usize,
    next_cc_idx: usize,
    current_beat: f64,
    last_click_key: Option<(usize, i64)>,
    click: ClickOsc,
    #[cfg(test)]
    pub(crate) click_events: Vec<(f64, bool)>,
    /// Fixed-size, zero-allocation scheduled note-off table for timeline playback.
    active_note_offs: [(f64, u8, u8); 256],
    active_note_offs_len: usize,
    /// Fixed-size, zero-allocation countdown table for `PreviewNote` auto-release (ensures
    /// `.sf2` SoundFont voices always receive `note_off_ch` after `duration_sec`).
    preview_note_offs: [(u32, u8, u8); 32],
    preview_note_offs_len: usize,
    /// Fixed-size, zero-allocation per-channel pitch-bend glide state for external TSP & MIDI out.
    active_pitch_glides: [ActivePitchGlide; 16],
    ch_bend_range: [u8; 16],
    last_program_per_ch: [u8; 16],
    midi_out_tx: Option<SyncSender<MidiOutMsg>>,
    retired_tx: Option<SpscProducer<RetiredAudioPayload>>,
    pub(crate) clock: Arc<SharedClock>,
    pub(crate) left_scratch: Vec<f32>,
    pub(crate) right_scratch: Vec<f32>,
}

impl AudioKernel {
    pub(crate) fn new(sample_rate: u32, clock: Arc<SharedClock>) -> Self {
        Self::new_with_channels(sample_rate, clock, None, None)
    }

    pub(crate) fn new_with_channels(
        sample_rate: u32,
        clock: Arc<SharedClock>,
        midi_out_tx: Option<SyncSender<MidiOutMsg>>,
        retired_tx: Option<SpscProducer<RetiredAudioPayload>>,
    ) -> Self {
        Self {
            sample_rate: sample_rate.max(8_000),
            synth: ActiveSynth::new_builtin(sample_rate),
            fallback_builtin: Some(ActiveSynth::new_builtin(sample_rate)),
            timeline: None,
            timeline_epoch: 0,
            next_event_idx: 0,
            next_cc_idx: 0,
            current_beat: 0.0,
            last_click_key: None,
            click: ClickOsc::default(),
            #[cfg(test)]
            click_events: Vec::new(),
            active_note_offs: [(0.0, 0, 0); 256],
            active_note_offs_len: 0,
            preview_note_offs: [(0, 0, 0); 32],
            preview_note_offs_len: 0,
            active_pitch_glides: [ActivePitchGlide::default(); 16],
            ch_bend_range: [2; 16],
            last_program_per_ch: [255; 16],
            midi_out_tx,
            retired_tx,
            clock,
            left_scratch: vec![0.0; 2048],
            right_scratch: vec![0.0; 2048],
        }
    }

    #[inline]
    fn emit_midi_out(&self, msg: MidiOutMsg) {
        if let Some(tx) = &self.midi_out_tx {
            let _ = tx.try_send(msg);
        }
    }

    #[inline]
    fn retire_timeline(&mut self, next: Option<Box<CompiledTimeline>>) {
        let old = std::mem::replace(&mut self.timeline, next);
        if let Some(old_tl) = old {
            if let Some(tx) = &self.retired_tx {
                let _ = tx.try_push(RetiredAudioPayload::Timeline(old_tl));
            }
        }
    }

    #[inline]
    fn retire_synth(&mut self, next: ActiveSynth) {
        let old = std::mem::replace(&mut self.synth, next);
        if let Some(tx) = &self.retired_tx {
            let _ = tx.try_push(RetiredAudioPayload::Synth(old));
        }
    }

    #[cfg(test)]
    pub(crate) fn set_synth_for_test(&mut self, next: ActiveSynth) {
        self.synth = next;
    }

    /// Zero-allocation RT guard: if an active external TSP adapter process faults or crashes,
    /// immediately swaps in the pre-allocated built-in piano and retires the dead backend off-RT.
    #[inline]
    fn recover_if_synth_faulted(&mut self) {
        if self.synth.is_faulted() {
            if let Some(fallback) = self.fallback_builtin.take() {
                self.retire_synth(fallback);
            }
            self.last_program_per_ch = [255; 16];
            self.clock.mark_adapter_fault();
        }
    }

    fn reset_all_pitch_bends(&mut self) {
        for ch in 0u8..16 {
            let slot = &mut self.active_pitch_glides[ch as usize];
            if slot.active || slot.last_sent_14bit != 8192 {
                slot.active = false;
                slot.last_sent_14bit = 8192;
                self.synth.pitch_bend_at(0, ch, 8192);
                self.emit_midi_out(MidiOutMsg::PitchBend {
                    ch,
                    value_14bit: 8192,
                });
            }
        }
    }

    pub(crate) fn start_timeline(&mut self, tl: CompiledTimeline) {
        let epoch = self.clock.next_epoch();
        self.start_timeline_boxed(epoch, Box::new(tl));
    }

    pub(crate) fn start_timeline_boxed(&mut self, epoch: u64, tl: Box<CompiledTimeline>) {
        if self.clock.current_epoch() != epoch {
            self.retire_timeline(Some(tl));
            self.retire_timeline(None);
            return;
        }
        self.timeline_epoch = epoch;
        self.reset_all_pitch_bends();
        self.ch_bend_range = [2; 16];
        self.synth.all_notes_off();
        self.emit_midi_out(MidiOutMsg::AllNotesOff);
        self.active_note_offs_len = 0;
        self.preview_note_offs_len = 0;
        self.last_program_per_ch = [255; 16];
        self.current_beat = 0.0;
        self.last_click_key = None;
        #[cfg(test)]
        self.click_events.clear();
        self.next_event_idx = 0;
        self.next_cc_idx = 0;
        self.clock.set_if_epoch(epoch, true, tl.start_beat);
        self.retire_timeline(Some(tl));
    }

    /// Seamlessly hot-swaps a recompiled timeline mid-playback (e.g. live Solo / Mute / Volume / Pan)
    /// without interrupting the playhead cursor or allocating on the RT thread.
    pub(crate) fn hot_swap_timeline_boxed(&mut self, next_tl: Box<CompiledTimeline>) {
        if self.timeline.is_none() {
            self.retire_timeline(Some(next_tl));
            self.retire_timeline(None);
            return;
        }
        let mut audible_mask = 0u16;
        for ev in &next_tl.events {
            audible_mask |= 1u16 << (ev.channel.min(15));
        }
        for cc in &next_tl.control_events {
            if cc.beat <= 1e-4 && (cc.controller == 7 || cc.controller == 10) {
                audible_mask |= 1u16 << (cc.channel.min(15));
                self.synth
                    .control_change_at(0, cc.channel, cc.controller, cc.value);
                self.emit_midi_out(MidiOutMsg::ControlChange {
                    ch: cc.channel,
                    cc: cc.controller,
                    val: cc.value,
                });
            }
        }
        // Immediately release currently ringing notes on any channel that just became muted.
        let mut i = 0usize;
        while i < self.active_note_offs_len {
            let (_, ch, midi) = self.active_note_offs[i];
            if (audible_mask & (1u16 << ch.min(15))) == 0 {
                self.active_note_offs_len -= 1;
                self.active_note_offs[i] = self.active_note_offs[self.active_note_offs_len];
                self.synth.note_off_at(0, ch, midi);
                self.emit_midi_out(MidiOutMsg::NoteOff { ch, midi });
            } else {
                i += 1;
            }
        }
        let clamped_beat = self.current_beat.min(next_tl.total_beats);
        self.current_beat = clamped_beat;
        self.next_event_idx = next_tl
            .events
            .partition_point(|e| e.start_beat < clamped_beat);
        self.next_cc_idx = next_tl
            .control_events
            .partition_point(|c| c.beat <= clamped_beat);
        self.retire_timeline(Some(next_tl));
    }

    pub(crate) fn trigger_preview_note(
        &mut self,
        channel: u8,
        program: u8,
        midi: u8,
        velocity: u8,
        duration_sec: f32,
    ) {
        let ch = channel.min(15);
        if self.last_program_per_ch[ch as usize] != program {
            self.last_program_per_ch[ch as usize] = program;
            self.synth.program_change(ch, program);
            self.emit_midi_out(MidiOutMsg::ProgramChange { ch, program });
        }
        let release_frames =
            ((duration_sec.clamp(0.05, 4.0) * (self.sample_rate as f32)) as u32).max(1);
        let mut updated_existing = false;
        for slot in &mut self.preview_note_offs[..self.preview_note_offs_len] {
            if slot.1 == ch && slot.2 == midi {
                self.synth.note_off_ch(ch, midi);
                slot.0 = release_frames;
                updated_existing = true;
                break;
            }
        }
        if !updated_existing {
            if self.preview_note_offs_len >= self.preview_note_offs.len() {
                let (_, old_ch, old_midi) = self.preview_note_offs[0];
                self.synth.note_off_ch(old_ch, old_midi);
                self.preview_note_offs[0] = (release_frames, ch, midi);
            } else {
                self.preview_note_offs[self.preview_note_offs_len] = (release_frames, ch, midi);
                self.preview_note_offs_len += 1;
            }
        }
        self.synth.note_on_ch(ch, midi, velocity, duration_sec);
        self.emit_midi_out(MidiOutMsg::NoteOn {
            ch,
            midi,
            vel: velocity,
            auto_off_ms: (duration_sec * 1000.0).clamp(50.0, 2000.0) as u16,
        });
    }

    pub(crate) fn advance_preview_note_offs(&mut self, frames: usize) {
        let step = frames.min(u32::MAX as usize) as u32;
        let mut i = 0;
        while i < self.preview_note_offs_len {
            let rem = self.preview_note_offs[i].0.saturating_sub(step);
            if rem == 0 {
                let (_, ch, midi) = self.preview_note_offs[i];
                self.preview_note_offs_len -= 1;
                self.preview_note_offs[i] = self.preview_note_offs[self.preview_note_offs_len];
                self.synth.note_off_ch(ch, midi);
            } else {
                self.preview_note_offs[i].0 = rem;
                i += 1;
            }
        }
    }

    fn drain_commands(&mut self, rx: &SpscConsumer<AudioCommand>) -> bool {
        while let Some(cmd) = rx.try_pop() {
            match cmd {
                AudioCommand::PreviewNote {
                    channel,
                    program,
                    midi,
                    velocity,
                    duration_sec,
                } => {
                    self.trigger_preview_note(channel, program, midi, velocity, duration_sec);
                }
                AudioCommand::StartTimeline(epoch, tl) => {
                    self.start_timeline_boxed(epoch, tl);
                }
                AudioCommand::HotSwapTimeline(tl) => {
                    self.hot_swap_timeline_boxed(tl);
                }
                AudioCommand::Stop(stop_epoch) => {
                    if self.clock.current_epoch() == stop_epoch {
                        self.retire_timeline(None);
                        self.active_note_offs_len = 0;
                        self.preview_note_offs_len = 0;
                        self.last_click_key = None;
                        self.reset_all_pitch_bends();
                        self.synth.all_notes_off();
                        self.emit_midi_out(MidiOutMsg::AllNotesOff);
                        self.clock.set_if_epoch(
                            stop_epoch,
                            false,
                            self.clock.snapshot().current_quarter_beat,
                        );
                    }
                }
                AudioCommand::SwapSynth(next_synth) => {
                    self.retire_synth(next_synth);
                    self.preview_note_offs_len = 0;
                    self.last_program_per_ch = [255; 16];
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
        let speed = self.clock.playback_speed();
        let (seg_idx, seg_bpm, seg_start, seg_beat_unit, seg_is_count_in) = tl
            .segment_for_timeline_beat(self.current_beat)
            .map(|(idx, seg)| {
                (
                    idx,
                    seg.bpm_at_offset(self.current_beat - seg.timeline_start_beat)
                        .max(30.0),
                    seg.timeline_start_beat,
                    seg.beat_unit_quarters.max(0.125),
                    seg.is_count_in,
                )
            })
            .unwrap_or((0, tl.bpm.max(30.0), 0.0, 1.0, false));
        let beats_per_sec = (seg_bpm * speed).max(15.0) / 60.0;
        let delta_beats = (frames as f64 / self.sample_rate as f64) * beats_per_sec;
        let next_beat = self.current_beat + delta_beats;

        // Trigger metronome woodblock click aligned to each segment's actual meter & beat unit
        // (always active during a leading count-in bar so the player hears the preparation clicks).
        if (seg_is_count_in || self.clock.metronome.load(Ordering::Relaxed))
            && self.current_beat < tl.total_beats - 1e-6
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

        // Release notes whose duration ended within this block (sample-accurate offset).
        let frame_offset_for = |beat: f64| -> u16 {
            if delta_beats <= 1e-9 || frames <= 1 {
                0
            } else {
                let frac = ((beat - self.current_beat) / delta_beats).clamp(0.0, 1.0);
                (frac * (frames.saturating_sub(1) as f64)).round() as u16
            }
        };

        let mut idx = 0;
        while idx < self.active_note_offs_len {
            if self.active_note_offs[idx].0 <= next_beat {
                let (end_beat, ch, midi) = self.active_note_offs[idx];
                self.active_note_offs_len -= 1;
                self.active_note_offs[idx] = self.active_note_offs[self.active_note_offs_len];
                self.synth.note_off_at(frame_offset_for(end_beat), ch, midi);
                self.emit_midi_out(MidiOutMsg::NoteOff { ch, midi });
            } else {
                idx += 1;
            }
        }

        // Emit scheduled MIDI Control Changes (e.g. CC64 sustain pedal).
        while let Some(cc_ev) = tl.control_events.get(self.next_cc_idx) {
            if cc_ev.beat <= next_beat {
                self.synth.control_change_at(
                    frame_offset_for(cc_ev.beat),
                    cc_ev.channel,
                    cc_ev.controller,
                    cc_ev.value,
                );
                self.emit_midi_out(MidiOutMsg::ControlChange {
                    ch: cc_ev.channel,
                    cc: cc_ev.controller,
                    val: cc_ev.value,
                });
                self.next_cc_idx += 1;
            } else {
                break;
            }
        }

        // Trigger scheduled notes starting within this block.
        while let Some(ev) = tl.events.get(self.next_event_idx) {
            if ev.start_beat <= next_beat {
                let ev_bpm = (tl.bpm_at_timeline_beat(ev.start_beat) * speed).max(15.0);
                let dur_sec = (ev.duration_beats / (ev_bpm / 60.0)) as f32;
                let ch = ev.channel.min(15);
                let f_off = frame_offset_for(ev.start_beat);
                if self.last_program_per_ch[ch as usize] != ev.program {
                    self.last_program_per_ch[ch as usize] = ev.program;
                    self.synth.program_change_at(f_off, ch, ev.program);
                    self.emit_midi_out(MidiOutMsg::ProgramChange {
                        ch,
                        program: ev.program,
                    });
                }
                // Flush and replace any still-active NoteOff on the same `(channel, midi)` before
                // re-striking so a stale NoteOff can never fire mid-note and chop the new note.
                let mut existing = 0;
                let mut had_active = false;
                while existing < self.active_note_offs_len {
                    if self.active_note_offs[existing].1 == ch
                        && self.active_note_offs[existing].2 == ev.midi
                    {
                        self.active_note_offs_len -= 1;
                        self.active_note_offs[existing] =
                            self.active_note_offs[self.active_note_offs_len];
                        had_active = true;
                    } else {
                        existing += 1;
                    }
                }
                if had_active {
                    self.synth.note_off_at(f_off, ch, ev.midi);
                    self.emit_midi_out(MidiOutMsg::NoteOff { ch, midi: ev.midi });
                }
                self.synth.note_on_articulated_at(
                    f_off,
                    ch,
                    ev.midi,
                    ev.velocity,
                    dur_sec,
                    ev.glide_semitones,
                    ev.glide_release,
                    ev.glide_delay_ratio,
                    ev.palm_muted,
                    ev.harmonic_pure,
                    ev.vibrato,
                );
                if ev.glide_semitones.abs() > 1e-4 && ch != 9 {
                    let req_range = if ev.glide_semitones.abs() > 2.0 {
                        12u8
                    } else {
                        2u8
                    };
                    if self.ch_bend_range[ch as usize] != req_range {
                        self.ch_bend_range[ch as usize] = req_range;
                        for &(cc, val) in &[(101u8, 0u8), (100, 0), (6, req_range), (38, 0)] {
                            self.synth.control_change_at(f_off, ch, cc, val);
                            self.emit_midi_out(MidiOutMsg::ControlChange { ch, cc, val });
                        }
                    }
                    self.active_pitch_glides[ch as usize] = ActivePitchGlide {
                        active: true,
                        start_beat: ev.start_beat,
                        duration_beats: ev.duration_beats.max(0.04),
                        delay_ratio: ev.glide_delay_ratio,
                        semitones: ev.glide_semitones,
                        release: ev.glide_release,
                        range_semitones: req_range as f32,
                        last_sent_14bit: self.active_pitch_glides[ch as usize].last_sent_14bit,
                    };
                }
                self.emit_midi_out(MidiOutMsg::NoteOn {
                    ch,
                    midi: ev.midi,
                    vel: ev.velocity,
                    auto_off_ms: 0,
                });
                let end_beat = ev.start_beat + ev.duration_beats;
                if self.active_note_offs_len < self.active_note_offs.len() {
                    self.active_note_offs[self.active_note_offs_len] = (end_beat, ch, ev.midi);
                    self.active_note_offs_len += 1;
                } else {
                    // Fixed-capacity table full: evict earliest-ending voice without allocating.
                    let mut earliest = 0usize;
                    for i in 1..self.active_note_offs_len {
                        if self.active_note_offs[i].0 < self.active_note_offs[earliest].0 {
                            earliest = i;
                        }
                    }
                    let (_, old_ch, old_midi) = self.active_note_offs[earliest];
                    self.synth.note_off_ch(old_ch, old_midi);
                    self.emit_midi_out(MidiOutMsg::NoteOff {
                        ch: old_ch,
                        midi: old_midi,
                    });
                    self.active_note_offs[earliest] = (end_beat, ch, ev.midi);
                }
                self.next_event_idx += 1;
            } else {
                break;
            }
        }

        // Drive smooth 14-bit Pitch Bend updates (`TSP_EV_PITCH_BEND` & MIDI `0xE0`) for active glides.
        for ch in 0u8..16 {
            let slot = self.active_pitch_glides[ch as usize];
            if !slot.active {
                continue;
            }
            let elapsed = next_beat - slot.start_beat;
            if elapsed >= slot.duration_beats {
                self.active_pitch_glides[ch as usize].active = false;
                if slot.last_sent_14bit != 8192 {
                    self.active_pitch_glides[ch as usize].last_sent_14bit = 8192;
                    self.synth.pitch_bend_at(0, ch, 8192);
                    self.emit_midi_out(MidiOutMsg::PitchBend {
                        ch,
                        value_14bit: 8192,
                    });
                }
                continue;
            }
            let delay_b = slot.duration_beats * f64::from(slot.delay_ratio.clamp(0.0, 0.85));
            let semi = if elapsed >= delay_b {
                let glide_span = if slot.release {
                    (slot.duration_beats * 0.80).max(0.04)
                } else {
                    (slot.duration_beats * f64::from(0.85 - slot.delay_ratio.clamp(0.0, 0.70)))
                        .max(0.04)
                };
                let u = ((elapsed - delay_b) / glide_span).clamp(0.0, 1.0) as f32;
                let shape = if slot.release {
                    let s = if u < 0.5 { u * 2.0 } else { (1.0 - u) * 2.0 };
                    s * s * (3.0 - 2.0 * s)
                } else {
                    u * u * (3.0 - 2.0 * u)
                };
                slot.semitones * shape
            } else {
                0.0
            };
            let norm = (semi / slot.range_semitones.max(1.0)).clamp(-1.0, 1.0);
            let val_14 = (8192.0 + norm * 8191.0).round().clamp(0.0, 16383.0) as u16;
            if val_14 != slot.last_sent_14bit {
                self.active_pitch_glides[ch as usize].last_sent_14bit = val_14;
                self.synth.pitch_bend_at(0, ch, val_14);
                self.emit_midi_out(MidiOutMsg::PitchBend {
                    ch,
                    value_14bit: val_14,
                });
            }
        }

        let tl_start = tl.start_beat;
        let tl_loop_start = tl.loop_start_tl_beat;
        let tl_total = tl.total_beats;
        let tl_end = tl_total + 0.15;
        let has_cc = !tl.control_events.is_empty();
        let loop_next_ev = tl.events.partition_point(|e| e.start_beat < tl_loop_start);
        let loop_next_cc = tl
            .control_events
            .partition_point(|c| c.beat < tl_loop_start);
        let score_beat = tl.score_beat_for_timeline_beat(next_beat);
        self.current_beat = next_beat;
        if self.current_beat >= tl_end {
            if self.clock.loop_enabled.load(Ordering::Relaxed) && tl_total > tl_loop_start + 1e-6 {
                // Zero-allocation lock-free loop wrap skipping any leading count-in bar.
                for i in 0..self.active_note_offs_len {
                    let (_, ch, midi) = self.active_note_offs[i];
                    self.synth.note_off_ch(ch, midi);
                    self.emit_midi_out(MidiOutMsg::NoteOff { ch, midi });
                }
                self.active_note_offs_len = 0;
                self.reset_all_pitch_bends();
                if has_cc {
                    self.synth.control_change_at(0, 0, 64, 0);
                    self.emit_midi_out(MidiOutMsg::ControlChange {
                        ch: 0,
                        cc: 64,
                        val: 0,
                    });
                }
                self.current_beat = tl_loop_start;
                self.next_event_idx = loop_next_ev;
                self.next_cc_idx = loop_next_cc;
                self.last_click_key = None;
                self.clock.set_if_epoch(self.timeline_epoch, true, tl_start);
            } else {
                self.retire_timeline(None);
                self.active_note_offs_len = 0;
                self.last_click_key = None;
                self.reset_all_pitch_bends();
                self.synth.all_notes_off();
                self.emit_midi_out(MidiOutMsg::AllNotesOff);
                self.clock
                    .set_if_epoch(self.timeline_epoch, false, tl_start);
            }
        } else {
            self.clock
                .set_if_epoch(self.timeline_epoch, true, score_beat);
        }
    }

    pub(crate) fn render_block(&mut self, frames: usize) -> (&[f32], &[f32]) {
        let n = frames.min(self.left_scratch.len());
        self.recover_if_synth_faulted();
        self.advance_preview_note_offs(n);
        self.advance_timeline(n);
        self.synth
            .render(&mut self.left_scratch[..n], &mut self.right_scratch[..n]);
        self.recover_if_synth_faulted();
        self.click.mix_into(
            &mut self.left_scratch[..n],
            &mut self.right_scratch[..n],
            self.sample_rate,
        );
        (&self.left_scratch[..n], &self.right_scratch[..n])
    }
}

/// Real-time audio playback & note-scrubbing engine with optional lock-free MIDI Output.
/// Automatically degrades to a headless silent-clock fallback on CI runners without audio devices.
pub struct AudioEngine {
    tx: Mutex<SpscProducer<AudioCommand>>,
    sample_rate: u32,
    midi_out_ctrl: Sender<MidiOutControl>,
    midi_out_port: Mutex<Option<String>>,
    clock: Arc<SharedClock>,
    _stream: Option<Stream>,
    pub backend_label: String,
}

fn spawn_midi_out_thread(
    retired_rx: SpscConsumer<RetiredAudioPayload>,
) -> (SyncSender<MidiOutMsg>, Sender<MidiOutControl>) {
    let (ev_tx, ev_rx) = mpsc::sync_channel::<MidiOutMsg>(1024);
    let (ctrl_tx, ctrl_rx) = mpsc::channel::<MidiOutControl>();
    thread::spawn(move || {
        let mut bridge = MidiOutputBridge::new_disconnected();
        let mut pending_note_offs: Vec<(Instant, u8, u8)> = Vec::new();
        loop {
            // Drain retired synths/timelines safely off the real-time audio callback thread.
            while let Some(retired) = retired_rx.try_pop() {
                drop(retired);
            }
            while let Ok(ctrl) = ctrl_rx.try_recv() {
                match ctrl {
                    MidiOutControl::Connect(target) => {
                        pending_note_offs.clear();
                        match target.as_deref() {
                            None => bridge.disconnect(),
                            Some(MidiOutputBridge::VIRTUAL_PORT_KEY) => {
                                let _ = bridge
                                    .create_virtual_source(MidiOutputBridge::VIRTUAL_PORT_NAME);
                            }
                            Some(name) => {
                                let _ = bridge.connect_by_name(name);
                            }
                        }
                    }
                    MidiOutControl::Shutdown => {
                        while let Some(retired) = retired_rx.try_pop() {
                            drop(retired);
                        }
                        bridge.disconnect();
                        return;
                    }
                }
            }
            while let Ok(msg) = ev_rx.try_recv() {
                dispatch_midi_out(&mut bridge, msg, &mut pending_note_offs);
            }
            let now = Instant::now();
            let mut i = 0;
            while i < pending_note_offs.len() {
                if pending_note_offs[i].0 <= now {
                    let (_, ch, midi) = pending_note_offs.swap_remove(i);
                    bridge.send_note_off(ch, midi);
                } else {
                    i += 1;
                }
            }
            thread::sleep(Duration::from_millis(2));
        }
    });
    (ev_tx, ctrl_tx)
}

fn dispatch_midi_out(
    bridge: &mut MidiOutputBridge,
    msg: MidiOutMsg,
    pending_note_offs: &mut Vec<(Instant, u8, u8)>,
) {
    match msg {
        MidiOutMsg::NoteOn {
            ch,
            midi,
            vel,
            auto_off_ms,
        } => {
            bridge.send_note_on(ch, midi, vel);
            if auto_off_ms > 0 {
                pending_note_offs.push((
                    Instant::now() + Duration::from_millis(auto_off_ms as u64),
                    ch,
                    midi,
                ));
            }
        }
        MidiOutMsg::NoteOff { ch, midi } => bridge.send_note_off(ch, midi),
        MidiOutMsg::ProgramChange { ch, program } => bridge.send_program_change(ch, program),
        MidiOutMsg::ControlChange { ch, cc, val } => bridge.send_cc(ch, cc, val),
        MidiOutMsg::PitchBend { ch, value_14bit } => bridge.send_pitch_bend(ch, value_14bit),
        MidiOutMsg::AllNotesOff => {
            pending_note_offs.clear();
            bridge.all_notes_off();
        }
    }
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
        let (retired_tx, retired_rx) = spsc_ring::<RetiredAudioPayload>(64);
        let (midi_out_tx, midi_out_ctrl) = spawn_midi_out_thread(retired_rx);

        if try_hardware {
            if let Some((stream, tx, sample_rate, label)) =
                try_open_cpal_stream(clock.clone(), Some(midi_out_tx.clone()), retired_tx, true)
            {
                return Self {
                    tx: Mutex::new(tx),
                    sample_rate,
                    midi_out_ctrl,
                    midi_out_port: Mutex::new(None),
                    clock,
                    _stream: Some(stream),
                    backend_label: label,
                };
            }
            // Retry with OS default buffer size if the hardware rejected a low-latency fixed size.
            let (retry_retired_tx, retry_retired_rx) = spsc_ring::<RetiredAudioPayload>(64);
            let (retry_midi_tx, retry_midi_ctrl) = spawn_midi_out_thread(retry_retired_rx);
            let _ = midi_out_ctrl.send(MidiOutControl::Shutdown);
            if let Some((stream, tx, sample_rate, label)) = try_open_cpal_stream(
                clock.clone(),
                Some(retry_midi_tx.clone()),
                retry_retired_tx,
                false,
            ) {
                return Self {
                    tx: Mutex::new(tx),
                    sample_rate,
                    midi_out_ctrl: retry_midi_ctrl,
                    midi_out_port: Mutex::new(None),
                    clock,
                    _stream: Some(stream),
                    backend_label: label,
                };
            }
            // Hardware open failed; spin a fresh retirement ring for the headless clock fallback.
            let (fallback_retired_tx, fallback_retired_rx) = spsc_ring::<RetiredAudioPayload>(64);
            let (fb_midi_tx, fb_midi_ctrl) = spawn_midi_out_thread(fallback_retired_rx);
            let _ = retry_midi_ctrl.send(MidiOutControl::Shutdown);
            return Self::spawn_headless_engine(
                clock,
                fb_midi_tx,
                fb_midi_ctrl,
                fallback_retired_tx,
            );
        }

        Self::spawn_headless_engine(clock, midi_out_tx, midi_out_ctrl, retired_tx)
    }

    fn spawn_headless_engine(
        clock: Arc<SharedClock>,
        midi_out_tx: SyncSender<MidiOutMsg>,
        midi_out_ctrl: Sender<MidiOutControl>,
        retired_tx: SpscProducer<RetiredAudioPayload>,
    ) -> Self {
        // Graceful headless fallback: lightweight clock thread drives timeline state without panicking.
        let (tx, rx) = spsc_ring::<AudioCommand>(256);
        let fallback_clock = clock.clone();
        thread::spawn(move || {
            let mut kernel = AudioKernel::new_with_channels(
                DEFAULT_SAMPLE_RATE,
                fallback_clock,
                Some(midi_out_tx),
                Some(retired_tx),
            );
            let mut last = Instant::now();
            loop {
                if !kernel.drain_commands(&rx) {
                    break;
                }
                let now = Instant::now();
                let elapsed = now.saturating_duration_since(last).as_secs_f64();
                last = now;
                let frames = ((elapsed * DEFAULT_SAMPLE_RATE as f64) as usize).clamp(1, 2048);
                kernel.advance_preview_note_offs(frames);
                kernel.advance_timeline(frames);
                thread::sleep(Duration::from_millis(12));
            }
        });

        Self {
            tx: Mutex::new(tx),
            sample_rate: DEFAULT_SAMPLE_RATE,
            midi_out_ctrl,
            midi_out_port: Mutex::new(None),
            clock,
            _stream: None,
            backend_label: "Headless Silent Clock".to_owned(),
        }
    }

    fn send_command(&self, cmd: AudioCommand) {
        if let Ok(guard) = self.tx.lock() {
            let _ = guard.try_push(cmd);
        }
    }

    /// Returns the active output sample rate in Hz.
    pub fn sample_rate(&self) -> u32 {
        self.sample_rate
    }

    /// Returns `true` if the underlying hardware audio output stream has reported an error.
    pub fn has_stream_error(&self) -> bool {
        self.clock.has_stream_error()
    }

    /// Connects MIDI Output to a named port, `MidiOutputBridge::VIRTUAL_PORT_KEY`, or `None` (disabled).
    pub fn select_midi_output(&self, target: Option<&str>) {
        if let Ok(mut guard) = self.midi_out_port.lock() {
            *guard = target.map(str::to_owned);
        }
        let _ = self
            .midi_out_ctrl
            .send(MidiOutControl::Connect(target.map(str::to_owned)));
    }

    /// Returns the currently selected MIDI Output port key (`None`, `"__virtual__"`, or port name).
    pub fn selected_midi_output(&self) -> Option<String> {
        self.midi_out_port.lock().ok().and_then(|g| g.clone())
    }

    /// Lists currently available hardware/IAC MIDI output port names.
    pub fn list_midi_output_ports() -> Vec<String> {
        MidiOutputBridge::list_ports()
    }

    /// Immediately plays a brief piano preview tone when typing or selecting a note.
    pub fn preview_note(&self, midi: u8) {
        self.preview_note_on_channel(midi, 0, 0);
    }

    /// Immediately plays a brief preview tone on the specified MIDI channel and GM program.
    pub fn preview_note_on_channel(&self, midi: u8, channel: u8, program: u8) {
        self.send_command(AudioCommand::PreviewNote {
            channel,
            program,
            midi,
            velocity: 92,
            duration_sec: 0.32,
        });
    }

    /// Compiles and starts playback of `doc` from `start_measure_idx`.
    pub fn play_score(&self, doc: &ScoreDocument, start_measure_idx: usize) {
        let timeline = compile_score_timeline(doc, start_measure_idx);
        let epoch = self.clock.next_epoch();
        self.clock.set(true, timeline.start_beat);
        self.send_command(AudioCommand::StartTimeline(epoch, Box::new(timeline)));
    }

    /// Compiles and starts playback of `doc` with explicit A–B range and count-in options.
    pub fn play_score_with_options(&self, doc: &ScoreDocument, opts: PlaybackOptions) {
        let timeline = compile_score_timeline_with_options(doc, opts);
        let epoch = self.clock.next_epoch();
        self.clock.set(true, timeline.start_beat);
        self.send_command(AudioCommand::StartTimeline(epoch, Box::new(timeline)));
    }

    /// Recompiles and hot-swaps the active playback timeline mid-stream (e.g. after toggling
    /// part Solo/Mute or adjusting part Volume/Pan) without restarting or moving the playhead.
    pub fn hot_swap_timeline(&self, doc: &ScoreDocument, opts: PlaybackOptions) {
        if !self.clock.snapshot().is_playing {
            return;
        }
        let timeline = compile_score_timeline_with_options(doc, opts);
        self.send_command(AudioCommand::HotSwapTimeline(Box::new(timeline)));
    }

    /// Stops active score playback and releases all voices.
    pub fn stop(&self) {
        let epoch = self.clock.next_epoch();
        let beat = self.clock.snapshot().current_quarter_beat;
        self.clock.set(false, beat);
        self.send_command(AudioCommand::Stop(epoch));
    }

    /// Spawns and hot-swaps an external `TSP v1` synthesizer adapter onto the audio thread
    /// off-RT, returning the loaded target display name.
    pub fn load_external_synth(&self, spec: &ExternalSynthSpec) -> anyhow::Result<String> {
        let (synth, name) = ActiveSynth::from_realtime_external(spec, self.sample_rate)?;
        self.swap_synth(synth);
        Ok(name)
    }

    /// Hot-swaps an already-constructed `ActiveSynth` onto the audio thread without allocating
    /// or parsing on the real-time callback thread.
    pub fn swap_synth(&self, synth: ActiveSynth) {
        self.send_command(AudioCommand::SwapSynth(synth));
    }

    /// Reverts back to the built-in 48-voice acoustic piano synthesizer.
    pub fn reset_builtin_piano(&self) {
        self.swap_synth(ActiveSynth::new_builtin(self.sample_rate));
    }

    /// Returns `true` (once) if an external TSP adapter faulted and `AudioKernel` fell back to
    /// the built-in piano so the UI can display a clean non-intrusive toast.
    pub fn take_adapter_fault(&self) -> bool {
        self.clock.take_adapter_fault()
    }

    /// Enables or disables the zero-allocation woodblock metronome click during playback.
    pub fn set_metronome(&self, enabled: bool) {
        self.clock.metronome.store(enabled, Ordering::Relaxed);
    }

    pub fn metronome_enabled(&self) -> bool {
        self.clock.metronome.load(Ordering::Relaxed)
    }

    /// Enables or disables zero-allocation seamless playback looping (live mid-playback safe).
    pub fn set_loop_enabled(&self, enabled: bool) {
        self.clock.loop_enabled.store(enabled, Ordering::Relaxed);
    }

    pub fn loop_enabled(&self) -> bool {
        self.clock.loop_enabled.load(Ordering::Relaxed)
    }

    /// Sets the live non-destructive practice tempo multiplier (`0.25 ..= 2.0`, default `1.0`).
    pub fn set_playback_speed(&self, ratio: f64) {
        self.clock.set_playback_speed(ratio);
    }

    pub fn playback_speed(&self) -> f64 {
        self.clock.playback_speed()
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
        self.send_command(AudioCommand::Shutdown);
        let _ = self.midi_out_ctrl.send(MidiOutControl::Shutdown);
    }
}

fn try_open_cpal_stream(
    clock: Arc<SharedClock>,
    midi_out_tx: Option<SyncSender<MidiOutMsg>>,
    retired_tx: SpscProducer<RetiredAudioPayload>,
    prefer_fixed_buffer: bool,
) -> Option<(Stream, SpscProducer<AudioCommand>, u32, String)> {
    let host = cpal::default_host();
    let device = host.default_output_device()?;
    let supported = device.default_output_config().ok()?;
    let sample_rate = supported.sample_rate();
    let channels = supported.channels() as usize;
    let sample_format = supported.sample_format();
    let mut config: cpal::StreamConfig = supported.into();
    if prefer_fixed_buffer {
        if let cpal::SupportedBufferSize::Range { min, max } = supported.buffer_size() {
            if (*min..=*max).contains(&256) {
                config.buffer_size = cpal::BufferSize::Fixed(256);
            } else if (*min..=*max).contains(&512) {
                config.buffer_size = cpal::BufferSize::Fixed(512);
            }
        }
    }

    let (tx, rx) = spsc_ring::<AudioCommand>(256);
    let err_clock = clock.clone();
    let mut kernel =
        AudioKernel::new_with_channels(sample_rate, clock, midi_out_tx, Some(retired_tx));

    let err_fn = move |err| {
        if !err_clock.mark_stream_error() {
            eprintln!("tacet-audio stream error: {err}");
        }
    };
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
    Some((stream, tx, sample_rate, label))
}
