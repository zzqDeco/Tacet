<p align="center">
  <img src="assets/readme/logo.png" alt="Tacet" width="96" />
</p>

<h1 align="center">Tacet</h1>

<p align="center">
  <strong>Native 120 FPS sheet music studio with pluggable input methods and publication-grade SMuFL engraving.</strong>
</p>

<p align="center">
  <a href="https://github.com/zzqDeco/Tacet/releases/latest"><img src="https://img.shields.io/github/v/release/zzqDeco/Tacet?label=release&color=2f6feb" alt="Latest Release" /></a>
  <a href="https://github.com/zzqDeco/Tacet/actions/workflows/ci.yml"><img src="https://github.com/zzqDeco/Tacet/actions/workflows/ci.yml/badge.svg" alt="CI" /></a>
  <img src="https://img.shields.io/badge/platform-macOS%20%7C%20Linux%20%7C%20Windows-555" alt="Platforms: macOS, Linux, Windows" />
  <a href="LICENSE"><img src="https://img.shields.io/badge/license-Apache--2.0-2da44e" alt="License: Apache-2.0" /></a>
</p>

<p align="center">
  <a href="#installation"><b>Download</b></a> ·
  <a href="#how-it-works"><b>How It Works</b></a> ·
  <a href="#features"><b>Features</b></a> ·
  <a href="#formats--cli"><b>Formats &amp; CLI</b></a> ·
  <a href="#plugins--extensibility"><b>Plugins</b></a> ·
  <a href="docs/ARCHITECTURE.md"><b>Architecture</b></a> ·
  <a href="CONTRIBUTING.md"><b>Contributing</b></a>
</p>

<p align="center">
  <picture>
    <source media="(prefers-color-scheme: dark)" srcset="assets/readme/studio-dark.png" />
    <source media="(prefers-color-scheme: light)" srcset="assets/readme/studio-light.png" />
    <img src="assets/readme/studio-light.png" alt="Tacet Studio running natively on macOS" width="100%" />
  </picture>
</p>

<br />

Music notation tools have historically forced a choice between point-and-click desktop editors that slow down rapid entry and batch text compilers (like LilyPond or ABC) that sacrifice immediate visual feedback and lock collaborators into one syntax.

