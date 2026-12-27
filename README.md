# Tacet

> **Live WYSIWYM sheet music studio** — a native 120 FPS Rust + GPUI score editor with an IME-style pluggable authoring layer.

Tacet decouples **how you like to write music** from **what the score means** and **how it is engraved**. Just as writers choose Pinyin, Shuangpin, or Wubi while every document stores canonical Unicode, Tacet lets musicians write using **anchored LilyPond-style relative pitch**, **movable-do Jianpu numbers (首调简谱)**, or **Vim / MIDI step input** on top of the exact same lossless, Git-diff-friendly `.tacet` score file.

---

## Key Highlights (`v0.6.0`)

- **Publication Engraving, Part Extraction & 6-Language Polish**: Multi-voice rest separation and simultaneous notehead 2nd/unison collision avoidance, boxed **Rehearsal Marks** (`[A]`/`[B]`), **Tremolo** slashes & **Glissando** strokes, **Part Extraction** (`⌥⌘E` / `--export-parts-pdf`) with automatic H-bar **multi-measure rest collapsing**, native **Jianpu** & synchronized **Staff + Jianpu Dual View** (`⌥⌘J`), and 100% localized 6-language UI (`zh-CN`, `en-US`, `ja-JP`, `ko-KR`, `fr-FR`, `de-DE`) + updated 7-chapter User Manual.
- **Unified Command Palette (`⌘K` / `/`), Live MIDI Recording & Mixer**: Searchable palette for hairpins, sustain pedal, `8va`/`8vb`, grace notes, ornaments, pickups, D.C./D.S./Fine/Coda, multi-verse lyrics, smart transposition, and GM instruments. Real-time hardware **MIDI In/Out** (with virtual MIDI source for DAWs), **live MIDI recording & quantization** (`⇧⌘R`), per-part **Mute / Solo** & Rehearsal jump list inside the File Drawer (`⌘B`), atomic **20s autosave & crash recovery**, and **system-level incremental engraving** (`--benchmark`).
- **Official Zero-Dependency WASM Dialect SDK (`tacet-dialect-sdk`)**: Ergonomic Rust SDK wrapping Tacet's fuel-metered `"tacet_host"` WASM ABI (`export_tacet_dialect!`, native stub tests, `--check-plugins` diagnostics), shipping **three** real WebAssembly dialects out of the box: **`fixed-do-wasm`**, **`guitar-tab-wasm`** (`1:0`..`6:24` EADGBE), and **`drum-grid-wasm`** (`bd`/`sn`/`hh`/`oh`/`cr`/`rd`).
- **Three-Platform Releases & CLI Utilities**: Native builds and verified archives for **macOS (arm64 `.dmg` + Homebrew Cask `tacet.rb`)**, **Windows (x86_64 `.zip`)**, and **Linux (x86_64 `.tar.gz` with PNG icon & `install-linux.sh`)**, plus CJK PDF vector font fallback and `--batch-convert`.

- **Paper-First Minimalist Multi-Tab Editor**: Clean document tab strip with content-hash dirty tracking (`●`, automatically cleared when undoing back to the saved state), native macOS Open / Save / Save As / unsaved-close dialogs, optional File Drawer (`Cmd+B`), and distraction-free Focus Mode (`Shift+Cmd+F`) with zero editing toolbar clutter.
- **Zero-Layout-Shift Live WYSIWYM & Direct Score Interactions**:
  - Engraved five-line staves never collapse into raw text lines when focused. Clicking any measure or note reveals a compact single-line inline input beneath that system while the staff above re-engraves live at 120 FPS.
  - **Direct Mouse Gestures on the Score**: Drag noteheads vertically for live diatonic pitch scrubbing with piano preview; **Right-click** a note to cycle rhythmic duration; **Double-click** a note to toggle dotted duration; **`Option+Click`** a note to toggle ties; click **Title / Composer / Tempo / Key / Meter** directly on the score header to edit or cycle in place; click surrounding paper margin to dismiss inline editing.
