# Contributing to Tacet

Before modifying architecture or core contracts, read:
- [`AGENTS.md`](AGENTS.md) — non-negotiable engineering and product invariants
- [`docs/ARCHITECTURE.md`](docs/ARCHITECTURE.md) — full system design, crate topology, authoring protocol, and engraving pipeline

---

## 1. Workspace Crate Boundaries

```text
tacet-app (GPUI 120 FPS Studio)
 ├── tacet-dialects ──► tacet-authoring-api ──► tacet-ir
 ├── tacet-engraving ─────────────────────────► tacet-ir
 ├── tacet-format ────────────────────────────► tacet-ir
 └── tacet-audio ─────────────────────────────► tacet-ir
```

- `tacet-ir`: Zero UI/IO dependencies. Owns canonical `ScoreDocument`, `Pitch`, `MusicalDuration` (`Ratio<u32>`), `Measure`, `TimedEvent`, `ScoreTransaction`, and reversible `DocumentHistory`.
- `tacet-authoring-api`: Extension traits (`TextDialect`, `ModalInputController`), `LensMask`, `InlineSessionState`, and `EventId`-preserving patch builder.
- `tacet-dialects`: Built-in authoring frontends (`lily-relative`, `jianpu-movable-do`, `vim-step`).
- `tacet-format`: Lossless `.tacet` canonical format serializer/parser and ABC Notation importer/exporter.
- `tacet-engraving`: Pure-Rust SMuFL layout engine (`Bravura` & `Petaluma` metadata), `DisplayList`, `HitMap`, and standalone vector SVG renderer.
- `tacet-audio`: Lock-free `cpal` acoustic piano DSP + optional `rustysynth` SoundFont renderer, `midir` MIDI input bridge, and atomic playback cursor clock.
- `tacet-app`: GPUI `0.3` native desktop application and CLI (`--version`, `--smoke-test`, `--export-svg`).

---

## 2. Local Verification Matrix

Run these checks locally before opening a pull request:

```sh
cargo fmt --all -- --check
cargo clippy --workspace --all-targets -- -D warnings
cargo test --workspace
cargo run -p tacet-app -- --version
cargo run -p tacet-app -- --smoke-test
```

---

## 3. Branching, Pull Requests & Immutable Releases (GitButler Workflow)

1. **Trunk-Based Development**: `main` is the only ongoing development branch.
2. **GitButler Native Branches (No Worktrees)**:
   - Use `but commit -b <branch> -m "..."` for focused branches (`feat/*`, `fix/*`, `chore/*`, `docs/*`, `polish/*`).
   - Use GitButler stacked branches (`but branch new <child> --above <parent>`) when changes build on an unmerged branch, and GitButler parallel virtual branches in `gitbutler/workspace` when working on disjoint crates simultaneously.
   - Publish Pull Requests with `but pr new <branch>` (never `gh pr create` for stacked branches).
   - Ensure all GitHub Actions CI checks (`headless-core` on Ubuntu and `macos-studio` on macOS) are green before squash-merging into `main`.
   - Sync your workspace afterward with `but pull --check && but pull`.
3. **Immutable Releases**:
   - Cut releases strictly from a verified `main` commit by creating a new permanent `release/vMAJOR.MINOR.PATCH` branch targeting that exact `main` SHA.
   - `.github/workflows/release.yml` validates branch immutability and `main` SHA parity, re-runs CI, builds the release binary archive, creates the permanent tag `vMAJOR.MINOR.PATCH`, and publishes the GitHub Release.
   - Never delete, force-push, or append commits to a published `release/v*` branch or tag; any fix must merge to `main` and cut a new version.

---

## 4. License

Tacet is licensed under the [Apache License, Version 2.0](LICENSE). Bundled SMuFL music fonts (`Bravura` and `Petaluma`) are distributed under the SIL Open Font License 1.1 (`assets/fonts/OFL-*.txt`).
