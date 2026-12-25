<script lang="ts">
  import { getBook } from "../api";
  import { toPublication } from "../publication";
  import type { BookWithPages } from "../types";
  import FlatReader from "./FlatReader.svelte";
  import Reader3D from "./Reader3D.svelte";

  interface Props {
    bookId: string;
    onBack: () => void;
    onEdit?: () => void;
  }

  let { bookId, onBack, onEdit }: Props = $props();

  let loaded = $state<BookWithPages | null>(null);
  let error = $state<string | null>(null);
  let readerMode = $state<"flat" | "3d">("flat");
  // Shared page position so switching Flat <-> 3D never resets to the cover.
  let pageIndex = $state(0);

  $effect(() => {
    let active = true;
    loaded = null;
    error = null;
    pageIndex = 0;
    getBook(bookId)
      .then((result) => {
        if (active) loaded = result;
      })
      .catch((e: unknown) => {
        if (active) error = e instanceof Error ? e.message : String(e);
      });
    return () => {
      active = false;
    };
  });

  let publication = $derived(loaded ? toPublication(loaded) : null);
  let canEdit = $derived(loaded ? !loaded.book.is_sample : false);
</script>

{#if error}
  <div class="toolbar">
    <button type="button" class="btn btn-secondary" onclick={onBack} aria-label="Back to shelf">
      &larr; Shelf
    </button>
  </div>
  <div class="status status-error" role="alert">
    <p><strong>Could not open this book.</strong> {error}</p>
  </div>
{:else if !publication}
  <p>Opening your book&hellip;</p>
{:else}
  <div class="reader-mode-bar view-toggle" role="group" aria-label="Reader display mode">
    <button
      type="button"
      class="btn btn-secondary btn-compact"
      class:is-pressed={readerMode === "flat"}
      aria-pressed={readerMode === "flat"}
      onclick={() => (readerMode = "flat")}
    >
      Quiet Page
    </button>
    <button
      type="button"
      class="btn btn-secondary btn-compact"
      class:is-pressed={readerMode === "3d"}
      aria-pressed={readerMode === "3d"}
      title="Optional 3D page-flip preview"
      onclick={() => (readerMode = "3d")}
    >
      3D Page-Flip
    </button>
  </div>
  {#if readerMode === "3d"}
    <Reader3D
      {publication}
      {onBack}
      onEdit={canEdit ? onEdit : undefined}
      onSwitchFlat={() => (readerMode = "flat")}
      initialIndex={pageIndex}
      onIndexChange={(i) => (pageIndex = i)}
    />
  {:else}
    <FlatReader
      {publication}
      {onBack}
      onEdit={canEdit ? onEdit : undefined}
      initialIndex={pageIndex}
      onIndexChange={(i) => (pageIndex = i)}
    />
  {/if}
{/if}