- **IME-Style Pluggable Authoring Architecture**:
  - **`Lily-Relative` (`Ctrl+1`)**: Nearest-fourth relative pitch (`c d e f g a b c`), inline absolute anchors (`c5`, `e4/4`), sticky durations, chord symbols (`[Cmaj7]`), ties/slurs, **and automatic downstream octave compensation (`Shift+Cmd+G`)** so editing `g4 c d e` → `e4 c' d e` mid-stream never cascades an octave shift through downstream notes.
  - **`Jianpu (首调简谱)` (`Ctrl+2`)**: Movable-do `1..7` scale degrees automatically transposed against the measure's `KeySignature` (`1=G` maps `1` → `G4`, `#4` → `C#5`), supporting `_` (`/8`), `__` (`/16`), `-` sustain dashes, `'`/`, ` octave markers, and `[Chord]` symbols.
  - **`Vim / Step Mode` (`Ctrl+3`)**: Keyboard-first modal canvas navigation (`h/l` move, `[`/`]` bar jump, `j/k` diatonic step transpose, `1/2/4/8/6` duration, `.` dot, `t` tie, `a..g` step entry) + hardware MIDI keyboard step input (`midir`).
- **Non-Destructive Lens Merging**: Simple authoring dialects declare a `LensMask` and preserve `EventId` identities so unprojected articulations (`staccato`, `tenuto`, `accent`, `fermata`), dynamics (`pp..ff`), lyrics, and secondary voices remain untouched.
- **Pure-Rust SMuFL Engraving (`Bravura` & `Petaluma`)**: Resolution-independent `StaffSpaces` layout engine with logarithmic spring-rod spacing, adaptive system breaking, intra-measure accidental state machines, beat-grouped damped-slope beams, tapered cubic-Bézier ties/slurs, Grand Staff bracing, pixel-snapped staves, and standalone vector **SVG export** (`Cmd+E`).
- **Built-in Real-Time Piano Audio & Animated Playback Cursor**: Lock-free `cpal` 24-voice physical-harmonic acoustic piano synthesizer (plus hot-swappable `rustysynth` `.sf2` SoundFont support), instant note scrubbing, and `Cmd+Enter` / `Space` score playback with a smooth 120 FPS cursor.
- **Decoupled 6-Language i18n (`tacet-i18n`), Themes & Built-in User Manual**: Headless, data-driven TOML localization crate supporting **简体中文 (`zh-CN`)**, **English (`en-US`)**, **日本語 (`ja-JP`)**, **한국어 (`ko-KR`)**, **Français (`fr-FR`)**, and **Deutsch (`de-DE`)**—covering every macOS menu, dialog, semantic parser diagnostic (`DiagnosticKind`), and all 7 chapters of the built-in **User Manual** (`Tacet → About Tacet (User Manual)…`, `Cmd+?` / `F1`). Auto-detects macOS system preferred language, switches live via Menu Bar `Tacet → Language`, `Shift+Cmd+L`, or `--lang <locale>`, and pairs three paper-and-ink themes (`Opt+Cmd+T`: **Classic Bravura**, **Real Book Petaluma**, **Midnight Studio**).

---

## Same Measure, Three Authoring Habits, One Canonical File

| Layer / Habit | Measure Representation (Key of G major, 4/4) |
| :--- | :--- |
| **Canonical `.tacet` on disk** | `[part.measures."0001"]` `voices = ["g4/4 b4/8 c#5/8 d5/2"]`, `chords = "0/1:G"` |
| **`Lily-Relative` Inline Input** | `[G] g4/4 b8 c# d2` *(with automatic downstream octave guard)* |
| **`Jianpu (首调简谱)` Inline Input** | `[G] 1 3_ #4_ 5 -` *(auto-mapped to G major tonic)* |
| **`Vim / Step` Canvas** | `g` → `8` `b` `c` → `2` `d` *(or play notes on a USB MIDI keyboard)* |

---

## Workspace Architecture

