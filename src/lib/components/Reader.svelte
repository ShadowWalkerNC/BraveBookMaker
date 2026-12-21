<script lang="ts">
  import { exportPublication, getBook, savePageText } from "../api";
  import type { BookWithPages } from "../types";

  interface Props {
    bookId: string;
    onBack: () => void;
  }

  let { bookId, onBack }: Props = $props();

  let loaded = $state<BookWithPages | null>(null);
  let error = $state<string | null>(null);
  let index = $state(0);
  let exporting = $state(false);
  let exportPath = $state<string | null>(null);
  let exportError = $state<string | null>(null);
  let editing = $state(false);
  let saving = $state(false);
  let draft = $state("");
  let saveError = $state<string | null>(null);
  let saveStatus = $state<string | null>(null);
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

  let isSample = $derived(
    loaded?.book.title === "Bramble the Brave Bunny" &&
      loaded?.book.author === "Sample Storybook" &&
      loaded?.book.age_band === "4-7" &&
      loaded?.pages[0]?.text === "Bramble was a small bunny with very long ears and a very big heart. Every morning, Bramble ate one crunchy carrot and planned one brave thing."
  );

  function beginEdit() {
    if (!loaded || !current || exporting || isSample) return;
    const placeholder = `Page ${current.page_number} of ${loaded.book.page_count} — “${loaded.book.title}” starts here. Write this page in the storyboard slice; your words will live on this device.`;
    draft = current.text === placeholder ? "" : current.text;
    saveStatus = null;
    saveError = null;
    exportPath = null;
    exportError = null;
    editing = true;
  }

  function discardEdit() {
    if (saving) return;
    draft = "";
    saveError = null;
    editing = false;
  }

  async function saveEdit() {
    if (!loaded || !current || !editing || saving) return;
    const book = loaded;
    const page = current;
    saving = true;
    saveError = null;
    try {
      const saved = await savePageText(book.book.id, page.page_number, page.text, draft);
      loaded = {
        ...book,
        pages: book.pages.map((page) => page.page_number === saved.page_number ? saved : page),
      };
      editing = false;
      draft = "";
      saveStatus = `Page ${saved.page_number} saved.`;
    } catch (e: unknown) {
      saveError = e instanceof Error ? e.message : String(e);
    } finally {
      saving = false;
    }
  }

  async function savePublication() {
    if (editing || exporting || !loaded || pageCount === 0) return;
    exporting = true;
    exportPath = null;
    exportError = null;
    try {
      exportPath = await exportPublication(loaded.book.id);
    } catch (e: unknown) {
      exportError = e instanceof Error ? e.message : String(e);
    } finally {
      exporting = false;
    }
  }

  function prev() {
    if (!editing && index > 0) index -= 1;
  }

  function next() {
    if (!editing && index < pageCount - 1) index += 1;
  }

  function handleKeydown(event: KeyboardEvent) {
    if (editing || event.defaultPrevented) return;
    if (event.key === "Escape" && !exporting) onBack();
    else if (event.key === "ArrowLeft") prev();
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
  <button type="button" class="btn btn-secondary" onclick={onBack} aria-label="Back to shelf" disabled={editing || exporting}>
    &larr; Shelf
  </button>
  {#if loaded}
    <h2 tabindex="-1">{loaded.book.title}</h2>
    <button type="button" class="btn btn-secondary" onclick={savePublication} disabled={editing || exporting || pageCount === 0}>
      {exporting ? "Exporting…" : "Export book file"}
    </button>
  {/if}
</div>

{#if exportError}
  <p class="status status-error" role="alert">Could not export this book. {exportError}</p>
{:else if exportPath}
  <p class="status" role="status">Exported a text-only Pagemaster book file to <strong>{exportPath}</strong>.</p>
{/if}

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
    {#if editing}
      <label for="page-draft">Page {index + 1} story text</label>
      <textarea id="page-draft" rows="8" bind:value={draft} disabled={saving}></textarea>
      <p>Save or discard your draft before changing pages or exporting.</p>
      <button type="button" class="btn btn-primary" onclick={saveEdit} disabled={saving}>
        {saving ? "Saving…" : "Save page"}
      </button>
      <button type="button" class="btn btn-secondary" onclick={discardEdit} disabled={saving}>
        Discard draft
      </button>
      {#if saveError}
        <p role="alert">Could not save this page. {saveError} Your draft is still here.</p>
      {/if}
    {:else}
      <p style:white-space="pre-wrap">{current.text}</p>
      {#if !isSample}
        <button type="button" class="btn btn-secondary" onclick={beginEdit} disabled={exporting}>
          Edit page text
        </button>
      {/if}
    {/if}
    {#if saveStatus}
      <p role="status">{saveStatus}</p>
    {/if}
  </div>
  <nav class="reader-nav" aria-label="Reader pages">
    <button type="button" class="btn btn-secondary" onclick={prev} disabled={editing || index === 0}>
      &larr; Previous
    </button>
    <span class="reader-count" role="status" aria-live="polite">
      Page {index + 1} of {pageCount}
    </span>
    <button
      type="button"
      class="btn btn-secondary"
      onclick={next}
      disabled={editing || index === pageCount - 1}
    >
      Next &rarr;
    </button>
  </nav>
{/if}
