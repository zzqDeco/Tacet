//! Sandboxed, fuel-metered WebAssembly (`wasmi`) plugin runtime for external authoring dialects.
//!
//! Supports both:
//! 1. **Zero-Alloc Host-Import ABI (`"tacet_host"`)** — guest exports `tacet_parse_host()` and
//!    `tacet_project_host()`, ideal for compact `.wat` or `no_std` WebAssembly dialects.
//! 2. **Linear-Memory JSON ABI** — guest exports `memory`, optional `tacet_alloc(i32) -> i32`,
//!    `tacet_parse_measure(ptr, len) -> i64`, and `tacet_project_measure(ptr, len) -> i64`.
//!
//! Every invocation runs inside a fresh `wasmi::Store` capped at `MAX_PLUGIN_FUEL` so untrusted
//! third-party dialects cannot infinite-loop, crash, or access host memory/files.

use std::borrow::Cow;
use std::collections::HashMap;
use std::fs;
use std::ops::Range;
use std::path::{Path, PathBuf};

use num_rational::Ratio;
use serde::{Deserialize, Serialize};
use tacet_authoring_api::{
    compute_meter_diagnostic, DiagnosticKind, DiagnosticSeverity, DialectCapabilities,
    DialectContext, DialectDiagnostic, DialectParseOutput, DraftEvent, LensMask, ProjectedText,
    TextDialect,
};
use tacet_ir::{
    decompose_duration, duration_from_denom_and_dots, quarter, DiatonicStep, EventId, EventKind,
    FretPosition, GuitarBrushDirection, GuitarHarmonicKind, GuitarSlideKind, KeySignature, Measure,
    NoteData, Pitch, ScoreDocument, SlurRole,
};
use wasmi::{Caller, Config, Engine, Linker, Module, Store};

const MAX_PLUGIN_FUEL: u64 = 5_000_000;

/// Built-in real WebAssembly (`.wat`) dialect plugin: **Fixed-Do Numeric (`1=C .. 7=B`)**.
/// Executes entirely inside the sandboxed `wasmi` interpreter.
pub const BUNDLED_FIXED_DO_WAT: &str = include_str!("../plugins/fixed-do.wat");

pub const BUNDLED_FIXED_DO_MANIFEST: &str = r#"id = "fixed-do-wasm"
display_name = "Fixed-Do Numeric (WASM)"
short_badge = "FIXED-DO"
"#;

/// Built-in real WebAssembly (`.wat`) dialect plugin: **Guitar Tablature (`1:0`..`6:24`, standard EADGBE)**.
pub const BUNDLED_GUITAR_TAB_WAT: &str = include_str!("../plugins/guitar-tab.wat");

pub const BUNDLED_GUITAR_TAB_MANIFEST: &str = r#"id = "guitar-tab-wasm"
display_name = "Guitar Tablature EADGBE (WASM)"
short_badge = "TAB"
"#;

/// Built-in real WebAssembly (`.wat`) dialect plugin: **Drum Kit Shorthand (`bd`, `sn`, `hh`, `oh`, `lt`, `mt`, `ht`, `cr`, `rd`)**.
pub const BUNDLED_DRUM_GRID_WAT: &str = include_str!("../plugins/drum-grid.wat");

pub const BUNDLED_DRUM_GRID_MANIFEST: &str = r#"id = "drum-grid-wasm"
display_name = "Drum Kit Grid (WASM)"
short_badge = "DRUMS"
"#;

#[derive(Debug, Clone, Deserialize)]
pub struct WasmPluginManifest {
    pub id: String,
    pub display_name: String,
    pub short_badge: String,
    #[serde(default)]
    pub chords: bool,
}

#[derive(Debug, Clone, Copy)]
struct InputNoteSnapshot {
    step: i32,
    alter: i32,
    octave: i32,
    string: i32,
    fret: i32,
    tech_bits: i32,
    bend_q: i32,
}

#[derive(Debug, Clone)]
struct InputEventSnapshot {
    id: EventId,
    is_rest: bool,
    step: i32,
    alter: i32,
    octave: i32,
    denom: i32,
    dots: i32,
    tie: bool,
    notes: Vec<InputNoteSnapshot>,
}

