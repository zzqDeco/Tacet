# Security Policy

## Supported Versions

Security fixes are backported by releasing a new immutable semantic version from `main`.

| Version | Supported |
| ------- | --------- |
| `0.7.x` | Yes |
| `0.6.x` | Security fixes via upgrade to `0.7.x` |
| `< 0.6` | No |

## Reporting a Vulnerability

Please **do not** open a public GitHub Issue for security vulnerabilities.

Instead, report vulnerabilities privately via [GitHub Security Advisories](https://github.com/zzqDeco/Tacet/security/advisories/new) with:

- Affected version, OS, and architecture (`tacet --version`)
- Minimal reproduction input (e.g., `.tacet`, `.musicxml`, `.mxl`, `.mid`, or `.wasm` dialect file)
- Impact assessment and suggested remediation, if any

We aim to acknowledge reports within 72 hours and coordinate a fix before public disclosure.

## Security Architecture & Sandbox Guarantees

- **Sandboxed WebAssembly Authoring Dialects**: Third-party `.wasm` and `.wat` authoring plugins execute inside `wasmi` (a pure-Rust WebAssembly interpreter without JIT compilation), with fresh per-invocation stores, zero filesystem or network host imports, and a strict fuel cap (`MAX_PLUGIN_FUEL = 5_000_000`) to prevent denial-of-service infinite loops.
- **macOS Hardened Runtime**: Signed macOS releases enable Apple's Hardened Runtime (`--options runtime --timestamp`) without `com.apple.security.cs.allow-jit` or `allow-unsigned-executable-memory` exceptions, and undergo Apple Notarization + ticket stapling.
- **Supply-Chain Auditing**: Pull requests are audited automatically with `cargo-deny` against the RustSec Advisory Database, SPDX license compliance, and pinned registry sources.
- **Memory & FFI Discipline**: All workspace crates enforce `unsafe_op_in_unsafe_fn = "deny"` and `clippy::undocumented_unsafe_blocks = "deny"`; every FFI boundary documents explicit `// SAFETY:` invariants.
