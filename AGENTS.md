# Tacet Engineering Instructions

- **IME-Style Decoupling**: `tacet-ir`, `tacet-engraving`, `tacet-format`, and `tacet-audio` must never depend on `tacet-dialects` or `gpui`. Authoring habits (`lily-relative`, `jianpu-movable-do`, `vim-step`, future WASM plugins) talk exclusively to `tacet-authoring-api` and emit `ScoreTransaction` ops against canonical `ScoreDocument` IR.
- **Zero-Layout-Shift WYSIWYM**: Engraved staff lines never collapse into raw text lines on cursor focus. Inline measure text editing lives in a dedicated measure ribbon anchored directly beneath the active system, while the staff above updates live.
- **Non-Destructive Lens Merging**: Simple authoring dialects declare their `LensMask` and match `EventId` anchors when patching a measure so unprojected articulations, dynamics, lyrics, and secondary voices remain intact.
- **Anchored Relative Pitch Safety**: Relative-pitch dialects must support inline absolute octave anchors (`c5`) and automatic downstream octave compensation on mid-stream edits so editing one note never cascades an octave shift through downstream measures.
- **Headless Testable Engraving**: `tacet-engraving` operates strictly in resolution-independent `StaffSpaces` (`1.0 sp` = distance between two adjacent staff lines) with zero GPUI or window dependency, outputting a deterministic `DisplayList`, `HitMap`, and SVG renderer.
- **Audio Real-Time Safety**: Audio rendering threads must never allocate or block on locks; headless CI environments without audio hardware must degrade gracefully to a silent playback clock without panicking.
- **Trunk-Based GitButler & Immutable Releases**:
  - `main` is the only ongoing development branch. Every change lands via a focused Pull Request (`feat/*`, `fix/*`, `chore/*`, `docs/*`, `polish/*`) that passes CI before squash-merging.
  - Use GitButler (`but`) for all version-control writes—use stacked branches (`--above`) and parallel applied virtual branches (`gitbutler/workspace`), never raw `git` write commands or worktrees for parallel work.
  - `release/vX.Y.Z` branches and `vX.Y.Z` tags are permanent immutable archives cut strictly from verified `main`. Never delete, rewrite, or append commits to a published release branch or tag.
- **Verification Discipline**: Always run `cargo fmt --all -- --check`, `cargo clippy --workspace --all-targets -- -D warnings`, `cargo test --workspace`, and `cargo run -p tacet-app -- --smoke-test` before opening or merging a PR.
