<div align="center">

<img src="assets/readme/logo.png" alt="Tacet" width="104" />

# Tacet

**A native sheet music studio with pluggable input methods and publication-grade SMuFL engraving.**

[![CI](https://github.com/zzqDeco/Tacet/actions/workflows/ci.yml/badge.svg)](https://github.com/zzqDeco/Tacet/actions/workflows/ci.yml)
[![Latest Release](https://img.shields.io/github/v/release/zzqDeco/Tacet?color=2f6feb)](https://github.com/zzqDeco/Tacet/releases/latest)
[![License: Apache-2.0](https://img.shields.io/badge/license-Apache--2.0-brightgreen)](LICENSE)

[Why Tacet](#why-tacet) ·
[Showcase](#showcase) ·
[Installation](#installation) ·
[Formats & CLI](#formats--cli) ·
[Extensibility](#extensibility) ·
[Architecture](docs/ARCHITECTURE.md) ·
[Contributing](CONTRIBUTING.md)

</div>

---

## Why Tacet

Music notation tools have long split into two camps: point-and-click desktop editors that grow tedious during rapid entry and produce opaque binary files, and batch text compilers (such as LilyPond or ABC) that trade away live visual interaction and bind every collaborator to a single syntax.

**Tacet bridges both.** Written in Rust and rendered natively at 120 FPS with [GPUI](https://www.gpui.rs/), Tacet decouples **how you enter music** from **what the score represents**—just as an input method editor (IME) separates keystrokes from canonical Unicode text. Musicians working in LilyPond-style relative pitch, movable-do Jianpu numbers, Guitar TAB, Drum grids, modal Vim keys, mouse gestures, or hardware MIDI keyboards all edit the exact same lossless, Git-friendly `.tacet` score live.

### Highlights

- **Write music your way** — Switch freely between relative-pitch text, movable-do Jianpu (`1`–`7`), direct canvas tablature and drum-kit keys, modal step input, mouse pitch scrubbing, MIDI keyboards, and sandboxed WebAssembly dialects.
- **Zero-layout-shift WYSIWYM** — Engraved staves never collapse into raw text when focused. Inline measure editing lives in a compact ribbon beneath the active system while notation re-engraves on every keystroke, preserving unprojected dynamics, articulations, lyrics, and secondary voices.
- **Four synchronized notation views** — Toggle seamlessly between Five-Line Staff, Numbered Notation (Jianpu), Staff + Jianpu Dual, and Staff + Guitar TAB Dual across the interactive canvas, A4 print preview, SVG, PNG, and PDF exports.
- **Full guitar, bass & percussion engraving** — 4-to-8-string tablature with 9 tuning presets, capo (`0`–`12`), automatic chord fretboard diagrams, bends with release curves, slides, harmonics, vibrato, tapping, strummed brush arrows, `let ring`, palm muting, ghost notes, and SMuFL drum-kit notation.
- **Practice-ready audio & live mixer** — Zero-allocation built-in synthesis for piano, acoustic/electric/overdrive guitars, electric bass, and drums; live mid-playback per-part `Mute`/`Solo`/`Volume`/`Pan`; A–B range looping, count-in, `50%`–`150%` practice speed scaling, and automatic page turns.
- **Open formats & headless CLI** — Lossless `.tacet` files plus MusicXML 4.0 (`.musicxml`/`.mxl`), Guitar Pro (`.gp`/`.gp5`), Standard MIDI, ABC, vector PDF/SVG, 300-DPI PNG, and 16-bit PCM WAV.

---

## Showcase

<p align="center">
  <img src="assets/readme/showcase-dual-jianpu.png" alt="Ode to Joy engraved in synchronized Five-Line Staff and Movable-Do Jianpu Dual View" width="880" />
  <br />
  <sub><em>Synchronized Five-Line Staff and Movable-Do Jianpu Dual View — rendered directly by Tacet's pure-Rust Bravura engine.</em></sub>
</p>

### One Score, Any Input Habit

Every input method projects and patches the same measure without altering unrelated markings. Here is the opening bar of *Ode to Joy* (G major, `4/4`) across four authoring habits:

| Authoring Habit | Opening Measure Input |
| :--- | :--- |
| **Lily-Relative** (`Ctrl+1`) | `[G] b4 b c d` *(anchored relative pitch with downstream octave guard)* |
| **Jianpu Movable-Do** (`Ctrl+2`) | `[G] 3 3 4 5` *(resolved automatically against `1 = G`)* |
| **Guitar TAB (WASM)** | `[G] 2:0/4 2:0/4 2:1/4 2:3/4` *(explicit `string:fret` with tuning & capo)* |
| **Vim Step / MIDI** (`Ctrl+3`) | `b` `b` `c` `d` on canvas, or play directly on a USB MIDI keyboard |

<details>
<summary>View the canonical <code>.tacet</code> file stored on disk</summary>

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
chords = "0/1:G"
voices = ["b4/4(@mf b4/4 c5/4 d5/4)"]
lyrics = "0:Freu- 1:de 2:schö- 3:ner"
```

</details>

<p align="center">
  <img src="assets/readme/showcase-guitar-drums.png" alt="Drop-D Guitar Tablature with chord diagrams, techniques, and SMuFL Drum Kit" width="880" />
  <br />
  <sub><em>Drop-D Guitar Tablature (chord fretboard diagrams, ghost fret, tap, vibrato, full bend, natural harmonic, let ring) paired with SMuFL Drum Kit notation.</em></sub>
</p>

---

## Installation

### Prebuilt Binaries

Download signed, ready-to-run builds for your platform from [GitHub Releases](https://github.com/zzqDeco/Tacet/releases/latest):

- **macOS (Apple Silicon)** — Developer-ID signed and Apple-notarized `.dmg` installer, `.tar.gz` archive, or Homebrew Cask (`tacet.rb` attached to each release).
- **Linux (`x86_64`)** — `.tar.gz` archive bundled with desktop metadata and `install-linux.sh`.
- **Windows (`x86_64`)** — Portable `.zip` archive with native GUI and CLI support.

### Building from Source

Requires **Rust 1.89 or later**:

```sh
git clone https://github.com/zzqDeco/Tacet.git
cd Tacet
cargo run --release -p tacet-app
```

Tacet ships with a six-language interface (`en-US`, `zh-CN`, `ja-JP`, `ko-KR`, `fr-FR`, `de-DE`) selectable via `--lang <locale>` or `Shift+Cmd+L`. Full keyboard shortcuts, canvas gestures, and editing workflows are documented inside the application under **Tacet → About Tacet (User Manual)…** (`Cmd+?` / `F1`).

---

## Formats & CLI

| Format | Support | Notes |
| :--- | :--- | :--- |
| **Tacet (`.tacet`)** | Read / Write | Lossless, measure-scoped TOML designed for clean Git diffs |
| **MusicXML 4.0 (`.musicxml`, `.mxl`)** | Read / Write | Full multi-part notation, tablature, percussion, mixer, and metadata |
| **Guitar Pro (`.gp`, `.gp5`, `.gp3`, `.gp4`)** | Read / Write (`.gp`/`.gp5`); Read (`.gp3`/`.gp4`) | Multi-track tablature, tunings, capo, chord diagrams, techniques, and drums |
| **Standard MIDI (`.mid`)** | Read / Write | Multi-channel tracks, tempo map, programs, volume/pan, and percussion |
| **ABC Notation (`.abc`)** | Read / Write | Melodies, chord symbols, and standard lead-sheet headers |
| **PDF / SVG / PNG / WAV** | Export | Paginated A4 vector PDF, individual part PDFs, vector SVG, 300-DPI PNG, 16-bit WAV |

The desktop binary doubles as a headless CLI for publishing pipelines and batch conversions:

```sh
# Render publication output in any notation view (staff | jianpu | dual | staff-tab)
tacet --export-pdf score.tacet score.pdf --view dual
tacet --export-parts-pdf score.tacet ./parts-pdf
tacet --export-png score.tacet score.png --view staff-tab
tacet --export-svg score.tacet score.svg

# Convert between notation and audio formats
tacet --export-musicxml score.tacet score.musicxml
tacet --export-gp score.tacet score.gp
tacet --export-wav score.tacet score.wav

# Batch-convert a directory (pdf | svg | musicxml | mid | tacet | gp | gp5)
tacet --batch-convert ./scores ./out --to pdf
```

Run `tacet --help` for the complete flag reference, plugin diagnostics (`--check-plugins`), and engraving benchmarks (`--benchmark`).

---

## Extensibility

- **WebAssembly Notation Dialects ([`tacet-dialect-sdk`](crates/tacet-dialect-sdk))** — Author custom input languages in Rust targeting `wasm32-unknown-unknown`. Plugins execute in a fuel-metered `wasmi` sandbox with no filesystem or network access and ship with a native `cargo test` stub host. Tacet bundles `fixed-do-wasm`, `guitar-tab-wasm`, and `drum-grid-wasm` as reference implementations.
- **External Synthesizer Adapters (`TSP v1`)** — Tacet hosts out-of-process SoundFont (`.sf2`), WebAssembly DSP, and native plug-in synthesizers over a shared-memory IPC protocol ([`tacet-synth-protocol`](crates/tacet-synth-protocol)) with sample-accurate MIDI and 14-bit pitch-bend events.

---

## Architecture & Verification

Tacet is organized as an 11-crate Rust workspace enforcing strict dependency boundaries between headless notation/engraving/audio crates and the GPUI desktop workbench:

| Crate | Responsibility |
| :--- | :--- |
| `tacet-ir` | Canonical `ScoreDocument` IR, exact rational durations, reversible transactions, and part extraction |
| `tacet-format` | Codecs for `.tacet`, MusicXML 4.0 / `.mxl`, Guitar Pro (`.gp`/`.gp5`), MIDI, and ABC |
| `tacet-engraving` | Headless SMuFL layout engine (`Bravura` & `Petaluma`), 4 notation views, SVG, PNG, and vector PDF |
| `tacet-authoring-api` | `TextDialect` and `ModalInputController` contracts, `LensMask`, and `EventId`-preserving patching |
| `tacet-dialect-sdk` | Zero-dependency Rust SDK for authoring sandboxed WASM notation dialects |
| `tacet-dialects` | Built-in frontends (`lily-relative`, `jianpu-movable-do`, `vim-step`) and `wasmi` plugin host |
| `tacet-synth-protocol` | `TSP v1` shared-memory synthesizer IPC protocol and external adapter discovery |
| `tacet-audio` | Lock-free `cpal` physical-modeling synthesis, live mixer hot-swap, WAV export, and MIDI I/O |
| `tacet-i18n` | Declarative 6-locale TOML bundles, semantic diagnostics, and built-in 7-chapter User Manual |
| `tacet-ui` | Tokenized GPUI design system, WCAG-verified themes, and shared workbench components |
| `tacet-app` | Native multi-tab/split-pane GPUI studio, packaging hooks, CLI, and live UI self-test harness |

Every pull request is verified across macOS, Linux, and Windows via `cargo fmt`, `cargo clippy -D warnings`, `cargo deny`, full unit and integration tests, multi-layer pixel alpha-mask collision auditing, SSIM Golden PNG regression, and cross-engine differential verification against **Verovio**, **music21**, and **GNU LilyPond** across a 152-work ground-truth corpus.

For detailed subsystem internals, contribution workflow, and security guarantees, see [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md), [`CONTRIBUTING.md`](CONTRIBUTING.md), and [`SECURITY.md`](SECURITY.md).

---

## License

Tacet is licensed under the [Apache License, Version 2.0](LICENSE). Bundled `Bravura` and `Petaluma` SMuFL music fonts are distributed under the SIL Open Font License 1.1 (`assets/fonts/OFL-*.txt`).