```text
Tacet/
├── assets/                   # Bundled SIL OFL 1.1 Bravura & Petaluma SMuFL fonts + metadata
├── docs/ARCHITECTURE.md      # Detailed engineering specification
└── crates/
    ├── tacet-ir              # Canonical ScoreDocument IR, Ratio durations, ScoreTransaction, Undo/Redo
    ├── tacet-format          # Lossless .tacet TOML format + ABC, MusicXML 4.0 / .mxl, and MIDI codecs
    ├── tacet-engraving       # Pure-Rust SMuFL layout engine, Alto clef, tuplets, repeats, SVG, A4 pagination & vector PDF
    ├── tacet-authoring-api   # TextDialect, ModalInputController, LensMask, InlineSessionState
    ├── tacet-dialect-sdk     # Zero-dependency Rust SDK for authoring sandboxed WASM dialects
    ├── tacet-dialects        # Built-in authoring frontends + wasmi plugins (fixed-do, guitar-tab, drum-grid)
    ├── tacet-i18n            # Decoupled TOML resource bundles (zh-CN, en-US, ja-JP, ko-KR, fr-FR, de-DE) & localized diagnostics
    ├── tacet-audio           # Lock-free cpal acoustic piano DSP + metronome + rustysynth SF2 + offline WAV + midir + atomic clock
    └── tacet-app             # GPUI 0.3 native multi-tab studio, .icns rasterizer & CLI (--export-svg/pdf/musicxml/mxl/midi/wav)
```

---

## Quick Start

### Launch the Desktop Studio (macOS / Rust 1.85+)

```sh
cargo run -p tacet-app
cargo run -p tacet-app -- --lang zh-CN   # zh-CN | en-US | ja-JP | ko-KR | fr-FR | de-DE
```

### Open an Existing `.tacet` or `.abc` Score, or Export Vector SVG from CLI

```sh
cargo run -p tacet-app -- path/to/score.tacet
cargo run -p tacet-app -- --export-svg score.abc score.svg
cargo run -p tacet-app -- --smoke-test
cargo run -p tacet-app -- --ui-self-test
cargo run -p tacet-app -- --version
```

### Essential Keyboard Shortcuts

Full chapter-by-chapter gesture and shortcut documentation is built into the app under **Menu Bar → `Tacet → About Tacet (User Manual)…`** (`Cmd+?` / `F1`).

| Shortcut | Action |
| :--- | :--- |
| `Cmd+N` / `Cmd+T` / `Cmd+W` | New blank score tab / Close active tab |
| `Cmd+O` / `Cmd+S` / `Shift+Cmd+S` | Open `.tacet`/`.abc` / Save / Save As |
| `Cmd+E` / `Shift+Cmd+E` | Export vector `.svg` / Export `.abc` |
| `Ctrl+Tab` / `Cmd+1..9` | Switch open tabs |
| `Cmd+D` / `Ctrl+1` `Ctrl+2` `Ctrl+3` | Cycle or jump to `Lily-Relative` / `Jianpu 首调` / `Vim Step` |
| `Cmd+/` / `Shift+Cmd+F` / `Cmd+B` | Projected Source View / Focus Mode / File Drawer |
| `Cmd+Enter` / `Space` / `Shift+Cmd+Enter` | Play / Stop from active measure / Play from Measure 1 |
| `Tab` / `Shift+Tab` / `\|` | Move to next / previous measure (auto-appends bar at end) |
| `Alt+↑` / `Alt+↓` / `Cmd+↑` / `Cmd+↓` | Diatonic step or octave transpose |
| `Alt+D` / `Alt+.` / `Alt+T` | Cycle note duration / Toggle dot / Toggle tie |
| `Cmd+I` / `Ctrl+Alt+↑↓` / `Ctrl+Alt+M` / `Ctrl+Alt+=-` | Edit title & tempo / Shift key / Cycle meter / Step BPM |
| `Opt+Cmd+T` / `Shift+Cmd+L` | Cycle theme / Cycle UI language (`zh/en/ja/ko/fr/de`) |
| `Cmd+Z` / `Shift+Cmd+Z` | Undo / Redo across all dialects and direct score gestures |
| `Cmd+=` / `Cmd+-` / `Cmd+0` | Zoom staff scale in / out / reset 100% |
| `Cmd+?` / `F1` | Open About Tacet & 7-Chapter User Manual |

---

## Development, Testing & Release Governance

Tacet follows a trunk-based GitButler PR workflow and immutable semantic releases (`release/vX.Y.Z` permanent archive branches cut strictly from verified `main`). See [`AGENTS.md`](AGENTS.md) and [`CONTRIBUTING.md`](CONTRIBUTING.md).

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p tacet-app -- --smoke-test
cargo run -p tacet-app -- --ui-self-test
```

## License

Apache License 2.0 ([LICENSE](LICENSE)). Bundled `Bravura` and `Petaluma` SMuFL music fonts are licensed under the SIL Open Font License 1.1 (`assets/fonts/OFL-*.txt`).
