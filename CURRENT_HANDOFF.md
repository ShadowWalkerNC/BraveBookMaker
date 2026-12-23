# CURRENT_HANDOFF.md — PageMasterStudio Version 2.0-C (Three.js 3D Shelf & Page-Flip Reader)

Branch: `pagemaster/release1` (pushed to `origin/pagemaster/release1` at `https://github.com/ShadowWalkerNC/PageMasterStudio.git`; stacked on docs commit `81155a1`, v2.0-B `7a933a4`, v2.0-A `1e50782`, v1.6 `3f449e7`, v1.5 `bf37868`, v1.0 `42edde8`; `main` untouched).
Gate: one reviewed PR per slice; never merge without Nate.
License: Dual-licensed **`MIT OR Apache-2.0`** (`LICENSE-MIT`, `LICENSE-APACHE`; notices in `THIRD_PARTY_NOTICES.md`).

## Verification — Version 2.0-C (Stage 1 of Multi-Platform Plan, 2026-12-22)

- **Dependencies added:** `three@0.188.0` (`MIT`) and `@types/three@0.188.0` (`MIT`) — recorded in `THIRD_PARTY_NOTICES.md`. Zero Rust dependencies added.
- **Offline boundary:** `capabilities/default.json` `permissions: []`, strict CSP (`media-src 'self' data:;`, zero remote hosts), `0` `{@html}` hits, `0` forbidden network crates.
- **Frontend:**
  - `npm test` (`vitest run`): **11/11 files, 56/56 tests pass** (adds `Three3D.test.ts` verifying graceful fallback to `SpineShelf` / `FlatReader` when WebGL is unavailable).
  - `npm run check` (`svelte-check`): **0 errors, 0 warnings**.
  - `npm run build` (`vite build`): exit 0 (`2.48s`, `136` modules transformed; note Rollup >500 kB chunk warning from bundled Three.js).
- **Rust (`src-tauri`):**
  - `cargo test --offline`: **29/29 pass**, 0 warnings.
  - `cargo build --release --offline` (`custom-protocol` enabled): exit 0 (`1m 07s`), `src-tauri\target\release\pagemaster.exe` (`14,309,888` B, SHA-256 `628FC878D98211ACED4A381A0654B070E7BADB0CED0A66B295B3B78C3957423C`).
- **Live WebView2 WebGL verification:**
  - Attempted Muse CLI QA (`muse exec --trust-workspace --effort medium`); it produced no output or `.qa/v20c*` files after 3m17s and was cancelled. Completed direct DPI-aware PowerShell screenshot QA instead (`HasExited=False`, `Responding=True`, `Title='Pagemaster'`, exited cleanly via `CloseMainWindow()`).
  - `.qa/v20c_lib.png`: Branded `PM` titlebar icon and clean `Bookshelf | 3D Shelf | Grid | Import Backup | + New Book` toolbar.
  - `.qa/v20c_shelf3d.png`: Real Three.js WebGL bookshelf renders wooden plank, 4 3D cloth hardcover books, `test` pulled forward and rotated to show front cover (`test / by nate`), keyboard selector pills underneath.
  - `.qa/v20c_reader3d.png` & `.qa/v20c_reader3d_p1.png`: Real Three.js 3D open-book spread renders cover on right, flips smoothly on `ArrowRight` to put cover on left and Page 1 (`test`, page `1`) on right.
- **Minor UI note:** In `Reader3D`, the `Flat Reader` button appears both in the top mode toggle bar and inside `Reader3D`'s toolbar (safe to remove the duplicate in a future slice).

## Verification — Version 2.0-B (Historical, commit `7a933a4`, 2026-12-22)

- **Offline boundary:** `capabilities/default.json` `permissions: []`, strict CSP (`media-src 'self' data:;`, zero remote hosts), `0` `{@html}` hits, `0` forbidden network crates, `0` new Cargo/npm dependencies.
- **Rust (`src-tauri`):**
  - `cargo test --offline`: **29/29 pass**, 0 warnings (adds `story_to_spoken_text_strips_markdown`, `list_offline_voices_returns_windows_voices`, and `synthesizes_valid_wav_offline`).
  - `cargo build --release --offline` (`custom-protocol` enabled): exit 0 (`1m 49s`), `src-tauri\target\release\pagemaster.exe` (`14,184,448` B, SHA-256 `85CE44F0D2F5F829805F1C7D99658A2B67C38CA4C1A9485FB9C88F762F9192CE`).
