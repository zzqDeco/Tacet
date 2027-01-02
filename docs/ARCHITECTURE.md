# Tacet Engineering Architecture

> **Live WYSIWYM sheet music studio** — a native 120 FPS Rust + GPUI score editor with an IME-style pluggable authoring layer, pure-Rust SMuFL engraving, and sandboxed WebAssembly dialects.

---

## 1. Core Architectural Invariants

1. **Semantic Core Decoupled from Authoring Habits (IME Paradigm)**
   Just as writers choose their preferred input method while files store canonical Unicode, Tacet separates *how a musician enters music* (`tacet-authoring-api` + `tacet-dialects`) from *what the score means* (`tacet-ir`). Collaborators using LilyPond-style relative pitch, movable-do Jianpu numbers, Vim/MIDI step entry, or custom WebAssembly dialects (`fixed-do-wasm`, `guitar-tab-wasm`, `drum-grid-wasm`) edit the exact same `.tacet` score interchangeably.
   - `tacet-ir`, `tacet-engraving`, `tacet-format`, and `tacet-audio` **never** depend on `tacet-dialects` or `gpui`.
2. **Zero-Layout-Shift Live WYSIWYM**
   Engraved staves stay rendered at all times. Clicking or focusing a measure opens a buttonless **Inline Measure Ribbon** anchored directly beneath that system without collapsing the five-line staff above. Each keystroke updates the score at 120 FPS via incremental engraving cache invalidation with immediate audio scrubbing; `⌘/` toggles Full-Document Projected Source view and `⌘K` opens the localized Command Palette.
3. **Measure-Scoped Determinism & Reversible Transactions**
   On-disk `.tacet` files serialize each measure with explicit pitches and durations, eliminating cross-measure octave avalanches in Git diffs. In memory, every mutation—whether from text typing, mouse dragging, modal shortcuts, or hardware MIDI recording—flows through `ScoreTransaction`, providing unified Undo/Redo and granular `DirtySummary` invalidation.
4. **Headless Pure-Rust SMuFL Engraving**
   `tacet-engraving` computes layout strictly in resolution-independent `StaffSpaces` (`1.0 sp` = distance between adjacent staff lines) using official SMuFL metadata (`Bravura` & `Petaluma`), outputting deterministic `DisplayList`, `HitMap`, `visual_digest` hashes, standalone SVG, and paginated multi-page vector PDF (with platform-aware CJK fallback).
5. **Memory, FFI & Sandbox Safety**
   The workspace enforces `[workspace.lints]` (`unsafe_op_in_unsafe_fn = "deny"`, `clippy::undocumented_unsafe_blocks = "deny"`, `dbg_macro = "deny"`, `todo = "deny"`, `unimplemented = "deny"`), documents explicit `// SAFETY:` invariants on every FFI/WASM boundary, eliminates `Box::leak` via `Cow<'static, str>` on `DialectCapabilities`, and audits dependencies via `cargo-deny`.

---

## 2. Workspace Crate Topology (11 Crates)

```text
Tacet/
├── assets/
│   ├── fonts/          # Bravura.otf, Petaluma.otf (SIL OFL 1.1)
│   ├── metadata/       # bravura_metadata.json, petaluma_metadata.json (SMuFL)
│   ├── macos/          # entitlements.plist (Hardened Runtime, zero JIT exceptions)
│   ├── readme/         # Logo and high-DPI engraving showcase plates
│   └── windows/        # tacet.ico, tacet.rc (Win32 icon & VERSIONINFO)
├── scripts/            # package-{macos,linux}.sh, package-windows.ps1, generate-homebrew-cask.sh, run_differential_oracle.py
└── crates/
    ├── tacet-ir             # Canonical ScoreDocument, Pitch, Ratio durations, ScoreSpanner, ScoreTransaction, part extraction
    ├── tacet-authoring-api  # TextDialect, ModalInputController, LensMask, InlineSessionState, EventId-preserving patching
    ├── tacet-dialect-sdk    # Zero-dependency Rust SDK for external wasm32-unknown-unknown dialects + native test stub host
    ├── tacet-dialects       # Built-in frontends (lily-relative, jianpu-movable-do, vim-step) + wasmi plugin runtime + plugins/*.wat
    ├── tacet-i18n           # Decoupled 6-language TOML bundles (zh-CN, en-US, ja-JP, ko-KR, fr-FR, de-DE) + 7-chapter manual
    ├── tacet-format         # Lossless .tacet TOML + ABC, MusicXML 4.0 / .mxl, Guitar Pro (.gp/.gp5/.gp3/.gp4), and MIDI codecs
    ├── tacet-engraving      # Modular SMuFL layout engine, Jianpu & Staff+TAB Dual views, IncrementalEngraveCache, SVG/PNG/PDF
    ├── tacet-synth-protocol # TSP v1 shared-memory IPC wire protocol (incl. 14-bit pitch bend) and external adapter discovery
    ├── tacet-audio          # Lock-free cpal piano/guitar/bass/drum DSP + TSP v1 host + live mixer hot-swap + WAV + MIDI I/O
    ├── tacet-ui             # Tokenized GPUI design system, WCAG-verified themes, concentric geometry & reusable components
    └── tacet-app            # GPUI 0.3 120 FPS multi-pane studio, AutosaveManager, macos_guard, icon_gen, CLI & --ui-self-test
```

