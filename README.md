# Tacet

> **The Typora of musical scores** — a native 120 FPS Rust + GPUI live WYSIWYM sheet music editor with an IME-style pluggable authoring layer.

Tacet decouples **how you like to write music** from **what the score means** and **how it is engraved**. Just as writers choose Pinyin, Shuangpin, or Wubi while every document stores canonical Unicode, Tacet lets musicians write using **anchored LilyPond-style relative pitch**, **movable-do Jianpu numbers (首调简谱)**, or **Vim / MIDI step input** on top of the exact same lossless, Git-diff-friendly `.tacet` score file.

---

## Key Highlights (`v0.1.0`)

- **Zero-Layout-Shift Live WYSIWYM**: Engraved five-line staves never collapse into raw text lines when focused. Clicking any bar opens an **Inline Measure Ribbon** anchored right below that system while the staff above updates live at 120 FPS with bidirectional cursor ↔ notehead highlighting.
- **IME-Style Pluggable Authoring Architecture**:
  - **`Lily-Relative`**: Nearest-fourth relative pitch (`c d e f g a b c`), inline absolute anchors (`c5`, `e4/4`), sticky durations, chord symbols (`[Cmaj7]`), ties/slurs, **and automatic downstream octave compensation** so editing `g4 c d e` → `e4 c' d e` mid-stream never cascades an octave shift through downstream notes.
  - **`Jianpu (首调简谱)`**: Movable-do `1..7` scale degrees automatically transposed against the measure's `KeySignature` (`1=G` maps `1` → `G4`, `#4` → `C#5`), supporting `_` (`/8`), `=` (`/16`), `-` sustain dashes, `'`/`, ` octave markers, and `[Chord]` symbols.
  - **`Vim / Step Mode`**: Keyboard-first modal canvas navigation (`h/l` move, `w/b` bar jump, `j/k` diatonic step transpose, `J/K` octave jump, `1/2/4/8/6` duration, `.` dot, `t` tie, `a..g` step entry) + hardware MIDI keyboard step input (`midir`).
- **Non-Destructive Lens Merging**: Simple authoring dialects declare a `LensMask` and preserve `EventId` identities so unprojected articulations (`staccato`, `tenuto`, `accent`, `fermata`), dynamics (`pp..ff`), lyrics, and secondary voices remain untouched.
- **Pure-Rust SMuFL Engraving (`Bravura` & `Petaluma`)**: Resolution-independent `StaffSpaces` layout engine with logarithmic spring-rod spacing, adaptive system breaking, intra-measure accidental state machines, beat-grouped damped-slope beams, tapered cubic-Bézier ties/slurs, Grand Staff bracing, pixel-snapped staves, and standalone vector **SVG export**.
- **Built-in Real-Time Piano Audio & Animated Playback Cursor**: Lock-free `cpal` 24-voice physical-harmonic acoustic piano synthesizer (plus hot-swappable `rustysynth` `.sf2` SoundFont support), instant note scrubbing, and `Space` score playback with a smooth 120 FPS cursor.
- **Typora-Grade Themes (`Cmd+T`) & Full Projected Source View (`Cmd+/`)**: Switch seamlessly between **Classic Engraving (`Bravura`)**, **Real Book Jazz (`Petaluma` handwritten)**, and **Midnight Studio** dark mode.

---

## Same Measure, Three Authoring Habits, One Canonical File

| Layer / Habit | Measure Representation (Key of G major, 4/4) |
| :--- | :--- |
| **Canonical `.tacet` on disk** | `[part.measures."0001"]` `voices = ["g4/4 b4/8 c#5/8 d5/2"]`, `chords = "0/1:G"` |
| **`Lily-Relative` Ribbon** | `[G] g4/4 b8 c# d2` *(with automatic downstream octave guard)* |
| **`Jianpu (首调简谱)` Ribbon** | `[G] 1 3_ #4_ 5 -` *(auto-mapped to G major tonic)* |
| **`Vim / Step` Canvas** | `g` → `8` `b` `c` → `2` `d` *(or play notes on a USB MIDI keyboard)* |

---

## Workspace Architecture

```text
Tacet/
├── assets/                   # Bundled SIL OFL 1.1 Bravura & Petaluma SMuFL fonts + metadata
├── docs/ARCHITECTURE.md      # Detailed engineering specification
└── crates/
    ├── tacet-ir              # Canonical ScoreDocument IR, Ratio durations, ScoreTransaction, Undo/Redo
    ├── tacet-format          # Lossless .tacet TOML format + ABC Notation import/export
    ├── tacet-engraving       # Pure-Rust SMuFL layout engine, DisplayList, HitMap, SVG renderer
    ├── tacet-authoring-api   # TextDialect, ModalInputController, LensMask, InlineSessionState
    ├── tacet-dialects        # Built-in authoring frontends (lily-relative, jianpu-movable-do, vim-step)
    ├── tacet-audio           # Lock-free cpal acoustic piano DSP + rustysynth SF2 + midir + atomic clock
    └── tacet-app             # GPUI 0.3 native desktop studio + CLI (--version, --smoke-test, --export-svg)
```

---

## Quick Start

### Launch the Desktop Studio (macOS / Rust 1.85+)

```sh
cargo run -p tacet-app
```

### Open an Existing `.tacet` or `.abc` Score, or Export Vector SVG from CLI

```sh
cargo run -p tacet-app -- path/to/score.tacet
cargo run -p tacet-app -- --export-svg score.abc score.svg
cargo run -p tacet-app -- --smoke-test
cargo run -p tacet-app -- --version
```

### Keyboard Shortcuts

| Shortcut | Action |
| :--- | :--- |
| `Cmd+D` | Cycle authoring mode (`Lily-Relative` → `Jianpu 首调` → `Vim / Step`) |
| `Cmd+/` | Toggle WYSIWYM Engraved Canvas ↔ Full Projected Source View |
| `Cmd+T` | Cycle theme (`Classic Bravura` → `Real Book Petaluma` → `Midnight Studio`) |
| `Space` | Play / Stop score playback from selected measure |
| `Tab` / `Shift+Tab` / `\|` | Glide inline ribbon to next / previous measure (auto-appends bar at end) |
| `Enter` / `Esc` | Open / dismiss inline measure ribbon |
| `Alt+↑` / `Alt+↓` | Diatonic step transpose (or drag noteheads vertically with mouse) |
| `Cmd+↑` / `Cmd+↓` | Octave transpose |
| `Cmd+Z` / `Cmd+Shift+Z` | Undo / Redo across all dialects and canvas edits |
| `Cmd+S` / `Cmd+E` | Save canonical `.tacet` / Export vector `.svg` |
| `Cmd+=` / `Cmd+-` / `Cmd+0` | Zoom staff scale in / out / reset |

---

## Development, Testing & Release Governance

Tacet follows a trunk-based GitButler PR workflow and immutable semantic releases (`release/vX.Y.Z` permanent archive branches cut strictly from verified `main`). See [`AGENTS.md`](AGENTS.md) and [`CONTRIBUTING.md`](CONTRIBUTING.md).

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p tacet-app -- --smoke-test
```

## License

Apache License 2.0 ([LICENSE](LICENSE)). Bundled `Bravura` and `Petaluma` SMuFL music fonts are licensed under the SIL Open Font License 1.1 (`assets/fonts/OFL-*.txt`).