- **Frontend:**
  - `npm test` (`vitest run`): **10/10 files, 54/54 tests pass** (adds `listOfflineVoices` / `generatePageTts` API tests and Storyboard `Generate Voice` test).
  - `npm run check` (`svelte-check`): **0 errors, 0 warnings**.
  - `npm run build` (`vite build`): exit 0 (`4.99s`, `131` modules).
- **Live Windows screenshot verification (`.qa/v20b_builder.png`, no new books added, exited cleanly):**
  - New terracotta **`PM`** icon renders crisply in the Windows titlebar, replacing the legacy `"BB"` icon.
  - **Read-Aloud Narration (Page 1)** bar displays `● Record`, `Import Audio`, `David ▾` (installed offline Windows voice), `Generate Voice`, and local-only hint on a single clean row above the page dock with zero overlap.

## What Was Added in Version 2.0-B

- **Offline Windows SAPI Voice Synthesis (`src-tauri/src/tts.rs`, `src-tauri/src/lib.rs`):** Queries installed enabled `System.Speech.Synthesis.SpeechSynthesizer` voices (`list_offline_voices`) and synthesizes canonical story text (`story_to_spoken_text` stripping `#`/`**`/`*` markers) to WAV (`generate_page_tts`) using hidden PowerShell (`CREATE_NO_WINDOW`), UTF-8 temp file + environment variables (zero shell interpolation of user text), `validate_audio_bytes()` verification, and unconditional temp cleanup.
- **Storyboard Voice Picker (`src/lib/types.ts`, `src/lib/api.ts`, `src/lib/components/Storyboard.svelte`):** Displays installed offline voices `<select>` and `Generate Voice` button inside `.narration-bar` (blocks with a clear toast if unsaved edits or blank text).
- **Branded `PM` Icon Set (`src-tauri/icons/`):** Regenerated all desktop/app/store icon assets via `npx tauri icon` from a terracotta `#9c4a1f` rounded square with bold `#fffdf8` `"PM"` monogram.

## Remaining for Future Milestones

- Optional neural offline TTS (Piper/Kokoro ONNX), optional BYO-key art/narration via Windows Credential Manager with explicit per-call consent, Three.js 3D shelf, Windows code-signing certificate (NSIS/MSIX), and embedded Unicode TTF font subsetting in PDF export.

## Verification — Version 2.0-A (Historical, commit `1e50782`, 2026-12-22)

- **Offline boundary:**
  - `src-tauri/capabilities/default.json`: `permissions` is `[]`.
  - `src-tauri/tauri.conf.json`: strict CSP adds `media-src 'self' data:;` (zero remote hosts).
  - `cargo tree --manifest-path src-tauri/Cargo.toml --target x86_64-pc-windows-msvc -e normal --offline`: **0** forbidden network crates.
  - `src/` grep for `{@html`: **0** matches.
  - **0** new Cargo or npm dependencies added.
- **Rust (`src-tauri`):**
  - `cargo test --offline`: **26/26 pass**, 0 warnings (adds `migrates_v2_schema_to_v3_and_validates_page_audio` covering `PRAGMA user_version = 3`, WAV/WebM magic-byte validation, fake HTML/SVG rejection, sample read-only rejection, and extends `.pagemaster` v2 backup round-trip + collision-safe copy with WAV narration bytes).
  - `cargo build --release --offline` (`custom-protocol` enabled): exit 0 (`1m 25s`), `src-tauri\target\release\pagemaster.exe` (`13,983,232` B, SHA-256 `FD7F2D52FCB0CD6E375535A507E495CB90BFDCD27C84313492851FAFB9981BC6`).
- **Frontend:**
  - `npm test` (`vitest run`): **10/10 files, 53/53 tests pass** (adds audio API command tests, Storyboard Import/Remove narration tests, and FlatReader audio + Auto-turn pages tests).
  - `npm run check` (`svelte-check`): **0 errors, 0 warnings**.
  - `npm run build` (`vite build`): exit 0 (`1.75s`, `131` modules).
