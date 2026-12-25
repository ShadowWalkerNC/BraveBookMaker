<script lang="ts">
  import { ageBandLabel, trimAspectRatio, trimLabel, type Book } from "../types";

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
  let failedCoverUris = $state<Record<string,string>>({});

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

  function actualCover(book: Book): string | null {
    const uri = coverUris[book.id] ?? null;
    return uri && failedCoverUris[book.id] !== uri ? uri : null;
  }
  function coverFailed(book: Book, uri: string) {
    failedCoverUris = {...failedCoverUris,[book.id]:uri};
  }
  function selectBook(book: Book) {
    if (deletingId === book.id) return;
    selectedId = book.id;
    confirmingDeleteId = null;
  }
  function openBook(book: Book) {
    if (deletingId === book.id) return;
    confirmingDeleteId = null;
    onOpen(book);
  }
  function bookKey(event: KeyboardEvent, book: Book) {
    if (event.key === "Enter") {
      event.preventDefault();
      if (!event.repeat) openBook(book);
    }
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
  <p class="shelf-interaction-hint">Select or tap a book to see details. Double-click or press Enter to read. Space selects a focused book.</p>
  <ul class="spine-shelf" aria-label="Books on shelf">
    {#each books as book (book.id)}
      {@const uri = actualCover(book)}
      <li>
        <button
          type="button"
          class="book-spine"
          class:is-active={selectedBook?.id === book.id}
          style={`--spine-color: ${book.cover_color || spineColor(book.id)}`}
          onclick={() => selectBook(book)}
          ondblclick={() => openBook(book)}
          onkeydown={(event) => bookKey(event, book)}
          disabled={deletingId === book.id}
          aria-pressed={selectedBook?.id === book.id}
          aria-label={`${book.title} by ${book.author}, ${book.written_pages} of ${book.page_count} pages written, ${uri ? "cover artwork" : book.cover_image ? "cover unavailable" : "no cover artwork"}`}
        >
          <span class="shelf-book-art">
            {#if uri}
              <img src={uri} alt="" draggable="false" onerror={()=>coverFailed(book,uri)} />
            {:else}
              <span class="shelf-no-cover">{book.cover_image ? "Cover unavailable" : "No cover artwork"}</span>
            {/if}
          </span>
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
  {@const selectedCoverUri = actualCover(book)}
  <section class="spine-details" aria-labelledby={`selected-${book.id}`}>
    <div class="spine-details-main">
      <div
        class="spine-cover-thumb"
        style={`--cover-color: ${book.cover_color || spineColor(book.id)}; --trim-aspect: ${trimAspectRatio(book.trim)}`}
      >
        {#if selectedCoverUri}
          <img src={selectedCoverUri} alt={book.cover_alt || `${book.title} cover`} onerror={()=>coverFailed(book,selectedCoverUri)} />
        {:else}
          <span class="cover-cloth-mini">
            <span class="cover-cloth-mini-band"></span>
            <span class="cover-cloth-mini-title">{book.cover_image ? "Cover unavailable" : "No cover artwork"}</span>
          </span>
        {/if}
      </div>

      <div class="spine-info">
      <div class="spine-title-row">
        <h3 id={`selected-${book.id}`}>{book.title}</h3>
        {#if book.is_sample}
          <span class="badge">Sample &middot; Read-only</span>
        {:else if percent === 100}
          <span class="badge badge-done">Complete</span>
        {:else}
          <span class="badge badge-draft">In progress</span>
        {/if}
      </div>
      <p class="byline">
        by {book.author} &middot; {ageBandLabel(book.age_band)} &middot; {book.page_count} pages &middot; <span class="nowrap">{trimLabel(book.trim)}</span>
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
          onclick={() => openBook(book)}
          disabled={deletingId === book.id}
        >
          Read
        </button>
      {:else}
        <button
          type="button"
          class="btn btn-primary"
          onclick={() => openBook(book)}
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
