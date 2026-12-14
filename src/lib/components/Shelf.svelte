<script lang="ts">
  import { deleteBook, listBooks } from "../api";
  import { FIXED_TRIM_LABEL, type Book } from "../types";
  import BookCard from "./BookCard.svelte";

  interface Props {
    onOpen: (book: Book) => void;
    onNew: () => void;
  }

  let { onOpen, onNew }: Props = $props();

  let books = $state<Book[] | null>(null);
  let error = $state<string | null>(null);
  let deletingId = $state<string | null>(null);

  $effect(() => {
    listBooks()
      .then((loaded) => {
        books = loaded;
      })
      .catch((e: unknown) => {
        error = e instanceof Error ? e.message : String(e);
      });
  });

  async function handleDelete(book: Book) {
    deletingId = book.id;
    try {
      await deleteBook(book.id);
      books = (books ?? []).filter((b) => b.id !== book.id);
    } catch (e: unknown) {
      error = e instanceof Error ? e.message : String(e);
    } finally {
      deletingId = null;
    }
  }
</script>

<div class="toolbar">
  <h2 tabindex="-1">My Shelf</h2>
  <button type="button" class="btn btn-primary" onclick={onNew}>+ New Book</button>
</div>

{#if error}
  <div class="status status-error" role="alert">
    <p><strong>Could not load your shelf.</strong> {error}</p>
  </div>
{:else if books === null}
  <p>Loading your shelf&hellip;</p>
{:else if books.length === 0}
  <div class="empty-shelf">
    <p><strong>Your shelf is empty.</strong></p>
    <p>Create your first book to get started. It stays on this device.</p>
    <p><button type="button" class="btn btn-primary" onclick={onNew}>+ New Book</button></p>
  </div>
{:else}
  <ul class="shelf-grid">
    {#each books as book (book.id)}
      <li>
        <BookCard
          {book}
          trimLabel={book.trim === "square-8x8" ? FIXED_TRIM_LABEL : book.trim}
          deleting={deletingId === book.id}
          onOpen={() => onOpen(book)}
          onDelete={() => handleDelete(book)}
        />
      </li>
    {/each}
  </ul>
{/if}