- **Live Windows screenshot verification** (no new books added; app exited cleanly):
  - `.qa/v20_library_low.png`: `12 / 12 written (100%)` wraps cleanly below the progress bar with zero clipping next to `Open Builder`, and `"Square 8×8 in"` stays on one line. Existing books intact across `user_version = 2 → 3` migration.
  - `.qa/v20_builder_scrolled.png`: New **Read-Aloud Narration (Page 1)** bar (`● Record`, `Import Audio`, `WAV, MP3, OGG, M4A, or WebM · stays local`) renders cleanly between `.text-pane` and `.builder-dock` with zero overlap.
- **Muse CLI note:** Delegated Slice 1 to `muse exec --trust-workspace --effort medium`; it drifted to a different feature (`narration_text` text script instead of `audio_file` real audio) and was cancelled and reverted cleanly via `git checkout -- .` before implementing v2.0-A directly.

## What Was Added in Version 2.0-A

- **Schema v3 & magic-byte audio storage (`models.rs`, `db.rs`):** Added `Page.audio_file: Option<String>` and in-place `PRAGMA user_version = 3` migration; `MAX_AUDIO_BYTES = 15 MiB`; `validate_audio_bytes()` sniffing WAV, OGG, WebM, MP3, and M4A/MP4 headers (rejects empty/oversized/HTML/SVG files); `set_page_audio`, `set_page_audio_bytes`, `remove_page_audio`, `read_page_audio_bytes`, `read_page_audio_data_uri`; best-effort audio cleanup on page delete.
- **`.pagemaster` backup & IPC (`backup.rs`, `publication.rs`, `lib.rs`):** Raised backup limits (`150 MiB`, `196` entries) for 64-page illustrated+narrated books; bundles `assets/<page_id>-audio.<ext>` losslessly with magic-byte re-validation on import; added 4 `async` + `spawn_blocking` commands (`pick_page_audio`, `save_page_audio_bytes`, `remove_page_audio`, `read_page_audio`).
- **Storyboard & Reader audio UI (`Storyboard.svelte`, `FlatReader.svelte`, `app.css`):** Added native `MediaRecorder` Record/Stop with live timer and graceful mic-unavailable fallback, Import/Remove Audio, `<audio controls>` preview, Reader Play/Pause + **Auto-turn pages** toggle (advances on `ended` and auto-plays next narrated page), and fixed `SpineShelf` progress-row clipping.

## Deferred for Future v2.0 Slices / Milestones

- Live microphone capture & real audio file playback end-to-end inside an interactive Windows session (automated QA verified UI rendering, DB/backup unit tests, and frontend mocks).
- Optional offline local TTS (Piper/Kokoro ONNX), optional BYO-key art/narration via Windows Credential Manager with explicit per-call consent, Three.js 3D shelf, Windows code-signing certificate, PDF TTF font subsetting, and replacing legacy `"BB"` icon in `src-tauri/icons/`.

## Verification — Version 1.6 Layout & Ergonomics Polish (Historical, commit `3f449e7`, 2026-12-22)

- Fixes applied (`src-tauri/tauri.conf.json`, `src/app.css`, `src/lib/components/Storyboard.svelte`, `src/lib/components/SpineShelf.svelte`):
  - **Window height & centering:** Default window set to `1100×620` with `"center": true` so at 150% DPI on 1920×1080 the full window (`1672×986` physical) clears the Windows taskbar.
  - **Builder scrolling & zero overlap:** `.builder-shell` scrolls vertically; `.builder-spread` uses `flex: 1 0 auto; min-height: 0;` with `.builder-spread.layout-art-top { grid-template-rows: auto minmax(14rem, 1fr); }`; `.art-pane` and `.text-pane` use `overflow: visible` (`text-pane` `min-height: 14rem`, `.wysiwyg-editor` `min-height: 7rem`) so `Save page` / `Discard` always pushes `.builder-dock` cleanly below it.
  - **Two-column Create New Book form:** `.book-form` uses a 2-column grid (collapsing to 1 column under `40rem`) so **Trim size** and **Create Book** fit above the fold without scrolling.
  - **Toolbar clarity & Undo/Redo icons:** Added uppercase `Size` and `Align` captions in `Storyboard.svelte` and enlarged Undo/Redo glyphs (`.tool-btn-icon` `1.35rem`).
  - **Toast placement:** Moved `.toast-region` to `top: 5.5rem; right: 1rem;` so the taskbar cannot overlap notifications.
  - **Library trim wrapping:** Wrapped `trimLabel(book.trim)` in `<span class="nowrap">` inside `SpineShelf.svelte` so `"Square 8×8 in"` stays on one line.
