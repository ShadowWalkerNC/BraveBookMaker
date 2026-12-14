# CURRENT_HANDOFF.md — PR 1: Offline shelf

Branch: `feat/offline-shelf` (master preserved, nothing merged).
Gate: one reviewed PR per slice; never merge without Nate.

## Done

Warm 2D shelf + fictional sample (`Bramble the Brave Bunny`, 8 pages) +
reader (keyboard arrows, touch swipe, page status) + New Book (title,
author, age band, page count, fixed Square 8x8 trim) + delete. Bundled
SQLite at `%APPDATA%/com.bravebookmaker.app/brave-book-maker.db`.
A11y: 18px body, 48px actions/inputs, visible focus, skip link, 200% zoom
reflow, no GPU. Rust 1.99 stable MSVC, Tauri 2.13, Svelte 5, Vite 6.

## Exact evidence (Windows x64, this machine, 2026-12-14)

- `npm test`: 12/12 pass. `npm run check`: 0 errors, 0 warnings.
- `npm run build`: dist bundle in 15.5s.
- `cargo test` (src-tauri): 5/5 pass, exit 0 (seed-once, roundtrip,
  validation, delete, reopen durability).
- `cargo build`: exit 0, debug exe 14,296,064 B.
- `cargo build --release`: exit 0, exe 10,077,696 B; launches, window up,
  DB 24,576 B created, cleaned after. (First release exe built while a
  temporary debug patch was applied, so it was rebuilt after the revert
  and re-smoked; see below.)
- UI-driven E2E on the real app (temporary debugger-port patch, reverted
  after; no keystroke tools — antivirus blocks them): seed visible, New
  Book clicked, title+author filled, submitted, reader showed
  `Page 1 of 12`, relaunch shelf showed `Bramble the Brave Bunny |
  Moon Boat`. App-data dir removed after; screenshots are page pixels
  only, fictional data, in `$env:TEMP/bbm-pr1-evidence/` (01-shelf,
  02-newbook, 03-reader, 04-reopened).
- WebView2 runtimes present: 158.0.4370.61, 159.0.4402.55.

## GitHub (authorized 3:14 PM ET: public repo for this project)

- Auth verified: `ShadowWalkerNC` (Nathaniel Cowperthwaite), `repo` scope.
- `ShadowWalkerNC/BraveBookMaker` did not exist; created PUBLIC; draft PR
  `feat/offline-shelf` -> `main` opened; URLs/numbers recorded in the
  final handoff message. No license selected, no merge, no release.

## Still unverified / next

- Nate review + merge of PR 1.
- Next gated slice: storyboard (placeholder pages are real UI text
  pointing at it). Then backup, Credential Manager enrollment, text help,
  budget, character sheet/art, home PDF, signed pilot, KDP, public
  reader, optional 3D.
