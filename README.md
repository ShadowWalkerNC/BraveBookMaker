# Pagemaster

**A local-first children's book studio for Windows x64.** Authors bring their own writing, organize and edit pages in a storyboard, export and import portable book files, and read offline through either an animated CSS/SVG spine shelf or an accessible flat reader.

No account, no GPU required, no network calls, and no uploads.

## Current status (`pagemaster/release1`)

- **Desktop app:** Tauri 2 + WebView2, Svelte 5 + TypeScript + Vite, bundled `rusqlite` (SQLite with WAL, `busy_timeout`, foreign keys, startup-only migrations, transactional writes, and a seed-once sample book).
- **Authoring:** Create a book (4–64 pages, fixed Square 8×8 trim, plain-text validation), edit page text, add pages, delete pages (confirm first, minimum 4), reorder pages up/down while keeping persistent page UUIDs, and guard unsaved drafts on navigation and window close.
- **Portable book format v1:** Single UTF-8 JSON file containing `format`, `version`, book UUID, `title`, `author`, `age_band`, `trim`, timestamps, ordered `{ id, text }` pages, and an `assets` array (must be empty in release 1). Export and import use the native Save/Open dialog via Rust (`tauri-plugin-dialog`); the frontend has zero filesystem or network permissions.
- **Dual reader:** One decoupled `FlatReader` component consumes a format-v1 book object, accessible from both the animated CSS/SVG **Spine shelf** (respects `prefers-reduced-motion`) and the **Accessible list** toggle. 18px body text, 48px targets, visible `:focus-visible`, skip link, keyboard navigation (`ArrowLeft`/`ArrowRight`/`Esc`), touch swipe, and 200% zoom reflow.
- **Strict offline boundary:** `capabilities/default.json` grants `permissions: []`, `tauri.conf.json` enforces a strict CSP (`default-src 'self'`), and CI guards against added network crates.

## Not in release 1 (deferred)

- Three.js 3D WebGL shelf (Milestone 2, consuming the same format-v1 book object)
- Script import, media/asset bundles (art & audio), and PDF export
- Public library, publishing, free borrowing, paid downloads, revenue sharing, and Amazon/KDP print
- Optional user-supplied API keys for art or narration (later milestone with Windows Credential Manager storage, explicit per-call consent, no automatic cloud transfers, and no child photos/likeness uploads)

Core authorship is human. No AI story, script, or curriculum writing or rewriting is included.

## Build and test from source (Windows x64)

```powershell
npm ci
npm test
npm run check
npm run build
cd src-tauri
cargo test
cargo build --release
```

Release binary: `src-tauri\target\release\pagemaster.exe`. Data is stored locally at `%APPDATA%\com.pagemaster.studio\pagemaster.db`.

## License

Dual-licensed under either of:

- **MIT License** ([LICENSE-MIT](LICENSE-MIT))
- **Apache License, Version 2.0** ([LICENSE-APACHE](LICENSE-APACHE))

at your option.
