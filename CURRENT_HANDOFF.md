# CURRENT_HANDOFF.md — Pagemaster Version 1.0

Branch: `pagemaster/release1` (branched from PR #3 head `8b4bec3a44f867722c8158643d919a05414b3aa2`, stacked on PR #1 `6ab1c29`; `main` untouched).
Gate: one reviewed PR per slice; never merge without Nate. Nothing pushed or merged.
License: Dual-licensed **`MIT OR Apache-2.0`** (`LICENSE-MIT`, `LICENSE-APACHE`).

## Post-Review Verification — Version 1.0 (Windows x64, 2026-12-22)

- Toolchain: Node `v24.21.0`, npm `11.19.0`, `rustc 1.99.0`, `cargo 1.99.0`.
- Offline boundary policy check (matches `.github/workflows/ci.yml`):
  - `src-tauri/capabilities/default.json`: `permissions` is `[]`.
  - `src-tauri/tauri.conf.json`: strict CSP (`default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self' ipc: http://ipc.localhost; object-src 'none'; base-uri 'self'; frame-ancestors 'none'`).
  - `src-tauri/Cargo.toml` / `cargo tree --target x86_64-pc-windows-msvc -e normal`: zero forbidden network crates; `flate2 = "1"` (`v1.1.11`) declared directly.
  - `src/` grep for `{@html`: 0 matches.
- `npm test` (`vitest run`): **48/48 pass** across 10 test files (`a11y-css`, `publication`, `api`, `richtext`, `validation`, `FlatReader`, `WysiwygEditor`, `WysiwygEditor.regression`, `ShelfShowcase`, `Storyboard`).
- `npm run check` (`svelte-check`): **0 errors, 0 warnings**.
- `npm run build` (`vite build`): exit 0 (`7.00s`, `dist/` embedded via `custom-protocol`).
- `cargo test` (`src-tauri`): **23/23 pass**, 0 warnings, exit 0 (covers legacy DB `books`+`pages` migration and `PRAGMA user_version = 1`, cover CRUD + sample read-only guard, `.pagemaster` v2 ZIP lossless round-trip + collision-safe reimport + raw Central Directory duplicate check + ZIP64 checked-offset/multi-disk & traversal/zip-bomb limits, `flate2` PDF export, and EPUB 3 cover/layouts).
- `cargo build --release` (`src-tauri`, `custom-protocol` default feature): exit 0 (`4m 25s`), `src-tauri\target\release\pagemaster.exe` (`13,719,552` B, SHA-256 `ECCAFEC5AD2C6CA470523A90A70022AB2FB2CB75D63458BDBDDBFB01B5417AE0`).
- Windows release launch smoke (launched with isolated `APPDATA` temp dir; Tauri `SHGetKnownFolderPath` resolved `%APPDATA%\com.pagemaster.studio\pagemaster.db` cleanly):
  - `HasExited: False`, `Responding: True`, `MainWindowTitle: 'Pagemaster'`.
  - Confirmed SQLite store (`pagemaster.db` `4,096` B, `pagemaster.db-shm` `32,768` B, `pagemaster.db-wal` `251,352` B) opened cleanly; temp directory removed and no `pagemaster.exe` process left running.
  - `CloseMainWindow()` exited cleanly (`CloseMainWindow: True`, `ExitedAfterClose: True`).

## Version 1.0 Studio Upgrade Summary

- **Schema & Cover Storage (`models.rs`, `db.rs`):** Added `PAGE_LAYOUTS` (`art-top`, `side-by-side`, `full-bleed`, `text-only`), `Book` cover fields (`cover_color`, `cover_image`, `cover_alt`), `Page.layout`, safe in-place `ALTER TABLE` migration for `books` and `pages` with `PRAGMA user_version = 1`, `update_book`, `set_cover_image`/`remove_cover_image`/`read_cover_image_*` with magic-byte PNG/JPG/WebP validation and `is_sample` read-only enforcement.
- **Lossless `.pagemaster` Backup & Exporters (`backup.rs`, `export_pdf.rs`, `export_epub.rs`, `lib.rs`):**
  - `.pagemaster` v2 ZIP backup & auto-detect import (`.pagemaster` ZIP + legacy v1 `.json`) with raw ZIP Central Directory duplicate detection, `100 MiB` cumulative decompressed limit, `10 MiB` per-image / `4 MiB` manifest limits, `<= 128` entries, traversal/unreferenced-asset rejection, and collision-safe UUID remapping.
  - Real `flate2` zlib compression, cover art + `cover_color` Cover Page 0, and all 4 layouts on `8×8 in` (`576×576 pt`) PDF pages.
  - EPUB 3 cover page (`OEBPS/cover.xhtml`), `properties="cover-image"`, per-layout CSS classes, and `text-only` illustration suppression.
  - Added 6 `async` + `spawn_blocking` Tauri commands (`update_book`, `pick_cover_image`, `remove_cover_image`, `read_cover_image`, `export_backup`, `import_backup`) with `.set_parent(&window)` on native file dialogs.
- **WYSIWYG Studio, Layouts, Cover Showcase & Reader (`src/`):**
  - `WysiwygEditor.svelte` (`contenteditable` built strictly with `document.createElement` + `textContent`, zero `{@html}`, plain-text paste, live Bold/Italic/Heading DOM `Range` formatting, canonical `#`/`**`/`*` serialization).
  - Live 4-layout selector and accessible Cover & Book Settings modal in `Storyboard.svelte`, plus `.pagemaster` backup export/import actions.
  - Cover art thumbnails / cloth-bound `cover_color` covers + completion progress bars in `Shelf.svelte`, `SpineShelf.svelte`, and `BookCard.svelte`; Cover Page 0 + layout-aware `FlatReader.svelte`.

## Review Fixes Applied (Baseline over `b0b49c4`, preserved in Version 1.0)

- **High #1:** OS window close (`X` / `Alt+F4`) intercepts `WindowEvent::CloseRequested` using `DirtyFlag` + `set_dirty_state`/`confirm_close` so unsaved Storyboard drafts are guarded.
- **High #2:** `Storyboard.handleDeletePage` wrapped in `guardNavigation`.
- **High #3:** `<main tabindex="-1">` + focus moved to view `<h2>` on mount (`Shelf`, `NewBookForm`, `Storyboard`, `FlatReader`).
- **High #4:** Unsaved-draft alert focused and scrolled into view when triggered; `Esc` cancels the prompt cleanly.
- **Medium #5:** Strict ID (`[A-Za-z0-9-_]`, max 128) and timestamp (max 64) checks in `publication::validate_metadata` + defensive call inside `db::import_publication`.
- **Medium #6:** Raised `MAX_PACKAGE_BYTES` to `4 MiB` so valid `64 × 32 KiB` books export cleanly.
- **Medium #7:** File dialogs set `.set_parent(&window)` and run inside `spawn_blocking`.
- **Medium #8:** `.shelf-grid` collapses to `1fr` inside `@media (max-width: 40rem)`.
- **Medium #9:** `viewMode` (`spine` / `list`) lifted to `App.svelte` so it persists across reading/editing.
- **Medium #10:** Added `overflow-wrap: anywhere`, reduced-motion active spine outline, and `|dx| > |dy|` check on `FlatReader` swipe.
- **Low #12:** `PRAGMA busy_timeout = 5000;` runs before `PRAGMA journal_mode = WAL;`.

## Still pending Nate's review

- Interactive offline demo on `src-tauri\target\release\pagemaster.exe` (network off).
- Approve push/PR creation and eventual merge into `main` (and superseding draft PR #2).
