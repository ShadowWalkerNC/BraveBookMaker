# PageMasterStudio Roadmap

Local-first children's picture-book and read-aloud audiobook studio for Windows x64 (previously `BraveBookMaker` / Pagemaster). No account, no GPU required, no network calls from the app, and no cloud uploads.

> **Rename note:** The GitHub repository was renamed from `BraveBookMaker` to **`PageMasterStudio`**. Local storage stays at `%APPDATA%\com.pagemaster.studio\pagemaster.db` so existing books are preserved automatically.

See [README.md](README.md) for the current feature set and build instructions.

## Principles (binding)

- Local-first: all persistence through Tauri commands to `%APPDATA%\com.pagemaster.studio\pagemaster.db`.
- Strict offline boundary: `permissions: []`, strict CSP, zero network crates.
- Human authorship: no AI story, script, or curriculum writing/rewriting.
- Accessibility contract: 18px body text, 48px minimum primary actions and inputs, visible `:focus-visible`, skip link, keyboard operability, 200% zoom reflow, `prefers-reduced-motion` support.

## Shipped (`pagemaster/release1`)

- **v1.0 (`42edde8`) Studio upgrade:** WYSIWYG storyboard, 4 page layouts, cover storage, lossless `.pagemaster` v2 backup, `flate2` PDF 1.4 and EPUB 3 export, spine shelf and `FlatReader`.
- **v1.5 (`bf37868`) Software polish:** 3 trim sizes (`Square 8×8 in`, `Portrait 8.5×11 in`, `Trade 6×9 in`), Fit/Fill image toggle (`PRAGMA user_version = 2`), per-page 50-entry Undo/Redo, `THIRD_PARTY_NOTICES.md`.
- **v1.6 (`3f449e7`) Layout & ergonomics polish:** window sizing/centering (`1100×620`), builder scrolling fixes, two-column New Book form, `Size`/`Align` toolbar captions, top-right toasts, single-line trim label.
- **v2.0-A (`1e50782`) Read-aloud audio:** schema `PRAGMA user_version = 3`, per-page `audio_file` storage with magic-byte validation (`<= 15 MiB`), record/import/remove audio, `.pagemaster` audio backup (`150 MiB` / `196` entries), reader Auto-turn pages, `SpineShelf` progress-row clipping fix.
- **v2.0-B (`7a933a4`) Offline voice synthesis & icon:** offline Windows SAPI voice listing and WAV synthesis (`System.Speech`), Storyboard voice picker + `Generate Voice`, terracotta `PM` icon set.

## Next — v2.0-C & Public Distribution

- **3D bookshelf:** Three.js WebGL shelf consuming the same publication data; CSS/SVG spine shelf remains the accessible fallback (`prefers-reduced-motion` safe).
- **Neural offline narration:** optional offline local TTS (e.g., Piper / Kokoro ONNX).
- **Optional BYO keys:** user-supplied keys for art or narration only, stored in Windows Credential Manager with explicit per-call consent; no automatic cloud transfers, no child photos/likeness uploads.
- **Distribution:** Windows code-signing certificate for NSIS/MSIX installers.
- **Export fidelity:** embedded Unicode TTF font subsetting in PDF export.

## Future

- **v3.0 — Digital library & publishing:** free public digital library and intentional publishing (strictly opt-in, never automatic).
- **v4.0 — Print & education:** print-on-demand (KDP/Lulu, bleed/CMYK), optional paid downloads, revenue sharing, and isolated educational exercise runner.

## Non-goals

- No accounts, telemetry, or cloud uploads.
- No AI-generated stories, scripts, or curriculum.
- No WebGL in release 1.
