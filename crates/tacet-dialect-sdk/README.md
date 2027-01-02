# `tacet-dialect-sdk`

Zero-dependency Rust SDK for authoring sandboxed WebAssembly (`wasm32-unknown-unknown`) music notation dialects for **[Tacet](https://github.com/zzqDeco/Tacet)**.

## Overview

- **Zero external dependencies**: Compiles to compact `.wasm` binaries targeting Tacet's `"tacet_host"` host-import ABI without requiring a JSON serializer or dynamic allocator inside the guest module.
- **Native `cargo test` stub host**: Provides an in-memory `tacet_dialect_sdk::stub` harness on non-`wasm32` targets, enabling unit testing of `parse` and `project` implementations with standard `cargo test`.
- **Fuel-metered sandbox isolation**: Plugins execute inside Tacet's pure-Rust `wasmi` runtime with no filesystem or network access and a strict execution-fuel budget.

## Quick Start

```rust
use tacet_dialect_sdk::{
    emit_note, emit_rest, emit_str, export_tacet_dialect, input_events, report_error,
    source_bytes, with_token_anchor,
};

fn parse_measure() {
    let raw = source_bytes();
    let text = String::from_utf8_lossy(&raw);
    let mut off = 0;
    for tok in text.split_whitespace() {
        let start = text[off..].find(tok).map(|p| off + p).unwrap_or(off);
        let end = start + tok.len();
        off = end;
        match tok {
            "0" => emit_rest(1, 4, 0, start, end),
            "1" => emit_note(0, 0, 4, 1, 4, 0, false, start, end),
            _ => report_error(start, end, 2),
        }
    }
}

fn project_measure() {
    for (idx, ev) in input_events().into_iter().enumerate() {
        if idx > 0 {
            emit_str(" ");
        }
        with_token_anchor(idx, || {
            emit_str(if ev.is_rest { "0" } else { "1" });
        });
    }
}

export_tacet_dialect!(parse = parse_measure, project = project_measure);
```

Build and install into Tacet's dialect folder (`~/Library/Application Support/Tacet/dialects` on macOS, `%APPDATA%\Tacet\dialects` on Windows, `~/.config/tacet/dialects` on Linux):

```sh
cargo build --target wasm32-unknown-unknown --release
tacet --check-plugins
```

## License

Licensed under the [Apache License, Version 2.0](../../LICENSE).
