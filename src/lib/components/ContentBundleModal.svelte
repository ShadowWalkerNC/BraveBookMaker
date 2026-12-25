<script lang="ts">
  import { onMount } from "svelte";
  import {
    commitContentBundle,
    discardContentBundle,
    pickAndInspectContentBundle,
  } from "../api";
  import {
    trimLabel,
    type BookWithPages,
    type BundleInspectionReport,
    type PlainManuscriptSplitMode,
} from "../types";

  interface Props {
    onImported: (book: BookWithPages) => void;
    onClose: () => void;
  }

  let { onImported, onClose }: Props = $props();

  let splitMode = $state<PlainManuscriptSplitMode>("blank-lines");
  let pickSeparateMedia = $state(false);
  let picking = $state(false);
  let committing = $state(false);
  let confirmedRights = $state(false);
  let allowDuplicate = $state(false);
  let closed = false;
  let pickGeneration = 0;
  let errorMsg = $state<string | null>(null);
  let report = $state<BundleInspectionReport | null>(null);
  let headingEl = $state<HTMLHeadingElement | null>(null);
  let dialogEl: HTMLDialogElement;
  let closing = $state(false);
  let opener: HTMLElement | null = null;

  function leaveDialog() {
    if (dialogEl?.open) dialogEl.close();
    if (opener?.isConnected) opener.focus();
  }

  onMount(() => {
    opener = document.activeElement instanceof HTMLElement ? document.activeElement : null;
    // Native top layer blocks background pointer and keyboard interaction.
    // If unavailable, fail closed rather than rendering an inline importer.
    try {
      dialogEl.showModal();
      headingEl?.focus();
    } catch {
      closed = true;
      onClose();
    }
    return () => {
      closed = true;
      pickGeneration += 1;
      leaveDialog();
    };
  });

  async function releaseTokenIfAny(tokenToRelease?: string) {
    const token = tokenToRelease ?? report?.bundle_token;
    if (token) {
      try {
        await discardContentBundle(token);
      } catch {
        // Best-effort release; expired/used tokens fail closed on the backend.
      }
    }
  }

  async function handleClose() {
    if (committing || closing || closed) return;
    closing = true;
    closed = true;
    pickGeneration += 1;
    const token = report?.bundle_token;
    report = null;
    confirmedRights = false;
    allowDuplicate = false;
    await releaseTokenIfAny(token);
    leaveDialog();
    onClose();
  }

  function handleCancel(event: Event) {
    // The browser must not dismiss the dialog while a write is in flight.
    event.preventDefault();
    void handleClose();
  }

  async function handlePick(pickMode: "folder" | "file") {
    if (picking || committing || closing || closed) return;
    picking = true;
    errorMsg = null;
    confirmedRights = false;
    allowDuplicate = false;
    const myGen = ++pickGeneration;
    try {
      const prevToken = report?.bundle_token;
      report = null;
      await releaseTokenIfAny(prevToken);
      const next = await pickAndInspectContentBundle(
        pickMode,
        splitMode,
        pickSeparateMedia,
      );
      if (closed || myGen !== pickGeneration) {
        if (next?.bundle_token) {
          await releaseTokenIfAny(next.bundle_token);
        }
        return;
      }
      if (next) {
        report = next;
      }
    } catch (e: unknown) {
      if (!closed && myGen === pickGeneration) {
        errorMsg = e instanceof Error ? e.message : String(e);
      }
    } finally {
      if (myGen === pickGeneration) {
        picking = false;
      }
    }
  }

  async function handleCommit() {
    if (!report || !report.can_commit || !confirmedRights || committing || closing || closed) return;
    if (report.duplicate_of_existing_book && !allowDuplicate) return;
    committing = true;
    errorMsg = null;
    const token = report.bundle_token;
    const sha = report.bundle_sha256;
    const dupAllowed = allowDuplicate;
    try {
      const imported = await commitContentBundle(token, sha, true, dupAllowed, false);
      report = null;
      confirmedRights = false;
      allowDuplicate = false;
      closed = true;
      leaveDialog();
      onImported(imported);
    } catch (e: unknown) {
      report = null;
      confirmedRights = false;
      allowDuplicate = false;
      const msg = e instanceof Error ? e.message : String(e);
      errorMsg = `${msg} Please re-preview the bundle before trying again.`;
    } finally {
      committing = false;
    }
  }
