<script lang="ts">
  import type { Publication } from "../types";

  interface Props {
    publication: Publication;
    onBack: () => void;
    onEdit?: () => void;
  }

  let { publication, onBack, onEdit }: Props = $props();

  let headingEl = $state<HTMLHeadingElement | null>(null);
  let index = $state(0);
  let touchStartX = $state<number | null>(null);
  let touchStartY = $state<number | null>(null);

  let pageCount = $derived(publication.pages.length);
  let current = $derived(publication.pages[index] ?? null);

  $effect(() => {
    void publication.id;
    index = 0;
    headingEl?.focus();
  });

  function prev() {
    if (index > 0) index -= 1;
  }

  function next() {
    if (index < pageCount - 1) index += 1;
  }

  function handleKeydown(event: KeyboardEvent) {
    if (event.defaultPrevented) return;
    if (event.key === "Escape") onBack();
    else if (event.key === "ArrowLeft") prev();
    else if (event.key === "ArrowRight") next();
  }

  function handleTouchStart(event: TouchEvent) {
    const touch = event.touches[0];
    touchStartX = touch?.clientX ?? null;
    touchStartY = touch?.clientY ?? null;
  }

  function handleTouchEnd(event: TouchEvent) {
    if (touchStartX === null || touchStartY === null) return;
    const touch = event.changedTouches[0];
    const endX = touch?.clientX ?? touchStartX;
    const endY = touch?.clientY ?? touchStartY;
    const dx = endX - touchStartX;
    const dy = endY - touchStartY;
    touchStartX = null;
    touchStartY = null;
    if (Math.abs(dx) <= Math.abs(dy)) return;
    if (dx <= -48) next();
    else if (dx >= 48) prev();
  }
</script>

<svelte:window onkeydown={handleKeydown} />

<div class="toolbar">
  <button type="button" class="btn btn-secondary" onclick={onBack} aria-label="Back to shelf">
    &larr; Shelf
  </button>
  <h2 tabindex="-1" bind:this={headingEl}>{publication.title}</h2>
  {#if onEdit}
    <button type="button" class="btn btn-secondary" onclick={onEdit}>Edit in Storyboard</button>
  {/if}
</div>

<p class="byline">by {publication.author} &middot; Ages {publication.age_band}</p>

{#if pageCount === 0}
  <p>This book has no pages yet.</p>
{:else if current}
  <div
    class="reader-page"
    role="region"
    aria-label={`Page ${index + 1} of ${pageCount}`}
    ontouchstart={handleTouchStart}
    ontouchend={handleTouchEnd}
  >
    {#if current.text}
      <p class="page-text">{current.text}</p>
    {:else}
      <p class="page-empty">This page has no story text yet.</p>
    {/if}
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
