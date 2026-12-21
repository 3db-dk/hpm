# Code Review Guide (`hpm`)

## What failure means in this repo
- **Public docs branding leaks**: naming TumbleTrove or `houdinihub` / `api.3db.dk` in `docs/`, `README.md`, `CONTRIBUTING.md`, or `CHANGELOG.md` (HPM docs are registry-agnostic).
- **Docs index drift**: adding or renaming a page in `docs/` without updating both `docs/SUMMARY.md` (mdBook) and `docs/manifest.toml` (VitePress), or breaking `crates/hpm-cli/tests/docs.rs`.
- **Desktop embedder contract breaks**: breaking `hpm-core` storage/process/exec-mode invariants shared with TumbleTrove Desktop.
- **MSRV / lint regressions**: breaking Rust 1.89 compatibility or `cargo clippy --all-targets -- -D warnings`.

## Review rules
- **Evidence required**: cite a specific `file:line` for every behavioral claim or defect.
- **Nit cap (max 5, non-blocking)**: style, naming, and minor cleanups are nits — report at most 5 and never return `changes_requested` for nits alone.
- **Blocking vs non-blocking**: request changes only for concrete correctness, security/safety, protocol/ABI compatibility, or missing-test issues.
