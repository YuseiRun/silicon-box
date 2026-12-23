# AGENTS.md

Guidance for agents working on silicon-box.

## Rust edition and module layout

- The crate uses Rust 2024 (`edition = "2024"` in `Cargo.toml`).
- Do not create `mod.rs` files. For submodules, use `src/foo.rs` next to a
  `src/foo/` directory (e.g. `src/foo/bar.rs`) instead; flat `src/*.rs`
  modules are fine too.

## Testing

- When creating new code, make sure there are tests that touch it.
- Run `cargo test --all-targets` before calling a change done. CI also
  enforces 85% line coverage.
- Prefer pure helpers (parsing, matching, decisions) so logic can be tested
  without a terminal or a VM.
