<script lang="ts">
  import { listen } from "@tauri-apps/api/event";
  import {
    addPage,
    confirmClose,
    deletePage,
    exportPublication,
    getBook,
    reorderPage,
    savePageText,
    setDirtyState,
  } from "../api";
  import { PAGE_COUNT_MAX, PAGE_COUNT_MIN, type BookWithPages } from "../types";

  interface Props {
    bookId: string;
    onBack: () => void;
    onRead: () => void;
  }

  let { bookId, onBack, onRead }: Props = $props();

  let headingEl = $state<HTMLHeadingElement | null>(null);
  let leaveAlertEl = $state<HTMLDivElement | null>(null);
  let loaded = $state<BookWithPages | null>(null);
  let loadError = $state<string | null>(null);
  let actionError = $state<string | null>(null);
  let statusMessage = $state<string | null>(null);
  let selectedPageId = $state<string | null>(null);
  let draft = $state("");
  let busy = $state(false);
  let exporting = $state(false);
  let confirmingDeletePageId = $state<string | null>(null);
  let pendingLeaveAction = $state<(() => void) | null>(null);

  $effect(() => {
    headingEl?.focus();
  });

  $effect(() => {
    let active = true;
    loaded = null;
    loadError = null;
    getBook(bookId)
      .then((result) => {
        if (!active) return;
        loaded = result;
        const first = result.pages[0] ?? null;
        selectedPageId = first?.id ?? null;
        draft = first?.text ?? "";
      })
      .catch((e: unknown) => {
        if (!active) return;
        loadError = e instanceof Error ? e.message : String(e);
      });
    return () => {
      active = false;
    };
  });

  let selectedPage = $derived(
    loaded?.pages.find((p) => p.id === selectedPageId) ?? null,
  );
  let isDirty = $derived(
    selectedPage !== null && draft !== selectedPage.text,
  );
  let pageCount = $derived(loaded?.pages.length ?? 0);
  let isSample = $derived(loaded?.book.is_sample ?? false);

  $effect(() => {
    void setDirtyState(isDirty).catch(() => {});
    return () => {
      void setDirtyState(false).catch(() => {});
    };
  });

  $effect(() => {
    let unlisten: (() => void) | null = null;
    listen("pagemaster://close-requested", () => {
      pendingLeaveAction = () => {
        void confirmClose();
      };
    })
      .then((fn) => {
        unlisten = fn;
      })
      .catch(() => {});
    return () => {
      unlisten?.();
    };
  });

  $effect(() => {
    if (pendingLeaveAction && leaveAlertEl) {
      leaveAlertEl.scrollIntoView({ block: "nearest" });
      leaveAlertEl.focus();
    }
  });

  function handleBeforeUnload(event: BeforeUnloadEvent) {
    if (isDirty) {
      event.preventDefault();
      event.returnValue = "";
    }
  }

  function guardNavigation(action: () => void) {
    if (busy || exporting) return;
    if (isDirty) {
      pendingLeaveAction = action;
      return;
    }
    action();
  }

  function discardAndProceed() {
    if (selectedPage) draft = selectedPage.text;
    const action = pendingLeaveAction;
    pendingLeaveAction = null;
    action?.();
  }

  function cancelLeave() {
    pendingLeaveAction = null;
  }

  function selectPage(pageId: string) {
    if (pageId === selectedPageId) return;
    guardNavigation(() => {
      const target = loaded?.pages.find((p) => p.id === pageId);
      if (!target) return;
      selectedPageId = target.id;
      draft = target.text;
      actionError = null;
      statusMessage = null;
      confirmingDeletePageId = null;
    });
  }

  async function saveCurrentPage() {
    if (!loaded || !selectedPage || busy || isSample) return;
    busy = true;
    actionError = null;
    statusMessage = null;
    try {
      const saved = await savePageText(
        loaded.book.id,
        selectedPage.id,
        selectedPage.text,
        draft,
      );
      loaded = {
        ...loaded,
        pages: loaded.pages.map((p) => (p.id === saved.id ? saved : p)),
      };
      draft = saved.text;
      statusMessage = `Page ${saved.position} saved.`;
    } catch (e: unknown) {
      actionError = e instanceof Error ? e.message : String(e);
    } finally {
      busy = false;
    }
  }

  async function handleAddPage() {
    if (!loaded || busy || isSample || pageCount >= PAGE_COUNT_MAX) return;
    guardNavigation(async () => {
      if (!loaded) return;
      busy = true;
      actionError = null;
      statusMessage = null;
      try {
        const updated = await addPage(loaded.book.id);
        loaded = updated;
        const added = updated.pages[updated.pages.length - 1];
        if (added) {
          selectedPageId = added.id;
          draft = added.text;
        }
        statusMessage = `Added page ${updated.pages.length}.`;
      } catch (e: unknown) {
        actionError = e instanceof Error ? e.message : String(e);
      } finally {
        busy = false;
      }
    });
  }

  async function handleReorder(pageId: string, direction: "up" | "down") {
    if (!loaded || busy || isSample) return;
    guardNavigation(async () => {
      if (!loaded) return;
      busy = true;
      actionError = null;
      statusMessage = null;
      try {
        const updated = await reorderPage(loaded.book.id, pageId, direction);
        loaded = updated;
        const current = updated.pages.find((p) => p.id === selectedPageId);
        if (current) draft = current.text;
        statusMessage = "Page order updated.";
      } catch (e: unknown) {
        actionError = e instanceof Error ? e.message : String(e);
      } finally {
        busy = false;
      }
    });
  }

  function handleDeletePage(pageId: string) {
    if (!loaded || busy || isSample || pageCount <= PAGE_COUNT_MIN) return;
    guardNavigation(async () => {
      if (!loaded) return;
      confirmingDeletePageId = null;
      busy = true;
      actionError = null;
      statusMessage = null;
      try {
        const updated = await deletePage(loaded.book.id, pageId);
        loaded = updated;
        const nextSelected =
          updated.pages.find((p) => p.id === selectedPageId) ??
          updated.pages[0] ??
          null;
        selectedPageId = nextSelected?.id ?? null;
        draft = nextSelected?.text ?? "";
        statusMessage = "Page deleted.";
      } catch (e: unknown) {
        actionError = e instanceof Error ? e.message : String(e);
      } finally {
        busy = false;
      }
    });
  }

  async function handleExport() {
    if (!loaded || busy || exporting) return;
    if (isDirty) {
      actionError = "Save or discard your current draft before exporting.";
      return;
    }
    exporting = true;
    actionError = null;
    statusMessage = null;
    try {
      const fileName = await exportPublication(loaded.book.id);
      if (fileName) {
        statusMessage = `Exported book file: ${fileName}`;
      }
    } catch (e: unknown) {
      actionError = e instanceof Error ? e.message : String(e);
    } finally {
      exporting = false;
    }
  }

  function previewText(text: string): string {
    const trimmed = text.trim();
    if (!trimmed) return "Blank page";
    return trimmed.length > 48 ? `${trimmed.slice(0, 48)}…` : trimmed;
  }

  function handleKeydown(event: KeyboardEvent) {
    if (event.key !== "Escape" || event.defaultPrevented) return;
    if (pendingLeaveAction) {
      cancelLeave();
      return;
    }
    guardNavigation(onBack);
  }
