//! Tacet Synth Protocol (`TSP v1`): unified wire protocol, shared-memory audio/event data plane,
//! adapter manifest discovery, and timeout-isolated out-of-process host bridge.
//!
//! External synthesizer adapters (`.sf2` SoundFont, WebAssembly DSP, macOS AudioUnit, CLAP, VST3)
//! run in independent child processes outside Tacet core, speaking:
//! 1. **Control Plane**: UTF-8 line-delimited JSON (`NDJSON`) over `stdin` / `stdout`.
//! 2. **Data Plane**: Zero-copy file-backed `mmap` (`TspSharedBlock`, `36,896` bytes `#[repr(C)]`)
//!    carrying sample-accurate `TspMidiEvent`s and planar stereo `f32` PCM buffers.

use std::fs::{self, File, OpenOptions};
use std::io::{self, BufRead, BufReader, Write};
use std::path::{Path, PathBuf};
use std::process::{Child, ChildStdin, Command, Stdio};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::mpsc::{self, Receiver};
use std::thread;
use std::time::{Duration, Instant};

use anyhow::{bail, Context, Result};
use memmap2::{MmapMut, MmapOptions};
use serde::{Deserialize, Serialize};

/// Shared-memory header magic bytes (`"TSP1"`).
pub const TSP_MAGIC: u32 = 0x5453_5031;
/// Current Tacet Synth Protocol major wire version.
pub const TSP_PROTOCOL_VERSION: u32 = 1;
/// Maximum stereo sample frames per `ProcessBlock` transfer.
pub const TSP_MAX_FRAMES: usize = 4096;
/// Maximum sample-accurate MIDI events per `ProcessBlock` transfer.
pub const TSP_MAX_EVENTS: usize = 512;

/// Event opcodes stored in [`TspMidiEvent::kind`].
pub const TSP_EV_NOTE_ON: u8 = 1;
pub const TSP_EV_NOTE_OFF: u8 = 2;
pub const TSP_EV_CONTROL_CHANGE: u8 = 3;
pub const TSP_EV_PROGRAM_CHANGE: u8 = 4;
pub const TSP_EV_ALL_NOTES_OFF: u8 = 5;
/// 14-bit MIDI Pitch Bend (`data1` = LSB 7-bit, `data2` = MSB 7-bit; `8192` = center).
pub const TSP_EV_PITCH_BEND: u8 = 6;

/// Shared block flag bit: indicates faster-than-real-time offline rendering (`--export-wav`).
pub const TSP_FLAG_OFFLINE: u32 = 1 << 0;

static NEXT_SHM_NONCE: AtomicU64 = AtomicU64::new(1);

/// Single sample-accurate MIDI/control event inside [`TspSharedBlock`].
#[repr(C)]
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct TspMidiEvent {
    /// Sample offset within the current block (`0..frames`).
    pub frame_offset: u16,
    /// Event opcode (`TSP_EV_*`).
    pub kind: u8,
    /// MIDI channel `0..=15`.
    pub channel: u8,
    /// MIDI note `0..=127`, controller number `0..=127`, or program number `0..=127`.
    pub data1: u8,
    /// Velocity `0..=127` or CC value `0..=127`.
    pub data2: u8,
    pub _pad: u16,
}

impl TspMidiEvent {
    pub const fn note_on(frame_offset: u16, channel: u8, midi: u8, velocity: u8) -> Self {
        Self {
            frame_offset,
            kind: TSP_EV_NOTE_ON,
            channel: channel & 0x0F,
            data1: midi & 0x7F,
            data2: velocity & 0x7F,
            _pad: 0,
        }
    }

    pub const fn note_off(frame_offset: u16, channel: u8, midi: u8) -> Self {
        Self {
            frame_offset,
            kind: TSP_EV_NOTE_OFF,
            channel: channel & 0x0F,
            data1: midi & 0x7F,
            data2: 0,
            _pad: 0,
        }
    }

    pub const fn control_change(frame_offset: u16, channel: u8, controller: u8, value: u8) -> Self {
        Self {
            frame_offset,
            kind: TSP_EV_CONTROL_CHANGE,
            channel: channel & 0x0F,
            data1: controller & 0x7F,
            data2: value & 0x7F,
            _pad: 0,
        }
    }

    pub const fn program_change(frame_offset: u16, channel: u8, program: u8) -> Self {
        Self {
            frame_offset,
            kind: TSP_EV_PROGRAM_CHANGE,
            channel: channel & 0x0F,
            data1: program & 0x7F,
            data2: 0,
            _pad: 0,
        }
    }

    pub const fn all_notes_off(frame_offset: u16) -> Self {
        Self {
            frame_offset,
            kind: TSP_EV_ALL_NOTES_OFF,
            channel: 0,
            data1: 0,
            data2: 0,
            _pad: 0,
        }
    }

