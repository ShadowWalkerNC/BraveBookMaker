<script lang="ts">
  import type { Book } from "../types";

  interface Props {
    book: Book;
    trimLabel: string;
    deleting: boolean;
    onOpen: () => void;
    onDelete: () => void;
  }

  let { book, trimLabel, deleting, onOpen, onDelete }: Props = $props();
</script>

<article class="book-card" aria-labelledby={`book-${book.id}`}>
  <h3 id={`book-${book.id}`}>{book.title}</h3>
  <p class="byline">by {book.author}</p>
  <ul class="book-meta">
    <li>Ages {book.age_band}</li>
    <li>{book.page_count} pages</li>
    <li>{trimLabel}</li>
  </ul>
  <div class="card-actions">
    <button type="button" class="btn btn-primary" onclick={onOpen}>Open</button>
    <button
      type="button"
      class="btn btn-danger"
      onclick={onDelete}
      disabled={deleting}
      aria-label={`Delete ${book.title}`}
    >
      {deleting ? "Deleting…" : "Delete"}
    </button>
  </div>
</article>