---

## 3. Canonical Score IR & Transactions (`tacet-ir`)

- **Stable Identity**: `slotmap::SlotMap<EventId, TimedEvent>` gives every note, chord, or rest a stable handle across measure edits so unprojected attributes (`ArticulationSet`, `OrnamentSet`, `GraceNote`, `DynamicMark`, secondary voices) stay intact when a simplified dialect patches pitch/rhythm.
- **Exact Pitch Spelling & Smart Transposition**: `Pitch { step: DiatonicStep, alter: i8, octave: i8 }` distinguishes enharmonics (`C#4` vs `Db4`) and drives key-aware score transposition including slash-chord roots/basses.
- **Rational Durations & Spanners**: `MusicalDuration = num_rational::Ratio<u32>` represents standard, dotted, and tuplet durations without floating-point drift. Cross-measure `ScoreSpanner` records hairpins (`<` / `>`), sustain pedals (`Ped. — *`), and `8va`/`8vb` lines; `Measure` supports pickup bars (`is_pickup`), boxed rehearsal marks (`rehearsal_mark`), navigation signs (`Segno`, `Coda`, `D.C./D.S.`), repeats/voltas, mid-score attribute changes, and multi-verse lyrics.
- **Parts, Mixer & Extraction**: Each `Part` stores `midi_channel`, `gm_program`, `muted`, and `solo` flags; `ScoreDocument::extract_part(part_idx)` extracts a standalone single-part score for part printing with automatic multi-measure rest collapsing.
- **Reversible History**: `DocumentHistory` executes `ScoreTransaction` ops (including `SetPartMixer`, `RenamePart`, `ReorderPart`, `InsertMeasureAt`, `DeleteMeasureAt`, `SetRehearsalMark`) and emits `DirtySummary` for incremental layout invalidation.

---

## 4. Pluggable Authoring Protocol & WebAssembly SDK (`tacet-authoring-api`, `tacet-dialects`, `tacet-dialect-sdk`)

- **Dual Extension Interfaces**:
  1. `TextDialect` (`project_measure`, `parse_measure`, `on_midstream_edit`) with non-destructive `LensMask` merging and `Cow<'static, str>` `DialectCapabilities` (zero heap leakage across plugin reloads).
  2. `ModalInputController` (`handle_key`, `handle_midi_note_on`) for canvas keyboard/MIDI entry (`vim-step`).
- **Anchored Relative Pitch + Downstream Compensation (`lily-relative`)**: Resolves bare notes to the nearest fourth ($S_0 - S_{\text{prev}} \in [-3, +3]$), supports inline octave anchors (`c5`), and runs `on_midstream_edit` to compensate downstream tokens across fourth boundaries so editing one pitch never cascades octave shifts.
- **Movable-Do Jianpu (`jianpu-movable-do`)**: Maps degrees `1..=7` and rest `0` against active key tonic with `'`, `,`, `_`, `=`, `-`, `.`, `~`, tuplets, and `[Chord]` symbols.
- **Sandboxed `wasmi` Plugin Runtime**: Executes external `.wasm` and `.wat` plugins under a strict `MAX_PLUGIN_FUEL = 5_000_000` budget with two supported ABIs:
  - Zero-alloc `"tacet_host"` host-import ABI (powered by `tacet-dialect-sdk` and bundled `plugins/{fixed-do,guitar-tab,drum-grid}.wat`).
  - Linear-memory JSON ABI (`tacet_parse_measure` / `tacet_project_measure`).
  - Diagnostics & load errors are tracked cleanly via `DialectRegistry::load_errors()` and `tacet --check-plugins`.