    /// Creates a 14-bit MIDI Pitch Bend event (`value_14bit` in `0..=16383`, center `8192`).
    pub const fn pitch_bend(frame_offset: u16, channel: u8, value_14bit: u16) -> Self {
        let clamped = if value_14bit > 0x3FFF {
            0x3FFF
        } else {
            value_14bit
        };
        Self {
            frame_offset,
            kind: TSP_EV_PITCH_BEND,
            channel: channel & 0x0F,
            data1: (clamped & 0x7F) as u8,
            data2: ((clamped >> 7) & 0x7F) as u8,
            _pad: 0,
        }
    }

    /// Decodes the 14-bit pitch bend value from `data1` (LSB) and `data2` (MSB).
    pub const fn pitch_bend_value(&self) -> u16 {
        (((self.data2 & 0x7F) as u16) << 7) | ((self.data1 & 0x7F) as u16)
    }
}

/// Fixed-size zero-copy shared-memory data plane block (`36,896` bytes exact).
#[repr(C)]
pub struct TspSharedBlock {
    pub magic: u32,
    pub version: u32,
    pub sample_rate: u32,
    pub frames: u32,
    pub event_count: u32,
    pub flags: u32,
    pub seq: u64,
    pub events: [TspMidiEvent; TSP_MAX_EVENTS],
    pub left: [f32; TSP_MAX_FRAMES],
    pub right: [f32; TSP_MAX_FRAMES],
}

/// Cross-platform file-backed `mmap` wrapper over [`TspSharedBlock`].
pub struct TspSharedMemory {
    path: PathBuf,
    owned_by_host: bool,
    mmap: MmapMut,
    _file: File,
}

impl TspSharedMemory {
    /// Creates and maps a fresh shared-memory block owned by the host (unlinked on `Drop`).
    pub fn create_host(sample_rate: u32) -> Result<Self> {
        let nonce = NEXT_SHM_NONCE.fetch_add(1, Ordering::Relaxed);
        let pid = std::process::id();
        let path = std::env::temp_dir().join(format!("tacet-tsp-{pid}-{nonce}.shm"));
        let size = std::mem::size_of::<TspSharedBlock>() as u64;
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(true)
            .open(&path)
            .with_context(|| format!("failed to create TSP shm file {}", path.display()))?;
        file.set_len(size)
            .with_context(|| format!("failed to size TSP shm file {}", path.display()))?;

        // SAFETY: `file` was just created exclusively for this session and sized to
        // `size_of::<TspSharedBlock>()`. Access between host and adapter process is strictly
        // serialized by the `ProcessBlock` -> `BlockReady` control-plane handshake.
        let mmap = unsafe {
            MmapOptions::new()
                .len(size as usize)
                .map_mut(&file)
                .context("failed to mmap TSP shared block")?
        };
        let mut shm = Self {
            path,
            owned_by_host: true,
            mmap,
            _file: file,
        };
        let blk = shm.block_mut();
        blk.magic = TSP_MAGIC;
        blk.version = TSP_PROTOCOL_VERSION;
        blk.sample_rate = sample_rate;
        blk.frames = 0;
        blk.event_count = 0;
        blk.flags = 0;
        blk.seq = 0;
        Ok(shm)
    }

    /// Attaches to an existing host-created shared-memory block from an external adapter process.
    pub fn open_guest(path: &Path) -> Result<Self> {
        let size = std::mem::size_of::<TspSharedBlock>();
        let file = OpenOptions::new()
            .read(true)
            .write(true)
            .open(path)
            .with_context(|| format!("failed to open TSP shm file {}", path.display()))?;
        let meta = file.metadata()?;
        if (meta.len() as usize) < size {
            bail!(
                "TSP shm file {} too small ({} < {size})",
                path.display(),
                meta.len()
            );
        }
        // SAFETY: `file` is at least `size_of::<TspSharedBlock>()` bytes long, and host/guest
        // mutations are strictly serialized by the `ProcessBlock` -> `BlockReady` handshake.
        let mmap = unsafe {
            MmapOptions::new()
                .len(size)
                .map_mut(&file)
                .context("failed to mmap guest TSP shared block")?
        };
        let shm = Self {
            path: path.to_path_buf(),
            owned_by_host: false,
            mmap,
            _file: file,
        };
        let blk = shm.block();
        if blk.magic != TSP_MAGIC || blk.version != TSP_PROTOCOL_VERSION {
            bail!(
                "invalid TSP shm header (magic=0x{:08x}, version={})",
                blk.magic,
                blk.version
            );
        }
        Ok(shm)
    }

    pub fn path(&self) -> &Path {
        &self.path
    }