**Tacet treats music entry like an Input Method Editor (IME).** Built in Rust on [GPUI](https://www.gpui.rs/), it decouples *how you enter music* from *what the score stores* and *how it is engraved*. Musicians working in LilyPond-style relative pitch, movable-do Jianpu numbers, Guitar TAB, Drum grids, modal Vim keys, direct mouse gestures, or hardware MIDI keyboards all edit the exact same lossless, Git-friendly `.tacet` score live at 120 FPS.

---

## How It Works

Every input method projects and patches the same canonical measure without disturbing unprojected dynamics, articulations, lyrics, or secondary voices. Here is the opening bar of *Ode to Joy* (G major, `4/4`) across four authoring habits:

| Authoring Habit | Measure 1 Input |
| :--- | :--- |
| **Lily-Relative** (`Ctrl+1`) | `[G] b4/4(\mf b c d)` *(anchored relative pitch with downstream octave guard)* |
| **Jianpu Movable-Do** (`Ctrl+2`) | `[G] 3 3 4 5` *(resolved automatically against `1 = G`)* |
| **Guitar TAB (WASM)** | `[G] 2:0/4 2:0/4 2:1/4 2:3/4` *(explicit `string:fret` with tuning & capo)* |
| **Vim Step / MIDI** (`Ctrl+3`) | `b` `b` `c` `d` on canvas, or play directly on a USB MIDI keyboard |

<details>
<summary>View the canonical <code>.tacet</code> representation stored on disk</summary>

```toml
[score]
version = 1
title = "Ode to Joy (Theme)"
composer = "Ludwig van Beethoven"
key = "G"
time = "4/4"
tempo = 116

[[part]]
id = "p1"
name = "Piano RH"
clef = "treble"

[part.measures."0001"]
rehearsal = "A"
chords = "0/1:G"
voices = ["b4/4(@mf b4/4 c5/4 d5/4)"]
lyrics = "0:Freu- 1:de 2:schö- 3:ner"
```

</details>

<p align="center">
  <img src="assets/readme/showcase-dual-jianpu.png" alt="Synchronized Five-Line Staff and Movable-Do Jianpu Dual View" width="880" />
  <br />
  <sub><em>Synchronized Five-Line Staff and Movable-Do Jianpu Dual View — engraved natively by Tacet's pure-Rust Bravura engine.</em></sub>
</p>

---

## Features

### Zero-Layout-Shift Live Engraving & Four Notation Views
- **Continuous engraved canvas**: Staves never collapse into raw source code on focus; inline measure editing lives in a floating ribbon anchored directly beneath the active system while notation re-engraves on every keystroke.
- **Four synchronized views (`Opt+Cmd+J`)**: Switch instantaneously between **Five-Line Staff**, **Numbered Notation (Jianpu)**, **Staff + Jianpu Dual**, and **Staff + Guitar TAB Dual** across the interactive editor, A4 print preview, SVG, PNG, and vector PDF.
- **Publication SMuFL typography**: Bundled `Bravura` and `Petaluma` fonts, logarithmic spring-rod spacing, polyphonic collision avoidance, tuplets, ornaments, hairpins, ottava lines, repeats/voltas, rehearsal marks, concert-pitch toggling, and single-part extraction with automatic multi-measure rest consolidation.

### Guitar, Bass & Percussion Studio
- **Complete fretted-instrument notation**: 4-to-8-string tablature, 9 tuning presets (Standard, Drop D, E♭, DADGAD, Open G, 7-String, 4/5-String Bass, Ukulele), capo (`0`–`12`), automatic chord fretboard diagrams, bends with release curves, slides, harmonics, vibrato, tapping, strummed brush arrows, `let ring`, palm muting, and ghost notes.
- **Direct single-key canvas entry**: Type frets (`0`–`29`) and technique keys directly on TAB staves, or toggle kicks, snares, hi-hats, cymbals, toms, ghost notes, and accents directly on SMuFL Drum Kit staves.
- **Bidirectional Guitar Pro support**: Native multi-track import and export for `.gp` (GP7/GP8) and `.gp5`, plus `.gp3`/`.gp4` import.

<p align="center">
  <img src="assets/readme/showcase-guitar-drums.png" alt="Drop-D Guitar Tablature and SMuFL Drum Kit engraving" width="880" />
  <br />
  <sub><em>Drop-D Guitar Tablature (chord diagrams, ghost fret, tap, vibrato, full bend, natural harmonic, let ring) paired with SMuFL Drum Kit notation.</em></sub>
</p>

### Real-Time Audio, Practice Transport & Live Mixer
- **Zero-allocation built-in synthesis**: Real-time physical-modeling engines for acoustic piano, nylon/steel/clean/overdrive guitars, electric bass, and General MIDI percussion, with graceful headless fallback on CI servers.
- **Live practice controls**: Hot-swappable mid-playback per-part `Mute`, `Solo`, `Volume`, and `Pan`, A–B measure range looping, 1-bar metronome count-in, non-destructive `50%`–`150%` tempo scaling, seamless click-to-seek, and music-stand automatic page turns.
- **MIDI I/O**: Hardware MIDI input/output, virtual MIDI DAW routing, and quantized live MIDI recording (`Shift+Cmd+R`).

### Multi-Pane Workbench & Six-Language Interface
- **IDE-grade score workspace**: Drag-reorderable tabs, horizontal and vertical split panes, Quick Open (`Cmd+P`), searchable Command Palette (`Cmd+K`), Go to Measure (`Cmd+G`), Find in Score (`Cmd+F`), workspace directory explorer with external file-change detection, and crash-safe hot-exit session restore.
- **Three themes & six locales**: Switch live across *Classic Engraving*, *Real Book Jazz*, and *Midnight Studio* themes, and six full translations (`en-US`, `zh-CN`, `ja-JP`, `ko-KR`, `fr-FR`, `de-DE`) including a built-in seven-chapter User Manual (`Cmd+?` / `F1`).

---

## Installation

### Prebuilt Releases

Download signed release archives from [GitHub Releases](https://github.com/zzqDeco/Tacet/releases/latest):

| Platform | Package | Notes |
| :--- | :--- | :--- |
| **macOS** (`arm64`) | `.dmg` / `.tar.gz` / `tacet.rb` | Developer-ID signed & Apple-notarized; Homebrew Cask included per release |
| **Linux** (`x86_64`) | `.tar.gz` | Bundled desktop entry, icons, MIME types, and `install-linux.sh` |
| **Windows** (`x86_64`) | `.zip` | Portable native GUI and CLI archive |

### Building from Source

Requires **Rust 1.89 or later**:

```sh
git clone https://github.com/zzqDeco/Tacet.git
cd Tacet
cargo run --release -p tacet-app
```

<details>
<summary>Linux build prerequisites (Debian / Ubuntu &amp; Fedora)</summary>

```sh
# Debian / Ubuntu
sudo apt install pkg-config libasound2-dev libfontconfig1-dev libfreetype-dev libwayland-dev libxkbcommon-dev libvulkan-dev

# Fedora
sudo dnf install pkg-config alsa-lib-devel fontconfig-devel freetype-devel wayland-devel libxkbcommon-devel vulkan-loader-devel
```

</details>

---

## Formats & CLI

| Format | Direction | Scope |
| :--- | :--- | :--- |
| **Tacet (`.tacet`)** | Read / Write | Lossless, measure-scoped TOML built for clean Git diffs |
| **MusicXML 4.0 (`.musicxml`, `.mxl`)** | Read / Write | Multi-part notation, tablature, percussion, mixer, and metadata |
| **Guitar Pro (`.gp`, `.gp5`, `.gp3`, `.gp4`)** | Read / Write (`.gp`/`.gp5`); Read (`.gp3`/`.gp4`) | Multi-track tablature, tunings, capo, chord diagrams, techniques, and drums |
| **Standard MIDI (`.mid`)** | Read / Write | Multi-channel tracks, tempo maps, GM programs, volume/pan, and drums |
| **ABC Notation (`.abc`)** | Read / Write | Melodies, chord symbols, and standard lead-sheet headers |
| **PDF / SVG / PNG / WAV** | Export | Paginated A4 vector PDF, individual part PDFs, SVG, 300-DPI PNG, 16-bit WAV |

The desktop executable doubles as a headless CLI for publishing and batch conversion:

```sh
# Render scores in any view mode (staff | jianpu | dual | staff-tab)
tacet --export-pdf score.tacet score.pdf --view dual
tacet --export-parts-pdf score.tacet ./parts-pdf
tacet --export-png score.tacet score.png --view staff-tab

# Convert between notation and audio formats
tacet --export-musicxml score.tacet score.musicxml
tacet --export-gp score.tacet score.gp
tacet --export-wav score.tacet score.wav

# Batch-convert a folder (pdf | svg | musicxml | mid | tacet | gp | gp5)
tacet --batch-convert ./scores ./out --to pdf
```

Run `tacet --help` for the complete flag reference, `--check-plugins`, and `--benchmark`.

---

## Plugins & Extensibility

- **WebAssembly Notation Dialects ([`tacet-dialect-sdk`](crates/tacet-dialect-sdk))** — Write custom input languages in zero-dependency Rust targeting `wasm32-unknown-unknown`. Plugins execute in a fuel-metered `wasmi` sandbox with no filesystem or network privileges and include a native `cargo test` host stub. Ships with `fixed-do-wasm`, `guitar-tab-wasm`, and `drum-grid-wasm`.
- **External Synthesizer Adapters ([`tacet-synth-protocol`](crates/tacet-synth-protocol))** — Host out-of-process SoundFont (`.sf2`), WebAssembly DSP, and native audio plug-in adapters over the shared-memory `TSP v1` protocol with sample-accurate MIDI and 14-bit pitch bend.

---

## Architecture, Verification & Contributing

Tacet is structured as an 11-crate Rust workspace enforcing strict separation between headless notation/engraving/audio crates and the GPUI desktop UI. Every pull request is validated across macOS, Linux, and Windows by static analysis (`cargo fmt`, `cargo clippy -D warnings`, `cargo deny`), multi-layer pixel alpha-mask collision auditing, SSIM Golden PNG visual regression, live-window UI self-tests, and cross-engine differential verification against **Verovio**, **music21**, and **GNU LilyPond** across a 152-work ground-truth corpus.

- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) — Subsystem topology, IR model, engraving pipeline, and audio architecture
- [`CONTRIBUTING.md`](CONTRIBUTING.md) — Local verification matrix, GitButler PR workflow, and immutable release governance
- [`SECURITY.md`](SECURITY.md) — Vulnerability reporting and WASM sandbox guarantees

---

## License

Tacet is licensed under the [Apache License, Version 2.0](LICENSE). Bundled `Bravura` and `Petaluma` SMuFL music fonts are distributed under the SIL Open Font License 1.1 (`assets/fonts/OFL-*.txt`).
