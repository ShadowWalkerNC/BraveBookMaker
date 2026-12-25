# PageMasterStudio

![PageMasterStudio library shelf concept illustration, not an application screenshot](docs/assets/pagemaster-shelf-concept.svg)

**A local-first book studio, library and reader for human-authored books.** PageMasterStudio is being developed as a Windows desktop workspace for composing illustrated books, recording or adding narration, reading offline and preparing print PDF and EPUB editions.

> **Development status:** This default branch contains project documentation. The Windows application is being developed and reviewed separately. This repository is not a public installer, completed publishing service or release announcement.

## Create, read and prepare a book

```mermaid
flowchart LR
    A["Human-authored manuscript"] --> B["Local storyboard and assets"]
    B --> C["Preview and validate"]
    C --> D["Local reader"]
    C --> E["Private editable backup"]
    C --> F["PDF and EPUB export for review"]
    F -.-> G["Future opt-in publishing"]
```

The author owns the writing and editorial decisions. The private working library is separate from any future public library; an approved export is not automatically published.

### Windows studio and reader

- Compose pages with your own manuscript, illustrations and narration. Organize the book's pages, cover, trim size and layout in a storyboard.
- Read from a local library through an accessible flat reader. An optional animated Three.js bookshelf and page-turn view are being developed as experimental alternatives, not requirements.
- Keep private reader notes and editorial content separate. Use an editable book archive to preserve your work; inspect publication exports before sending them to anyone.
- Prepare PDF and EPUB editions through an export and preflight workflow. Review typography, page fit, illustration quality and accessibility before printing or sharing.

The current Windows implementation uses Rust, Tauri, WebView2, Svelte, TypeScript and local SQLite. The local workflow is designed to work without an account or automatic cloud uploads. System installation requirements may vary.

## What is verified and what is not

| Area | Status |
| --- | --- |
| Local Windows authoring, library and reader | Implemented in development branches and exercised in local review builds; full current live user acceptance is pending. |
| Manuscript intake, local asset management and reader persistence | Under review with automated checks. Save/reopen, accessibility and complete creator workflows require exact-build verification. |
| PDF, EPUB and editable archives | Development implementations have automated verification. Final visual inspection of exported documents and full creator-to-reader acceptance are still required. |
| Optional 3D shelf and reader | Experimental local review feature. Accessible flat reading remains the primary path. |
| Desktop distribution | A public installer or supported release is not announced. |
| Public library, account and publishing service | Planned; not live. |
| Mobile and web clients | Planned; no supported release claimed. |

This table describes development progress, not features available from the documentation-only default branch. No public download or launch date is promised.

## Authorship, accessibility and privacy

- **Human authorship:** The app will not generate or rewrite stories, scripts or curriculum. Authors supply the text. Artwork and narration must be owned or appropriately licensed. Optional AI-assisted art or voice tools with author consent are a future feature, not an automatic upload or writing service.
- **Local data:** The default design keeps working books on the user's computer. A private archive may include reader annotations and should be handled as sensitive. PDF and EPUB exports are intended for publication review, not as a substitute for an editable private backup.
- **Accessibility:** Keyboard navigation, readable layouts, visible focus, reduced-motion support and an accessible flat reader are core design goals and require verification on actual devices. Alternative text and captions are distinct.
- **Safe publication:** Any future public service must publish only author-approved editions. Drafts, credentials and private source assets must stay private. Uploaded books must not execute embedded code. Rights, moderation, reporting and removal procedures require separate review.

## Roadmap

1. **Finish the local creator workflow.** Verify manuscript intake, page/asset editing, save/reopen, reading, privacy and real exported PDF/EPUB files end to end in an isolated review library.
2. **Prepare a supported Windows release.** Complete accessibility, responsive-layout and installation checks, document supported workflows and publish verified release artifacts only after review.
3. **Expand the reader and library.** Develop optional richer reader views and device-appropriate layouts, with an accessible reading path.
4. **Evaluate opt-in publishing.** Design a separate public library, author accounts, rights and privacy controls. Free access is the intended direction; paid downloads, print fulfillment, revenue sharing and educational extensions are later considerations, not commitments.

## Development and support

Application changes are reviewed on feature branches. Documentation, code, testing evidence and release claims should match the same reviewed version before publication. Do not use a development build against an existing book library without a verified backup and compatible migration process.

See the repository's [pull requests](https://github.com/ShadowWalkerNC/PageMasterStudio/pulls) for development and review history. Public repository visibility alone does not establish license terms for every branch, dependency or book; consult the applicable license and notices with a reviewed code release.

No public library, download service, purchase or cloud account is required for the planned local studio workflow.