    pub fn block(&self) -> &TspSharedBlock {
        let ptr = self.mmap.as_ptr();
        debug_assert!(self.mmap.len() >= std::mem::size_of::<TspSharedBlock>());
        debug_assert!((ptr as usize).is_multiple_of(std::mem::align_of::<TspSharedBlock>()));
        // SAFETY: `mmap` is page-aligned (>= 4096 bytes) and sized to `size_of::<TspSharedBlock>()`.
        // All fields of `TspSharedBlock` are plain scalars/arrays valid for any bit pattern.
        unsafe { &*(ptr as *const TspSharedBlock) }
    }

    pub fn block_mut(&mut self) -> &mut TspSharedBlock {
        let ptr = self.mmap.as_mut_ptr();
        debug_assert!(self.mmap.len() >= std::mem::size_of::<TspSharedBlock>());
        debug_assert!((ptr as usize).is_multiple_of(std::mem::align_of::<TspSharedBlock>()));
        // SAFETY: `mmap` is exclusively borrowed mutably here, page-aligned, and sized to
        // `size_of::<TspSharedBlock>()`; host/guest access is turn-based across `ProcessBlock`.
        unsafe { &mut *(ptr as *mut TspSharedBlock) }
    }
}

impl Drop for TspSharedMemory {
    fn drop(&mut self) {
        if self.owned_by_host {
            let _ = fs::remove_file(&self.path);
        }
    }
}

/// Target instrument / patch descriptor reported by an external adapter via `ListTargets`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct SynthTargetDescriptor {
    pub id: String,
    pub display_name: String,
    #[serde(default)]
    pub kind: String,
}

/// Host -> Adapter NDJSON control-plane request.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "op", rename_all = "snake_case")]
pub enum HostRequest {
    Handshake {
        protocol_version: u32,
    },
    ListTargets,
    Configure {
        sample_rate: u32,
        max_frames: u32,
        shm_path: String,
    },
    LoadTarget {
        target: String,
    },
    ProcessBlock {
        frames: u32,
        event_count: u32,
        seq: u64,
    },
    AllNotesOff,
    OpenEditor,
    CloseEditor,
    Shutdown,
}

/// Adapter -> Host NDJSON control-plane response.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(tag = "status", rename_all = "snake_case")]
pub enum AdapterResponse {
    Handshake {
        protocol_version: u32,
        adapter_id: String,
        display_name: String,
        #[serde(default)]
        supports_offline_render: bool,
        #[serde(default)]
        supports_editor_gui: bool,
        #[serde(default)]
        file_extensions: Vec<String>,
    },
    Targets {
        targets: Vec<SynthTargetDescriptor>,
    },
    Configured,
    TargetLoaded {
        display_name: String,
    },
    BlockReady {
        frames: u32,
        seq: u64,
    },
    Ok,
    Error {
        message: String,
    },
}

/// Declarative manifest (`<id>.toml`) placed alongside an external adapter executable in `synth-adapters/`.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct AdapterManifest {
    pub protocol_version: u32,
    pub id: String,
    pub display_name: String,
    pub executable: String,
    #[serde(default)]
    pub file_extensions: Vec<String>,
    #[serde(default = "default_true")]
    pub supports_offline_render: bool,
    #[serde(default)]
    pub supports_system_targets: bool,
    #[serde(default)]
    pub supports_editor_gui: bool,
}

fn default_true() -> bool {
    true
}

/// Adapter discovered from disk along with its resolved executable path and probed system/patch targets.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct DiscoveredAdapter {
    pub manifest: AdapterManifest,
    pub executable_path: PathBuf,
    pub targets: Vec<SynthTargetDescriptor>,
}

/// Returns the directory scanned for external TSP synthesizer adapters (`TACET_SYNTH_ADAPTER_DIR`
/// override, or OS-standard `Tacet/synth-adapters`).
pub fn default_synth_adapter_dir() -> Option<PathBuf> {
    if let Ok(val) = std::env::var("TACET_SYNTH_ADAPTER_DIR") {
        let trimmed = val.trim();
        if !trimmed.is_empty() {
            return Some(PathBuf::from(trimmed));
        }
    }
    #[cfg(target_os = "macos")]
    {
        let home = std::env::var_os("HOME").map(PathBuf::from)?;
        Some(
            home.join("Library")
                .join("Application Support")
                .join("Tacet")
                .join("synth-adapters"),
        )
    }
    #[cfg(target_os = "windows")]
    {
        if let Some(appdata) = std::env::var_os("APPDATA").map(PathBuf::from) {
            return Some(appdata.join("Tacet").join("synth-adapters"));
        }
        let home = std::env::var_os("USERPROFILE").map(PathBuf::from)?;
        Some(home.join(".tacet").join("synth-adapters"))
    }
    #[cfg(all(not(target_os = "macos"), not(target_os = "windows")))]
    {
        if let Some(xdg) = std::env::var_os("XDG_CONFIG_HOME").map(PathBuf::from) {
            return Some(xdg.join("tacet").join("synth-adapters"));
        }
        let home = std::env::var_os("HOME").map(PathBuf::from)?;
        Some(home.join(".config").join("tacet").join("synth-adapters"))
    }
}