---

## 5. Pure-Rust SMuFL Engraving Pipeline (`tacet-engraving`)

The layout engine is decomposed into focused modules under `crates/tacet-engraving/src/layout/`:
- `sizing.rs`: Measure spring-rod sizing, accidental column stacking, system breaking, and vertical extent transforms.
- `multirest.rs`: Single-part H-bar multi-measure rest collapsing (`collapse_mm_rests_in_system`).
- `beaming.rs`: Beat-grouped sloped beams, tuplet brackets/numerals, stems, and flags.
- `glyphs.rs`: Clefs, key/time signatures, ledger lines, tapered Bézier ties/slurs, grand-staff braces, and articulations.
- `mod.rs`: System assembly, multi-voice rest separation & 2nd-interval notehead displacement, spanners, rehearsal boxes, tremolo/glissando, and **`IncrementalEngraveCache`** (`engrave_score_incremental`, achieving >800x speedup on single-measure edits in large scores).

Additional engraving modules:
- `jianpu_layout.rs`: Native numbered-notation engraving and synchronized **Staff + Jianpu Dual View** (`⌥⌘J`) across canvas, A4 print pages, SVG, and PDF.
- `pdf.rs` & `svg.rs`: Standalone W3C SVG and pure-Rust multi-page vector PDF renderer with cross-platform CJK TrueType/OpenType glyph fallback (`TACET_CJK_FONT`).
- `visual_regression.rs`: 2D collision/bounds auditor and deterministic `visual_digest(&EngravedScore) -> u64` regression tests.

---

## 6. Audio, Real-Time MIDI & Desktop Studio (`tacet-synth-protocol`, `tacet-audio`, `tacet-i18n`, `tacet-ui`, `tacet-app`)

- **Real-Time Audio & External Synthesizer Host (`tacet-audio`, `tacet-synth-protocol`)**: Lock-free, zero-allocation `cpal` callback driving physical-modeling synthesis (acoustic piano, nylon/steel/clean/overdrive guitars, electric bass, and GM percussion) or out-of-process `TSP v1` shared-memory adapters (SoundFont `.sf2`, WebAssembly DSP, native plug-ins) with 14-bit pitch bend, mid-playback live mixer hot-swapping (`Mute`/`Solo`/`Volume`/`Pan`), offline WAV rendering, live hardware MIDI beat quantizer (`MidiRecorder`, `⇧⌘R`), and `MidiOutputBridge` (hardware + `"Tacet Virtual MIDI"` DAW routing). Headless CI runners degrade cleanly to a silent playback clock.
- **Complete 6-Language Localization (`tacet-i18n`)**: All menus, actions, sidebar labels, 62 `⌘K` Command Palette entries (with bilingual search), semantic parser `DiagnosticKind` messages, and the 7-chapter User Manual live in declarative TOML bundles (`zh-CN`, `en-US`, `ja-JP`, `ko-KR`, `fr-FR`, `de-DE`).
- **Desktop Packaging & Platform Hygiene (`tacet-app` + `scripts/`)**:
  - **macOS**: `macos_guard` AppKit `NSTextInputClient` safety wrapper, `AutosaveManager` (20s atomic crash recovery), Bravura G-clef `.icns`, `dev.tacet.score` exported UTI, Hardened Runtime (`assets/macos/entitlements.plist`), Developer ID signing, Apple Notarization + Stapling (`scripts/package-macos.sh`, `scripts/setup-apple-signing.sh`), and Homebrew Cask (`tacet.rb`).
  - **Windows**: Pure-Rust multi-resolution `.ico` generator (`--generate-ico`), Win32 `tacet.rc` icon & `VERSIONINFO` embedding via `build.rs`, console-free release GUI subsystem with `AttachConsole(ATTACH_PARENT_PROCESS)` for CLI flags, and optional `signtool.exe` signing.
  - **Linux**: High-res icon, FreeDesktop `.desktop`, AppStream MetaInfo (`dev.tacet.studio.metainfo.xml`), shared-mime-info (`dev.tacet.studio.xml`), and `install-linux.sh`.
