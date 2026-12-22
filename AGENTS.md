# AGENTS.md — Pagemaster

Local-first children's book studio. Windows x64 desktop app: stable Rust,
Tauri 2 + WebView2, Svelte 5 + TypeScript + Vite, bundled rusqlite (SQLite).
No GPU required, no account, no network calls from the app.

## Workflow (binding)

- One reviewed PR per slice. Never merge without Nate.
- Work on `pagemaster/*` or `feat/*` branches; `main` stays clean until reviewed.
- Each slice ends at review: local diff + draft PR text, no remote
  creation without a verified destination.
- Never upload private sources, publish, spend, or change Railway.

## Stack rules

- Rust stable (MSVC target), Tauri 2, Svelte 5 runes, TS strict.
- rusqlite `bundled`: the DB engine ships inside the exe.
- All persistence through Tauri commands to `%APPDATA%\com.pagemaster.studio\pagemaster.db`.
  Frontend must never touch the filesystem or network directly.
- No WebGL in release 1 (CSS/SVG spine shelf + flat accessible reader; Three.js waits for Milestone 2).

## Authorship and privacy policy

- Core authorship is human. No AI story, script, or curriculum writing/rewriting.
- Optional user-supplied keys for art or narration only (later milestone),
  stored in Windows Credential Manager with explicit per-call consent.
- No automatic cloud transfers, no child photos or likeness uploads.

## Accessibility contract (every slice)

- 18px body text, 48px minimum primary actions and inputs.
- Visible `:focus-visible` on all interactive elements, skip link.
- Keyboard operable (Esc back, arrows in reader), touch swipe in reader.
- Layout reflows at 200% zoom (single column under 40rem).
- Respect `prefers-reduced-motion`.

## Checks before review

- `npm test` (vitest), `npm run check` (svelte-check, 0 errors/warnings).
- `npm run build`, then `cargo test` in `src-tauri`.
- Launch the built exe on Windows at least once per slice; record the
  exact result or blocker in `CURRENT_HANDOFF.md`.