/// Scans `default_synth_adapter_dir()` for installed `TSP v1` external adapters.
pub fn discover_adapters() -> Vec<DiscoveredAdapter> {
    default_synth_adapter_dir()
        .map(|dir| discover_adapters_in_dir(&dir))
        .unwrap_or_default()
}

/// Scans `dir` for `*.toml` adapter manifests, resolves executables, and probes `ListTargets`.
pub fn discover_adapters_in_dir(dir: &Path) -> Vec<DiscoveredAdapter> {
    let Ok(entries) = fs::read_dir(dir) else {
        return Vec::new();
    };
    let mut manifests: Vec<PathBuf> = entries
        .flatten()
        .map(|e| e.path())
        .filter(|p| p.extension().and_then(|s| s.to_str()) == Some("toml"))
        .collect();
    manifests.sort();

    let mut out = Vec::new();
    for m_path in manifests {
        let Ok(raw) = fs::read_to_string(&m_path) else {
            continue;
        };
        let Ok(manifest) = toml::from_str::<AdapterManifest>(&raw) else {
            continue;
        };
        if manifest.protocol_version != TSP_PROTOCOL_VERSION {
            continue;
        }
        let Some(exe) = resolve_adapter_executable(dir, &manifest.executable) else {
            continue;
        };
        let targets = if manifest.supports_system_targets {
            probe_adapter_targets(&exe, Duration::from_millis(1500)).unwrap_or_default()
        } else {
            Vec::new()
        };
        out.push(DiscoveredAdapter {
            manifest,
            executable_path: exe,
            targets,
        });
    }
    out
}

fn resolve_adapter_executable(dir: &Path, executable: &str) -> Option<PathBuf> {
    let raw = PathBuf::from(executable);
    let candidate = if raw.is_absolute() {
        raw
    } else {
        dir.join(&raw)
    };
    if candidate.is_file() {
        return Some(candidate);
    }
    #[cfg(target_os = "windows")]
    {
        let with_exe = candidate.with_extension("exe");
        if with_exe.is_file() {
            return Some(with_exe);
        }
    }
    None
}

/// Briefly spawns `executable` to perform `Handshake` + `ListTargets` + `Shutdown`.
pub fn probe_adapter_targets(
    executable: &Path,
    timeout: Duration,
) -> Result<Vec<SynthTargetDescriptor>> {
    let mut proc = AdapterProcess::spawn_raw(executable, &[])?;
    let hs = proc.rpc(
        &HostRequest::Handshake {
            protocol_version: TSP_PROTOCOL_VERSION,
        },
        timeout,
    )?;
    match hs {
        AdapterResponse::Handshake {
            protocol_version, ..
        } if protocol_version == TSP_PROTOCOL_VERSION => {}
        other => bail!("unexpected handshake response: {other:?}"),
    }
    let resp = proc.rpc(&HostRequest::ListTargets, timeout)?;
    let _ = proc.rpc(&HostRequest::Shutdown, Duration::from_millis(100));
    match resp {
        AdapterResponse::Targets { targets } => Ok(targets),
        AdapterResponse::Error { message } => bail!("list_targets error: {message}"),
        other => bail!("unexpected list_targets response: {other:?}"),
    }
}

struct AdapterProcess {
    child: Child,
    stdin: ChildStdin,
    stdout_rx: Receiver<io::Result<String>>,
}

impl AdapterProcess {
    fn spawn_raw(executable: &Path, extra_env: &[(&str, &str)]) -> Result<Self> {
        let mut cmd = Command::new(executable);
        cmd.stdin(Stdio::piped())
            .stdout(Stdio::piped())
            .stderr(Stdio::null());
        for &(k, v) in extra_env {
            cmd.env(k, v);
        }
        let mut child = cmd
            .spawn()
            .with_context(|| format!("failed to spawn TSP adapter {}", executable.display()))?;
        let stdin = child
            .stdin
            .take()
            .context("TSP adapter missing piped stdin")?;
        let stdout = child
            .stdout
            .take()
            .context("TSP adapter missing piped stdout")?;
        let (tx, rx) = mpsc::channel();
        thread::Builder::new()
            .name("tacet-tsp-stdout".to_owned())
            .spawn(move || {
                let mut reader = BufReader::new(stdout);
                loop {
                    let mut line = String::new();
                    match reader.read_line(&mut line) {
                        Ok(0) => break,
                        Ok(_) => {
                            if tx.send(Ok(line)).is_err() {
                                break;
                            }
                        }
                        Err(err) => {
                            let _ = tx.send(Err(err));
                            break;
                        }
                    }
                }
            })
            .context("failed to spawn TSP stdout reader thread")?;
        Ok(Self {
            child,
            stdin,
            stdout_rx: rx,
        })
    }

