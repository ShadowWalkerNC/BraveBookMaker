# Pagemaster

![Pagemaster banner: concept art of an illustrated library shelf, not a screenshot](docs/assets/pagemaster-shelf-concept.svg)

**A local-first book studio and a free digital library in development.** Authors bring their own writing. The planned reader lets people discover published books on an animated Three.js shelf.

## How a book goes from draft to reader

**Target workflow:** The manuscript stays on the author’s computer. Only an edition the author approves enters the public library.

```mermaid
flowchart LR
    subgraph Local["Private author workspace"]
        A["Human-authored manuscript"] --> B["Storyboard and assets"]
        B --> C["Preview and validate"]
    end
    C --> D{"Author approves publication?"}
    D -->|Not yet| B
    D -->|Publish| E["Approved edition"]
    E --> F["Free library and share link"]
```

## What this project is

- **Authoring:** Import or edit your own manuscript, organize pages in a storyboard, add artwork or narration, and preview the book. The Windows studio is the starting point; publishing is separate and intentional.
- **Reading:** Browse a virtual bookshelf with visible spines, pull out a book, and turn pages. The reader presents the interactive elements chosen by the author. A children's book can have tappable illustrations and sounds; a course can have assignments and exercises. Provide a keyboard-friendly, reduced-motion reader as well.
- **Free participation:** Reading, sharing, and publishing eligible books are intended to be free. Authors sign in and accept the publishing terms before making a book public. Public access is for approved editions, not private drafts or source assets.
- **Human-authored policy:** AI-assisted illustration and voiceover are optional. The studio will not provide AI story, script, or curriculum writing or rewriting. Authors may use their own artwork and recordings. Attestation and reporting support this policy; no automated detector is presented as proof of authorship.

## How the reader uses a published book

**Target design:** The animated shelf and the reduced-motion list both open the same edition. The book determines what the reader shows; uploaded books do not run code.

```mermaid
flowchart TD
    A["Free library"] --> B["Animated Three.js shelf"]
    A --> C["Accessible list and reduced motion"]
    B --> D["Same structured book reader"]
    C --> D
    D --> E["Page text and illustrations"]
    D --> F["Optional narration or tap-to-play sound"]
    D --> G["Author-selected exercises"]
```

## Current status

The early Windows studio is being developed on feature branches. The default branch currently carries project documentation. The existing storyboard and script import are the foundation, not a finished publishing workflow. An isolated Windows build containing the native PDF command compiled. The latest native save-dialog export has **not** been verified. A flat reader prototype and standalone book-package tests have run in disposable copies; they are not a joined export-to-reader workflow. The Three.js shelf, public reader, accounts, publishing, payments, and print fulfillment are not live.

## Release plan

| Milestone | Deliverable | What proves it |
| --- | --- | --- |
| **1. Make one real book** | Import one existing human-authored script, preserve stable page IDs, attach author-owned art or audio, and produce a versioned book package. | Edit, reorder, save, and reopen without losing page order or asset links. Validate the book package; test missing fields. Check native PDF export separately on Windows. |
| **2. Read one published book** | Build the real Three.js spine-first shelf and accessible reader against the same package. Approve and publish one fictional or cleared title with a free link. | A reader with no author access can open the link, pull the book from the shelf, and read it. Test mouse, touch, keyboard, reduced motion, and denial of access to the draft. |
| **3. Expand author tools and library** | Add publishing terms, moderation and reporting, optional illustration and voiceover workflows, and more author-selected reader elements. | Verify rights and publication settings, cancel or retry asset generation without losing approved assets, remove a publication, and confirm old links no longer expose withdrawn material. |

**Parallel work:** The studio lane owns the book package and validators. The reader lane builds the shelf against a fictional fixture that follows that package. QA independently exercises the Windows and browser flows. Publishing policy, privacy and licensing review can proceed in parallel without changing the app. Integrate only after a working export can be consumed by the reader.

## Privacy and later work

- Keep drafts and provider credentials local. Optional provider calls require informed author action. Never put keys in the repository, book packages, shared assets, or logs.
- Treat text, images, audio and interactions as structured content. Do not execute code embedded in uploaded books. A separate, isolated educational runner would be needed before offering Python or compiler exercises.
- Optional purchases of licensed digital downloads, creator/platform revenue sharing, and hardcopy ordering come **after** the free library works. Revenue split, print partner, rights terms, and fees are not decided.
- Metaverse integration is a future interface, not a dependency of the first reader.

Pagemaster is the development name. Open-source licensing is an intended project direction; do not infer license terms from repository visibility.
