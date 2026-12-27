# Changelog

All notable changes to **Tacet** are documented in this file.

The format follows [Keep a Changelog](https://keepachangelog.com/en/1.1.0/), and this project adheres to [Semantic Versioning](https://semver.org/spec/v2.0.0.html).

## [0.7.0] - 2026-12-27

### Added
- Apple Developer ID code signing, Hardened Runtime entitlements (`assets/macos/entitlements.plist`), `dev.tacet.score` exported UTI, Universal Binary `lipo` support, `xcrun notarytool` + `xcrun stapler` automation in `scripts/package-macos.sh`, and `scripts/setup-apple-signing.sh` helper.
- Native Windows multi-resolution `.ico` generator (`--generate-ico`), Win32 resource embedding (`assets/windows/tacet.rc`, `crates/tacet-app/build.rs`), console-free release GUI subsystem with CLI parent-console attachment, and optional Authenticode signing hook.
- Linux FreeDesktop AppStream MetaInfo (`dev.tacet.studio.metainfo.xml`) and shared-mime-info (`dev.tacet.studio.xml`) desktop integration.
- Supply-chain & license CI audit (`deny.toml` + `cargo-deny`), Dependabot configuration, `SECURITY.md`, Issue/PR templates, and GitHub Repository Rulesets protecting `main`, `release/v*`, and `v*` tags.
- 100% 6-language localization covering sidebar `PARTS`/`REHEARSALS`/`REC` and all 62 `⌘K` Command Palette commands with bilingual search.
- `crates.io`-ready package metadata (`rust-version`, `homepage`, `description`, `readme`, `keywords`, `categories`) across all 9 crates plus `crates/tacet-dialect-sdk/README.md`.

### Changed
- Enforced `[workspace.lints]` (`unsafe_op_in_unsafe_fn`, `undocumented_unsafe_blocks`, `dbg_macro`, `todo`, `unimplemented`) across all 9 crates with explicit `// SAFETY:` invariants on every `unsafe` block.
- Replaced `Box::leak` / `intern_static` in `tacet-dialects` with `Cow<'static, str>` on `DialectCapabilities` and extracted bundled `.wat` plugins into `crates/tacet-dialects/plugins/*.wat`.
- Eliminated remaining production `.unwrap()` calls across the workspace.
- Decomposed `crates/tacet-engraving/src/layout.rs` into focused submodules (`layout/{mod,sizing,multirest,beaming,glyphs}.rs`).
- Rewrote `docs/ARCHITECTURE.md` and `CONTRIBUTING.md` to reflect the complete `v0.7.0` 9-crate architecture and signed release workflow.

## [0.6.0] - 2026-12-27

### Added
- Multi-voice rest separation, chord 2nd-interval displacement, boxed rehearsal marks (`[A]`/`[B]`), tremolo & glissando rendering, single-part extraction with H-bar multi-measure rest collapsing (`⌥⌘E`), and `--export-parts-pdf`.
- Per-part Mute/Solo mixer (`M`/`S` in sidebar), live hardware MIDI recording with beat quantization (`⇧⌘R`), 20-second atomic crash-recovery autosave, and `IncrementalEngraveCache` (>800x speedup on single-measure edits).
- Zero-dependency `tacet-dialect-sdk` crate, bundled `guitar-tab-wasm` and `drum-grid-wasm` WebAssembly plugins, `--check-plugins`, `--benchmark`, and `--batch-convert` CLI workflows.
- Deterministic `visual_digest` engraving regression test suite, Homebrew Cask formula generator (`tacet.rb`), and Linux desktop installer (`install-linux.sh`).

## [0.5.0] - 2026-12-27

### Added
- Native Jianpu (numbered notation) engraving and synchronized Staff + Jianpu Dual View (`⌥⌘J`) across canvas, A4 print pages, SVG, and PDF.
- Per-part MIDI channel & GM program support, `.mid` CC64 sustain pedal export, lock-free `MidiOutputBridge` (hardware + `"Tacet Virtual MIDI"` DAW port), and 9 GM instrument palette commands.
- Cross-platform CJK vector PDF font fallback, Windows/Linux packaging scripts, and 3-OS GitHub Actions CI & Release pipelines.
- Unified interaction workflow resolving all notation completeness and UX polish issues (`#16`–`#29`): spanners (hairpins, sustain pedal, 8va/8vb), ornaments, grace notes, pickup bars, D.C./D.S./Coda navigation, smart transposition, mid-score clef/key/meter changes, multi-verse lyrics, and `⌘K` Command Palette.

## [0.4.0] - 2026-12-26

### Added
- Complete MusicXML 4.0 / `.mxl` ZIP and Standard MIDI File (Format 0/1) round-trip codecs, paginated A4 vector PDF export, and offline WAV rendering.
- Sandboxed `wasmi` WebAssembly dialect plugin runtime with bundled `fixed-do-wasm` dialect.
- Comprehensive 2D visual engraving regression auditor and AppKit/GPUI `--ui-self-test` harness.

## [0.3.0] - 2026-12-26

### Added
- Minimalist buttonless & guideless WYSIWYM interface with multi-tab document editing, preferences persistence, native macOS file dialogs, and 7-chapter User Manual inside `About Tacet`.
- Decoupled 6-language TOML internationalization (`tacet-i18n`: `zh-CN`, `en-US`, `ja-JP`, `ko-KR`, `fr-FR`, `de-DE`).

## [0.2.0] - 2026-12-25

### Added
- `macos_guard` Objective-C `NSTextInputClient` range & NULL-pointer guard preventing AppKit/IME crashes.
- macOS `.app` bundle, `.icns` rasterizer, and `.dmg` release packaging pipeline.

## [0.1.0] - 2026-12-25

### Added
- Initial Rust + GPUI `0.3` live WYSIWYM sheet music studio with canonical `tacet-ir`, pluggable `tacet-authoring-api` (`lily-relative`, `jianpu-movable-do`, `vim-step`), pure-Rust SMuFL `tacet-engraving` (`Bravura` & `Petaluma`), `.tacet`/ABC codecs, and `cpal` real-time piano synthesizer.