#[derive(Default)]
struct HostState {
    source_bytes: Vec<u8>,
    key_fifths: i32,
    time_num: i32,
    time_den: i32,
    input_events: Vec<InputEventSnapshot>,
    emitted_events: Vec<DraftEvent>,
    span_map: Vec<(Range<usize>, usize)>,
    diagnostics: Vec<DialectDiagnostic>,
    output_bytes: Vec<u8>,
    open_anchor_start: HashMap<i32, usize>,
    token_anchors: Vec<(Range<usize>, EventId)>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct JsonParseRequest {
    source: String,
    key_fifths: i8,
    time_num: u8,
    time_den: u8,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct JsonDraftEvent {
    step: i32,
    alter: i8,
    octave: i8,
    numer: u32,
    denom: u32,
    #[serde(default)]
    dots: u8,
    #[serde(default)]
    tie: bool,
    span_start: usize,
    span_end: usize,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct JsonParseResponse {
    events: Vec<JsonDraftEvent>,
    #[serde(default)]
    errors: Vec<String>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
struct JsonProjectEvent {
    is_rest: bool,
    step: i32,
    alter: i32,
    octave: i32,
    denom: i32,
    dots: i32,
    tie: bool,
}

/// Returns the default user directory scanned for third-party `.wasm` / `.wat` authoring plugins.
pub fn default_plugin_dir() -> Option<PathBuf> {
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME").map(PathBuf::from)?;
        Some(
            home.join("Library")
                .join("Application Support")
                .join("Tacet")
                .join("dialects"),
        )
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) {
            return Some(appdata.join("Tacet").join("dialects"));
        }
        let home = std::env::var_os("USERPROFILE").map(PathBuf::from)?;
        Some(home.join(".tacet").join("dialects"))
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from) {
            return Some(xdg.join("tacet").join("dialects"));
        }
        let home = std::env::var_os("HOME").map(PathBuf::from)?;
        Some(home.join(".config").join("tacet").join("dialects"))
    }
}

/// Seeds all bundled reference `.wat` dialect plugins into `dir` if missing (and safely
/// upgrades unmodified legacy v0.10.0 seeded `guitar-tab.wat` / `drum-grid.wat` files).
pub fn seed_default_plugins_in_dir(dir: &Path) -> std::io::Result<()> {
    fs::create_dir_all(dir)?;
    for (stem, wat, manifest) in [
        ("fixed-do", BUNDLED_FIXED_DO_WAT, BUNDLED_FIXED_DO_MANIFEST),
        (
            "guitar-tab",
            BUNDLED_GUITAR_TAB_WAT,
            BUNDLED_GUITAR_TAB_MANIFEST,
        ),
        (
            "drum-grid",
            BUNDLED_DRUM_GRID_WAT,
            BUNDLED_DRUM_GRID_MANIFEST,
        ),
    ] {
        let wat_path = dir.join(format!("{stem}.wat"));
        let toml_path = dir.join(format!("{stem}.toml"));
        let should_upgrade_stock = if let Ok(existing) = fs::read_to_string(&wat_path) {
            (stem == "guitar-tab"
                && existing.contains("(func $open_midi")
                && !existing.contains("(i32.const 4096)"))
                || (stem == "drum-grid"
                    && existing.contains(";; bd / kk -> C2 (36)")
                    && !existing.contains("set_last_note_technique"))
                || (stem == "drum-grid"
                    && existing.contains(";; bd -> C2 (36)")
                    && !existing.contains("append_chord_note"))
        } else {
            false
        };
        if !wat_path.exists() || should_upgrade_stock {
            fs::write(&wat_path, wat)?;
        }
        if !toml_path.exists() {
            fs::write(toml_path, manifest)?;
        }
    }
    Ok(())
}

/// Sandboxed `wasmi` WebAssembly plugin implementing `TextDialect`.
pub struct WasmDialectPlugin {
    engine: Engine,
    module: Module,
    linker: Linker<HostState>,
    caps: DialectCapabilities,
}

impl WasmDialectPlugin {
    /// Compiles a `.wasm` binary or `.wat` text buffer into a sandboxed dialect plugin.
    pub fn from_bytes(bytes: &[u8], manifest: WasmPluginManifest) -> Result<Self, String> {
        let mut cfg = Config::default();
        cfg.consume_fuel(true);
        let engine = Engine::new(&cfg);
        let module = Module::new(&engine, bytes)
            .map_err(|e| format!("failed to compile WASM dialect '{}': {e}", manifest.id))?;
        let linker = Self::build_linker(&engine)?;

        let mut target_lens = LensMask::PITCH_AND_RHYTHM | LensMask::TIES_AND_SLURS;
        if manifest.chords {
            target_lens |= LensMask::CHORD_SYMBOLS;
        }
        let caps = DialectCapabilities {
            id: Cow::Owned(manifest.id),
            display_name: Cow::Owned(manifest.display_name),
            short_badge: Cow::Owned(manifest.short_badge),
            target_lens,
            supports_downstream_compensation: false,
        };
        Ok(Self {
            engine,
            module,
            linker,
            caps,
        })
    }

    /// Instantiates the bundled real WebAssembly `fixed-do-wasm` plugin.
    pub fn bundled_fixed_do() -> Result<Self, String> {
        let manifest: WasmPluginManifest =
            toml::from_str(BUNDLED_FIXED_DO_MANIFEST).map_err(|e| e.to_string())?;
        Self::from_bytes(BUNDLED_FIXED_DO_WAT.as_bytes(), manifest)
    }

    /// Instantiates the bundled real WebAssembly `guitar-tab-wasm` plugin.
    pub fn bundled_guitar_tab() -> Result<Self, String> {
        let manifest: WasmPluginManifest =
            toml::from_str(BUNDLED_GUITAR_TAB_MANIFEST).map_err(|e| e.to_string())?;
        Self::from_bytes(BUNDLED_GUITAR_TAB_WAT.as_bytes(), manifest)
    }

