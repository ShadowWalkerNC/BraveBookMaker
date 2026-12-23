# Third-Party Notices

Pagemaster is dual-licensed under **MIT OR Apache-2.0** (see [`LICENSE-MIT`](./LICENSE-MIT) and [`LICENSE-APACHE`](./LICENSE-APACHE)).

This file lists the direct Rust and JavaScript/TypeScript packages used to build and run Pagemaster, as verified offline from `src-tauri/Cargo.toml`, `src-tauri/Cargo.lock`, `package.json`, and local package caches.

## Verification Summary

- **Offline boundary (`x86_64-pc-windows-msvc`, normal dependencies):** 0 forbidden network crates (`reqwest`, `hyper`, `ureq`, `curl`, `surf`, `isahc`, `awc`).
- **Total resolved Windows normal crates:** 294.
- **Strong copyleft scan (Windows normal crates):** 0 GPL/AGPL/SSPL-only crates detected (all crates inspected use permissive licenses or permissive dual-license choices such as `MIT OR Apache-2.0`).

## Rust Direct Dependencies (`src-tauri/Cargo.toml`)

| Crate | Version | License | Notes |
| --- | --- | --- | --- |
| `tauri` | 2.13.1 | `Apache-2.0 OR MIT` | Desktop shell & WebView2 host (`custom-protocol` enabled by default) |
| `tauri-plugin-dialog` | 2.9.0 | `Apache-2.0 OR MIT` | Native OS file open/save dialogs |
| `serde` | 1.0.230 | `MIT OR Apache-2.0` | Serialization framework |
| `serde_json` | 1.0.157 | `MIT OR Apache-2.0` | JSON IPC and publication v1 format |
| `rusqlite` | 0.32.1 | `MIT` | SQLite wrapper (`bundled` feature compiles SQLite via `libsqlite3-sys` 0.30.1; SQLite itself is public domain) |
| `uuid` | 1.29.3 | `Apache-2.0 OR MIT` | Stable UUID v4 identifiers for books and pages |
| `base64` | 0.22.1 | `MIT OR Apache-2.0` | Data-URI encoding for local image previews |
| `image` | 0.25.10 | `MIT OR Apache-2.0` | PNG, JPEG, and WebP decoding/validation and PDF cover-crop processing |
| `zip` | 2.6.1 | `MIT` | EPUB 3 and lossless `.pagemaster` v2 ZIP archives (`deflate` only) |
| `flate2` | 1.1.11 | `MIT OR Apache-2.0` | Deflate/zlib compression for PDF image streams and archives |
| `pdf-writer` | 0.12.1 | `MIT OR Apache-2.0` | PDF 1.4 generation |

### Rust Build & Dev Dependencies

| Crate | Version | License | Role |
| --- | --- | --- | --- |
| `tauri-build` | 2.8.1 | `Apache-2.0 OR MIT` | Build script helper (not shipped) |
| `tempfile` | 3.27.0 | `MIT OR Apache-2.0` | Isolated temp directories in tests (not shipped) |

## Frontend Direct Dependencies (`package.json`)

| Package | Version | License | Role |
| --- | --- | --- | --- |
| `@tauri-apps/api` | 2.13.0 | `Apache-2.0 OR MIT` | Frontend IPC bindings |
| `svelte` | 5.61.0 | `MIT` | UI framework (compiled into `dist/`) |
| `three` | 0.188.0 | `MIT` | Optional 3D interactive bookshelf & page-flip reader (zero network) |

### Frontend Build & Test DevDependencies (not shipped)

| Package | Version | License |
| --- | --- | --- |
| `@sveltejs/vite-plugin-svelte` | 5.1.1 | `MIT` |
| `@tauri-apps/cli` | 2.13.1 | `Apache-2.0 OR MIT` |
| `@types/node` | 26.6.12 | `MIT` |
| `@types/three` | 0.188.0 | `MIT` |
| `jsdom` | 25.0.1 | `MIT` |
| `svelte-check` | 4.8.0 | `MIT` |
| `typescript` | 5.6.3 | `Apache-2.0` |
| `vite` | 6.4.6 | `MIT` |
| `vitest` | 3.2.7 | `MIT` |

## Runtime Platform Component

- **Microsoft Edge WebView2 Runtime** (Windows system component used by Tauri 2). Governed by Microsoft's system license terms and not redistributed inside Pagemaster's portable executable.