</script>

<dialog
  class="bundle-modal"
  aria-labelledby="bundle-modal-title"
  bind:this={dialogEl}
  oncancel={handleCancel}
>
    <div class="bundle-modal-header">
      <h2 id="bundle-modal-title" tabindex="-1" bind:this={headingEl}>
        Import Local Content Bundle
      </h2>
      <button
        type="button"
        class="btn btn-secondary btn-compact"
        onclick={handleClose}
        disabled={committing || closing}
      >
        Close
      </button>
    </div>

    <div class="bundle-modal-body">
    <p class="bundle-intro">
      Read-only preview first: choose a folder or a <code>page-manifest.json</code> / plain manuscript
      (<code>.txt</code>, <code>.md</code>) with numbered original artwork and optional audio. Source
      files are never modified.
    </p>

    <div class="bundle-picker-controls">
      <div class="field">
        <label for="bundle-split-mode">Plain manuscript page break rule</label>
        <select
          id="bundle-split-mode"
          class="layout-select"
          bind:value={splitMode}
          disabled={picking || committing || closing}
        >
          <option value="blank-lines">Blank lines</option>
          <option value="divider">Divider lines (---, ===, ***)</option>
        </select>
      </div>
      <label class="preflight-bleed-toggle">
        <input
          type="checkbox"
          bind:checked={pickSeparateMedia}
          disabled={picking || committing || closing}
        />
        <span>Pick a separate folder for numbered images/audio</span>
      </label>
      <div class="bundle-picker-actions">
        <button
          type="button"
          class="btn btn-secondary"
          onclick={() => handlePick("folder")}
          disabled={picking || committing || closing}
        >
          {picking ? "Scanning…" : "Choose Bundle Folder"}
        </button>
        <button
          type="button"
          class="btn btn-secondary"
          onclick={() => handlePick("file")}
          disabled={picking || committing || closing}
        >
          {picking ? "Scanning…" : "Choose Manifest / Manuscript"}
        </button>
      </div>
    </div>

    {#if errorMsg}
      <div class="status status-error" role="alert">
        <p>{errorMsg}</p>
      </div>
    {/if}

    {#if report}
      <section class="bundle-preview" aria-label="Bundle preview summary">
        <div class="bundle-summary-grid">
          <div class="bundle-cover-box">
            {#if report.cover_thumbnail_data_uri}
              <img
                class="bundle-thumb bundle-cover-thumb"
                src={report.cover_thumbnail_data_uri}
                alt="Decoded cover preview for {report.title}"
              />
              <span class="bundle-meta-note">
                Cover: {report.cover_filename}
                {#if report.cover_dimensions}
                  ({report.cover_dimensions[0]}&times;{report.cover_dimensions[1]})
                {/if}
              </span>
            {:else}
              <div class="bundle-thumb-missing">No cover image matched</div>
            {/if}
          </div>

          <div class="bundle-facts">
            <h3>{report.title}</h3>
            <p class="bundle-meta-line">
              <strong>Author:</strong> {report.author}
            </p>
            <p class="bundle-meta-line">
              <strong>Audience:</strong> {report.raw_audience}
              {#if report.raw_audience !== report.resolved_age_band}
                &rarr; {report.resolved_age_band}
              {/if}
              &middot; <strong>Trim:</strong> {trimLabel(report.trim)}
              &middot; <strong>Pages:</strong> {report.page_count}
            </p>
            <p class="bundle-meta-line">
              <strong>Matched art:</strong> {report.matched_image_pages.length}/{report.page_count}
              &middot; <strong>Audio:</strong> {report.matched_audio_pages.length}/{report.page_count}
              &middot; <strong>Fingerprint:</strong> <code>{report.bundle_sha256.slice(0, 16)}&hellip;</code>
            </p>
            <p class="bundle-meta-line">
              <strong>Rights status:</strong> <code>{report.rights_status}</code>
              &middot; Publication cleared: <strong>{report.is_publication_cleared ? "Yes" : "No"}</strong>
            </p>
          </div>
        </div>

        <div class="bundle-warnings" role="status">
          <p><strong>Rights &amp; License Notice:</strong> {report.rights_warning}</p>
          {#if report.content_notice}
            <p><strong>Source notice:</strong> {report.content_notice}</p>
          {/if}
          {#if report.credits}
            <p><strong>Source credits:</strong> {report.credits}</p>
          {:else}
            <p><strong>Source credits:</strong> Not supplied. Retain the original source attribution separately.</p>
          {/if}
          {#if report.dedication}
            <p><strong>Dedication:</strong> {report.dedication}</p>
          {/if}
          {#if report.cover_alt}
            <p><strong>Cover description:</strong> {report.cover_alt}</p>
          {/if}
          {#if report.manuscript_split_notice}
            <p>{report.manuscript_split_notice}</p>
          {/if}
          {#if report.missing_image_pages.length > 0}
            <p>Missing page images: {report.missing_image_pages.join(", ")}</p>
          {/if}
        </div>

        {#if report.validation_errors.length > 0 || report.duplicate_image_errors.length > 0}
          <div class="status status-error" role="alert">
            <p><strong>Import blocked — fix these issues before importing:</strong></p>
            <ul>
              {#each report.validation_errors as err}
                <li>{err}</li>
              {/each}
              {#each report.duplicate_image_errors as dup}
                <li>{dup}</li>
              {/each}
            </ul>
          </div>
        {/if}

        <ul class="bundle-page-list" aria-label="Mapped bundle pages">
          {#each report.pages as pg (pg.position)}
            <li class="bundle-page-row">
              {#if pg.image_thumbnail_data_uri}
                <img
                  class="bundle-thumb bundle-page-thumb"
                  src={pg.image_thumbnail_data_uri}
                  alt="Page {pg.position} decoded preview"
                />
              {:else}
                <div class="bundle-thumb-missing bundle-page-thumb">No image</div>
              {/if}
              <div class="bundle-page-info">
                <strong>Page {pg.position}</strong>
                <span class="bundle-meta-note">
                  {pg.text_bytes} B
                  {#if pg.image_filename}
                    &middot; Art: {pg.image_filename}
                    {#if pg.image_dimensions}
                      ({pg.image_dimensions[0]}&times;{pg.image_dimensions[1]})
                    {/if}
                  {:else}
                    &middot; Art missing
                  {/if}
                  {#if pg.audio_filename}
                    &middot; Audio: {pg.audio_filename}
                  {/if}
                  {#if pg.has_art_note}
                    &middot; Scene note attached
                  {/if}
                </span>
                <p class="bundle-text-preview">{pg.text_preview}</p>
              </div>
            </li>
          {/each}
        </ul>

      </section>
    {/if}
    </div>
    <footer class="bundle-modal-footer">
    {#if report?.can_commit}
          <div class="bundle-confirm">
            {#if report.duplicate_of_existing_book}
              <label class="preflight-bleed-toggle bundle-dup-confirm">
                <input
                  type="checkbox"
                  data-testid="confirm-duplicate-copy"
                  bind:checked={allowDuplicate}
                  disabled={committing || closing}
                />
                <span>
                  This exact bundle already has {report.existing_duplicate_book_ids.length} {report.existing_duplicate_book_ids.length === 1 ? "copy" : "copies"} in this library. Import another copy.
                </span>
              </label>
            {/if}
            <label class="preflight-bleed-toggle">
              <input
                type="checkbox"
                data-testid="confirm-rights"
                bind:checked={confirmedRights}
                disabled={committing || closing}
              />
              <span>
                I reviewed this exact preview (<code>{report.bundle_sha256.slice(0, 12)}&hellip;</code>) and am authorized to import these files privately as a new book.
              </span>
            </label>
          </div>
    {/if}
      <div class="bundle-confirm-actions">
        <button type="button" class="btn btn-secondary" onclick={handleClose} disabled={committing || closing}>
          Cancel
        </button>
        {#if report?.can_commit}
          <button
            type="button"
            class="btn btn-primary"
            onclick={handleCommit}
            disabled={!confirmedRights || (report.duplicate_of_existing_book && !allowDuplicate) || committing || closing}
          >
            {committing ? "Importing." : "Import as New Book"}
          </button>
        {/if}
      </div>
    </footer>
</dialog>
