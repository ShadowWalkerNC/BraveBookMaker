<script lang="ts">
  import { deleteBook, importPublication, listBooks } from "../api";
  import { FIXED_TRIM_LABEL, type Book } from "../types";
  import BookCard from "./BookCard.svelte";
  import SpineShelf from "./SpineShelf.svelte";

  interface Props {
    viewMode: "spine" | "list";
    onViewModeChange: (mode: "spine" | "list") => void;
    onOpen: (book: Book) => void;
    onEdit: (book: Book) => void;
    onNew: () => void;
  }

  let { viewMode, onViewModeChange, onOpen, onEdit, onNew }: Props = $props();

  let headingEl = $state<HTMLHeadingElement | null>(null);
  let books = $state<Book[] | null>(null);
  let loadError = $state<string | null>(null);
  let actionError = $state<string | null>(null);
  let statusMessage = $state<string | null>(null);
  let deletingId = $state<string | null>(null);
  let importing = $state(false);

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

  async function handleDelete(book: Book) {
    deletingId = book.id;
    actionError = null;
    statusMessage = null;
    try {
      await deleteBook(book.id);
      books = (books ?? []).filter((b) => b.id !== book.id);
      statusMessage = `Deleted “${book.title}”.`;
    } catch (e: unknown) {
      actionError = e instanceof Error ? e.message : String(e);
    } finally {
      deletingId = null;
    }
  }

  async function handleImport() {
    if (importing) return;
    importing = true;
    actionError = null;
    statusMessage = null;
    try {
      const imported = await importPublication();
      if (imported) {
        books = [...(books ?? []), imported.book];
        statusMessage = `Imported “${imported.book.title}”.`;
      }
    } catch (e: unknown) {
      actionError = e instanceof Error ? e.message : String(e);
    } finally {
      importing = false;
    }
  }
</script>

<div class="toolbar">
  <h2 tabindex="-1" bind:this={headingEl}>My Shelf</h2>
  <div class="form-actions">
    <div class="view-toggle" role="group" aria-label="Shelf display mode">
      <button
        type="button"
        class="btn btn-secondary"
        class:is-pressed={viewMode === "spine"}
        aria-pressed={viewMode === "spine"}
        onclick={() => onViewModeChange("spine")}
      >
        Spine shelf
      </button>
      <button
        type="button"
        class="btn btn-secondary"
        class:is-pressed={viewMode === "list"}
        aria-pressed={viewMode === "list"}
        onclick={() => onViewModeChange("list")}
      >
        Accessible list
      </button>
    </div>
    <button
      type="button"
      class="btn btn-secondary"
      onclick={handleImport}
      disabled={importing}
    >
      {importing ? "Importing…" : "Import book file"}
    </button>
    <button type="button" class="btn btn-primary" onclick={onNew}>+ New Book</button>
  </div>
</div>

{#if actionError}
  <div class="status status-error" role="alert">
    <p>{actionError}</p>
  </div>
{/if}
{#if statusMessage}
  <p class="status-note" role="status">{statusMessage}</p>
{/if}

{#if loadError}
  <div class="status status-error" role="alert">
    <p><strong>Could not load your shelf.</strong> {loadError}</p>
  </div>
{:else if books === null}
  <p>Loading your shelf&hellip;</p>
{:else if books.length === 0}
  <div class="empty-shelf">
    <p><strong>Your shelf is empty.</strong></p>
    <p>Create your first book to get started. It stays on this device.</p>
    <p><button type="button" class="btn btn-primary" onclick={onNew}>+ New Book</button></p>
  </div>
{:else if viewMode === "spine"}
  <SpineShelf
    {books}
    {deletingId}
    {onOpen}
    {onEdit}
    onDelete={handleDelete}
  />
{:else}
  <ul class="shelf-grid">
    {#each books as book (book.id)}
      <li>
        <BookCard
          {book}
          trimLabel={book.trim === "square-8x8" ? FIXED_TRIM_LABEL : book.trim}
          deleting={deletingId === book.id}
          onOpen={() => onOpen(book)}
          onEdit={() => onEdit(book)}
          onDelete={() => handleDelete(book)}
        />
      </li>
    {/each}
  </ul>
{/if}
