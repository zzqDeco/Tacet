# Tacet

> **A native, GPU-accelerated music engraving, authoring, and playback studio written in Rust and GPUI.**

Tacet is a cross-platform music notation application designed around strict separation between **authoring input modalities**, **canonical musical semantics**, and **typographic engraving**. Modeled on Input Method Editor (IME) architecture, Tacet allows musicians to author scores using relative-pitch text notation, movable-do numbered notation, modal keyboard entry, direct canvas manipulation, hardware MIDI keyboards, or sandboxed WebAssembly dialects while reading from and writing to a single lossless, version-control-friendly `.tacet` intermediate representation.

---

## Architectural Principles

- **Input-Method Decoupling**: Core notation (`tacet-ir`), file codecs (`tacet-format`), engraving (`tacet-engraving`), and real-time audio (`tacet-audio`) have no dependency on any authoring frontend or UI toolkit. Every authoring dialect communicates exclusively through `tacet-authoring-api` and emits atomic `ScoreTransaction` operations against the canonical `ScoreDocument` intermediate representation.
- **Zero-Layout-Shift WYSIWYM Editing**: Engraved staves remain continuously rendered at 120 FPS and never collapse into raw text upon cursor focus. Textual measure editing takes place inside a fixed-height inline measure ribbon anchored beneath the active system while the engraved notation above updates in real time.
- **Non-Destructive Lens Merging**: Textual authoring dialects declare a `LensMask` and preserve stable `EventId` identities when patching a measure. Unprojected metadata—such as articulations, dynamics, ornaments, lyrics, and secondary voices—remains intact across edits.
- **Anchored Relative-Pitch Stability**: Relative-pitch dialects support inline absolute octave anchors (e.g., `c5`, `e4/4`) together with automatic downstream octave compensation so mid-stream pitch modifications do not cascade unintended octave shifts into subsequent measures.

### Canonical Representation Across Authoring Modalities

All authoring frontends operate over the same canonical score representation. The table below illustrates an identical measure in G major (`4/4`):

| Representation / Input Modality | Measure Encoding (G major, 4/4) |
| :--- | :--- |
| **Canonical `.tacet` IR (on disk)** | `[part.measures."0001"]` `voices = ["g4/4 b4/8 c#5/8 d5/2"]`, `chords = "0/1:G"` |
| **`lily-relative` (Inline Ribbon)** | `[G] g4/4 b8 c# d2` *(with automatic downstream octave compensation)* |
| **`jianpu-movable-do` (Inline Ribbon)** | `[G] 1 3_ #4_ 5 -` *(automatically resolved against the active key signature)* |
| **`guitar-tab-wasm` (WASM Dialect)** | `[G] 3:0/4 2:0/8 2:2/8 2:3/2` *(explicit string:fret mapping with tuning & capo)* |
| **`vim-step` / MIDI Input** | Modal canvas entry (`g` → `8` `b` `c` → `2` `d`) or real-time USB MIDI keyboard input |

---

## Core Capabilities

### SMuFL Engraving & Multi-Notation Typography (`tacet-engraving`)

- **Resolution-Independent Layout Engine**: Pure-Rust engraving operating strictly in `StaffSpaces` (`1.0 sp` equals the vertical distance between adjacent staff lines) with zero windowing or GPU dependency, producing deterministic `DisplayList`, `HitMap`, vector SVG, 300-DPI PNG, and paginated A4 vector PDF outputs.
- **Publication Typography**: Bundled SIL OFL 1.1 `Bravura` and `Petaluma` SMuFL fonts, logarithmic spring-rod horizontal spacing, adaptive system breaking, intra-measure accidental state machines, polyphonic voice collision resolution, damped-slope beaming, tapered cubic-Bézier ties and slurs, tuplets, ornaments (trills, mordents, turns, arpeggios, tremolos, glissandi), hairpins, sustain pedals, ottava lines (`8va`/`8vb`), repeats and volta brackets, rehearsal marks, and structural navigation marks (`D.C.`, `D.S.`, `To Coda`, `Fine`).
- **Four Synchronized Notation Views**: Switch instantaneously across **Five-Line Staff**, **Numbered Notation (Jianpu)**, **Staff + Jianpu Dual View**, and **Staff + Tablature Dual View** (`Opt+Cmd+J`) with synchronized rendering across the interactive canvas, A4 print preview, SVG, PNG, and PDF exports.
- **Fretted Instruments & Percussion**: 4-to-8-string guitar, bass, and ukulele tablature with 9 built-in tuning presets, capo transposition (`0`–`12`), automatic chord fretboard diagrams, pitch bends with release curves, slides, natural and artificial harmonics, hammer-ons and pull-offs, vibrato waves, tapping badges, directional brush arrows, `let ring` and `P.M.` spanners, parenthesized ghost notes, and SMuFL drum-kit notation.
- **Part Extraction & Transposing Instruments**: Individual part extraction (`Opt+Cmd+E` / `--export-parts-pdf`) with automatic H-bar multi-measure rest consolidation and live toggling between concert pitch and transposed written notation (`Ctrl+Opt+T`).

