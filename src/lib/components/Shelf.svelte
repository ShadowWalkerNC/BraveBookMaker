<script lang="ts">
  import {
    deleteBook,
    exportEpub,
    exportPdf,
    importBackup,
    listBooks,
    readCoverImage,
  } from "../api";
  import { toastError, toastSuccess } from "../toast.svelte";
  import { trimLabel, type Book, type BookWithPages } from "../types";
  import BookCard from "./BookCard.svelte";
  import ContentBundleModal from "./ContentBundleModal.svelte";
  import Shelf3D from "./Shelf3D.svelte";
  import SpineShelf from "./SpineShelf.svelte";

  interface Props {
    viewMode: "spine" | "3d" | "list";
    onViewModeChange: (mode: "spine" | "3d" | "list") => void;
    onOpen: (book: Book) => void;
    onEdit: (book: Book) => void;
    onNew: () => void;
    reduceMotion?: boolean;
    systemReduced?: boolean;
    onToggleMotion?: () => void;
  }

  let { viewMode, onViewModeChange, onOpen, onEdit, onNew, reduceMotion=false, systemReduced=false, onToggleMotion }: Props = $props();

  const HIDE_QA_KEY = "pagemaster.hideQaBooks.v1";

  function isSyntheticQaBook(book: Book): boolean {
    return (
      !book.is_sample &&
      book.author.trim().toLowerCase() === "muse" &&
      /^(muse\s+qa|v\d+\s*qa)\b/i.test(book.title.trim())
    );
  }

  function loadHideQaPref(): boolean {
    try {
      const raw = localStorage.getItem(HIDE_QA_KEY);
      if (raw === "false") return false;
    } catch {
      // Ignore storage failures and keep default non-destructive filter.
    }
    return true;
  }

  let headingEl = $state<HTMLHeadingElement | null>(null);
  let books = $state<Book[] | null>(null);
  let hideQaBooks = $state(loadHideQaPref());
  let loadError = $state<string | null>(null);
  let actionError = $state<string | null>(null);
  let deletingId = $state<string | null>(null);
  let importing = $state(false);
  let showBundleModal = $state(false);
  let exportingId = $state<string | null>(null);
  let coverUris = $state<Record<string, string | null>>({});

  $effect(() => {
    headingEl?.focus();
  });

  $effect(() => {
    let active = true;
    listBooks()
      .then((loaded) => {
        if (active) books = loaded;
      })
      .catch((e: unknown) => {
        if (active) loadError = e instanceof Error ? e.message : String(e);
      });
    return () => {
      active = false;
    };
  });

  $effect(() => {
    const list = books;
    if (!list) return;
    let active = true;
    const withCover = list.filter((b) => b.cover_image !== null);
    if (withCover.length === 0) {
      coverUris = {};
      return;
    }
    Promise.all(
      withCover.map(async (b) => {
        try {
          const uri = await readCoverImage(b.id);
          return [b.id, uri] as const;
        } catch {
          return [b.id, null] as const;
        }
      }),
    ).then((entries) => {
      if (!active) return;
      const next: Record<string, string | null> = {};
      for (const [id, uri] of entries) {
        next[id] = uri;
      }
      coverUris = next;
    });
    return () => {
      active = false;
    };
  });

  let hiddenQaCount = $derived(
    (books ?? []).filter((b) => isSyntheticQaBook(b)).length,
  );
  let visibleBooks = $derived(
    hideQaBooks
      ? (books ?? []).filter((b) => !isSyntheticQaBook(b))
      : (books ?? []),
  );
  let shelfPage = $state(0);
  let viewportWidth = $state(1024);
  let viewportHeight = $state(700);
  let shelfSize = $derived(viewMode === "list"
    ? (viewportWidth < 650 ? 1 : viewportWidth < 900 ? 2 : 3)
    : (viewportWidth < 500 ? 2 : viewportWidth < 760 ? 3 : viewportWidth < 1000 ? 4 : viewMode === "3d" ? 4 : 5));
  let shelfPages = $derived(Math.max(1,Math.ceil(visibleBooks.length/shelfSize)));
  let currentShelfPage = $derived(Math.min(shelfPage,shelfPages-1));
  let displayedBooks = $derived(visibleBooks.slice(currentShelfPage*shelfSize,(currentShelfPage+1)*shelfSize));
  let useStaticShelf = $derived(viewMode === "3d" && (reduceMotion || viewportWidth < 650 || viewportHeight < 580));
  function moveShelfPage(delta:number){shelfPage=Math.max(0,Math.min(shelfPages-1,currentShelfPage+delta));}
  let totalWritten = $derived(
    visibleBooks.reduce((sum, b) => sum + b.written_pages, 0),
  );
  let totalPages = $derived(
    visibleBooks.reduce((sum, b) => sum + b.page_count, 0),
  );

  function toggleHideQaBooks() {
    hideQaBooks = !hideQaBooks; shelfPage=0;
    try {
      localStorage.setItem(HIDE_QA_KEY, hideQaBooks ? "true" : "false");
    } catch {
      // Keep choice in memory if storage is unavailable.
    }
  }

  async function handleDelete(book: Book) {
    deletingId = book.id;
    actionError = null;
    try {
      await deleteBook(book.id);
      books = (books ?? []).filter((b) => b.id !== book.id);
      toastSuccess(`Deleted “${book.title}”.`);
    } catch (e: unknown) {
      const msg = e instanceof Error ? e.message : String(e);
      actionError = msg;
      toastError(`Could not delete book: ${msg}`);
    } finally {
      deletingId = null;
    }
  }

  async function handleImport() {
    if (importing) return;
    importing = true;
    actionError = null;
    try {
      const imported = await importBackup();
      if (imported) {
        books = [...(books ?? []), imported.book];
        toastSuccess(`Imported “${imported.book.title}”.`);
      }
    } catch (e: unknown) {
      const msg = e instanceof Error ? e.message : String(e);
      actionError = msg;
      toastError(`Import failed: ${msg}`);
    } finally {
      importing = false;
    }
  }

  async function handleQuickExport(book: Book, kind: "pdf" | "epub") {
    if (exportingId) return;
    exportingId = book.id;
    actionError = null;
    try {
      const fileName =
        kind === "pdf" ? await exportPdf(book.id) : await exportEpub(book.id);
      if (fileName) {
        toastSuccess(`Exported ${kind.toUpperCase()}: ${fileName}`);
      }
    } catch (e: unknown) {
      const msg = e instanceof Error ? e.message : String(e);
      actionError = msg;
      toastError(msg);
    } finally {
      exportingId = null;
    }
  }
