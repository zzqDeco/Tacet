# Tacet Engineering Architecture

> **Live WYSIWYM sheet music studio** — a native Rust + GPUI score editor with an IME-style pluggable authoring layer.

---

## 1. Core Architectural Invariants

1. **Semantic Core Decoupled from Authoring Habits (IME Paradigm)**
   Just as Chinese writers freely choose Pinyin, Shuangpin, or Wubi while every file stores canonical Unicode, Tacet separates *how a musician enters music* (`Authoring Protocol`) from *what the score means* (`Canonical Score IR`). Collaborators using LilyPond-style relative pitch, movable-do Jianpu numbers, or Vim/MIDI step entry edit the exact same `.tacet` score interchangeably.
2. **Zero-Layout-Shift Live WYSIWYM**
   Engraved staves stay rendered at all times. Clicking or focusing a measure opens an **Inline Measure Ribbon** anchored directly beneath that system without collapsing the five-line staff above. Each keystroke updates the score at 120 FPS with immediate audio scrubbing; `Cmd+/` toggles Full-Document Projected Source view.
3. **Measure-Scoped Determinism & Reversible Transactions**
   On-disk `.tacet` files serialize each measure with explicit pitches and durations, eliminating cross-measure octave avalanches in Git diffs. In memory, every mutation—whether from text typing, mouse dragging, modal shortcuts, or MIDI input—flows through `ScoreTransaction`, providing unified Undo/Redo and dirty-measure invalidation.
4. **Headless Pure-Rust SMuFL Engraving**
   `tacet-engraving` computes layout in resolution-independent `StaffSpaces` (`1.0 sp` = vertical spacing between adjacent staff lines) using official SMuFL metadata (`Bravura` & `Petaluma`), outputting a renderer-agnostic `DisplayList` and `HitMap` consumed by both GPUI and the standalone SVG exporter.

---

## 2. Crate Topology

```text
Tacet/
├── assets/
│   ├── fonts/          # Bravura.otf, Petaluma.otf (SIL OFL 1.1)
│   └── metadata/       # bravura_metadata.json, petaluma_metadata.json (SMuFL)
└── crates/
    ├── tacet-ir             # Canonical ScoreDocument, Pitch, Ratio durations, ScoreTransaction, Undo History
    ├── tacet-authoring-api  # TextDialect, ModalInputController, LensMask, InlineSessionState
    ├── tacet-dialects       # Built-in frontends (lily-relative, jianpu-movable-do, vim-step) + sandboxed wasmi WASM plugin runtime
    ├── tacet-i18n           # Decoupled TOML resource bundles (zh-CN, en-US, ja-JP, ko-KR, fr-FR, de-DE) & DiagnosticKind formatting
    ├── tacet-format         # Lossless .tacet TOML format + ABC, MusicXML 4.0 / .mxl ZIP, and MIDI Format 0/1 codecs
    ├── tacet-engraving      # Pure-Rust SMuFL layout engine, DisplayList, HitMap, SVG, A4 pagination & vector PDF exporter
    ├── tacet-audio          # Lock-free cpal piano DSP + metronome + rustysynth SF2 + offline WAV + midir MIDI + atomic clock
    └── tacet-app            # GPUI 0.3 native 120 FPS desktop studio + CLI (--version, --smoke-test, --export-svg)
```

---

## 3. Canonical Score IR & Transactions (`tacet-ir`)

- **Stable Identity**: `slotmap::SlotMap<EventId, TimedEvent>` gives every note, chord, or rest a stable handle across measure edits so unprojected attributes (`ArticulationSet`, `DynamicMark`, secondary voices) are preserved when a simplified dialect patches pitch/rhythm.
- **Exact Pitch Spelling**: `Pitch { step: DiatonicStep, alter: i8, octave: i8 }` distinguishes enharmonic spellings (`C#4` vs `Db4`) required for accurate staff engraving and key-signature accidental state machines.
- **Rational Durations**: `MusicalDuration = num_rational::Ratio<u32>` represents whole (`1/1`), dotted quarter (`3/8`), and tuplet (`1/12`) durations without floating-point drift.
- **Reversible History**: `DocumentHistory` applies `ScoreTransaction` values, records inverse operations, supports `undo`/`redo`, and returns `DirtySummary` indicating which measures changed.

---

## 4. Pluggable Authoring Protocol (`tacet-authoring-api` & `tacet-dialects`)

### 4.1 Dual Extension Interfaces
1. **`TextDialect`** (`project_measure`, `parse_measure`, `on_midstream_edit`):
   Projects any measure into the user's preferred textual syntax and parses live keystrokes back into fault-tolerant `DraftEvent` streams + `TokenSpan -> EventIndex` maps for bidirectional cursor/note highlighting.
2. **`ModalInputController`** (`handle_key`, `handle_midi_note_on`):
   Intercepts keyboard or hardware MIDI events on the score canvas and directly emits `ScoreTransaction` commands.

