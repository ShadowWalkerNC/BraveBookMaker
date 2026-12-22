<script lang="ts">
  import { createBook } from "../api";
  import {
    AGE_BANDS,
    FIXED_TRIM_LABEL,
    PAGE_COUNT_DEFAULT,
    PAGE_COUNT_MAX,
    PAGE_COUNT_MIN,
    type BookWithPages,
    type NewBookInput,
  } from "../types";
  import { validateBookInput, type BookInputErrors } from "../validation";

  interface Props {
    onCreated: (created: BookWithPages) => void;
    onCancel: () => void;
  }

  let { onCreated, onCancel }: Props = $props();

  let headingEl = $state<HTMLHeadingElement | null>(null);
  let title = $state("");
  let author = $state("");
  let age_band = $state<string>(AGE_BANDS[1]);
  let page_count = $state(PAGE_COUNT_DEFAULT);
  let errors = $state<BookInputErrors>({});
  let submitError = $state<string | null>(null);
  let saving = $state(false);

  $effect(() => {
    headingEl?.focus();
  });

  async function handleSubmit(event: SubmitEvent) {
    event.preventDefault();
    const input: NewBookInput = {
      title: title.trim(),
      author: author.trim(),
      age_band,
      page_count,
    };
    errors = validateBookInput(input);
    if (Object.keys(errors).length > 0) return;
    saving = true;
    submitError = null;
    try {
      onCreated(await createBook(input));
    } catch (e: unknown) {
      submitError = e instanceof Error ? e.message : String(e);
    } finally {
      saving = false;
    }
  }
</script>

<div class="toolbar">
  <h2 tabindex="-1" bind:this={headingEl}>New Book</h2>
</div>

<form class="book-form" onsubmit={handleSubmit} novalidate>
  {#if submitError}
    <div class="status status-error" role="alert">
      <p><strong>Could not save your book.</strong> {submitError}</p>
    </div>
  {/if}

  <div class="field">
    <label for="book-title">Title</label>
    <input
      id="book-title"
      name="title"
      type="text"
      autocomplete="off"
      bind:value={title}
      aria-invalid={errors.title ? "true" : undefined}
      aria-describedby={errors.title ? "book-title-error" : undefined}
    />
    {#if errors.title}
      <p class="error" id="book-title-error">{errors.title}</p>
    {/if}
  </div>

  <div class="field">
    <label for="book-author">Author</label>
    <input
      id="book-author"
      name="author"
      type="text"
      autocomplete="off"
      bind:value={author}
      aria-invalid={errors.author ? "true" : undefined}
      aria-describedby={errors.author ? "book-author-error" : undefined}
    />
    {#if errors.author}
      <p class="error" id="book-author-error">{errors.author}</p>
    {/if}
  </div>

  <div class="field">
    <label for="book-age">Age band</label>
    <select
      id="book-age"
      name="age_band"
      bind:value={age_band}
      aria-invalid={errors.age_band ? "true" : undefined}
      aria-describedby={errors.age_band ? "book-age-error" : undefined}
    >
      {#each AGE_BANDS as band (band)}
        <option value={band}>Ages {band}</option>
      {/each}
    </select>
    {#if errors.age_band}
      <p class="error" id="book-age-error">{errors.age_band}</p>
    {/if}
  </div>

  <div class="field">
    <label for="book-pages">Page count</label>
    <input
      id="book-pages"
      name="page_count"
      type="number"
      min={PAGE_COUNT_MIN}
      max={PAGE_COUNT_MAX}
      step="1"
      bind:value={page_count}
      aria-invalid={errors.page_count ? "true" : undefined}
      aria-describedby={errors.page_count ? "book-pages-error" : "book-pages-hint"}
    />
    <p class="hint" id="book-pages-hint">
      Between {PAGE_COUNT_MIN} and {PAGE_COUNT_MAX} pages.
    </p>
    {#if errors.page_count}
      <p class="error" id="book-pages-error">{errors.page_count}</p>
    {/if}
  </div>

  <div class="field">
    <label for="book-trim">Trim size</label>
    <input
      id="book-trim"
      name="trim"
      type="text"
      readonly
      value={FIXED_TRIM_LABEL}
      aria-describedby="book-trim-hint"
    />
    <p class="hint" id="book-trim-hint">Release 1 uses one fixed square trim for every book.</p>
  </div>

  <div class="form-actions">
    <button type="submit" class="btn btn-primary" disabled={saving}>
      {saving ? "Saving…" : "Create Book"}
    </button>
    <button type="button" class="btn btn-secondary" onclick={onCancel} disabled={saving}>
      Cancel
    </button>
  </div>
</form>
