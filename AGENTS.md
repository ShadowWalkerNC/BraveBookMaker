# AGENTS.md — Brave Book Maker

Local-first children's book studio. Windows x64 desktop app: stable Rust,
Tauri 2 + WebView2, Svelte 5 + TypeScript + Vite, bundled rusqlite (SQLite).
No GPU, no account, no network calls from the app.

## Workflow (binding)

- One reviewed PR per slice. Never merge without Nate.
- Work on `feat/*` branches; `master` stays clean until reviewed.
- Each slice ends at review: local diff + draft PR text, no remote
  creation without a verified destination.
- Never upload private sources, publish, spend, or change Railway.

## Stack rules

- Rust stable (MSVC target), Tauri 2, Svelte 5 runes, TS strict.
- rusqlite `bundled`: the DB engine ships inside the exe.
- All persistence through Tauri commands to `%APPDATA%` SQLite.
  Frontend must never touch the filesystem or network directly.
- Flat CSS only, no WebGL/Canvas 3D (3D is an optional later slice).

## Accessibility contract (every slice)

- 18px body text, 48px minimum primary actions and inputs.
- Visible `:focus-visible` on all interactive elements, skip link.
- Keyboard operable (Esc back, arrows in reader), touch swipe in reader.
- Layout reflows at 200% zoom (single column under 40rem).

## Checks before review

- `npm test` (vitest), `npm run check` (svelte-check, 0 errors/warnings).
- `npm run build`, then `cargo test` in `src-tauri`.
- Launch the built exe on Windows at least once per slice; record the
  exact result or blocker in `CURRENT_HANDOFF.md`.

## Slice order (gated)

1. Offline shelf (this PR) → 2. storyboard → 3. backup →
4. Windows Credential Manager enrollment → 5. text help → 6. budget →
7. versioned character sheet/art → 8. home PDF → 9. signed Windows pilot →
10. KDP → 11. moderated public reader → 12. optional 3D.
