# Notes for contributors (people and agents)

- This is the Rust rewrite of github.com/syc-123/songcut-stream-clip. The reference is that
  repository's branch `存档1`; docs/MIGRATION.md has the phase plan and the file mapping.
- The HTTP API must stay identical to the Python studio (studio/server.py); phase 3 only adds the
  preview renderer's endpoints (`/wasm/songcut_wasm.wasm`, `/api/font-registry`, `/api/font-file`).
- Ported functions mirror the Python ones exactly; copy their test cases into Rust unit tests.
- Exports must match `存档1` frame for frame, or stay within the preview/export parity tolerance.
- Before pushing: `cargo fmt --all`, `cargo clippy --all-targets -- -D warnings`, `cargo test --all`.
- User-facing text (UI, messages, README) is Chinese; code comments are English.
