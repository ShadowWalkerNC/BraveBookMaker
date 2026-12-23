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
  import { trimLabel, type Book } from "../types";
  import BookCard from "./BookCard.svelte";
  import Shelf3D from "./Shelf3D.svelte";
  import SpineShelf from "./SpineShelf.svelte";

  interface Props {
    viewMode: "spine" | "3d" | "list";
    onViewModeChange: (mode: "spine" | "3d" | "list") => void;
    onOpen: (book: Book) => void;
    onEdit: (book: Book) => void;
    onNew: () => void;
  }

  let { viewMode, onViewModeChange, onOpen, onEdit, onNew }: Props = $props();

  let headingEl = $state<HTMLHeadingElement | null>(null);
  let books = $state<Book[] | null>(null);
  let loadError = $state<string | null>(null);
  let actionError = $state<string | null>(null);
  let deletingId = $state<string | null>(null);
  let importing = $state(false);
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

  let totalWritten = $derived(
    (books ?? []).reduce((sum, b) => sum + b.written_pages, 0),
  );
  let totalPages = $derived(
    (books ?? []).reduce((sum, b) => sum + b.page_count, 0),
  );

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

<section class="studio-hero" aria-labelledby="library-heading">
  <div>
    <h2 id="library-heading" tabindex="-1" bind:this={headingEl}>Your Library</h2>
    <p class="hero-sub">
      {#if books !== null}
        {books.length} {books.length === 1 ? "book" : "books"} &middot; {totalWritten} of {totalPages} pages written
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
        onclick={() => onViewModeChange("spine")}
      >
        Bookshelf
      </button>
      <button
        type="button"
        class="btn btn-secondary"
        class:is-pressed={viewMode === "3d"}
        aria-pressed={viewMode === "3d"}
        onclick={() => onViewModeChange("3d")}
      >
        3D Shelf
      </button>
      <button
        type="button"
        class="btn btn-secondary"
        class:is-pressed={viewMode === "list"}
        aria-pressed={viewMode === "list"}
        onclick={() => onViewModeChange("list")}
      >
        Grid
      </button>
    </div>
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
{:else if books.length === 0}
  <div class="empty-shelf">
    <p><strong>Your shelf is empty.</strong></p>
    <p>Create your first illustrated picture book. Everything stays private on this computer.</p>
    <p><button type="button" class="btn btn-primary" onclick={onNew}>+ Create Your First Book</button></p>
  </div>
{:else if viewMode === "spine"}
  <SpineShelf
    {books}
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
    {books}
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
    {#each books as book (book.id)}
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
