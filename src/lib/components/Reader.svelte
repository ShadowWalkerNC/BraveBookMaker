<script lang="ts">
  import { getBook } from "../api";
  import type { BookWithPages } from "../types";

  interface Props {
    bookId: string;
    onBack: () => void;
  }

  let { bookId, onBack }: Props = $props();

  let loaded = $state<BookWithPages | null>(null);
  let error = $state<string | null>(null);
  let index = $state(0);
  let touchStartX = $state<number | null>(null);

  $effect(() => {
    getBook(bookId)
      .then((result) => {
        loaded = result;
        index = 0;
      })
      .catch((e: unknown) => {
        error = e instanceof Error ? e.message : String(e);
      });
  });

  let pageCount = $derived(loaded?.pages.length ?? 0);
  let current = $derived(loaded?.pages[index] ?? null);

  function prev() {
    if (index > 0) index -= 1;
  }

  function next() {
    if (index < pageCount - 1) index += 1;
  }

  function handleKeydown(event: KeyboardEvent) {
    if (event.key === "ArrowLeft") prev();
    else if (event.key === "ArrowRight") next();
  }

  function handleTouchStart(event: TouchEvent) {
    touchStartX = event.touches[0]?.clientX ?? null;
  }

  function handleTouchEnd(event: TouchEvent) {
    if (touchStartX === null) return;
    const endX = event.changedTouches[0]?.clientX ?? touchStartX;
    const dx = endX - touchStartX;
    touchStartX = null;
    if (dx <= -48) next();
    else if (dx >= 48) prev();
  }
</script>

<svelte:window onkeydown={handleKeydown} />

<div class="toolbar">
  <button type="button" class="btn btn-secondary" onclick={onBack} aria-label="Back to shelf">
    &larr; Shelf
  </button>
  {#if loaded}
    <h2 tabindex="-1">{loaded.book.title}</h2>
  {/if}
</div>

{#if error}
  <div class="status status-error" role="alert">
    <p><strong>Could not open this book.</strong> {error}</p>
  </div>
{:else if !loaded}
  <p>Opening your book&hellip;</p>
{:else if pageCount === 0}
  <p>This book has no pages yet.</p>
{:else if current}
  <p class="byline">by {loaded.book.author} &middot; Ages {loaded.book.age_band}</p>
  <div
    class="reader-page"
    role="region"
    aria-label={`Page ${index + 1} of ${pageCount}`}
    ontouchstart={handleTouchStart}
    ontouchend={handleTouchEnd}
  >
    <p>{current.text}</p>
  </div>
  <nav class="reader-nav" aria-label="Reader pages">
    <button type="button" class="btn btn-secondary" onclick={prev} disabled={index === 0}>
      &larr; Previous
    </button>
    <span class="reader-count" role="status" aria-live="polite">
      Page {index + 1} of {pageCount}
    </span>
    <button
      type="button"
      class="btn btn-secondary"
      onclick={next}
      disabled={index === pageCount - 1}
    >
      Next &rarr;
    </button>
  </nav>
{/if}