    /// Instantiates the bundled real WebAssembly `drum-grid-wasm` plugin.
    pub fn bundled_drum_grid() -> Result<Self, String> {
        let manifest: WasmPluginManifest =
            toml::from_str(BUNDLED_DRUM_GRID_MANIFEST).map_err(|e| e.to_string())?;
        Self::from_bytes(BUNDLED_DRUM_GRID_WAT.as_bytes(), manifest)
    }

    /// Loads a plugin from disk (reading companion `<stem>.toml` manifest if present).
    pub fn from_path(path: &Path) -> Result<Self, String> {
        let bytes = fs::read(path)
            .map_err(|e| format!("failed to read WASM plugin {}: {e}", path.display()))?;
        let manifest_path = path.with_extension("toml");
        let manifest = if let Ok(raw) = fs::read_to_string(&manifest_path) {
            toml::from_str::<WasmPluginManifest>(&raw)
                .map_err(|e| format!("invalid manifest {}: {e}", manifest_path.display()))?
        } else {
            let stem = path
                .file_stem()
                .and_then(|s| s.to_str())
                .unwrap_or("wasm-dialect");
            WasmPluginManifest {
                id: format!("wasm-{stem}"),
                display_name: format!("{stem} (WASM)"),
                short_badge: "WASM".to_owned(),
                chords: false,
            }
        };
        Self::from_bytes(&bytes, manifest)
    }