    fn rpc(&mut self, req: &HostRequest, timeout: Duration) -> Result<AdapterResponse> {
        let mut payload = serde_json::to_string(req)?;
        payload.push('\n');
        self.stdin
            .write_all(payload.as_bytes())
            .context("failed writing request to TSP adapter")?;
        self.stdin
            .flush()
            .context("failed flushing request to TSP adapter")?;
        let line = self
            .stdout_rx
            .recv_timeout(timeout)
            .context("TSP adapter timed out or exited unexpectedly")??;
        let resp: AdapterResponse = serde_json::from_str(line.trim())
            .with_context(|| format!("malformed TSP adapter JSON response: {}", line.trim()))?;
        Ok(resp)
    }

    fn shutdown_best_effort(&mut self) {
        let _ = self.rpc(&HostRequest::Shutdown, Duration::from_millis(30));
        let deadline = Instant::now() + Duration::from_millis(30);
        while Instant::now() < deadline {
            if let Ok(Some(_)) = self.child.try_wait() {
                return;
            }
            thread::sleep(Duration::from_millis(3));
        }
        let _ = self.child.kill();
        let _ = self.child.wait();
    }
}

impl Drop for AdapterProcess {
    fn drop(&mut self) {
        self.shutdown_best_effort();
    }
}

/// Active host session managing one out-of-process external TSP synthesizer adapter.
pub struct TspAdapterSession {
    proc: AdapterProcess,
    shm: TspSharedMemory,
    seq: u64,
    pub adapter_id: String,
    pub adapter_display_name: String,
    pub target_display_name: String,
    pub supports_offline_render: bool,
    pub supports_editor_gui: bool,
}

impl TspAdapterSession {
    /// Spawns `executable`, negotiates `TSP v1`, attaches shared memory, and loads `target` if given.
    pub fn spawn(executable: &Path, sample_rate: u32, target: Option<&str>) -> Result<Self> {
        Self::spawn_with_env(executable, sample_rate, target, &[])
    }

    /// Same as [`Self::spawn`], passing optional environment variables to the child process.
    pub fn spawn_with_env(
        executable: &Path,
        sample_rate: u32,
        target: Option<&str>,
        extra_env: &[(&str, &str)],
    ) -> Result<Self> {
        let mut proc = AdapterProcess::spawn_raw(executable, extra_env)?;
        let hs = proc.rpc(
            &HostRequest::Handshake {
                protocol_version: TSP_PROTOCOL_VERSION,
            },
            Duration::from_secs(2),
        )?;
        let (adapter_id, adapter_display_name, supports_offline_render, supports_editor_gui) =
            match hs {
                AdapterResponse::Handshake {
                    protocol_version,
                    adapter_id,
                    display_name,
                    supports_offline_render,
                    supports_editor_gui,
                    ..
                } => {
                    if protocol_version != TSP_PROTOCOL_VERSION {
                        bail!(
                            "TSP protocol version mismatch: host={TSP_PROTOCOL_VERSION}, adapter={protocol_version}"
                        );
                    }
                    (
                        adapter_id,
                        display_name,
                        supports_offline_render,
                        supports_editor_gui,
                    )
                }
                AdapterResponse::Error { message } => bail!("adapter handshake failed: {message}"),
                other => bail!("unexpected adapter handshake response: {other:?}"),
            };

        let shm = TspSharedMemory::create_host(sample_rate)?;
        let cfg_resp = proc.rpc(
            &HostRequest::Configure {
                sample_rate,
                max_frames: TSP_MAX_FRAMES as u32,
                shm_path: shm.path().to_string_lossy().into_owned(),
            },
            Duration::from_secs(2),
        )?;
        match cfg_resp {
            AdapterResponse::Configured => {}
            AdapterResponse::Error { message } => bail!("adapter configure failed: {message}"),
            other => bail!("unexpected configure response: {other:?}"),
        }

        let target_display_name = if let Some(t) = target {
            let load_resp = proc.rpc(
                &HostRequest::LoadTarget {
                    target: t.to_owned(),
                },
                Duration::from_secs(4),
            )?;
            match load_resp {
                AdapterResponse::TargetLoaded { display_name } => display_name,
                AdapterResponse::Error { message } => {
                    bail!("adapter load_target '{t}' failed: {message}")
                }
                other => bail!("unexpected load_target response: {other:?}"),
            }
        } else {
            adapter_display_name.clone()
        };

        Ok(Self {
            proc,
            shm,
            seq: 0,
            adapter_id,
            adapter_display_name,
            target_display_name,
            supports_offline_render,
            supports_editor_gui,
        })
    }

