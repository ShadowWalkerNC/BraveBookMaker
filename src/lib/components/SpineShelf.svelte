<script lang="ts">
  import type { Book } from "../types";

  interface Props {
    books: Book[];
    deletingId: string | null;
    onOpen: (book: Book) => void;
    onEdit: (book: Book) => void;
    onDelete: (book: Book) => void;
  }

  let { books, deletingId, onOpen, onEdit, onDelete }: Props = $props();
  let selectedId = $state<string | null>(null);
  let confirmingDeleteId = $state<string | null>(null);

  const SPINE_COLORS = [
    "#7c3a15",
    "#2f5d50",
    "#3a4f7a",
    "#7a3e48",
    "#6b5b2b",
    "#4f4266",
  ];

  function spineColor(id: string): string {
    let hash = 0;
    for (let i = 0; i < id.length; i += 1) {
      hash = (hash * 31 + id.charCodeAt(i)) >>> 0;
    }
    return SPINE_COLORS[hash % SPINE_COLORS.length];
  }

  let selectedBook = $derived(
    books.find((b) => b.id === selectedId) ?? books[0] ?? null,
  );
</script>

<div class="spine-shelf-wrap">
  <ul class="spine-shelf" aria-label="Books on shelf">
    {#each books as book (book.id)}
      <li>
        <button
          type="button"
          class="book-spine"
          class:is-active={selectedBook?.id === book.id}
          style={`--spine-color: ${spineColor(book.id)}`}
          onclick={() => {
            selectedId = book.id;
            confirmingDeleteId = null;
          }}
          ondblclick={() => onOpen(book)}
          aria-pressed={selectedBook?.id === book.id}
          aria-label={`${book.title} by ${book.author}`}
        >
          <span class="spine-title">{book.title}</span>
          <span class="spine-author">{book.author}</span>
        </button>
      </li>
    {/each}
  </ul>
  <div class="shelf-ledge" aria-hidden="true"></div>
</div>

{#if selectedBook}
  {@const book = selectedBook}
  <section class="spine-details" aria-labelledby={`selected-${book.id}`}>
    <div>
      <h3 id={`selected-${book.id}`}>{book.title}</h3>
      <p class="byline">
        by {book.author} &middot; Ages {book.age_band} &middot; {book.page_count} pages
        {#if book.is_sample}
          &middot; Sample (read-only)
        {/if}
      </p>
    </div>
    <div class="card-actions">
      <button
        type="button"
        class="btn btn-primary"
        onclick={() => onOpen(book)}
        disabled={deletingId === book.id}
      >
        Read book
      </button>
      {#if !book.is_sample}
        <button
          type="button"
          class="btn btn-secondary"
          onclick={() => onEdit(book)}
          disabled={deletingId === book.id}
        >
          Edit
        </button>
      {/if}
      {#if confirmingDeleteId === book.id}
        <button
          type="button"
          class="btn btn-danger"
          onclick={() => {
            confirmingDeleteId = null;
            onDelete(book);
          }}
          disabled={deletingId === book.id}
        >
          Confirm delete
        </button>
        <button
          type="button"
          class="btn btn-secondary"
          onclick={() => (confirmingDeleteId = null)}
        >
          Cancel
        </button>
      {:else}
        <button
          type="button"
          class="btn btn-danger"
          onclick={() => (confirmingDeleteId = book.id)}
          disabled={deletingId === book.id}
        >
          {deletingId === book.id ? "Deleting…" : "Delete"}
        </button>
      {/if}
    </div>
  </section>
{/if}