    fn build_linker(engine: &Engine) -> Result<Linker<HostState>, String> {
        let mut linker = Linker::<HostState>::new(engine);
        linker
            .func_wrap(
                "tacet_host",
                "source_len",
                |caller: Caller<'_, HostState>| caller.data().source_bytes.len() as i32,
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "read_source_byte",
                |caller: Caller<'_, HostState>, idx: i32| -> i32 {
                    caller
                        .data()
                        .source_bytes
                        .get(idx as usize)
                        .copied()
                        .map(i32::from)
                        .unwrap_or(-1)
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "active_key_fifths",
                |caller: Caller<'_, HostState>| caller.data().key_fifths,
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap("tacet_host", "time_num", |caller: Caller<'_, HostState>| {
                caller.data().time_num
            })
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap("tacet_host", "time_den", |caller: Caller<'_, HostState>| {
                caller.data().time_den
            })
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "emit_event",
                |mut caller: Caller<'_, HostState>,
                 step: i32,
                 alter: i32,
                 octave: i32,
                 numer: i32,
                 denom: i32,
                 dots: i32,
                 tie: i32,
                 span_start: i32,
                 span_end: i32| {
                    let st = caller.data_mut();
                    let kind = if step < 0 {
                        EventKind::Rest
                    } else {
                        let dstep = DiatonicStep::from_euclid(step);
                        let pitch =
                            Pitch::new(dstep, alter.clamp(-2, 2) as i8, octave.clamp(0, 8) as i8);
                        EventKind::Note(NoteData::new(pitch))
                    };
                    let dur = Ratio::new(numer.max(1) as u32, denom.max(1) as u32);
                    let s0 = (span_start.max(0) as usize).min(st.source_bytes.len());
                    let s1 = (span_end.max(span_start) as usize).min(st.source_bytes.len());
                    let idx = st.emitted_events.len();
                    st.span_map.push((s0..s1, idx));
                    st.emitted_events.push(DraftEvent {
                        duration: dur,
                        dots: dots.clamp(0, 2) as u8,
                        kind,
                        tie_to_next: tie != 0,
                        slur: SlurRole::None,
                        articulations: None,
                        ornaments: None,
                        grace_notes: None,
                        dynamic: None,
                        source_span: s0..s1,
                    });
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "emit_fretted_event",
                |mut caller: Caller<'_, HostState>,
                 string: i32,
                 fret: i32,
                 numer: i32,
                 denom: i32,
                 dots: i32,
                 tie: i32,
                 span_start: i32,
                 span_end: i32| {
                    let st = caller.data_mut();
                    let s = string.clamp(1, 8) as u8;
                    let f = fret.clamp(0, 29) as u8;
                    let fp = FretPosition::new(s, f);
                    let key = KeySignature::new(st.key_fifths.clamp(-7, 7) as i8);
                    let pitch = fp.pitch_in_key(key);
                    let clamped_dots = dots.clamp(0, 2) as u8;
                    let dur = if numer == 1 && clamped_dots > 0 {
                        duration_from_denom_and_dots(denom.max(1) as u32, clamped_dots)
                    } else {
                        Ratio::new(numer.max(1) as u32, denom.max(1) as u32)
                    };
                    let s0 = (span_start.max(0) as usize).min(st.source_bytes.len());
                    let s1 = (span_end.max(span_start) as usize).min(st.source_bytes.len());
                    let idx = st.emitted_events.len();
                    st.span_map.push((s0..s1, idx));
                    st.emitted_events.push(DraftEvent {
                        duration: dur,
                        dots: clamped_dots,
                        kind: EventKind::Note(NoteData::with_fret(pitch, s, f, tie != 0)),
                        tie_to_next: tie != 0,
                        slur: SlurRole::None,
                        articulations: None,
                        ornaments: None,
                        grace_notes: None,
                        dynamic: None,
                        source_span: s0..s1,
                    });
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "append_chord_note",
                |mut caller: Caller<'_, HostState>,
                 step: i32,
                 alter: i32,
                 octave: i32,
                 string: i32,
                 fret: i32,
                 tie: i32| {
                    let st = caller.data_mut();
                    let key = KeySignature::new(st.key_fifths.clamp(-7, 7) as i8);
                    let note = if (1..=8).contains(&string) && fret >= 0 {
                        let s = string as u8;
                        let f = fret.clamp(0, 29) as u8;
                        let fp = FretPosition::new(s, f);
                        NoteData::with_fret(fp.pitch_in_key(key), s, f, tie != 0)
                    } else {
                        let dstep = DiatonicStep::from_euclid(step);
                        let pitch =
                            Pitch::new(dstep, alter.clamp(-2, 2) as i8, octave.clamp(0, 8) as i8);
                        NoteData::with_tie(pitch, tie != 0)
                    };
                    if let Some(last) = st.emitted_events.last_mut() {
                        match &mut last.kind {
                            EventKind::Note(first) => {
                                let first_copy = *first;
                                last.kind = EventKind::Chord(vec![first_copy, note]);
                            }
                            EventKind::Chord(notes) => {
                                notes.push(note);
                            }
                            EventKind::Rest => {
                                last.kind = EventKind::Note(note);
                            }
                        }
                        if tie != 0 {
                            last.tie_to_next = true;
                        }
                    }
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "set_last_note_technique",
                |mut caller: Caller<'_, HostState>, tech_bits: i32, bend_q: i32| {
                    let st = caller.data_mut();
                    if let Some(last) = st.emitted_events.last_mut() {
                        let apply = |nd: &mut NoteData| {
                            if (tech_bits & 1) != 0 {
                                nd.technique.dead_note = true;
                            }
                            if (tech_bits & 2) != 0 {
                                nd.technique.harmonic = Some(GuitarHarmonicKind::Natural);
                            }
                            if (tech_bits & 4) != 0 {
                                nd.technique.slide = Some(GuitarSlideKind::LegatoUp);
                            } else if (tech_bits & 8) != 0 {
                                nd.technique.slide = Some(GuitarSlideKind::LegatoDown);
                            }
                            if (tech_bits & 16) != 0 {
                                nd.technique.hammer_pull = true;
                            }
                            if (tech_bits & 32) != 0 {
                                nd.technique.palm_mute = true;
                            }
                            if (tech_bits & 128) != 0 {
                                nd.technique.vibrato = true;
                            }
                            if (tech_bits & 256) != 0 {
                                nd.technique.tap = true;
                            }
                            if (tech_bits & 512) != 0 {
                                nd.technique.let_ring = true;
                            }
                            if (tech_bits & 1024) != 0 {
                                nd.technique.ghost_note = true;
                            }
                            if (tech_bits & 2048) != 0 {
                                nd.technique.brush = Some(GuitarBrushDirection::Down);
                            } else if (tech_bits & 4096) != 0 {
                                nd.technique.brush = Some(GuitarBrushDirection::Up);
                            }
                            if bend_q > 0 {
                                nd.technique.bend_quarter_tones = bend_q.clamp(1, 12) as u8;
                                nd.technique.bend_release = (tech_bits & 64) != 0;
                            }
                        };
                        match &mut last.kind {
                            EventKind::Note(n) => apply(n),
                            EventKind::Chord(ns) => {
                                if let Some(n) = ns.last_mut() {
                                    apply(n);
                                }
                            }
                            EventKind::Rest => {}
                        }
                        if (tech_bits & 16) != 0 {
                            last.slur = match last.slur {
                                SlurRole::End | SlurRole::StartAndEnd => SlurRole::StartAndEnd,
                                _ => SlurRole::Start,
                            };
                        }
                    }
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "input_note_tech_bits",
                |caller: Caller<'_, HostState>, idx: i32, n_idx: i32| {
                    caller
                        .data()
                        .input_events
                        .get(idx as usize)
                        .and_then(|e| e.notes.get(n_idx as usize))
                        .map(|n| n.tech_bits)
                        .unwrap_or(0)
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "input_note_bend_q",
                |caller: Caller<'_, HostState>, idx: i32, n_idx: i32| {
                    caller
                        .data()
                        .input_events
                        .get(idx as usize)
                        .and_then(|e| e.notes.get(n_idx as usize))
                        .map(|n| n.bend_q)
                        .unwrap_or(0)
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "extend_last_event_quarter",
                |mut caller: Caller<'_, HostState>, span_end: i32| {
                    let st = caller.data_mut();
                    let max_len = st.source_bytes.len();
                    if let Some(last) = st.emitted_events.last_mut() {
                        last.duration += quarter();
                        last.dots = decompose_duration(last.duration)
                            .map(|(_, d)| d)
                            .unwrap_or(0);
                        let clamped = (span_end.max(0) as usize).min(max_len);
                        last.source_span.end = clamped;
                        if let Some((sp, _)) = st.span_map.last_mut() {
                            sp.end = clamped;
                        }
                    } else {
                        let clamped = (span_end.max(0) as usize).min(max_len);
                        st.diagnostics.push(DialectDiagnostic::new(
                            0..clamped,
                            DiagnosticSeverity::Error,
                            DiagnosticKind::SustainDashWithoutNote,
                        ));
                    }
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "emit_error",
                |mut caller: Caller<'_, HostState>, span_start: i32, span_end: i32, code: i32| {
                    let st = caller.data_mut();
                    let s0 = (span_start.max(0) as usize).min(st.source_bytes.len());
                    let s1 = (span_end.max(span_start) as usize).min(st.source_bytes.len());
                    let tok = String::from_utf8_lossy(&st.source_bytes[s0..s1]).into_owned();
                    let kind = match code {
                        1 => DiagnosticKind::ExpectedJianpuDegree { token: tok },
                        2 => DiagnosticKind::InvalidJianpuDegree {
                            ch: tok.chars().next().unwrap_or('?'),
                        },
                        _ => DiagnosticKind::Custom(format!("plugin error #{code}: '{tok}'")),
                    };
                    st.diagnostics.push(DialectDiagnostic::new(
                        s0..s1,
                        DiagnosticSeverity::Error,
                        kind,
                    ));
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "input_event_count",
                |caller: Caller<'_, HostState>| caller.data().input_events.len() as i32,
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "input_event_is_rest",
                |caller: Caller<'_, HostState>, idx: i32| {
                    caller
                        .data()
                        .input_events
                        .get(idx as usize)
                        .map(|e| i32::from(e.is_rest))
                        .unwrap_or(1)
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "input_event_step",
                |caller: Caller<'_, HostState>, idx: i32| {
                    caller
                        .data()
                        .input_events
                        .get(idx as usize)
                        .map(|e| e.step)
                        .unwrap_or(0)
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "input_event_alter",
                |caller: Caller<'_, HostState>, idx: i32| {
                    caller
                        .data()
                        .input_events
                        .get(idx as usize)
                        .map(|e| e.alter)
                        .unwrap_or(0)
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "input_event_octave",
                |caller: Caller<'_, HostState>, idx: i32| {
                    caller
                        .data()
                        .input_events
                        .get(idx as usize)
                        .map(|e| e.octave)
                        .unwrap_or(4)
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "input_event_denom",
                |caller: Caller<'_, HostState>, idx: i32| {
                    caller
                        .data()
                        .input_events
                        .get(idx as usize)
                        .map(|e| e.denom)
                        .unwrap_or(4)
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "input_event_dots",
                |caller: Caller<'_, HostState>, idx: i32| {
                    caller
                        .data()
                        .input_events
                        .get(idx as usize)
                        .map(|e| e.dots)
                        .unwrap_or(0)
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "input_event_tie",
                |caller: Caller<'_, HostState>, idx: i32| {
                    caller
                        .data()
                        .input_events
                        .get(idx as usize)
                        .map(|e| i32::from(e.tie))
                        .unwrap_or(0)
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "input_event_note_count",
                |caller: Caller<'_, HostState>, idx: i32| {
                    caller
                        .data()
                        .input_events
                        .get(idx as usize)
                        .map(|e| e.notes.len() as i32)
                        .unwrap_or(0)
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "input_note_step",
                |caller: Caller<'_, HostState>, idx: i32, n_idx: i32| {
                    caller
                        .data()
                        .input_events
                        .get(idx as usize)
                        .and_then(|e| e.notes.get(n_idx as usize))
                        .map(|n| n.step)
                        .unwrap_or(0)
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "input_note_alter",
                |caller: Caller<'_, HostState>, idx: i32, n_idx: i32| {
                    caller
                        .data()
                        .input_events
                        .get(idx as usize)
                        .and_then(|e| e.notes.get(n_idx as usize))
                        .map(|n| n.alter)
                        .unwrap_or(0)
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "input_note_octave",
                |caller: Caller<'_, HostState>, idx: i32, n_idx: i32| {
                    caller
                        .data()
                        .input_events
                        .get(idx as usize)
                        .and_then(|e| e.notes.get(n_idx as usize))
                        .map(|n| n.octave)
                        .unwrap_or(4)
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "input_note_string",
                |caller: Caller<'_, HostState>, idx: i32, n_idx: i32| {
                    caller
                        .data()
                        .input_events
                        .get(idx as usize)
                        .and_then(|e| e.notes.get(n_idx as usize))
                        .map(|n| n.string)
                        .unwrap_or(0)
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "input_note_fret",
                |caller: Caller<'_, HostState>, idx: i32, n_idx: i32| {
                    caller
                        .data()
                        .input_events
                        .get(idx as usize)
                        .and_then(|e| e.notes.get(n_idx as usize))
                        .map(|n| n.fret)
                        .unwrap_or(-1)
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "begin_token_anchor",
                |mut caller: Caller<'_, HostState>, event_idx: i32| {
                    let st = caller.data_mut();
                    let pos = st.output_bytes.len();
                    st.open_anchor_start.insert(event_idx, pos);
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "end_token_anchor",
                |mut caller: Caller<'_, HostState>, event_idx: i32| {
                    let st = caller.data_mut();
                    let end = st.output_bytes.len();
                    if let Some(start) = st.open_anchor_start.remove(&event_idx) {
                        if let Some(ev) = st.input_events.get(event_idx as usize) {
                            st.token_anchors.push((start..end, ev.id));
                        }
                    }
                },
            )
            .map_err(|e| e.to_string())?;
        linker
            .func_wrap(
                "tacet_host",
                "emit_output_byte",
                |mut caller: Caller<'_, HostState>, byte: i32| {
                    let st = caller.data_mut();
                    if st.output_bytes.len() < 4096 {
                        st.output_bytes.push(byte as u8);
                    }
                },
            )
            .map_err(|e| e.to_string())?;
        Ok(linker)
    }

