## Summary

<!-- Explain what changed, why it changed, and any key engineering trade-offs. -->

## Architectural Invariants

- [ ] `tacet-ir`, `tacet-engraving`, `tacet-format`, and `tacet-audio` remain independent of `tacet-dialects` and `gpui`.
- [ ] Zero-layout-shift WYSIWYM and minimalist buttonless / guideless canvas UX preserved.
- [ ] Any new user-facing copy is localized across all 6 `tacet-i18n` TOML bundles (`zh-CN`, `en-US`, `ja-JP`, `ko-KR`, `fr-FR`, `de-DE`).
- [ ] Every `unsafe` block has an explicit `// SAFETY:` invariant comment.

## Verification

- [ ] `cargo fmt --all -- --check`
- [ ] `cargo clippy --workspace --all-targets -- -D warnings`
- [ ] `cargo test --workspace`
- [ ] `cargo run -p tacet-app -- --smoke-test`
- [ ] `cargo deny check`