### Authoring Modalities & WebAssembly Dialect SDK (`tacet-dialects`, `tacet-dialect-sdk`)

- **Built-In Authoring Frontends**: Includes `lily-relative` (`Ctrl+1`), `jianpu-movable-do` (`Ctrl+2`), and modal `vim-step` (`Ctrl+3`), alongside direct canvas mouse gestures (vertical pitch scrubbing, duration cycling, dotted-note and tie toggles, inline header editing).
- **Direct Single-Key Tablature & Percussion Canvas Entry**: Dedicated canvas workflows on tablature staves (string cursor navigation, two-digit fret entry `0`–`29`, single-key technique toggles for bends, slides, harmonics, dead notes, hammer-ons/pull-offs, palm muting, vibrato, tapping, let ring, ghost notes, and brush strokes) and percussion staves (single-key drum voice toggling, ghost notes, and accents).
- **Sandboxed WebAssembly Dialect Plugins**: Powered by a fuel-metered `wasmi` runtime exposing the `"tacet_host"` ABI with no filesystem or network privileges. Ships with three bundled WebAssembly dialects (`fixed-do-wasm`, `guitar-tab-wasm`, and `drum-grid-wasm`) and the zero-dependency Rust guest SDK (`tacet-dialect-sdk`).

### Real-Time Audio, Practice Mixer & Synthesizer Protocol (`tacet-audio`, `tacet-synth-protocol`)

- **Real-Time Safe Audio Kernel**: Lock-free, allocation-free `cpal` rendering thread with built-in physical-modeling synthesis for acoustic piano, nylon/steel/clean/overdrive electric guitars, electric bass, and General MIDI percussion. Automatically degrades to a headless silent playback clock in environments without audio hardware.
- **Live Multi-Track Practice Mixer**: Per-part `Mute`, `Solo`, `Volume` (`CC 7`), and stereo `Pan` (`CC 10`) with lock-free mid-playback timeline hot-swapping, A–B measure range looping (`Opt+Cmd+L`), 1-bar metronome count-in (`Ctrl+Opt+K`), non-destructive practice tempo scaling (`50%`–`150%`), seamless live measure seeking, and music-stand automatic page-turn scrolling.
- **MIDI I/O & External Synthesizer Hosting (`TSP v1`)**: Hardware MIDI input/output (`midir`), virtual MIDI output port for DAW routing, quantized live MIDI recording (`Shift+Cmd+R`), and the shared-memory **Tacet Synth Protocol (`TSP v1`)** for out-of-process SoundFont (`.sf2`), WebAssembly DSP, and native plug-in synthesizer adapters with sample-accurate 14-bit pitch bend support.

### Format Interoperability (`tacet-format`)

| Format | Direction | Scope |
| :--- | :--- | :--- |
| **Tacet (`.tacet`)** | Bidirectional | Canonical, lossless, diff-friendly TOML representation |
| **MusicXML 4.0 (`.musicxml`, `.mxl`)** | Bidirectional | Full multi-part notation, tablature, percussion, mixer, and metadata |
| **Guitar Pro (`.gp`, `.gp5`, `.gp3`, `.gp4`)** | Bidirectional (`.gp`/`.gp5`); Import (`.gp3`/`.gp4`) | Multi-track tablature, tunings, capo, chord diagrams, techniques, and drums |
| **Standard MIDI (`.mid`)** | Bidirectional | Multi-channel tracks, tempo maps, programs, volume/pan, and percussion |
| **ABC Notation (`.abc`)** | Bidirectional | Lead sheets, melodies, chord symbols, and standard headers |
| **PDF / SVG / PNG / WAV** | Export | Paginated A4 vector PDF, full-part PDFs, vector SVG, 300-DPI PNG, 16-bit PCM WAV |