### 4.2 Buffer Ownership State Machine
- While the user is actively typing inside an inline measure ribbon, the dialect owns the raw string buffer and streams partial parsed IR upward for real-time engraving. The engine never overwrites the active typing buffer via `IR -> Text` round-tripping on keystrokes.
- External mutations (mouse drag pitch transposition, `Alt+Up/Down`, `Cmd+Z`, or moving focus to another measure) re-project from canonical IR into the inline buffer.

### 4.3 Anchored Relative Pitch + Automatic Downstream Compensation (`lily-relative`)
- Given predecessor diatonic index $S_{\text{prev}} = 7 \cdot \text{oct}_{\text{prev}} + \text{step}_{\text{prev}}$, a bare note letter resolves to the unique octave $\text{oct}_0$ satisfying $S_0 - S_{\text{prev}} \in [-3, +3]$ (nearest fourth), shifted by explicit `'` (`+1`) or `,` (`-1`). Writing an explicit octave digit (e.g. `c5`) anchors that note to absolute `C5` and resets the relative reference chain.
- **Downstream Pitch Preservation**: When editing note $i$ mid-stream (with a successor note $i+1$ already present), `on_midstream_edit` compares successor $i+1$'s pre-edit absolute diatonic index against its newly resolved index and automatically adjusts `'` / `,` on token $i+1$ whenever a fourth-threshold boundary is crossed—preserving relative typing speed while completely eliminating downstream octave avalanches.

### 4.4 Movable-Do Jianpu Dialect (`jianpu-movable-do`)
- Maps scale degrees `1..=7` and rest `0` against `DialectContext::active_key` tonic (e.g., `1` in G major produces `G4`, `#4` produces `C#5`), supporting `'`/`, ` octave shifts, `_`/`=` duration flags, `-` beat sustain extensions, `.` dots, `~` ties, and `[Chord]` symbols.

---

## 5. Pure-Rust SMuFL Engraving Pipeline (`tacet-engraving`)

1. **SMuFL Metric Loading**: Parses `bravura_metadata.json` / `petaluma_metadata.json` via `smufl::Metadata` for `engraving_defaults`, glyph advance widths, bounding boxes, and `stem_up_se` / `stem_down_nw` anchors.
2. **Stage 1 — Measure Sizing**: Computes clef/key/time preambles plus logarithmic spring-rod event spacing:
   $$w(d) = 1.6 + 1.15 \cdot \max\left(0, \log_2(16 d)\right)\ \text{sp}$$
   with extra rod clearance for accidentals and augmentation dots.
3. **Stage 2 — Adaptive System Breaking**: Fits measures into `viewport_width_sp` and distributes remaining horizontal space across measure springs for balanced left/right justification.
4. **Stage 3 — Musical Geometry**: Intra-measure accidental state machine, ledger lines, beat-grouped sloped beams (`slope <= 0.5 sp`), SMuFL flags for isolated eighths/sixteenths, tapered cubic-bezier ties/slurs, chord symbols, lyrics, dynamics, and multi-part Grand Staff bracing.
5. **Stage 4 — Output**: Produces `EngravedScore` (`DisplayList` primitives, `HitMap` rectangles for note/measure clicking and dragging, beat anchors for playback cursor interpolation) and supports direct W3C SVG export via `render_to_svg`.

---

## 6. GPUI 120 FPS Rendering & Audio (`tacet-app` & `tacet-audio`)

- **SMuFL Scaling & Baseline Alignment**: Per SMuFL spec, `1 em = 4.0 sp`, so font size is `4.0 * px_per_sp`. Each `ShapedLine` is painted at `point(x_px, y_px - shaped.ascent)` with `line_height = shaped.ascent + shaped.descent`, placing every SMuFL musical origin cleanly onto its target staff line or space.
- **Device-Pixel Snapping**: Horizontal staff lines snap to physical pixels via `window.scale_factor()` so all five staff lines appear uniform and sharp on Retina and standard displays.
- **Decoupled Internationalization (`tacet-i18n`)**: All user-facing copy—menus, actions, dialogs, message templates, semantic parser diagnostics (`DiagnosticKind`), and the 7-chapter User Manual—lives in external declarative TOML bundles (`crates/tacet-i18n/locales/{zh-CN,en-US,ja-JP,ko-KR,fr-FR,de-DE}.toml`) with zero GPUI dependency. Authoring dialects emit language-neutral `DiagnosticKind` values formatted at presentation time, and `tacet-app` dynamically drives the macOS Menu Bar `Language` submenu from `Locale::ALL`.
- **Audio Engine**: `cpal` real-time callback drives a zero-allocation 24-voice polyphonic physical-harmonic piano synthesizer (with hot-swappable `rustysynth` `.sf2` SoundFont support) plus optional `midir` hardware MIDI input and atomic beat clock synchronization. Headless CI runners degrade cleanly to a silent clock thread.