- `npm test` (`vitest run`): **10/10 files, 51/51 tests pass**.
- `npm run check` (`svelte-check`): **0 errors, 0 warnings**.
- `npm run build` (`vite build`): exit 0 (`3.13s`, `131` modules).
- `cargo build --manifest-path src-tauri/Cargo.toml --release --offline` (`custom-protocol` default feature): exit 0 (`2m 06s`), `src-tauri\target\release\pagemaster.exe` (`13,798,400` B, SHA-256 `D60EC30CDF62E3090994DBE0DC439A306EFE4088A3CD5CBAF98D55A6C980B1AF`).
- Live Windows screenshot verification (`.qa/v16_library.png`, `.qa/v16_library_low.png`, `.qa/t2_form.png`, `.qa/v16_builder_top.png`, `.qa/v16_builder_scrolled.png`; no new books added during re-check, app exited cleanly via `CloseMainWindow()`):
  - Window clears the taskbar (`1672×986` at `124,16`).
  - Create New Book fits all fields and `Create Book` / `Cancel` in two columns above the fold; toast appears cleanly top-right (`t3_builder.png`).
  - Builder displays full illustration pane, alt text input, `SIZE` / `ALIGN` captions, enlarged Undo/Redo icons, generous multi-line editor, and zero overlap between `.text-pane` (`Up to date` + `Save page`) and `.builder-dock` (`Prev`, chips `1..9`, `Next`, `Move`, `+ Page`, `Delete`).
  - `"Square 8×8 in"` renders on a single line in `SpineShelf` details.
- Remaining minor notes:
  - In `SpineShelf` details row (`v16_library_low.png`), `"12 / 12 written (100%)"` slightly clips next to `Open Builder` at default width (flex wrap/min-width tweak left for next slice).
  - Earlier automated GUI QA runs created 3 temporary books (`Muse QA` ×2, `V16 QA`) in `%APPDATA%\com.pagemaster.studio\pagemaster.db` alongside Nate's intact `"test"` (`12/12`) book; they can be deleted from the shelf.
  - Legacy `"BB"` titlebar/app icon files remain in `src-tauri/icons/`.

## Verification — Version 1.5 Software Polish (Historical, commit `bf37868`, 2026-12-22)

- Offline boundary & license check:
  - `src-tauri/capabilities/default.json`: `permissions` is `[]`.
  - `src-tauri/tauri.conf.json`: strict CSP (`default-src 'self'; script-src 'self'; style-src 'self' 'unsafe-inline'; img-src 'self' data:; connect-src 'self' ipc: http://ipc.localhost; object-src 'none'; base-uri 'self'; frame-ancestors 'none'`).
  - `cargo tree --manifest-path src-tauri/Cargo.toml --target x86_64-pc-windows-msvc -e normal --prefix none --offline`: **0** forbidden network crates (`294` total resolved Windows normal crates); **0** GPL/AGPL/SSPL-only crates.
  - `src/` grep for `{@html`: **0** matches.
  - Generated [`THIRD_PARTY_NOTICES.md`](THIRD_PARTY_NOTICES.md) from local manifests/caches.
