# Brave Book Maker

Local-first Windows picture-book studio (in development).

## For parents

Your child's stories live on this device. No account, no uploads, works
offline. This is an early developer preview (slice 1: offline shelf).
There is **no signed installer or download yet** — running it today means
building from source below.

First run, once the app window opens:

1. Open the sample book, `Bramble the Brave Bunny`, and flip pages.
2. Choose `+ New Book`, enter a title, author, age band, and page count.
3. Open your new book from the shelf, then close and reopen the app:
   it is still there. That is the whole promise of slice 1.

No AI account or API key is needed in this slice. Printing and the
storyboard editor arrive in later slices.

Install trouble: open an issue at
<https://github.com/ShadowWalkerNC/BraveBookMaker/issues> with your
Windows version plus the exact command you ran and its error text.

## Build from source

Tested 2026-12-14 on Windows 11 Home x64 (build 26300). Other machines
are not verified yet.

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

Run the debug app (tested): from the repo root, start the frontend in one
terminal with `npx vite --port 1420 --strictPort`, then launch
`src-tauri\target\debug\brave-book-maker.exe`. The warm shelf opens with
the sample book.

Or run the release app (tested, no dev server needed):

```powershell
cargo build --release
```

then launch `src-tauri\target\release\brave-book-maker.exe`. Books are
stored in `%APPDATA%\com.bravebookmaker.app\`.

Not verified in slice 1: `npx tauri dev`, `npx tauri build` installer
bundles, other Windows versions or architectures. Do not disable any
security warning to run these builds; the signed installer is a later
slice.
