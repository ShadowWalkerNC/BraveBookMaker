# Brave Book Maker

![Brave Book Maker banner](assets/brand-header.svg)

> A local-first Windows studio for making children’s picture books, with an editable storyboard and optional AI illustrations.

**Status: unsigned local preview. This is not a public download.** An unsigned Windows installer was built and hash-verified for private development. It is not a public download or a release and has not passed a clean Windows install test. Running the app today means building from source on Windows (below).

![Illustration of picture books on a shelf](assets/shelf-illustration.svg)

*Illustration, not a screenshot: what the shelf feels like.*

## What it is

A Windows x64 app for making picture books with a child. The first reviewed slice is a warm 2D shelf with a fictional 8-page sample book (`Bramble the Brave Bunny`), a reader (keyboard arrows, touch swipe, page status), and a New Book flow (title, author, age band, page count, fixed Square 8×8 trim) with delete. Everything is stored in bundled SQLite on the device and reopens offline. Accessibility contract: 18px body text, 48px actions and inputs, visible focus, skip link, single-column reflow at 200% zoom, no GPU required.

## User flow

```mermaid
flowchart LR
    Shelf["My Shelf"] --> Open["Open a book"]
    Open --> Reader["Reader: arrows or swipe"]
    Reader --> Board["Storyboard: paste, edit, arrange"]
    Board --> Reader
    Shelf --> New["+ New Book"] --> Shelf
    Shelf --> Restore["Restore backup"] --> Shelf
    Board --> Export["Export backup"]
```

## Where your stories live

```mermaid
flowchart TB
    App["Svelte UI: no file or network access"]
    App -->|Tauri commands| DB[("SQLite on this PC")]
    App -->|backup JSON file| You["A file you keep"]
    App -.->|not connected| Cloud["No cloud, no account"]
    App -.->|not live| AI["Gemini illustrations: not live, no key"]
```

## For parents

Your child's stories live on this device. No account, no uploads, works offline. This is an early developer preview (slice 1: offline shelf). There is **no signed installer or download yet** — running it today means building from source below.

First run, once the app window opens:

1. Open the sample book, `Bramble the Brave Bunny`, and flip pages.
2. Choose `+ New Book`, enter a title, author, age band, and page count.
3. Open your new book from the shelf, then close and reopen the app: it is still there. That is the whole promise of slice 1.

Removing the app: books stay in your Windows account's local app data. Close the app, then open **Settings → Apps → Installed apps**, find **Brave Book Maker**, and uninstall. There is no cloud copy, so back up first with help if the books matter.

No AI account or API key is needed in this slice. Printing, the storyboard editor, and illustrations arrive in later slices.

Install trouble: open an issue at <https://github.com/ShadowWalkerNC/BraveBookMaker/issues> with your Windows version plus the exact command you ran and its error text (or the step that failed and the warning text). Leave out children's names, stories, and personal file paths.

## Developers: build, run, test

Tested 2026-12-14 on Windows 11 Home x64 (build 26300). Other machines are not verified yet.

Prerequisites:

- Rust stable MSVC toolchain (`rustc 1.99.0`) plus Visual Studio 2022
  C++ Build Tools. Check: `rustc --version`.
- Node.js (`v24.21.0`) with npm (`11.19.0`). Check: `node --version`.
- WebView2 runtime (ships with Windows 11, kept updated by Windows
  Update). No extra download was needed here.

Commands (each one below was run and passed on the test machine):

```powershell
npm install
npm test
npm run check
npm run build
cd src-tauri
cargo test
cargo build
```

Run the debug app (tested): from the repo root, start the frontend in one terminal with `npx vite --port 1420 --strictPort`, then launch `src-tauri\target\debug\brave-book-maker.exe`. The warm shelf opens with the sample book.

Or run the release app (tested, no dev server needed):

```powershell
cargo build --release
```

then launch `src-tauri\target\release\brave-book-maker.exe`. Books are stored in `%APPDATA%\com.bravebookmaker.app\`.

Not verified in slice 1: `npx tauri dev`, `npx tauri build` installer bundles, other Windows versions or architectures. Do not disable any security warning to run these builds; the signed installer is a later slice.

## Download status

There is **no public download**. One unsigned NSIS preview was built once from the slice-1 source for private testing only (unsigned, install never run). Native file picker and clean-machine install are unverified. Newer work (storyboard editing, backup/restore, character cards) lives on a local branch until reviewed — it is not in any download because there is none.

## Roadmap

Gated slices, one reviewed PR each, nothing merges without Nate:

1. Offline shelf (under review as PR #1) → 2. storyboard editing → 3. backup/restore → 4. Windows Credential Manager enrollment → 5. text help → 6. budget → 7. versioned character sheet/art → 8. home PDF → 9. signed Windows pilot → 10. KDP → 11. moderated public reader → 12. optional 3D.

The illustration flow runs on the same boundary: deterministic requests plus a fake offline provider for review. Gemini integration is not live and needs separate permission and budget.

## Privacy and API boundaries

- The app makes no network calls, has no account, and stores books in local SQLite. Backup files are ordinary JSON files you choose where to keep.
- No AI provider is called. There is no key entry, no credential storage, and no paid call anywhere in the app.
- The native file picker and a clean-machine install are unverified and stay out of any family setup until they are.

## Windows signing caveat

Every build to date is **unsigned**. Windows will warn about an unknown publisher; on a family computer, stop and ask for help instead of bypassing the warning. A signed pilot with a verified publisher is a separate later slice.

## Contributing

One reviewed PR per slice; never merge without Nate. Work happens on `feat/*` branches; `main` stays clean until reviewed.