</script>

<svelte:window bind:innerWidth={viewportWidth} bind:innerHeight={viewportHeight} />
<section class="studio-hero" aria-labelledby="library-heading">
  <div>
    <h2 id="library-heading" tabindex="-1" bind:this={headingEl}>Your Library</h2>
    <p class="hero-sub">
      {#if books !== null}
        {visibleBooks.length} {visibleBooks.length === 1 ? "book" : "books"} &middot; {totalWritten} of {totalPages} pages written
        {#if hiddenQaCount > 0}
          &middot;
          <button type="button" class="inline-link-btn" onclick={toggleHideQaBooks}>
            {hideQaBooks
              ? `Show ${hiddenQaCount} QA test ${hiddenQaCount === 1 ? "book" : "books"}`
              : `Hide QA test ${hiddenQaCount === 1 ? "book" : "books"}`}
          </button>
        {/if}
      {:else}
        Loading your books&hellip;
      {/if}
    </p>
  </div>
  <div class="hero-actions">
    <div class="view-toggle" role="group" aria-label="Library display mode">
      <button
        type="button"
        class="btn btn-secondary"
        class:is-pressed={viewMode === "spine"}
        aria-pressed={viewMode === "spine"}
        onclick={() => {shelfPage=0;onViewModeChange("spine")}}
      >
        Bookshelf
      </button>
      <button
        type="button"
        class="btn btn-secondary"
        class:is-pressed={viewMode === "3d"}
        aria-pressed={viewMode === "3d"}
        title="Optional 3D shelf preview"
        onclick={() => {shelfPage=0;onViewModeChange("3d")}}
      >
        3D Shelf
      </button>
      <button
        type="button"
        class="btn btn-secondary"
        class:is-pressed={viewMode === "list"}
        aria-pressed={viewMode === "list"}
        onclick={() => {shelfPage=0;onViewModeChange("list")}}
      >
        Grid
      </button>
      {#if onToggleMotion}
        <button type="button" class="btn btn-secondary" aria-pressed={reduceMotion} disabled={systemReduced} onclick={onToggleMotion}>
          {systemReduced ? "Motion reduced by system" : reduceMotion ? "Motion reduced" : "Reduce motion"}
        </button>
      {/if}
    </div>
    <button
      type="button"
      class="btn btn-secondary"
      onclick={() => (showBundleModal = true)}
      disabled={importing}
    >
      Import Bundle
    </button>
    <button
      type="button"
      class="btn btn-secondary"
      onclick={handleImport}
      disabled={importing}
    >
      {importing ? "Importing…" : "Import Backup"}
    </button>
    <button type="button" class="btn btn-primary" onclick={onNew}>+ New Book</button>
  </div>
</section>
{#if visibleBooks.length > 0}
  <nav class="shelf-pagination" aria-label="Shelf pages">
    <button type="button" class="btn btn-secondary" aria-label="Previous shelf page" onclick={()=>moveShelfPage(-1)} disabled={currentShelfPage===0}>Previous</button>
    <span role="status" aria-live="polite">Shelf {currentShelfPage+1} of {shelfPages} / {visibleBooks.length} books</span>
    <button type="button" class="btn btn-secondary" aria-label="Next shelf page" onclick={()=>moveShelfPage(1)} disabled={currentShelfPage+1===shelfPages}>Next</button>
  </nav>
{/if}


{#if actionError}
  <div class="status status-error" role="alert">
    <p>{actionError}</p>
  </div>
{/if}

{#if loadError}
  <div class="status status-error" role="alert">
    <p><strong>Could not load your library.</strong> {loadError}</p>
  </div>
{:else if books === null}
  <p>Loading your shelf&hellip;</p>
{:else if visibleBooks.length === 0 && hiddenQaCount === 0}
  <div class="empty-shelf">
    <p><strong>Your shelf is empty.</strong></p>
    <p>Import a real book backup or create a book from your own manuscript. Everything stays private on this computer.</p>
    <p><button type="button" class="btn btn-primary" onclick={onNew}>+ Create Your First Book</button></p>
  </div>
{:else if visibleBooks.length === 0}
  <div class="empty-shelf">
    <p><strong>Only hidden QA test {hiddenQaCount === 1 ? "book is" : "books are"} in this library.</strong></p>
    <p>
      <button type="button" class="btn btn-secondary" onclick={toggleHideQaBooks}>
        Show {hiddenQaCount} QA test {hiddenQaCount === 1 ? "book" : "books"}
      </button>
      <button type="button" class="btn btn-primary" onclick={onNew}>+ Create Your First Book</button>
    </p>
  </div>
{:else if viewMode === "spine" || useStaticShelf}
  {#if useStaticShelf}<p role="status" class="shelf3d-fallback-note">{reduceMotion ? "Reduced motion is on." : "A compact display is active."} Showing the accessible bookshelf without 3D motion.</p>{/if}
  <SpineShelf
    books={displayedBooks}
    {coverUris}
    {deletingId}
    {exportingId}
    {onOpen}
    {onEdit}
    onExportPdf={(book) => handleQuickExport(book, "pdf")}
    onExportEpub={(book) => handleQuickExport(book, "epub")}
    onDelete={handleDelete}
  />
{:else if viewMode === "3d"}
  <Shelf3D
    books={displayedBooks}
    {coverUris}
    {deletingId}
    {exportingId}
    {onOpen}
    {onEdit}
    onExportPdf={(book) => handleQuickExport(book, "pdf")}
    onExportEpub={(book) => handleQuickExport(book, "epub")}
    onDelete={handleDelete}
  />
{:else}
  <ul class="shelf-grid">
    {#each displayedBooks as book (book.id)}
      <li>
        <BookCard
          {book}
          coverUri={coverUris[book.id] ?? null}
          trimLabel={trimLabel(book.trim)}
          deleting={deletingId === book.id}
          exporting={exportingId === book.id}
          onOpen={() => onOpen(book)}
          onEdit={() => onEdit(book)}
          onExportPdf={() => handleQuickExport(book, "pdf")}
          onExportEpub={() => handleQuickExport(book, "epub")}
          onDelete={() => handleDelete(book)}
        />
      </li>
    {/each}
  </ul>
{/if}

{#if showBundleModal}
  <ContentBundleModal
    onImported={(imported: BookWithPages) => {
      showBundleModal = false;
      books = [...(books ?? []), imported.book];
      toastSuccess(`Imported bundle “${imported.book.title}”.`);
    }}
    onClose={() => {
      showBundleModal = false;
    }}
  />
{/if}
