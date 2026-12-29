---
name: local-release
description: >-
  Use this skill when the user asks to release or publish xray-panel-rs.
  Builds the frontend and Linux musl binary locally via cargo-zigbuild,
  uploads the release tarball to GitHub Releases via gh CLI, and cleans up
  local dist/package artifacts afterward to save disk space while keeping
  target/ for fast incremental builds.
---

# Local Release Workflow (`xray-panel-rs`)

## Prerequisites
- Ensure `zig` is on `PATH` (if missing in the current shell, prepend `D:\Software\zig\ziglang`).
- Verify `cargo-zigbuild`, `gh` (authenticated), and the `x86_64-unknown-linux-musl` Rust target are installed.

## Steps

1. **Bump version & changelog**
   - Increment `version` in `Cargo.toml` and update the matching `xray-panel-rs` entry in `Cargo.lock`.
   - Prepend a `## [X.Y.Z] - YYYY-MM-DD` section to `CHANGELOG.md`.

2. **Build frontend**
   - In `frontend-3xui`: run `npm run typecheck` and `npm run build` (outputs to `../web/dist/`).

3. **Cross-compile Linux release binary**
   - Verify no CRLF exists in `migrations/*.sql` or `deploy/*` (Windows CRLF changes `sqlx::migrate!()` compile-time checksums and breaks upgrades on Linux servers):
     `git ls-files --eol migrations/ deploy/ | Select-String "w/crlf"` (must be empty; fix with `git checkout -- <file>`).
   - Run `cargo zigbuild --release --locked --target x86_64-unknown-linux-musl`.
   - If `ring` fails on Windows with `zig: error: unable to make temporary file: Permission denied` or `AccessDenied`, isolate temp/cache dirs under `target/` and set `NUM_JOBS=1` (`TEMP`, `TMP`, `ZIG_LOCAL_CACHE_DIR`, `ZIG_GLOBAL_CACHE_DIR`).

4. **Package tarball (matching CI layout)**
   - Create `dist/xray-panel-rs-linux-amd64-lumen/` containing:
     - `target/x86_64-unknown-linux-musl/release/xray-panel-rs`
     - `README.md`
     - `deploy/install.sh`
     - `deploy/xray-panel.service`
     - `deploy/xray-panel.env.example`
     - `SHA256SUMS` (lowercase SHA-256 of `xray-panel-rs`, format `<hash>  xray-panel-rs` with LF ending)
   - Pack `dist/xray-panel-rs-linux-amd64-lumen.tar.gz` using Python `tarfile` (NOT Windows `tar`, which strips executable bits on Windows) so that `xray-panel-rs` and `install.sh` have mode `0o755`, directory has `0o755`, and other files have `0o644`.
   - Extract the `## [X.Y.Z]` section from `CHANGELOG.md` into a temporary notes file (e.g. `dist/release_notes.md`).

5. **Commit, tag, push & upload to GitHub Release**
   - Commit source, `Cargo.toml`, `Cargo.lock`, and `CHANGELOG.md` changes.
   - Create tag `vX.Y.Z` and run `git push origin main vX.Y.Z`.
   - Upload via:
     `gh release create vX.Y.Z dist/xray-panel-rs-linux-amd64-lumen.tar.gz --title "vX.Y.Z" --notes-file dist/release_notes.md`
     (if the release already exists, use `gh release upload vX.Y.Z dist/xray-panel-rs-linux-amd64-lumen.tar.gz --clobber`).
   - Verify the uploaded asset with `gh release view vX.Y.Z`.

6. **Clean up local package artifacts**
   - Only after confirming the GitHub Release upload succeeded:
     - Remove `dist/xray-panel-rs-linux-amd64-lumen`, `dist/xray-panel-rs-linux-amd64-lumen.tar.gz`, and `dist/release_notes.md`.
     - Keep `target/` intact so subsequent builds remain incremental and fast.