- `npm test` (`vitest run`): **10/10 files, 51/51 tests pass**.
- `npm run check` (`svelte-check`): **0 errors, 0 warnings**.
- `npm run build` (`vite build`): exit 0 (`3.93s`, `131` modules transformed, `dist/` embedded via `custom-protocol`).
- `cargo test --manifest-path src-tauri/Cargo.toml --offline`: **25/25 pass**, 0 warnings, exit 0 (adds v1 → v2 `PRAGMA user_version = 2` migration test with default `image_fit = "contain"`, multi-trim persistence in DB & `.pagemaster` backup round-trip, `MediaBox` checks for `portrait-8.5x11` `[0 0 612 792]` and `trade-6x9` `[0 0 432 648]` + center-cropped `cover` RGB XObject in PDF, and `fit-cover` class in EPUB 3).
- `cargo build --manifest-path src-tauri/Cargo.toml --release --offline` (`custom-protocol` default feature): exit 0 (`2m 30s`), `src-tauri\target\release\pagemaster.exe` (`13,797,888` B, SHA-256 `D38E9E6E7B4C8C55E01A3ED559D312CDDFA581F53ACC075D4FF1C1BCB651D357`).
- Live Windows launch & visual screenshot check (against real `%APPDATA%\com.pagemaster.studio`, user data preserved):
  - `HasExited: False`, `Responding: True`, `MainWindowTitle: 'Pagemaster'`, `PID: 7696`.
  - Confirmed SQLite migrated cleanly in place (`pagemaster.db` `4,096` B, `pagemaster.db-shm` `32,768` B, `pagemaster.db-wal` `271,952` B).
  - `PrintWindow` screenshot (`ok=True`, `1115×737`, `69,790` B) visually inspected: embedded UI loads with zero localhost errors, `PM Pagemaster · Offline Book Studio` header renders crisply, and existing `"test"` book by `nate` (`12/12` pages written) is intact on the shelf.
  - Note: Under 150% Windows DPI scaling, `PrintWindow` captured the top-left `1115×737` pixels, so the lower Shelf details panel (with the new trim label) was below the capture crop.
  - `CloseMainWindow()` exited cleanly (`CloseMainWindow: True`, `ExitedAfterClose: True`).
- Earlier QA note: An attempted headless `muse exec --trust-workspace` GUI QA run stalled >5 min with zero output after boot and was cancelled; visual verification above was performed directly via `PrintWindow` + image inspection.

## Version 1.5 Software Polish Summary

- **Multi-Trim Support (`models.rs`, `db.rs`, `publication.rs`, `backup.rs`, `export_pdf.rs`, `types.ts`, `validation.ts`, `NewBookForm.svelte`, `Storyboard.svelte`, `Shelf.svelte`, `SpineShelf.svelte`):** Added `"square-8x8"` (`576×576 pt`), `"portrait-8.5x11"` (`612×792 pt`), and `"trade-6x9"` (`432×648 pt`) with validation, trim `<select>` in New Book and Cover & Book Settings, shelf trim labels, and dynamic PDF `MediaBox`/layout geometry.
- **Image Fit Toggle (`image_fit`: `"contain" | "cover"`, `PRAGMA user_version = 2`):** Safe in-place migration adding `pages.image_fit TEXT NOT NULL DEFAULT 'contain'`; persisted in SQLite, publication v1, and `.pagemaster` v2 backup; live **Fit / Fill** toggle in `Storyboard.svelte` illustration pane; `.fit-contain` / `.fit-cover` CSS in `FlatReader.svelte` and EPUB 3; center-cropped RGB XObject embedding for `cover` in `export_pdf.rs`.
- **WYSIWYG Undo/Redo (`WysiwygEditor.svelte`, `Storyboard.svelte`):** Per-page in-memory history stack capped at 50 entries, reset cleanly on page switch or external sync, wired to Undo/Redo toolbar buttons and `Ctrl+Z` / `Ctrl+Y` / `Ctrl+Shift+Z` (preventing native WebView2 `contenteditable` undo drift).
- **Third-Party Notices (`THIRD_PARTY_NOTICES.md`):** Documented all direct Rust and npm dependencies, versions, and permissive licenses (0 GPL/AGPL/SSPL-only crates).

## Remaining for Full Public v1.5 Distribution

- Windows code-signing certificate for NSIS/MSIX installers.
- Embedded Unicode TTF font subsetting in PDF export (for non-Latin-1 scripts).
- Optional replacement of the legacy `"BB"` titlebar/app icon files in `src-tauri/icons/`.

## Post-Review Verification — Version 1.0 (Historical, commit `42edde8`, 2026-12-22)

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