    fn trap_diagnostic(&self, source_len: usize, err: wasmi::Error) -> DialectDiagnostic {
        let msg = err.to_string();
        let kind = if msg.to_ascii_lowercase().contains("fuel") {
            DiagnosticKind::WasmPluginFuelExhausted {
                plugin: self.caps.id.to_string(),
            }
        } else {
            DiagnosticKind::WasmPluginTrap {
                plugin: self.caps.id.to_string(),
                reason: msg,
            }
        };
        DialectDiagnostic::new(0..source_len, DiagnosticSeverity::Error, kind)
    }
}

impl TextDialect for WasmDialectPlugin {
    fn capabilities(&self) -> DialectCapabilities {
        self.caps.clone()
    }

    fn project_measure(
        &self,
        _ctx: &DialectContext,
        measure: &Measure,
        doc: &ScoreDocument,
        voice_idx: usize,
    ) -> ProjectedText {
        let mut input_events = Vec::new();
        if let Some(voice) = measure.voices.get(voice_idx) {
            for &ev_id in &voice.events {
                if let Some(ev) = doc.events.get(ev_id) {
                    let (denom, dots) = decompose_duration(ev.duration).unwrap_or((4, ev.dots));
                    let encode_tech = |n: &NoteData| -> (i32, i32) {
                        let mut bits = 0i32;
                        if n.technique.dead_note {
                            bits |= 1;
                        }
                        if n.technique.harmonic.is_some() {
                            bits |= 2;
                        }
                        if let Some(sl) = n.technique.slide {
                            if sl.is_up() {
                                bits |= 4;
                            } else {
                                bits |= 8;
                            }
                        }
                        if n.technique.hammer_pull {
                            bits |= 16;
                        }
                        if n.technique.palm_mute {
                            bits |= 32;
                        }
                        if n.technique.bend_release {
                            bits |= 64;
                        }
                        if n.technique.vibrato {
                            bits |= 128;
                        }
                        if n.technique.tap {
                            bits |= 256;
                        }
                        if n.technique.let_ring {
                            bits |= 512;
                        }
                        if n.technique.ghost_note {
                            bits |= 1024;
                        }
                        match n.technique.brush {
                            Some(GuitarBrushDirection::Down) => bits |= 2048,
                            Some(GuitarBrushDirection::Up) => bits |= 4096,
                            None => {}
                        }
                        (bits, i32::from(n.technique.bend_quarter_tones))
                    };
                    let notes_vec: Vec<InputNoteSnapshot> = match &ev.kind {
                        EventKind::Rest => Vec::new(),
                        EventKind::Note(n) => {
                            let (tech_bits, bend_q) = encode_tech(n);
                            vec![InputNoteSnapshot {
                                step: n.pitch.step as i32,
                                alter: i32::from(n.pitch.alter),
                                octave: i32::from(n.pitch.octave),
                                string: n.fretted.map(|fp| i32::from(fp.string)).unwrap_or(0),
                                fret: n.fretted.map(|fp| i32::from(fp.fret)).unwrap_or(-1),
                                tech_bits,
                                bend_q,
                            }]
                        }
                        EventKind::Chord(notes) => notes
                            .iter()
                            .map(|n| {
                                let (tech_bits, bend_q) = encode_tech(n);
                                InputNoteSnapshot {
                                    step: n.pitch.step as i32,
                                    alter: i32::from(n.pitch.alter),
                                    octave: i32::from(n.pitch.octave),
                                    string: n.fretted.map(|fp| i32::from(fp.string)).unwrap_or(0),
                                    fret: n.fretted.map(|fp| i32::from(fp.fret)).unwrap_or(-1),
                                    tech_bits,
                                    bend_q,
                                }
                            })
                            .collect(),
                    };
                    if let Some(first) = notes_vec.first().copied() {
                        input_events.push(InputEventSnapshot {
                            id: ev_id,
                            is_rest: false,
                            step: first.step,
                            alter: first.alter,
                            octave: first.octave,
                            denom: denom as i32,
                            dots: i32::from(dots),
                            tie: ev.has_any_tie(),
                            notes: notes_vec,
                        });
                    } else {
                        input_events.push(InputEventSnapshot {
                            id: ev_id,
                            is_rest: true,
                            step: -1,
                            alter: 0,
                            octave: 4,
                            denom: denom as i32,
                            dots: i32::from(dots),
                            tie: false,
                            notes: Vec::new(),
                        });
                    }
                }
            }
        }

        let state = HostState {
            input_events,
            ..Default::default()
        };
        let mut store = Store::new(&self.engine, state);
        if store.set_fuel(MAX_PLUGIN_FUEL).is_err() {
            return ProjectedText {
                text: String::new(),
                token_anchors: Vec::new(),
            };
        }
        let Ok(instance) = self.linker.instantiate_and_start(&mut store, &self.module) else {
            return ProjectedText {
                text: String::new(),
                token_anchors: Vec::new(),
            };
        };

        // ABI 1: Zero-alloc host-import ABI
        if let Ok(func) = instance.get_typed_func::<(), ()>(&store, "tacet_project_host") {
            let _ = func.call(&mut store, ());
            let st = store.data();
            return ProjectedText {
                text: String::from_utf8_lossy(&st.output_bytes).into_owned(),
                token_anchors: st.token_anchors.clone(),
            };
        }

        // ABI 2: Linear-memory JSON ABI
        if let (Some(mem), Ok(alloc_fn), Ok(project_fn)) = (
            instance.get_memory(&store, "memory"),
            instance.get_typed_func::<i32, i32>(&store, "tacet_alloc"),
            instance.get_typed_func::<(i32, i32), i64>(&store, "tacet_project_measure"),
        ) {
            let payload: Vec<JsonProjectEvent> = store
                .data()
                .input_events
                .iter()
                .map(|e| JsonProjectEvent {
                    is_rest: e.is_rest,
                    step: e.step,
                    alter: e.alter,
                    octave: e.octave,
                    denom: e.denom,
                    dots: e.dots,
                    tie: e.tie,
                })
                .collect();
            let req = serde_json::to_vec(&payload).unwrap_or_default();
            if let Ok(ptr) = alloc_fn.call(&mut store, req.len() as i32) {
                if mem.write(&mut store, ptr as usize, &req).is_ok() {
                    if let Ok(packed) = project_fn.call(&mut store, (ptr, req.len() as i32)) {
                        let r_ptr = ((packed as u64) >> 32) as usize;
                        let r_len = ((packed as u64) & 0xFFFF_FFFF) as usize;
                        let mut buf = vec![0u8; r_len.min(64 * 1024)];
                        if mem.read(&store, r_ptr, &mut buf).is_ok() {
                            return ProjectedText {
                                text: String::from_utf8_lossy(&buf).into_owned(),
                                token_anchors: Vec::new(),
                            };
                        }
                    }
                }
            }
        }

        ProjectedText {
            text: String::new(),
            token_anchors: Vec::new(),
        }
    }

