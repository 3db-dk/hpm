---
name: verify
description: Verify an hpm change before committing or tagging.
---

# Verify hpm

1. `cargo fmt --check && cargo clippy --all-targets -- -D warnings`
2. `cargo test` (includes `crates/hpm-cli/tests/docs.rs` verifying `SUMMARY.md` and `manifest.toml` parity)
