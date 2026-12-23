<script lang="ts">
  import { trimLabel, type Book } from "../types";

  interface Props {
    books: Book[];
    coverUris?: Record<string, string | null>;
    deletingId: string | null;
    exportingId: string | null;
    onOpen: (book: Book) => void;
    onEdit: (book: Book) => void;
    onExportPdf: (book: Book) => void;
    onExportEpub: (book: Book) => void;
    onDelete: (book: Book) => void;
  }

  let {
    books,
    coverUris = {},
    deletingId,
    exportingId,
    onOpen,
    onEdit,
    onExportPdf,
    onExportEpub,
    onDelete,
  }: Props = $props();
  let selectedId = $state<string | null>(null);
  let confirmingDeleteId = $state<string | null>(null);

  const SPINE_COLORS = [
    "#8c3f1d",
    "#2a5c4f",
    "#334b76",
    "#7a3647",
    "#6b5825",
    "#4e3f6b",
  ];

  function spineColor(id: string): string {
    let hash = 0;
    for (let i = 0; i < id.length; i += 1) {
      hash = (hash * 31 + id.charCodeAt(i)) >>> 0;
    }
    return SPINE_COLORS[hash % SPINE_COLORS.length];
  }

  function pct(book: Book): number {
    return book.page_count > 0
      ? Math.round((book.written_pages / book.page_count) * 100)
      : 0;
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
          style={`--spine-color: ${book.cover_color || spineColor(book.id)}`}
          onclick={() => {
            selectedId = book.id;
            confirmingDeleteId = null;
          }}
          ondblclick={() => onOpen(book)}
          aria-pressed={selectedBook?.id === book.id}
          aria-label={`${book.title} by ${book.author}, ${book.written_pages} of ${book.page_count} pages written`}
        >
          <span class="spine-band" aria-hidden="true"></span>
          <span class="spine-title">{book.title}</span>
          <span class="spine-footer">
            <span class="spine-author">{book.author}</span>
            <span class="spine-progress">{book.written_pages}/{book.page_count}</span>
          </span>
        </button>
      </li>
    {/each}
  </ul>
  <div class="shelf-ledge" aria-hidden="true"></div>
</div>

{#if selectedBook}
  {@const book = selectedBook}
  {@const percent = pct(book)}
  {@const selectedCoverUri = coverUris[book.id] ?? null}
  <section class="spine-details" aria-labelledby={`selected-${book.id}`}>
    <div class="spine-details-main">
      <div
        class="spine-cover-thumb"
        style={`--cover-color: ${book.cover_color || spineColor(book.id)}`}
      >
        {#if selectedCoverUri}
          <img src={selectedCoverUri} alt={book.cover_alt || `${book.title} cover`} />
        {:else}
          <span class="cover-cloth-mini" aria-hidden="true">
            <span class="cover-cloth-mini-band"></span>
            <span class="cover-cloth-mini-title">{book.title}</span>
          </span>
        {/if}
      </div>

      <div class="spine-info">
      <div class="spine-title-row">
        <h3 id={`selected-${book.id}`}>{book.title}</h3>
        {#if book.is_sample}
          <span class="badge">Sample &middot; Read-only</span>
        {:else if percent === 100}
          <span class="badge badge-done">Ready to export</span>
        {:else}
          <span class="badge badge-draft">In progress</span>
        {/if}
      </div>
      <p class="byline">
        by {book.author} &middot; Ages {book.age_band} &middot; {book.page_count} pages &middot; <span class="nowrap">{trimLabel(book.trim)}</span>
      </p>
      <div class="book-progress-row">
        <div
          class="progress-track"
          role="progressbar"
          aria-valuenow={book.written_pages}
          aria-valuemin={0}
          aria-valuemax={book.page_count}
          aria-label="Pages written"
        >
          <div class="progress-fill" class:is-complete={percent === 100} style={`width: ${percent}%`}></div>
        </div>
        <span class="progress-label">{book.written_pages} / {book.page_count} written ({percent}%)</span>
      </div>
    </div>
    </div>

    <div class="card-actions">
      {#if !book.is_sample}
        <button
          type="button"
          class="btn btn-primary"
          onclick={() => onEdit(book)}
          disabled={deletingId === book.id}
        >
          Open Builder
        </button>
        <button
          type="button"
          class="btn btn-secondary"
          onclick={() => onOpen(book)}
          disabled={deletingId === book.id}
        >
          Read
        </button>
      {:else}
        <button
          type="button"
          class="btn btn-primary"
          onclick={() => onOpen(book)}
          disabled={deletingId === book.id}
        >
          Read Book
        </button>
      {/if}
      <button
        type="button"
        class="btn btn-secondary"
        onclick={() => onExportPdf(book)}
        disabled={exportingId === book.id || deletingId === book.id}
      >
        {exportingId === book.id ? "Exporting…" : "Export PDF"}
      </button>
      <button
        type="button"
        class="btn btn-secondary"
        onclick={() => onExportEpub(book)}
        disabled={exportingId === book.id || deletingId === book.id}
      >
        Export EPUB
      </button>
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
