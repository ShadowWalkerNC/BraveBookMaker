<script lang="ts">
  import { getBook } from "../api";
  import { toPublication } from "../publication";
  import type { BookWithPages } from "../types";
  import FlatReader from "./FlatReader.svelte";

  interface Props {
    bookId: string;
    onBack: () => void;
    onEdit?: () => void;
  }

  let { bookId, onBack, onEdit }: Props = $props();

  let loaded = $state<BookWithPages | null>(null);
  let error = $state<string | null>(null);

  $effect(() => {
    let active = true;
    loaded = null;
    error = null;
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
  <FlatReader {publication} {onBack} onEdit={canEdit ? onEdit : undefined} />
{/if}
