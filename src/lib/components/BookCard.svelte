<script lang="ts">
  import type { Book } from "../types";

  interface Props {
    book: Book;
    trimLabel: string;
    deleting: boolean;
    onOpen: () => void;
    onEdit: () => void;
    onDelete: () => void;
  }

  let { book, trimLabel, deleting, onOpen, onEdit, onDelete }: Props = $props();
  let confirmingDelete = $state(false);

  function requestDelete() {
    confirmingDelete = true;
  }

  function cancelDelete() {
    confirmingDelete = false;
  }

  function confirmDelete() {
    confirmingDelete = false;
    onDelete();
  }
</script>

<article class="book-card" aria-labelledby={`book-${book.id}`}>
  <h3 id={`book-${book.id}`}>{book.title}</h3>
  <p class="byline">by {book.author}</p>
  <ul class="book-meta">
    {#if book.is_sample}
      <li>Sample (read-only)</li>
    {/if}
    <li>Ages {book.age_band}</li>
    <li>{book.page_count} pages</li>
    <li>{trimLabel}</li>
  </ul>
  <div class="card-actions">
    <button type="button" class="btn btn-primary" onclick={onOpen} disabled={deleting}>
      Open
    </button>
    {#if !book.is_sample}
      <button type="button" class="btn btn-secondary" onclick={onEdit} disabled={deleting}>
        Edit
      </button>
    {/if}
    {#if confirmingDelete}
      <button
        type="button"
        class="btn btn-danger"
        onclick={confirmDelete}
        disabled={deleting}
        aria-label={`Confirm delete ${book.title}`}
      >
        Confirm delete
      </button>
      <button
        type="button"
        class="btn btn-secondary"
        onclick={cancelDelete}
        disabled={deleting}
      >
        Cancel
      </button>
    {:else}
      <button
        type="button"
        class="btn btn-danger"
        onclick={requestDelete}
        disabled={deleting}
        aria-label={`Delete ${book.title}`}
      >
        {deleting ? "Deleting…" : "Delete"}
      </button>
    {/if}
  </div>
</article>
