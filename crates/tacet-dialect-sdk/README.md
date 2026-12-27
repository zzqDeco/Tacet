# tacet-dialect-sdk

Official zero-dependency Rust SDK for authoring sandboxed WebAssembly (`.wasm`) notation dialects for **Tacet**.

## Quick Start

```rust
use tacet_dialect_sdk::{emit_note, emit_rest, emit_str, export_tacet_dialect, input_events, source_bytes, with_token_anchor};

fn parse() {
    let bytes = source_bytes();
    // Parse bytes and emit notes/rests with byte-span anchors for live diagnostics.
    let _ = bytes;
    emit_note(0, 0, 4, 1, 4, 0, false, 0, 1);
}

fn project() {
    for (idx, ev) in input_events().into_iter().enumerate() {
        if idx > 0 { emit_str(" "); }
        with_token_anchor(idx, || {
            if ev.is_rest { emit_rest(1, 4, 0, 0, 0); } else { emit_str("c4"); }
        });
    }
}

export_tacet_dialect!(parse = parse, project = project);
```

Compile to WebAssembly and drop `<name>.wasm` + `<name>.toml` into Tacet's dialect plugin directory:

```bash
rustup target add wasm32-unknown-unknown
cargo build --release --target wasm32-unknown-unknown
tacet --check-plugins
```

- **macOS**: `~/Library/Application Support/Tacet/dialects/`
- **Windows**: `%APPDATA%\Tacet\dialects\`
- **Linux**: `~/.config/tacet/dialects/`

All plugins run inside a fuel-metered `wasmi` sandbox with zero filesystem/network access.
