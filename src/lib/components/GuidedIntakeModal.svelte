<script lang="ts">
  import {
    applyManuscriptPages,
    assignArtFromTray,
    clearArtTray,
    pickArtBatch,
    pickManuscriptText,
  } from "../api";
  import {
    countOverwritePages,
    previewManuscriptSplit,
    validateManuscriptPages,
    type ManuscriptSplitMode,
  } from "../manuscript";
  import { toastError, toastSuccess } from "../toast.svelte";
  import type { ArtTrayItem, BookWithPages, Page } from "../types";

  interface Props {
    bookId: string;
    pages: Page[];
    hasCoverImage?: boolean;
    disabled?: boolean;
    onBookUpdated: (updated: BookWithPages) => void;
    onClose: () => void;
  }

  let {
    bookId,
    pages,
    hasCoverImage = false,
    disabled = false,
    onBookUpdated,
    onClose,
  }: Props = $props();

  let tab = $state<"manuscript" | "art">("manuscript");
  let rawText = $state("");
  let splitMode = $state<ManuscriptSplitMode>("blank-lines");
  let confirmOverwrite = $state(false);
  let confirmOmittedChunks = $state(false);
  let busy = $state(false);
  let intakeError = $state<string | null>(null);

  let trayItems = $state<ArtTrayItem[]>([]);
  let trayTargets = $state<Record<string, string>>({});
  let trayAssigned = $state<Record<string, string>>({});
  let confirmReplaceTrayId = $state<string | null>(null);
  let confirmReplaceAll = $state(false);

  let splitPreview = $derived(previewManuscriptSplit(rawText, splitMode));
  let previewPages = $derived(splitPreview.pages);
  let validationError = $derived(
    rawText.length > 0 ? validateManuscriptPages(previewPages) : null,
  );
  let overwriteCount = $derived(countOverwritePages(pages, previewPages.length));
  let batchLimit = $derived(Math.min(trayItems.length, pages.length));
  let replaceArtCount = $derived(
    trayItems.slice(0, batchLimit).filter((_, i) => Boolean(pages[i]?.image_file)).length,
  );

  // Release book-scoped art tray tokens when the modal closes or unmounts.
  $effect(() => {
    const bid = bookId;
    return () => {
      void clearArtTray(bid).catch(() => {});
    };
  });

  function hasExistingArt(choice: string): boolean {
    if (choice === "__cover") return hasCoverImage;
    return Boolean(pages.find((p) => p.id === choice)?.image_file);
  }

  function closeDialog() {
    if (busy) return;
    void clearArtTray(bookId).catch(() => {});
    onClose();
  }

  function handleKeydown(event: KeyboardEvent) {
    if (event.key === "Escape" && !busy) {
      event.preventDefault();
      closeDialog();
    }
  }

  async function handleLoadFile() {
    if (busy || disabled) return;
    intakeError = null;
    try {
      const text = await pickManuscriptText();
      if (text !== null) {
        rawText = text;
        confirmOverwrite = false;
        confirmOmittedChunks = false;
      }
    } catch (e: unknown) {
      intakeError = e instanceof Error ? e.message : String(e);
      toastError(intakeError);
    }
  }

  async function handleApplyManuscript() {
    if (busy || disabled) return;
    intakeError = null;
    const err = validateManuscriptPages(previewPages);
    if (err) {
      intakeError = err;
      toastError(err);
      return;
    }
    if (splitPreview.omittedEmptyChunks > 0 && !confirmOmittedChunks) {
      intakeError = "Confirm omitting empty or whitespace-only chunks before applying.";
      return;
    }
    if (overwriteCount > 0 && !confirmOverwrite) {
      intakeError = `Confirm replacing ${overwriteCount} existing page(s) before applying.`;
      return;
    }

    busy = true;
    try {
      const updated = await applyManuscriptPages(bookId, previewPages);
      onBookUpdated(updated);
      toastSuccess(`Imported ${previewPages.length} page(s) with reviewed boundaries.`);
      closeDialog();
    } catch (e: unknown) {
      intakeError = e instanceof Error ? e.message : String(e);
      toastError(`Manuscript import failed (no pages were changed): ${intakeError}`);
    } finally {
      busy = false;
    }
  }

  async function handlePickArt() {
    if (busy || disabled) return;
    intakeError = null;
    busy = true;
    try {
      const picked = await pickArtBatch(bookId);
      if (picked.length > 0) {
        const nextTargets = { ...trayTargets };
        picked.forEach((item, idx) => {
          const targetPage = pages[idx];
          nextTargets[item.tray_id] = targetPage ? targetPage.id : "__cover";
        });
        trayItems = [...trayItems, ...picked];
        trayTargets = nextTargets;
        confirmReplaceAll = false;
      }
    } catch (e: unknown) {
      intakeError = e instanceof Error ? e.message : String(e);
      toastError(intakeError);
    } finally {
      busy = false;
    }
  }

  async function handleAssignItem(trayId: string, confirmed = false) {
    if (busy || disabled) return;
    const choice = trayTargets[trayId] ?? "__cover";
    if (!confirmed && hasExistingArt(choice)) {
      confirmReplaceTrayId = trayId;
      return;
    }
    const pageId = choice === "__cover" ? null : choice;
    confirmReplaceTrayId = null;
    busy = true;
    intakeError = null;
    try {
      const updated = await assignArtFromTray(bookId, trayId, pageId);
      onBookUpdated(updated);
      const label =
        pageId === null
          ? "Cover"
          : `Page ${updated.pages.find((p) => p.id === pageId)?.position ?? ""}`;
      trayAssigned = { ...trayAssigned, [trayId]: label };
      toastSuccess(`Assigned artwork to ${label}.`);
    } catch (e: unknown) {
      intakeError = e instanceof Error ? e.message : String(e);
      toastError(intakeError);
    } finally {
      busy = false;
    }
  }

  async function handleAssignAllInOrder() {
    if (busy || disabled || trayItems.length === 0) return;
    if (replaceArtCount > 0 && !confirmReplaceAll) {
      intakeError = `Confirm replacing existing artwork on ${replaceArtCount} page(s) first.`;
      return;
    }
    busy = true;
    intakeError = null;
    try {
      let current: BookWithPages | null = null;
      const limit = Math.min(trayItems.length, pages.length);
      const nextAssigned = { ...trayAssigned };
      for (let i = 0; i < limit; i += 1) {
        const item = trayItems[i];
        const target = pages[i];
        current = await assignArtFromTray(bookId, item.tray_id, target.id);
        nextAssigned[item.tray_id] = `Page ${target.position}`;
      }
      if (current) onBookUpdated(current);
      trayAssigned = nextAssigned;
      confirmReplaceAll = false;
      toastSuccess(`Assigned ${limit} image(s) to Pages 1\u2013${limit}.`);
    } catch (e: unknown) {
      intakeError = e instanceof Error ? e.message : String(e);
      toastError(intakeError);
    } finally {
      busy = false;
    }
  }