    /// Processes one block of up to [`TSP_MAX_FRAMES`] stereo frames with sample-accurate `events`.
    pub fn process_block(
        &mut self,
        events: &[TspMidiEvent],
        frames: usize,
        offline: bool,
        out_l: &mut [f32],
        out_r: &mut [f32],
    ) -> Result<()> {
        let n = frames.min(TSP_MAX_FRAMES).min(out_l.len()).min(out_r.len());
        if n == 0 {
            return Ok(());
        }
        let ev_count = events.len().min(TSP_MAX_EVENTS);
        self.seq = self.seq.wrapping_add(1);
        let seq = self.seq;

        {
            let blk = self.shm.block_mut();
            blk.frames = n as u32;
            blk.event_count = ev_count as u32;
            blk.flags = if offline { TSP_FLAG_OFFLINE } else { 0 };
            blk.seq = seq;
            blk.events[..ev_count].copy_from_slice(&events[..ev_count]);
            blk.left[..n].fill(0.0);
            blk.right[..n].fill(0.0);
        }

        let timeout = if offline {
            Duration::from_secs(5)
        } else {
            Duration::from_millis(250)
        };
        let resp = self.proc.rpc(
            &HostRequest::ProcessBlock {
                frames: n as u32,
                event_count: ev_count as u32,
                seq,
            },
            timeout,
        )?;
        match resp {
            AdapterResponse::BlockReady {
                seq: r_seq,
                frames: r_frames,
            } => {
                if r_seq != seq {
                    bail!("TSP sequence mismatch: expected {seq}, got {r_seq}");
                }
                let copy_n = (r_frames as usize).min(n);
                let blk = self.shm.block();
                for i in 0..copy_n {
                    let l = blk.left[i];
                    let r = blk.right[i];
                    out_l[i] = if l.is_finite() {
                        l.clamp(-1.0, 1.0)
                    } else {
                        0.0
                    };
                    out_r[i] = if r.is_finite() {
                        r.clamp(-1.0, 1.0)
                    } else {
                        0.0
                    };
                }
                if copy_n < n {
                    out_l[copy_n..n].fill(0.0);
                    out_r[copy_n..n].fill(0.0);
                }
                Ok(())
            }
            AdapterResponse::Error { message } => bail!("adapter process_block error: {message}"),
            other => bail!("unexpected process_block response: {other:?}"),
        }
    }

    pub fn all_notes_off(&mut self) -> Result<()> {
        let _ = self
            .proc
            .rpc(&HostRequest::AllNotesOff, Duration::from_millis(250))?;
        Ok(())
    }

    pub fn open_editor(&mut self) -> Result<()> {
        match self
            .proc
            .rpc(&HostRequest::OpenEditor, Duration::from_secs(2))?
        {
            AdapterResponse::Ok => Ok(()),
            AdapterResponse::Error { message } => bail!("{message}"),
            other => bail!("unexpected open_editor response: {other:?}"),
        }
    }

    pub fn close_editor(&mut self) -> Result<()> {
        match self
            .proc
            .rpc(&HostRequest::CloseEditor, Duration::from_secs(2))?
        {
            AdapterResponse::Ok => Ok(()),
            AdapterResponse::Error { message } => bail!("{message}"),
            other => bail!("unexpected close_editor response: {other:?}"),
        }
    }
}

/// Static capability metadata reported by a guest adapter during `Handshake`.
#[derive(Debug, Clone)]
pub struct GuestAdapterInfo {
    pub adapter_id: String,
    pub display_name: String,
    pub supports_offline_render: bool,
    pub supports_editor_gui: bool,
    pub file_extensions: Vec<String>,
}

/// Trait implemented by external synthesizer adapters (and test harnesses) using [`run_guest_stdio_loop`].
pub trait TspGuestSynth {
    fn info(&self) -> GuestAdapterInfo;
    fn list_targets(&mut self) -> Vec<SynthTargetDescriptor> {
        Vec::new()
    }
    fn configure(&mut self, sample_rate: u32, max_frames: usize) -> Result<()>;
    fn load_target(&mut self, target: &str) -> Result<String>;
    fn handle_event(&mut self, ev: &TspMidiEvent);
    fn render_segment(&mut self, left: &mut [f32], right: &mut [f32]);
    fn all_notes_off(&mut self);
}

/// Slices `[0..frames]` at every `TspMidiEvent::frame_offset`, dispatching events sample-accurately
/// before rendering each contiguous sub-segment.
pub fn render_sample_accurate<G: TspGuestSynth + ?Sized>(
    guest: &mut G,
    events: &[TspMidiEvent],
    left: &mut [f32],
    right: &mut [f32],
) {
    let total = left.len().min(right.len());
    if total == 0 {
        return;
    }
    if events.is_empty() {
        guest.render_segment(&mut left[..total], &mut right[..total]);
        return;
    }
    let mut sorted: Vec<TspMidiEvent> = events.to_vec();
    sorted.sort_by_key(|e| e.frame_offset);

    let mut cursor = 0usize;
    let mut ev_idx = 0usize;
    while cursor < total {
        while ev_idx < sorted.len() && (sorted[ev_idx].frame_offset as usize).min(total) <= cursor {
            guest.handle_event(&sorted[ev_idx]);
            ev_idx += 1;
        }
        let next_pos = sorted
            .get(ev_idx)
            .map(|e| (e.frame_offset as usize).min(total))
            .unwrap_or(total);
        let seg_end = next_pos.max(cursor + 1).min(total);
        if seg_end > cursor {
            guest.render_segment(&mut left[cursor..seg_end], &mut right[cursor..seg_end]);
            cursor = seg_end;
        }
    }
    while ev_idx < sorted.len() {
        guest.handle_event(&sorted[ev_idx]);
        ev_idx += 1;
    }
}

