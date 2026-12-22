# CURRENT_HANDOFF.md — Pagemaster Release 1

Branch: `pagemaster/release1` (branched from PR #3 head `8b4bec3a44f867722c8158643d919a05414b3aa2`, stacked on PR #1 `6ab1c29`; `main` untouched).
Gate: one reviewed PR per slice; never merge without Nate. Nothing pushed or merged.
License: Dual-licensed **`MIT OR Apache-2.0`** (`LICENSE-MIT`, `LICENSE-APACHE`).

## Post-Review Verification (Windows x64, 2026-12-21)

- Toolchain: Node `v24.21.0`, npm `11.19.0`, `rustc 1.99.0`, `cargo 1.99.0`.
- Offline boundary policy check (matches `.github/workflows/ci.yml`):
  - `src-tauri/capabilities/default.json`: `permissions` is `[]`.
  - `src-tauri/tauri.conf.json`: strict CSP (`default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self' ipc: http://ipc.localhost; object-src 'none'; base-uri 'self'; frame-ancestors 'none'`).
  - `src-tauri/Cargo.toml`: zero forbidden network crates.
- `npm test`: **19/19 pass** (4 test files: `a11y-css`, `api`, `publication`, `validation`).
- `npm run check` (`svelte-check`): **0 errors, 0 warnings**.
- `npm run build` (`vite build`): exit 0 (868ms).
- `cargo test` (`src-tauri`): **11/11 pass** (0.10s), exit 0.
- `cargo build --release` (`src-tauri`): exit 0 (54.08s), `src-tauri\target\release\pagemaster.exe` (`11,049,984` B, SHA-256 `66D05053DB375E069AB283BE1B645B57CC6F61B0A05974D4DCB0159E6A7B9662`).
- Clean Windows release launch smoke (no debug patches, no pre-existing `%APPDATA%\com.pagemaster.studio`):
  - `HasExited: False`, `Responding: True`, `MainWindowTitle: 'Pagemaster'`.
  - Created `pagemaster.db` (`4,096` B), `pagemaster.db-shm` (`32,768` B), `pagemaster.db-wal` (`70,072` B).
  - `CloseMainWindow()` exited cleanly (`Exited after close: True`).
  - Throwaway `%APPDATA%\com.pagemaster.studio` removed after verification.

## Review Fixes Applied (from `.archify/REVIEW_FINDINGS.md`)

- **High #1:** OS window close (`X` / `Alt+F4`) now intercepts `WindowEvent::CloseRequested` using `DirtyFlag` + `set_dirty_state`/`confirm_close` so unsaved Storyboard drafts are guarded.
- **High #2:** `Storyboard.handleDeletePage` wrapped in `guardNavigation`.
- **High #3:** `<main tabindex="-1">` + focus moved to view `<h2>` on mount (`Shelf`, `NewBookForm`, `Storyboard`, `FlatReader`).
- **High #4:** Unsaved-draft alert focused and scrolled into view when triggered; `Esc` cancels the prompt cleanly.
- **Medium #5:** Strict ID (`[A-Za-z0-9-_]`, max 128) and timestamp (max 64) checks in `publication::validate_metadata` + defensive call inside `db::import_publication`.
- **Medium #6:** Raised `MAX_PACKAGE_BYTES` to `4 MiB` so valid `64 × 32 KiB` books export cleanly.
- **Medium #7:** File dialogs set `.set_parent(&window)` and run inside `spawn_blocking`.
- **Medium #8:** `.shelf-grid` collapses to `1fr` inside `@media (max-width: 40rem)`.
- **Medium #9:** `viewMode` (`spine` / `list`) lifted to `App.svelte` so it persists across reading/editing.
- **Medium #10:** Added `overflow-wrap: anywhere`, reduced-motion active spine outline, and `|dx| > |dy|` check on `FlatReader` swipe.
- **Low #12:** `PRAGMA busy_timeout = 5000;` now runs before `PRAGMA journal_mode = WAL;`.

## Still pending Nate's review

- Interactive 5-step offline demo on `src-tauri\target\release\pagemaster.exe` (network off).
- Approve push/PR creation and eventual merge into `main` (and superseding draft PR #2).