</script>

<svelte:window onkeydown={handleKeydown} />

<div
  class="cover-modal-backdrop"
  role="presentation"
  onclick={(e) => {
    if (e.target === e.currentTarget && !busy) closeDialog();
  }}
>
  <div
    class="cover-modal intake-modal"
    role="dialog"
    aria-modal="true"
    aria-labelledby="intake-modal-title"
  >
    <div class="cover-modal-header">
      <h3 id="intake-modal-title">Import Story &amp; Art</h3>
      <button
        type="button"
        class="btn btn-secondary btn-compact"
        onclick={closeDialog}
        disabled={busy}
        aria-label="Close import dialog"
      >
        Close
      </button>
    </div>

    <div class="intake-tabs view-toggle" role="tablist" aria-label="Import section">
      <button
        type="button"
        role="tab"
        aria-selected={tab === "manuscript"}
        class="btn btn-secondary btn-compact"
        class:is-pressed={tab === "manuscript"}
        onclick={() => (tab = "manuscript")}
        disabled={busy}
      >
        Manuscript
      </button>
      <button
        type="button"
        role="tab"
        aria-selected={tab === "art"}
        class="btn btn-secondary btn-compact"
        class:is-pressed={tab === "art"}
        onclick={() => (tab = "art")}
        disabled={busy}
      >
        Art Tray ({trayItems.length})
      </button>
    </div>

    {#if intakeError}
      <p class="error" role="alert">{intakeError}</p>
    {/if}

    {#if tab === "manuscript"}
      <p class="hint">
        Paste or load your exact story. Choose page boundaries; line endings are normalized and retained text is preserved. Review the preview before applying all pages together (or none on error).
      </p>

      <div class="form-actions">
        <button
          type="button"
          class="btn btn-secondary btn-compact"
          onclick={handleLoadFile}
          disabled={busy || disabled}
        >
          Load .txt / .md file
        </button>
        <div class="tool-group layout-control">
          <label for="intake-split-mode">Split by</label>
          <select
            id="intake-split-mode"
            class="layout-select"
            bind:value={splitMode}
            onchange={() => {
              intakeError = null;
              confirmOverwrite = false;
              confirmOmittedChunks = false;
            }}
            disabled={busy || disabled}
          >
            <option value="blank-lines">Blank lines</option>
            <option value="divider">Divider lines (---, ===, ***)</option>
          </select>
        </div>
      </div>

      <div class="field">
        <label for="intake-manuscript-text">Story text (verbatim)</label>
        <textarea
          id="intake-manuscript-text"
          class="quiet-notes-input"
          rows="7"
          bind:value={rawText}
          disabled={busy || disabled}
          placeholder="Paste Page 1 here&#10;&#10;Paste Page 2 after a blank line..."
          oninput={() => {
            intakeError = null;
            confirmOverwrite = false;
            confirmOmittedChunks = false;
          }}
        ></textarea>
      </div>

      {#if validationError}
        <p class="error" role="alert">{validationError}</p>
      {:else if previewPages.length > 0}
        <p class="hint" role="status">
          <strong>{previewPages.length} {previewPages.length === 1 ? "page" : "pages"} ready.</strong>
          {#if previewPages.length > pages.length}
            Will add {previewPages.length - pages.length} new page(s).
          {/if}
        </p>
        {#if splitPreview.omittedEmptyChunks > 0}
          <label class="intake-confirm-row">
            <input type="checkbox" bind:checked={confirmOmittedChunks} disabled={busy || disabled} />
            <span>Omit {splitPreview.omittedEmptyChunks} empty or whitespace-only chunk(s). Empty pages cannot be imported.</span>
          </label>
        {/if}
        <ol class="intake-preview-list" aria-label="Manuscript page preview">
          {#each previewPages.slice(0, 6) as chunk, i (i)}
            <li><strong>Page {i + 1}:</strong><span class="intake-page-excerpt">{chunk.slice(0, 120)}{chunk.length > 120 ? "…" : ""}</span></li>
          {/each}
          {#if previewPages.length > 6}
            <li class="hint">&hellip;and {previewPages.length - 6} more page(s).</li>
          {/if}
        </ol>
        {#if overwriteCount > 0}
          <label class="intake-confirm-row">
            <input type="checkbox" bind:checked={confirmOverwrite} disabled={busy} />
            <span>Replace text on {overwriteCount} existing written page(s)</span>
          </label>
        {/if}
      {/if}

      <div class="cover-modal-footer">
        <button type="button" class="btn btn-secondary" onclick={closeDialog} disabled={busy}>
          Cancel
        </button>
        <button
          type="button"
          class="btn btn-primary"
          onclick={handleApplyManuscript}
          disabled={
            busy ||
            disabled ||
            previewPages.length === 0 ||
            validationError !== null ||
            (splitPreview.omittedEmptyChunks > 0 && !confirmOmittedChunks) ||
            (overwriteCount > 0 && !confirmOverwrite)
          }
        >
          {busy ? "Applying…" : "Apply manuscript to book"}
        </button>
      </div>
    {:else}
      <p class="hint">
        Pick one or more original PNG, JPG, or WebP files and assign each to your cover or a page. Original files stay private on this PC.
      </p>

      <div class="form-actions">
        <button
          type="button"
          class="btn btn-secondary btn-compact"
          onclick={handlePickArt}
          disabled={busy || disabled}
        >
          + Pick artwork files
        </button>
        {#if trayItems.length > 0 && pages.length > 0}
          <button
            type="button"
            class="btn btn-secondary btn-compact"
            onclick={handleAssignAllInOrder}
            disabled={busy || disabled || (replaceArtCount > 0 && !confirmReplaceAll)}
          >
            Assign all in order (Pages 1–{batchLimit})
          </button>
        {/if}
      </div>

      {#if replaceArtCount > 0}
        <label class="intake-confirm-row">
          <input type="checkbox" bind:checked={confirmReplaceAll} disabled={busy} />
          <span>Replace existing artwork on {replaceArtCount} page(s)</span>
        </label>
      {/if}

      {#if trayItems.length === 0}
        <p class="hint">No artwork selected yet.</p>
      {:else}
        <ul class="intake-art-grid" aria-label="Selected artwork files">
          {#each trayItems as item (item.tray_id)}
            <li class="intake-art-row">
              <img src={item.preview_data_uri} alt={item.name} />
              <div class="intake-art-meta">
                <strong class="intake-art-name">{item.name}</strong>
                <div class="form-actions">
                  <select
                    class="layout-select"
                    aria-label={`Assign ${item.name} to`}
                    value={trayTargets[item.tray_id] ?? "__cover"}
                    onchange={(e) => {
                      confirmReplaceTrayId = null;
                      trayTargets = { ...trayTargets, [item.tray_id]: e.currentTarget.value };
                    }}
                    disabled={busy || disabled}
                  >
                    <option value="__cover">Cover</option>
                    {#each pages as p (p.id)}
                      <option value={p.id}>Page {p.position}</option>
                    {/each}
                  </select>
                  {#if confirmReplaceTrayId === item.tray_id}
                    <button
                      type="button"
                      class="btn btn-danger btn-compact"
                      onclick={() => handleAssignItem(item.tray_id, true)}
                      disabled={busy || disabled}
                    >
                      Confirm replace
                    </button>
                    <button
                      type="button"
                      class="btn btn-secondary btn-compact"
                      onclick={() => (confirmReplaceTrayId = null)}
                      disabled={busy}
                    >
                      Cancel
                    </button>
                  {:else}
                    <button
                      type="button"
                      class="btn btn-compact"
                      class:btn-primary={!trayAssigned[item.tray_id]}
                      class:btn-saved={!!trayAssigned[item.tray_id]}
                      onclick={() => handleAssignItem(item.tray_id)}
                      disabled={busy || disabled}
                    >
                      {trayAssigned[item.tray_id] ? `Assigned: ${trayAssigned[item.tray_id]}` : "Assign"}
                    </button>
                  {/if}
                </div>
              </div>
            </li>
          {/each}
        </ul>
      {/if}

      <div class="cover-modal-footer">
        <button type="button" class="btn btn-secondary" onclick={closeDialog} disabled={busy}>
          Done
        </button>
      </div>
    {/if}
  </div>
</div>

<style>
  .intake-page-excerpt { display: block; white-space: pre-wrap; overflow-wrap: anywhere; }
</style>
