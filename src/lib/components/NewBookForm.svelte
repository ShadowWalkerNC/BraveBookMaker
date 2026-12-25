<script lang="ts">
  import { createBook } from "../api";
  import { toastError, toastSuccess } from "../toast.svelte";
  import {
    AGE_BANDS,
    DEFAULT_AGE_BAND,
    ageBandLabel,
    FIXED_TRIM_ID,
    PAGE_COUNT_DEFAULT,
    PAGE_COUNT_MAX,
    PAGE_COUNT_MIN,
    TRIM_OPTIONS,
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
  let age_band = $state<string>(DEFAULT_AGE_BAND);
  let page_count = $state(PAGE_COUNT_DEFAULT);
  let trim = $state<string>(FIXED_TRIM_ID);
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
      trim,
    };
    errors = validateBookInput(input);
    if (Object.keys(errors).length > 0) {
      toastError("Please fix the highlighted fields before creating your book.");
      return;
    }
    saving = true;
    submitError = null;
    try {
      const created = await createBook(input);
      toastSuccess(`Created “${created.book.title}”.`);
      onCreated(created);
    } catch (e: unknown) {
      const msg = e instanceof Error ? e.message : String(e);
      submitError = msg;
      toastError(`Could not create book: ${msg}`);
    } finally {
      saving = false;
    }
  }
</script>

<div class="toolbar">
  <h2 tabindex="-1" bind:this={headingEl}>Create New Book</h2>
  <button type="button" class="btn btn-secondary" onclick={onCancel}>&larr; Library</button>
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
      oninput={() => {
        if (errors.title) errors = { ...errors, title: undefined };
      }}
      aria-invalid={errors.title ? "true" : undefined}
      aria-describedby={errors.title ? "book-title-error" : undefined}
    />
    {#if errors.title}
      <p class="error" id="book-title-error" role="alert">{errors.title}</p>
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
      oninput={() => {
        if (errors.author) errors = { ...errors, author: undefined };
      }}
      aria-invalid={errors.author ? "true" : undefined}
      aria-describedby={errors.author ? "book-author-error" : undefined}
    />
    {#if errors.author}
      <p class="error" id="book-author-error" role="alert">{errors.author}</p>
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
        <option value={band}>{ageBandLabel(band)}</option>
      {/each}
    </select>
    {#if errors.age_band}
      <p class="error" id="book-age-error" role="alert">{errors.age_band}</p>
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
      oninput={() => {
        if (errors.page_count) errors = { ...errors, page_count: undefined };
      }}
      aria-invalid={errors.page_count ? "true" : undefined}
      aria-describedby={errors.page_count ? "book-pages-error" : "book-pages-hint"}
    />
    <p class="hint" id="book-pages-hint">
      Between {PAGE_COUNT_MIN} and {PAGE_COUNT_MAX} pages. You can add or remove pages later.
    </p>
    {#if errors.page_count}
      <p class="error" id="book-pages-error" role="alert">{errors.page_count}</p>
    {/if}
  </div>

  <div class="field">
    <label for="book-trim">Trim size</label>
    <select
      id="book-trim"
      name="trim"
      bind:value={trim}
      onchange={() => {
        if (errors.trim) errors = { ...errors, trim: undefined };
      }}
      aria-invalid={errors.trim ? "true" : undefined}
      aria-describedby={errors.trim ? "book-trim-error" : "book-trim-hint"}
    >
      {#each TRIM_OPTIONS as opt (opt.id)}
        <option value={opt.id}>{opt.label}</option>
      {/each}
    </select>
    <p class="hint" id="book-trim-hint">Choose your page proportions for PDF and EPUB export.</p>
    {#if errors.trim}
      <p class="error" id="book-trim-error" role="alert">{errors.trim}</p>
    {/if}
  </div>

  <div class="form-actions">
    <button type="submit" class="btn btn-primary" disabled={saving}>
      {saving ? "Creating…" : "Create Book"}
    </button>
    <button type="button" class="btn btn-secondary" onclick={onCancel} disabled={saving}>
      Cancel
    </button>
  </div>
</form>