/// Runs the blocking `TSP v1` NDJSON + shared-memory loop over `stdin` / `stdout`.
pub fn run_guest_stdio_loop<G: TspGuestSynth>(guest: &mut G) -> Result<()> {
    let stdin = io::stdin();
    let stdout = io::stdout();
    let mut reader = BufReader::new(stdin.lock());
    let mut writer = stdout.lock();
    let mut shm: Option<TspSharedMemory> = None;
    let mut ev_scratch = Vec::with_capacity(TSP_MAX_EVENTS);

    loop {
        let mut line = String::new();
        let n = reader.read_line(&mut line)?;
        if n == 0 {
            break;
        }
        let trimmed = line.trim();
        if trimmed.is_empty() {
            continue;
        }
        let req: HostRequest = match serde_json::from_str(trimmed) {
            Ok(r) => r,
            Err(err) => {
                write_response(
                    &mut writer,
                    &AdapterResponse::Error {
                        message: format!("invalid request JSON: {err}"),
                    },
                )?;
                continue;
            }
        };

        let mut should_exit = false;
        let resp = match req {
            HostRequest::Handshake { protocol_version } => {
                if protocol_version != TSP_PROTOCOL_VERSION {
                    AdapterResponse::Error {
                        message: format!(
                            "unsupported protocol version {protocol_version} (expected {TSP_PROTOCOL_VERSION})"
                        ),
                    }
                } else {
                    let info = guest.info();
                    AdapterResponse::Handshake {
                        protocol_version: TSP_PROTOCOL_VERSION,
                        adapter_id: info.adapter_id,
                        display_name: info.display_name,
                        supports_offline_render: info.supports_offline_render,
                        supports_editor_gui: info.supports_editor_gui,
                        file_extensions: info.file_extensions,
                    }
                }
            }
            HostRequest::ListTargets => AdapterResponse::Targets {
                targets: guest.list_targets(),
            },
            HostRequest::Configure {
                sample_rate,
                max_frames,
                shm_path,
            } => match TspSharedMemory::open_guest(Path::new(&shm_path)).and_then(|opened| {
                guest.configure(sample_rate, (max_frames as usize).min(TSP_MAX_FRAMES))?;
                Ok(opened)
            }) {
                Ok(opened) => {
                    shm = Some(opened);
                    AdapterResponse::Configured
                }
                Err(err) => AdapterResponse::Error {
                    message: err.to_string(),
                },
            },
            HostRequest::LoadTarget { target } => match guest.load_target(&target) {
                Ok(display_name) => AdapterResponse::TargetLoaded { display_name },
                Err(err) => AdapterResponse::Error {
                    message: err.to_string(),
                },
            },
            HostRequest::ProcessBlock {
                frames,
                event_count,
                seq,
            } => {
                if let Some(mem) = shm.as_mut() {
                    let n_frames = (frames as usize).min(TSP_MAX_FRAMES);
                    let n_events = (event_count as usize).min(TSP_MAX_EVENTS);
                    let blk = mem.block_mut();
                    ev_scratch.clear();
                    ev_scratch.extend_from_slice(&blk.events[..n_events]);
                    blk.left[..n_frames].fill(0.0);
                    blk.right[..n_frames].fill(0.0);
                    render_sample_accurate(
                        guest,
                        &ev_scratch,
                        &mut blk.left[..n_frames],
                        &mut blk.right[..n_frames],
                    );
                    AdapterResponse::BlockReady {
                        frames: n_frames as u32,
                        seq,
                    }
                } else {
                    AdapterResponse::Error {
                        message: "adapter not configured before process_block".to_owned(),
                    }
                }
            }
            HostRequest::AllNotesOff => {
                guest.all_notes_off();
                AdapterResponse::Ok
            }
            HostRequest::OpenEditor | HostRequest::CloseEditor => AdapterResponse::Error {
                message: "adapter does not provide a native editor GUI".to_owned(),
            },
            HostRequest::Shutdown => {
                should_exit = true;
                AdapterResponse::Ok
            }
        };

        write_response(&mut writer, &resp)?;
        if should_exit {
            break;
        }
    }
    Ok(())
}

