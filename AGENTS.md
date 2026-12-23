# AGENTS.md

Guidance for agents working on silicon-box.

## Testing

- When creating new code, make sure there are tests that touch it.
- Run `cargo test --all-targets` before calling a change done. CI also
  enforces 85% line coverage.
- Prefer pure helpers (parsing, matching, decisions) so logic can be tested
  without a terminal or a VM.