</script>

<svelte:window onbeforeunload={handleBeforeUnload} onkeydown={handleKeydown} />

<div class="toolbar">
  <button
    type="button"
    class="btn btn-secondary"
    onclick={() => guardNavigation(onBack)}
    disabled={busy || exporting}
  >
    &larr; Shelf
  </button>
  {#if loaded}
    <h2 tabindex="-1" bind:this={headingEl}>{loaded.book.title} — Storyboard</h2>
    <div class="form-actions">
      <button
        type="button"
        class="btn btn-secondary"
        onclick={() => guardNavigation(onRead)}
        disabled={busy || exporting}
      >
        Read book
      </button>
      <button
        type="button"
        class="btn btn-primary"
        onclick={handleExport}
        disabled={busy || exporting || pageCount === 0}
      >
        {exporting ? "Exporting…" : "Export book file"}
      </button>
    </div>
  {/if}
</div>

{#if pendingLeaveAction}
  <div
    class="status status-error"
    role="alert"
    tabindex="-1"
    bind:this={leaveAlertEl}
  >
    <p><strong>You have unsaved changes on Page {selectedPage?.position}.</strong></p>
    <div class="form-actions">
      <button type="button" class="btn btn-danger" onclick={discardAndProceed}>
        Discard draft and continue
      </button>
      <button type="button" class="btn btn-secondary" onclick={cancelLeave}>
        Keep editing
      </button>
    </div>
  </div>
{/if}

{#if actionError}
  <p class="status status-error" role="alert">{actionError}</p>
{/if}
{#if statusMessage}
  <p class="status-note" role="status">{statusMessage}</p>
{/if}

{#if loadError}
  <div class="status status-error" role="alert">
    <p><strong>Could not open storyboard.</strong> {loadError}</p>
  </div>
{:else if !loaded}
  <p>Loading storyboard&hellip;</p>
{:else if isSample}
  <div class="status" role="status">
    <p>The sample book is read-only. Create a new book to edit pages and reorder them.</p>
    <button type="button" class="btn btn-primary" onclick={onRead}>Open Reader</button>
  </div>
{:else}
  <div class="storyboard-layout">
    <aside class="storyboard-list" aria-label="Book pages">
      <div class="storyboard-list-header">
        <h3>Pages ({pageCount})</h3>
        <button
          type="button"
          class="btn btn-secondary"
          onclick={handleAddPage}
          disabled={busy || pageCount >= PAGE_COUNT_MAX}
        >
          + Add page
        </button>
      </div>
      <ul>
        {#each loaded.pages as page, i (page.id)}
          <li class="storyboard-item" class:is-selected={page.id === selectedPageId}>
            <button
              type="button"
              class="btn btn-secondary storyboard-select"
              onclick={() => selectPage(page.id)}
              aria-current={page.id === selectedPageId ? "page" : undefined}
              disabled={busy}
            >
              <strong>Page {page.position}</strong>
              <span class="storyboard-preview">{previewText(page.text)}</span>
            </button>
            <div class="storyboard-item-actions">
              <button
                type="button"
                class="btn btn-secondary"
                onclick={() => handleReorder(page.id, "up")}
                disabled={busy || i === 0}
                aria-label={`Move page ${page.position} up`}
              >
                &uarr;
              </button>
              <button
                type="button"
                class="btn btn-secondary"
                onclick={() => handleReorder(page.id, "down")}
                disabled={busy || i === pageCount - 1}
                aria-label={`Move page ${page.position} down`}
              >
                &darr;
              </button>
              {#if confirmingDeletePageId === page.id}
                <button
                  type="button"
                  class="btn btn-danger"
                  onclick={() => handleDeletePage(page.id)}
                  disabled={busy}
                >
                  Confirm
                </button>
                <button
                  type="button"
                  class="btn btn-secondary"
                  onclick={() => (confirmingDeletePageId = null)}
                  disabled={busy}
                >
                  Cancel
                </button>
              {:else}
                <button
                  type="button"
                  class="btn btn-danger"
                  onclick={() => (confirmingDeletePageId = page.id)}
                  disabled={busy || pageCount <= PAGE_COUNT_MIN}
                  aria-label={`Delete page ${page.position}`}
                >
                  Delete
                </button>
              {/if}
            </div>
          </li>
        {/each}
      </ul>
    </aside>

    <section class="storyboard-editor" aria-label="Page editor">
      {#if selectedPage}
        <div class="editor-field">
          <label for="storyboard-draft">Page {selectedPage.position} story text</label>
          <textarea
            id="storyboard-draft"
            rows="10"
            bind:value={draft}
            disabled={busy}
            placeholder="Write this page in plain text..."
          ></textarea>
          <p class="hint">
            Plain text only (no HTML or executable links). Math like 2 &lt; 3 and x &lt; y is allowed.
            {#if isDirty}
              <strong>Unsaved changes.</strong>
            {/if}
          </p>
          <div class="form-actions">
            <button
              type="button"
              class="btn btn-primary"
              onclick={saveCurrentPage}
              disabled={busy || !isDirty}
            >
              {busy ? "Saving…" : "Save page"}
            </button>
            <button
              type="button"
              class="btn btn-secondary"
              onclick={() => {
                if (selectedPage) draft = selectedPage.text;
              }}
              disabled={busy || !isDirty}
            >
              Discard changes
            </button>
          </div>
        </div>
      {/if}
    </section>
  </div>
{/if}