fn write_response<W: Write>(writer: &mut W, resp: &AdapterResponse) -> Result<()> {
    let mut s = serde_json::to_string(resp)?;
    s.push('\n');
    writer.write_all(s.as_bytes())?;
    writer.flush()?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn wire_struct_sizes_match_tsp_v1_contract() {
        assert_eq!(std::mem::size_of::<TspMidiEvent>(), 8);
        assert_eq!(std::mem::size_of::<TspSharedBlock>(), 36_896);

        let center = TspMidiEvent::pitch_bend(7, 2, 8192);
        assert_eq!(center.kind, TSP_EV_PITCH_BEND);
        assert_eq!(center.channel, 2);
        assert_eq!(center.data1, 0);
        assert_eq!(center.data2, 64);
        assert_eq!(center.pitch_bend_value(), 8192);

        let max_pb = TspMidiEvent::pitch_bend(0, 1, 20_000);
        assert_eq!(max_pb.data1, 127);
        assert_eq!(max_pb.data2, 127);
        assert_eq!(max_pb.pitch_bend_value(), 16_383);
    }

    #[test]
    fn shared_memory_host_and_guest_roundtrip_and_cleans_up() {
        let mut host = TspSharedMemory::create_host(44_100).expect("create host shm");
        let shm_path = host.path().to_path_buf();
        assert!(shm_path.exists());

        host.block_mut().events[0] = TspMidiEvent::note_on(12, 1, 69, 108);
        host.block_mut().event_count = 1;
        host.block_mut().frames = 64;

        let mut guest = TspSharedMemory::open_guest(&shm_path).expect("open guest shm");
        assert_eq!(guest.block().magic, TSP_MAGIC);
        assert_eq!(guest.block().sample_rate, 44_100);
        assert_eq!(
            guest.block().events[0],
            TspMidiEvent::note_on(12, 1, 69, 108)
        );
        guest.block_mut().left[0] = 0.5;
        guest.block_mut().right[0] = -0.25;

        assert!((host.block().left[0] - 0.5).abs() < 1e-6);
        assert!((host.block().right[0] + 0.25).abs() < 1e-6);

        drop(guest);
        assert!(shm_path.exists(), "guest drop must not unlink host shm");
        drop(host);
        assert!(!shm_path.exists(), "host drop must unlink shm file");
    }

    #[test]
    fn sample_accurate_slicer_splits_at_exact_frame_offsets() {
        struct GateSynth {
            on: bool,
        }
        impl TspGuestSynth for GateSynth {
            fn info(&self) -> GuestAdapterInfo {
                GuestAdapterInfo {
                    adapter_id: "gate".to_owned(),
                    display_name: "Gate".to_owned(),
                    supports_offline_render: true,
                    supports_editor_gui: false,
                    file_extensions: Vec::new(),
                }
            }
            fn configure(&mut self, _: u32, _: usize) -> Result<()> {
                Ok(())
            }
            fn load_target(&mut self, t: &str) -> Result<String> {
                Ok(t.to_owned())
            }
            fn handle_event(&mut self, ev: &TspMidiEvent) {
                match ev.kind {
                    TSP_EV_NOTE_ON => self.on = true,
                    TSP_EV_NOTE_OFF | TSP_EV_ALL_NOTES_OFF => self.on = false,
                    _ => {}
                }
            }
            fn render_segment(&mut self, left: &mut [f32], right: &mut [f32]) {
                let v = if self.on { 1.0 } else { 0.0 };
                left.fill(v);
                right.fill(v);
            }
            fn all_notes_off(&mut self) {
                self.on = false;
            }
        }

        let mut synth = GateSynth { on: false };
        let events = [
            TspMidiEvent::note_off(24, 0, 60),
            TspMidiEvent::note_on(10, 0, 60, 100),
        ];
        let mut l = vec![0.0f32; 32];
        let mut r = vec![0.0f32; 32];
        render_sample_accurate(&mut synth, &events, &mut l, &mut r);
        assert!(l[..10].iter().all(|&s| s == 0.0));
        assert!(l[10..24].iter().all(|&s| s == 1.0));
        assert!(l[24..].iter().all(|&s| s == 0.0));
    }

    #[test]
    fn manifest_toml_roundtrips_and_nonexistent_dir_returns_empty() {
        let raw = r#"
protocol_version = 1
id = "sf2"
display_name = "SoundFont (.sf2) Synth"
executable = "tacet-adapter-sf2"
file_extensions = ["sf2"]
supports_offline_render = true
supports_system_targets = true
"#;
        let m: AdapterManifest = toml::from_str(raw).expect("parse manifest");
        assert_eq!(m.id, "sf2");
        assert_eq!(m.file_extensions, vec!["sf2"]);
        assert!(m.supports_offline_render);
        assert!(m.supports_system_targets);
        assert!(!m.supports_editor_gui);

        let missing = std::env::temp_dir().join("tacet-nonexistent-adapters-dir-xyz");
        assert!(discover_adapters_in_dir(&missing).is_empty());
    }
}
