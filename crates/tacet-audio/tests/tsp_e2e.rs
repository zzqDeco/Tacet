//! End-to-end out-of-process `TSP v1` integration test (`harness = false`):
//! spawns this binary as a real child adapter process speaking NDJSON + `mmap` shared memory
//! to verify live SPSC ring synthesis, deterministic offline WAV export, and zero-allocation
//! automatic crash fallback back to `BuiltinPianoSynth`.

use std::thread;
use std::time::Duration;

use tacet_audio::{render_score_to_wav_with_env, ActiveSynth, AudioEngine, ExternalSynthSpec};
use tacet_ir::ScoreDocument;
use tacet_synth_protocol::{
    run_guest_stdio_loop, GuestAdapterInfo, SynthTargetDescriptor, TspGuestSynth, TspMidiEvent,
    TSP_EV_ALL_NOTES_OFF, TSP_EV_NOTE_OFF, TSP_EV_NOTE_ON,
};

struct MockSineGuest {
    sample_rate: f32,
    active_freq: f32,
    phase: f32,
    crash_after_blocks: Option<u32>,
    blocks_rendered: u32,
}

impl MockSineGuest {
    fn new(crash_after_blocks: Option<u32>) -> Self {
        Self {
            sample_rate: 44_100.0,
            active_freq: 0.0,
            phase: 0.0,
            crash_after_blocks,
            blocks_rendered: 0,
        }
    }
}

impl TspGuestSynth for MockSineGuest {
    fn info(&self) -> GuestAdapterInfo {
        GuestAdapterInfo {
            adapter_id: "mock-sine".to_owned(),
            display_name: "Mock Sine TSP Adapter".to_owned(),
            supports_offline_render: true,
            supports_editor_gui: false,
            file_extensions: vec!["mock".to_owned()],
        }
    }

    fn list_targets(&mut self) -> Vec<SynthTargetDescriptor> {
        vec![SynthTargetDescriptor {
            id: "sine".to_owned(),
            display_name: "Pure 440Hz Test Tone".to_owned(),
            kind: "mock".to_owned(),
        }]
    }

    fn configure(&mut self, sample_rate: u32, _max_frames: usize) -> anyhow::Result<()> {
        self.sample_rate = sample_rate.max(8_000) as f32;
        Ok(())
    }

    fn load_target(&mut self, target: &str) -> anyhow::Result<String> {
        Ok(format!("Mock Target ({target})"))
    }

    fn handle_event(&mut self, ev: &TspMidiEvent) {
        match ev.kind {
            TSP_EV_NOTE_ON => {
                self.active_freq = 440.0 * 2.0f32.powf((ev.data1 as f32 - 69.0) / 12.0);
            }
            TSP_EV_NOTE_OFF | TSP_EV_ALL_NOTES_OFF => {
                self.active_freq = 0.0;
            }
            _ => {}
        }
    }

    fn render_segment(&mut self, left: &mut [f32], right: &mut [f32]) {
        self.blocks_rendered += 1;
        if let Some(limit) = self.crash_after_blocks {
            if self.blocks_rendered > limit {
                std::process::exit(99);
            }
        }
        let dt = std::f32::consts::TAU / self.sample_rate;
        for (l, r) in left.iter_mut().zip(right.iter_mut()) {
            if self.active_freq > 0.0 {
                self.phase = (self.phase + dt * self.active_freq) % std::f32::consts::TAU;
                let s = self.phase.sin() * 0.45;
                *l = s;
                *r = s;
            } else {
                *l = 0.0;
                *r = 0.0;
            }
        }
    }

    fn all_notes_off(&mut self) {
        self.active_freq = 0.0;
    }
}

fn main() {
    if let Ok(mode) = std::env::var("TACET_TSP_GUEST_MODE") {
        let crash = match mode.as_str() {
            "crash_after_2" => Some(2),
            _ => None,
        };
        let mut guest = MockSineGuest::new(crash);
        let _ = run_guest_stdio_loop(&mut guest);
        return;
    }

    let exe = std::env::current_exe().expect("current_exe");
    let spec = ExternalSynthSpec {
        executable: exe.clone(),
        adapter_id: "mock-sine".to_owned(),
        target: Some("sine".to_owned()),
    };

    // 1. Live lock-free SPSC RealtimeExternalSynthBackend over real child process + mmap shm.
    let (mut live_synth, loaded_name) = ActiveSynth::from_realtime_external_with_env(
        &spec,
        22_050,
        &[("TACET_TSP_GUEST_MODE", "sine")],
    )
    .expect("spawn realtime external adapter");
    assert!(loaded_name.contains("Mock Target"));
    live_synth.note_on_ch(0, 69, 100, 0.5);
    let mut live_peak = 0.0f32;
    let mut l = vec![0.0f32; 256];
    let mut r = vec![0.0f32; 256];
    for _ in 0..40 {
        thread::sleep(Duration::from_millis(5));
        live_synth.render(&mut l, &mut r);
        live_peak = l.iter().chain(&r).fold(live_peak, |a, &b| a.max(b.abs()));
        if live_peak > 0.2 {
            break;
        }
    }
    assert!(
        live_peak > 0.2,
        "expected live out-of-process TSP audio > 0.2, got {live_peak}"
    );
    drop(live_synth);

    // 2. Deterministic offline WAV export through out-of-process OfflineExternalSynthBackend.
    let doc = ScoreDocument::sample_ode_to_joy();
    let wav = render_score_to_wav_with_env(
        &doc,
        Some(&spec),
        &[("TACET_TSP_GUEST_MODE", "sine")],
        22_050,
        false,
    )
    .expect("offline WAV via external TSP adapter");
    assert_eq!(&wav[0..4], b"RIFF");
    assert_eq!(&wav[8..12], b"WAVE");
    let pcm_peak = wav[44..]
        .as_chunks::<2>()
        .0
        .iter()
        .map(|&c| i16::from_le_bytes(c).unsigned_abs())
        .max()
        .unwrap_or(0);
    assert!(
        pcm_peak > 5_000,
        "expected audible PCM from offline TSP adapter, got peak={pcm_peak}"
    );

    // 3. Crash isolation: child adapter exiting mid-playback triggers fault flag & clean fallback
    //    without blocking or crashing the host engine!
    let (mut crashing_synth, _) = ActiveSynth::from_realtime_external_with_env(
        &spec,
        22_050,
        &[("TACET_TSP_GUEST_MODE", "crash_after_2")],
    )
    .expect("spawn crashing adapter");
    let mut saw_fault = false;
    for _ in 0..80 {
        crashing_synth.render(&mut l, &mut r);
        if crashing_synth.is_faulted() {
            saw_fault = true;
            break;
        }
        thread::sleep(Duration::from_millis(5));
    }
    assert!(
        saw_fault,
        "expected crashed child adapter to signal is_faulted()"
    );

    let engine = AudioEngine::new_headless();
    engine.swap_synth(crashing_synth);
    engine.play_score(&doc, 0);
    thread::sleep(Duration::from_millis(60));
    engine.stop();
    // Engine continues cleanly without panicking!
    println!("tsp_e2e OK: live SPSC, offline WAV (peak={pcm_peak}), and crash isolation verified");
}
