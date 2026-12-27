# Contributing to Tacet

Before modifying architecture or core contracts, read:
- [`AGENTS.md`](AGENTS.md) — non-negotiable engineering and product invariants
- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) — full 9-crate system design, authoring protocol, engraving pipeline, and desktop packaging
- [`SECURITY.md`](SECURITY.md) — security reporting and sandbox guarantees

---

## 1. Workspace Crate Boundaries (9 Crates)

```text
tacet-app (GPUI 120 FPS Studio & CLI)
 ├── tacet-dialects ──► tacet-authoring-api ──► tacet-ir
 │     └── (external WASM plugins build against tacet-dialect-sdk)
 ├── tacet-engraving ─────────────────────────► tacet-ir
 ├── tacet-format ────────────────────────────► tacet-ir
 ├── tacet-audio ─────────────────────────────► tacet-ir
 └── tacet-i18n ──────► tacet-authoring-api
```

- `tacet-ir`: Zero UI/IO dependencies. Canonical `ScoreDocument`, `Pitch`, `MusicalDuration` (`Ratio<u32>`), `ScoreSpanner`, `ScoreTransaction`, `DocumentHistory`, and `extract_part`.
- `tacet-authoring-api`: Extension traits (`TextDialect`, `ModalInputController`), `LensMask`, `Cow<'static, str>` `DialectCapabilities`, `InlineSessionState`, and `EventId`-preserving patching.
- `tacet-dialect-sdk`: Zero-dependency Rust SDK (`wasm32-unknown-unknown` + native test stub host) for external WebAssembly dialect authors.
- `tacet-dialects`: Built-in authoring frontends (`lily-relative`, `jianpu-movable-do`, `vim-step`) and sandboxed `wasmi` plugin runtime with bundled `plugins/{fixed-do,guitar-tab,drum-grid}.wat`.
- `tacet-i18n`: Declarative 6-language TOML localization bundles (`zh-CN`, `en-US`, `ja-JP`, `ko-KR`, `fr-FR`, `de-DE`) covering all UI copy, 62 Command Palette actions, semantic diagnostics, and the 7-chapter User Manual.
- `tacet-format`: Lossless `.tacet` TOML format plus ABC, MusicXML 4.0 / `.mxl` ZIP, and Standard MIDI File (Format 0/1, channel/GM/CC64) codecs.
- `tacet-engraving`: Headless pure-Rust SMuFL layout engine (`layout/{mod,sizing,multirest,beaming,glyphs}`), `jianpu_layout` Dual View, `IncrementalEngraveCache`, SVG, paginated vector PDF, and deterministic `visual_digest` regression suite.
- `tacet-audio`: Lock-free `cpal` piano DSP, `rustysynth` SoundFont renderer, offline WAV export, live `MidiRecorder`, `MidiOutputBridge`, and atomic playback clock.
- `tacet-app`: GPUI `0.3` native 120 FPS desktop application, `AutosaveManager`, `macos_guard`, pure-Rust `.iconset`/`.ico` generator, and headless CLI utilities.

---

## 2. Local Verification Matrix

Run these checks locally before opening a pull request (all are enforced by GitHub Actions CI & `main` Repository Rulesets):

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo deny check
cargo run -p tacet-app -- --version
cargo run -p tacet-app -- --smoke-test
cargo run -p tacet-app -- --check-plugins
cargo run -p tacet-app -- --benchmark
```

On macOS desktop environments, also run the end-to-end GPUI/AppKit UI harness:

```sh
cargo run -p tacet-app -- --ui-self-test
```

Workspace crates enforce `[workspace.lints]`: `unsafe_op_in_unsafe_fn = "deny"`, `clippy::undocumented_unsafe_blocks = "deny"`, `clippy::dbg_macro = "deny"`, `clippy::todo = "deny"`, and `clippy::unimplemented = "deny"`.

---

## 3. Branching, Pull Requests & Immutable Releases (GitButler Workflow)

1. **Trunk-Based Development (`main` protected by GitHub Rulesets)**:
   - `main` requires Pull Requests, linear squash-merge history, and green checks across all 4 required CI jobs:
     - `Supply-Chain & License Audit`
     - `Full Studio Workspace (Ubuntu)`
     - `Full Studio Workspace (Windows)`
     - `Full Studio Workspace (macOS)`
2. **GitButler Native Branches (No Worktrees)**:
   - Use `but commit -b <branch> -m "..."` for focused branches (`feat/*`, `fix/*`, `refactor/*`, `chore/*`, `docs/*`).
   - Use GitButler stacked branches (`but commit --above <parent> -b <child>`) when changes build on an unmerged branch.
   - Publish Pull Requests with `but pr new <branch>` (never `gh pr create` for stacked branches).
   - After squash-merging, sync locally with `but pull`.
3. **Immutable Releases & Apple Developer Notarization**:
   - `release/v*` branches and `v*` tags are protected by immutable GitHub Repository Rulesets (updates, force-pushes, and deletions are blocked server-side).
   - Cut releases strictly from a verified `main` commit by creating a new permanent `release/vMAJOR.MINOR.PATCH` branch targeting that exact `main` SHA.
   - Maintainers configuring Apple Developer ID signing and notarization can use [`scripts/setup-apple-signing.sh`](scripts/setup-apple-signing.sh) to prepare an external CSR (`~/.config/tacet-signing/`), import `Developer ID Application` + App Store Connect API Key (`.p8`), and sync GitHub Actions Secrets cleanly.

---

## 4. License

Tacet is licensed under the [Apache License, Version 2.0](LICENSE). Bundled SMuFL music fonts (`Bravura` and `Petaluma`) are distributed under the SIL Open Font License 1.1 (`assets/fonts/OFL-*.txt`).