### Workbench, Design System & Internationalization (`tacet-app`, `tacet-ui`, `tacet-i18n`)

- **Multi-Pane Desktop Workbench**: Drag-reorderable multi-tab strip, horizontal and vertical split panes (`Cmd+\` / `Shift+Cmd+\`), Quick Open (`Cmd+P`), searchable Command Palette (`Cmd+K`), Go to Measure (`Cmd+G`), Go to Symbol (`Shift+Cmd+O`), Find in Score (`Cmd+F`), workspace directory explorer with external disk-change detection, and crash-safe hot-exit session persistence.
- **Tokenized Design System**: Shared `tacet-ui` component and token layer enforcing concentric border-radius geometry and WCAG contrast standards across three visual themes (*Classic Engraving*, *Real Book Jazz*, and *Midnight Studio*).
- **Six-Locale Internationalization**: Data-driven TOML localization across English (`en-US`), Simplified Chinese (`zh-CN`), Japanese (`ja-JP`), Korean (`ko-KR`), French (`fr-FR`), and German (`de-DE`), covering native menus, dialogs, parser diagnostics, command palette entries, and the built-in seven-chapter User Manual (`Cmd+?` / `F1`).

---

## Workspace Architecture

```text
Tacet/
├── assets/                       # Bundled SIL OFL 1.1 Bravura & Petaluma SMuFL fonts and metadata
├── docs/ARCHITECTURE.md          # Engineering specification and subsystem design notes
├── tests/                        # 152-work ground-truth corpus and Golden PNG visual baselines
└── crates/
    ├── tacet-ir                  # Canonical ScoreDocument IR, exact Ratio durations, ScoreTransaction, Undo/Redo
    ├── tacet-format              # Codecs for .tacet, MusicXML 4.0 / .mxl, Guitar Pro (.gp/.gp5), MIDI, and ABC
    ├── tacet-engraving           # Pure-Rust SMuFL layout engine, multi-notation views, SVG, PNG, A4 pagination & PDF
    ├── tacet-authoring-api       # TextDialect, ModalInputController, LensMask, and InlineSessionState contracts
    ├── tacet-dialect-sdk         # Zero-dependency Rust SDK for authoring sandboxed WASM notation dialects
    ├── tacet-dialects            # Built-in authoring dialects and fuel-metered wasmi plugin host
    ├── tacet-synth-protocol      # TSP v1 shared-memory IPC wire protocol and external adapter discovery
    ├── tacet-audio               # Lock-free cpal synthesis kernel, live mixer hot-swap, WAV renderer, and MIDI I/O
    ├── tacet-i18n                # Headless 6-locale TOML translation bundles, diagnostics, and user manual
    ├── tacet-ui                  # Tokenized GPUI design system, color palettes, typography, and reusable components
    └── tacet-app                 # Native GPUI desktop workbench, macOS/Windows/Linux packaging hooks, and CLI
```

---

## Installation & Usage

### Prebuilt Binaries

Signed and verified release packages are published on the [GitHub Releases](https://github.com/zzqDeco/Tacet/releases) page:

- **macOS (Apple Silicon)**: Developer-ID signed and Apple-notarized `.dmg` installer, `.tar.gz` archive, and Homebrew Cask (`tacet.rb`)
- **Linux (`x86_64`)**: `.tar.gz` archive with application icon and `install-linux.sh`
- **Windows (`x86_64`)**: `.zip` portable archive

### Building from Source

Requires **Rust 1.89 or later**:

```sh
cargo run --release -p tacet-app
cargo run --release -p tacet-app -- --lang en-US   # en-US | zh-CN | ja-JP | ko-KR | fr-FR | de-DE
```

### Command-Line Interface

Tacet exposes headless export, batch conversion, and diagnostic commands directly from the desktop binary:

```sh
# Open a score in the desktop studio
tacet path/to/score.tacet

# Export notation and audio artifacts
tacet --export-pdf score.tacet score.pdf --view staff         # staff | jianpu | dual | staff-tab
tacet --export-parts-pdf score.tacet ./parts-pdf
tacet --export-png score.tacet score.png --view staff-tab
tacet --export-svg score.tacet score.svg
tacet --export-musicxml score.tacet score.musicxml
tacet --export-mxl score.tacet score.mxl
tacet --export-gp score.tacet score.gp
tacet --export-gp5 score.tacet score.gp5
tacet --export-midi score.tacet score.mid
tacet --export-wav score.tacet score.wav

# Batch conversion and runtime diagnostics
tacet --batch-convert ./in_dir ./out_dir --to pdf             # pdf | svg | musicxml | mid | tacet | gp | gp5
tacet --check-plugins
tacet --benchmark
tacet --smoke-test
tacet --ui-self-test
tacet --version
```

### Essential Keyboard Shortcuts

Comprehensive gesture and shortcut documentation is available inside the application under **Menu Bar → `Tacet → About Tacet (User Manual)…`** (`Cmd+?` / `F1`).

| Shortcut | Action |
| :--- | :--- |
| `Cmd+N` / `Cmd+O` / `Cmd+S` / `Cmd+W` | New score tab / Open score / Save / Close active tab |
| `Cmd+P` / `Cmd+K` / `Cmd+F` | Quick Open / Command Palette / Find in Score |
| `Cmd+G` / `Shift+Cmd+O` | Go to Measure / Go to Symbol (Parts & Rehearsal Marks) |
| `Cmd+\` / `Shift+Cmd+\` / `Cmd+B` | Split pane right / Split pane down / Toggle File Drawer |
| `Cmd+D` / `Ctrl+1` `Ctrl+2` `Ctrl+3` | Cycle or select `lily-relative` / `jianpu-movable-do` / `vim-step` |
| `Opt+Cmd+J` / `Opt+Cmd+E` / `Ctrl+Opt+T` | Cycle notation view / Cycle extracted part / Toggle concert pitch |
| `Cmd+Enter` / `Space` / `Opt+Cmd+L` | Play or stop / Toggle A–B range or full-score loop |
| `Ctrl+Opt+S` / `Ctrl+Opt+U` / `Ctrl+Opt+Shift+U` | Live mixer: toggle Part Solo / toggle Part Mute / clear all |
| `Ctrl+Opt+G` / `Ctrl+Opt+Shift+G` / `Ctrl+Opt+F` | Export `.gp` / Export `.gp5` / Toggle chord fretboard diagrams |
| `Cmd+E` / `Opt+Cmd+G` / `Ctrl+Cmd+P` / `Opt+Cmd+W` | Export SVG / 300-DPI PNG / Vector PDF / 16-bit WAV |
| `Cmd+Z` / `Shift+Cmd+Z` | Undo / Redo across all dialects and canvas gestures |
| `Opt+Cmd+T` / `Shift+Cmd+L` / `Cmd+?` | Cycle visual theme / Cycle UI locale / Open User Manual |

---

## Verification & Quality Assurance

Every pull request is validated across macOS, Linux, and Windows by a multi-tier verification suite:

- **Static Analysis & Supply Chain**: `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, and `cargo deny check`.
- **Automated Visual & Typographic Auditing**: Deterministic 2D bounding-box geometry checks, multi-layer pixel alpha-mask collision auditing (`resvg` + `tiny-skia`), and SSIM Golden PNG visual regression tests.
- **Cross-Engine Differential Verification**: Automated differential testing comparing Tacet's notation semantics, accidental state machines, transposition, and engraving output against **Verovio**, **music21**, and **GNU LilyPond** across a 152-work ground-truth corpus.
- **End-to-End Runtime Self-Tests**: Headless codec/audio/engraving smoke tests (`--smoke-test`) and live native window UI integration tests (`--ui-self-test`).

```sh
cargo fmt --all -- --check
cargo deny check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p tacet-app -- --smoke-test
cargo run -p tacet-app -- --ui-self-test
```

---

## Governance & Contributing

Tacet follows a trunk-based GitButler pull-request workflow targeting `main` and immutable semantic release branches (`release/vX.Y.Z` cut strictly from verified `main`). Architectural invariants and contribution guidelines are documented in [`AGENTS.md`](AGENTS.md) and [`CONTRIBUTING.md`](CONTRIBUTING.md).

## License

Licensed under the [Apache License, Version 2.0](LICENSE). Bundled `Bravura` and `Petaluma` SMuFL music fonts are distributed under the SIL Open Font License 1.1 (`assets/fonts/OFL-*.txt`).