    fn parse_measure(&self, ctx: &DialectContext, source: &str) -> DialectParseOutput {
        let state = HostState {
            source_bytes: source.as_bytes().to_vec(),
            key_fifths: i32::from(ctx.active_key.fifths),
            time_num: i32::from(ctx.active_time.num),
            time_den: i32::from(ctx.active_time.den),
            ..Default::default()
        };
        let mut store = Store::new(&self.engine, state);
        if let Err(err) = store.set_fuel(MAX_PLUGIN_FUEL) {
            return DialectParseOutput {
                diagnostics: vec![self.trap_diagnostic(source.len(), err)],
                ..Default::default()
            };
        }
        let instance = match self.linker.instantiate_and_start(&mut store, &self.module) {
            Ok(i) => i,
            Err(err) => {
                return DialectParseOutput {
                    diagnostics: vec![self.trap_diagnostic(source.len(), err)],
                    ..Default::default()
                };
            }
        };

        // ABI 1: Zero-alloc host-import ABI
        if let Ok(func) = instance.get_typed_func::<(), ()>(&store, "tacet_parse_host") {
            if let Err(err) = func.call(&mut store, ()) {
                return DialectParseOutput {
                    diagnostics: vec![self.trap_diagnostic(source.len(), err)],
                    ..Default::default()
                };
            }
            let st = store.data();
            let mut events = st.emitted_events.clone();
            // Auto-close Hammer-On / Pull-Off slurs onto the immediately following pitched event.
            for idx in 0..events.len().saturating_sub(1) {
                let starts_hp = match &events[idx].kind {
                    EventKind::Note(n) => n.technique.hammer_pull,
                    EventKind::Chord(ns) => ns.iter().any(|n| n.technique.hammer_pull),
                    EventKind::Rest => false,
                };
                if starts_hp && !matches!(events[idx + 1].kind, EventKind::Rest) {
                    events[idx + 1].slur = match events[idx + 1].slur {
                        SlurRole::Start | SlurRole::StartAndEnd => SlurRole::StartAndEnd,
                        _ => SlurRole::End,
                    };
                }
            }
            let total_duration = events.iter().map(|e| e.duration).sum();
            let mut diagnostics = st.diagnostics.clone();
            if let Some(m_diag) =
                compute_meter_diagnostic(total_duration, ctx.active_time, source.len())
            {
                diagnostics.push(m_diag);
            }
            return DialectParseOutput {
                events,
                chords: None,
                repeat: None,
                attributes_change: None,
                is_pickup: None,
                navigation: None,
                span_map: st.span_map.clone(),
                total_duration,
                diagnostics,
            };
        }

        // ABI 2: Linear-memory JSON ABI
        if let (Some(mem), Ok(alloc_fn), Ok(parse_fn)) = (
            instance.get_memory(&store, "memory"),
            instance.get_typed_func::<i32, i32>(&store, "tacet_alloc"),
            instance.get_typed_func::<(i32, i32), i64>(&store, "tacet_parse_measure"),
        ) {
            let req = serde_json::to_vec(&JsonParseRequest {
                source: source.to_owned(),
                key_fifths: ctx.active_key.fifths,
                time_num: ctx.active_time.num,
                time_den: ctx.active_time.den,
            })
            .unwrap_or_default();
            if let Ok(ptr) = alloc_fn.call(&mut store, req.len() as i32) {
                if mem.write(&mut store, ptr as usize, &req).is_ok() {
                    match parse_fn.call(&mut store, (ptr, req.len() as i32)) {
                        Ok(packed) => {
                            let r_ptr = ((packed as u64) >> 32) as usize;
                            let r_len = ((packed as u64) & 0xFFFF_FFFF) as usize;
                            let mut buf = vec![0u8; r_len.min(64 * 1024)];
                            if mem.read(&store, r_ptr, &mut buf).is_ok() {
                                if let Ok(resp) = serde_json::from_slice::<JsonParseResponse>(&buf)
                                {
                                    let mut events = Vec::with_capacity(resp.events.len());
                                    let mut span_map = Vec::with_capacity(resp.events.len());
                                    for je in resp.events {
                                        let kind = if je.step < 0 {
                                            EventKind::Rest
                                        } else {
                                            EventKind::Note(NoteData::new(Pitch::new(
                                                DiatonicStep::from_euclid(je.step),
                                                je.alter.clamp(-2, 2),
                                                je.octave.clamp(0, 8),
                                            )))
                                        };
                                        let span = je.span_start.min(source.len())
                                            ..je.span_end.min(source.len());
                                        let idx = events.len();
                                        span_map.push((span.clone(), idx));
                                        events.push(DraftEvent {
                                            duration: Ratio::new(je.numer.max(1), je.denom.max(1)),
                                            dots: je.dots.min(2),
                                            kind,
                                            tie_to_next: je.tie,
                                            slur: SlurRole::None,
                                            articulations: None,
                                            ornaments: None,
                                            grace_notes: None,
                                            dynamic: None,
                                            source_span: span,
                                        });
                                    }
                                    let total_duration = events.iter().map(|e| e.duration).sum();
                                    let mut diagnostics: Vec<DialectDiagnostic> = resp
                                        .errors
                                        .into_iter()
                                        .map(|m| {
                                            DialectDiagnostic::new(
                                                0..source.len(),
                                                DiagnosticSeverity::Error,
                                                DiagnosticKind::Custom(m),
                                            )
                                        })
                                        .collect();
                                    if let Some(m_diag) = compute_meter_diagnostic(
                                        total_duration,
                                        ctx.active_time,
                                        source.len(),
                                    ) {
                                        diagnostics.push(m_diag);
                                    }
                                    return DialectParseOutput {
                                        events,
                                        chords: None,
                                        repeat: None,
                                        attributes_change: None,
                                        is_pickup: None,
                                        navigation: None,
                                        span_map,
                                        total_duration,
                                        diagnostics,
                                    };
                                }
                            }
                        }
                        Err(err) => {
                            return DialectParseOutput {
                                diagnostics: vec![self.trap_diagnostic(source.len(), err)],
                                ..Default::default()
                            };
                        }
                    }
                }
            }
        }

        DialectParseOutput {
            diagnostics: vec![DialectDiagnostic::new(
                0..source.len(),
                DiagnosticSeverity::Error,
                DiagnosticKind::WasmPluginTrap {
                    plugin: self.caps.id.to_string(),
                    reason: "missing supported parse export".to_owned(),
                },
            )],
            ..Default::default()
        }
    }
}
