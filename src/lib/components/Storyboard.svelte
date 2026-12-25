<script lang="ts">
  import { listen } from "@tauri-apps/api/event";
  import {
    addPage,
    confirmClose,
    deletePage,
    estimateIllustrationJob,
    exportBackup,
    exportEpub,
    exportPdf,
    preflightPdf,
    generatePageTts,
    getBook,
    getStudioConfig,
    movePage,
    listNarrationStatus,
    listOfflineVoices,
    listScenePrompts,
    pickCoverImage,
    pickPageAudio,
    pickPageImage,
    readCoverImage,
    readPageAudio,
    readPageImage,
    removeCoverImage,
    removePageAudio,
    removePageImage,
    reorderPage,
    reviewSceneReferenceBoard,
    savePage,
    savePageAudioBytes,
    saveScenePrompt,
    saveStudioConfig,
    setDirtyState,
    updateBook,
  } from "../api";
  import { toastError, toastSuccess } from "../toast.svelte";
  import {
    AGE_BANDS,
    DEFAULT_AGE_BAND,
    ageBandLabel,
    trimAspectRatio,
    trimLabel,
    COVER_COLORS,
    DEFAULT_COVER_COLOR,
    DEDICATION_MAX_CHARS,
    CREDITS_MAX_CHARS,
    CAPTION_MAX_CHARS,
    FIXED_TRIM_ID,
    IMAGE_ALT_MAX_CHARS,
    PAGE_COUNT_MAX,
    PAGE_COUNT_MIN,
    PAGE_LAYOUTS,
    TRIM_OPTIONS,
    type BookWithPages,
    type FontSize,
    type IllustrationEstimate,
    type IllustrationSettings,
    type ImageFit,
    type OfflineVoice,
    type Page,
    type PageLayout,
    type PageNarrationStatus,
    type PdfPreflightReport,
    type ScenePromptNote,
    type SceneReferenceBoard,
    type TextAlign,
    type UpdateBookInput,
  } from "../types";
  import {
    containsMarkup,
    validateCaption,
    validateUpdateBookInput,
    type UpdateBookErrors,
  } from "../validation";
  import GuidedIntakeModal from "./GuidedIntakeModal.svelte";
  import WysiwygEditor, { type FormatState, type HistoryState } from "./WysiwygEditor.svelte";

  interface Props {
    bookId: string;
    onBack: () => void;
    onRead: () => void;
  }

  const LAYOUT_LABELS: Record<PageLayout, string> = {
    "art-top": "Art Top",
    "side-by-side": "Side-by-Side",
    "full-bleed": "Full-Bleed",
    "text-only": "Text Only",
  };

  const SWATCH_NAMES: Record<string, string> = {
    "#8c3f1d": "Terracotta",
    "#2a5c4f": "Forest Green",
    "#334b76": "Slate Blue",
    "#7a3647": "Plum Berry",
    "#6b5825": "Warm Ochre",
    "#4e3f6b": "Deep Indigo",
  };

  let { bookId, onBack, onRead }: Props = $props();

  let headingEl = $state<HTMLHeadingElement | null>(null);
  let editorRef = $state<WysiwygEditor | null>(null);
  let leaveAlertEl = $state<HTMLDivElement | null>(null);
  let coverTriggerEl = $state<HTMLButtonElement | null>(null);
  let coverTitleEl = $state<HTMLInputElement | null>(null);
  let coverAuthorEl = $state<HTMLInputElement | null>(null);
  let coverAltEl = $state<HTMLInputElement | null>(null);

  let loaded = $state<BookWithPages | null>(null);
  let loadError = $state<string | null>(null);
  let selectedPageId = $state<string | null>(null);

  let draft = $state("");
  let textAlign = $state<TextAlign>("left");
  let fontSize = $state<FontSize>("md");
  let pageLayout = $state<PageLayout>("art-top");
  let imageFit = $state<ImageFit>("contain");
  let imageAlt = $state("");
  let imageCaption = $state("");
  let imageUri = $state<string | null>(null);
  let audioUri = $state<string | null>(null);
  let offlineVoices = $state<OfflineVoice[]>([]);
  let voiceDiscovery = $state<"loading" | "available" | "empty" | "error">("loading");
  let voiceDiscoveryAttempt = $state(0);
  let selectedVoice = $state<string>("");
  let voiceRate = $state<number>(0);
  let narrationStatuses = $state<PageNarrationStatus[]>([]);
  type BuilderTab = "spread" | "studio" | "narration";
  let activeTab = $state<BuilderTab>("spread");
  let tabRefs = $state<Record<BuilderTab, HTMLButtonElement | null>>({
    spread: null,
    studio: null,
    narration: null,
  });
  let showStudioPanel = $derived(activeTab === "studio");
  let studioConfig = $state<IllustrationSettings>({
    enabled: false,
    provider: "disabled",
    model: "",
    character_sheet: "",
    default_rights: "unverified-private",
    content_notice: "",
    updated_at: "0",
  });
  let scenePrompts = $state<ScenePromptNote[]>([]);
  let currentScenePrompt = $state("");
  let studioEstimate = $state<IllustrationEstimate | null>(null);
  let studioBusy = $state(false);
  let studioError = $state<string | null>(null);
  let sceneRefBoard = $state<SceneReferenceBoard | null>(null);
  let isRecording = $state(false);
  let recordSeconds = $state(0);
  let audioBusy = $state(false);
  let mediaRecorder: MediaRecorder | null = null;
  let mediaStream: MediaStream | null = null;
  let recordChunks: Blob[] = [];
  let recordTimer: ReturnType<typeof setInterval> | null = null;
  let recordAborted = false;
  let formatState = $state<FormatState>({ bold: false, italic: false, heading: false });
  let historyState = $state<HistoryState>({ canUndo: false, canRedo: false });

  let fieldError = $state<string | null>(null);
  let altError = $state<string | null>(null);
  let captionError = $state<string | null>(null);
  let justSaved = $state(false);
  let saveResetTimer: ReturnType<typeof setTimeout> | null = null;

  let busy = $state(false);
  let exporting = $state<string | null>(null);
  let confirmingDelete = $state(false);
  let pendingLeaveAction = $state<(() => void) | null>(null);

  // Cover & Book Settings Modal state
  let showCoverModal = $state(false);
  let showIntakeModal = $state(false);
  let showPdfPreflight = $state(false);
  let includePdfBleed = $state(false);
  let pdfPreflight = $state<PdfPreflightReport | null>(null);
  let preflightBusy = $state(false);
  let draggedPageId = $state<string | null>(null);
  let dropTargetPageId = $state<string | null>(null);
  let bookTitle = $state("");
  let bookAuthor = $state("");
  let bookAgeBand = $state<string>(DEFAULT_AGE_BAND);
  let bookTrim = $state<string>(FIXED_TRIM_ID);
  let bookCoverColor = $state<string>(DEFAULT_COVER_COLOR);
  let bookCoverAlt = $state("");
  let bookDedication = $state("");
  let bookCredits = $state("");
  let coverUri = $state<string | null>(null);
  let coverErrors = $state<UpdateBookErrors>({});
  let coverBusy = $state(false);
  let coverSaved = $state(false);

  function syncDraftFromPage(page: Page | null) {
    draft = page?.text ?? "";
    textAlign = page?.text_align ?? "left";
    fontSize = page?.font_size ?? "md";
    pageLayout = page?.layout ?? "art-top";
    imageFit = page?.image_fit ?? "contain";
    imageAlt = page?.image_alt ?? "";
    imageCaption = page?.caption ?? "";
    fieldError = null;
    altError = null;
    captionError = null;
    formatState = { bold: false, italic: false, heading: false };
    historyState = { canUndo: false, canRedo: false };
  }

  function clearJustSaved() {
    justSaved = false;
    if (saveResetTimer) {
      clearTimeout(saveResetTimer);
      saveResetTimer = null;
    }
  }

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
        syncDraftFromPage(first);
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
  let selectedIndex = $derived(
    loaded?.pages.findIndex((p) => p.id === selectedPageId) ?? -1,
  );
  let pageCount = $derived(loaded?.pages.length ?? 0);
  let isSample = $derived(loaded?.book.is_sample ?? false);

  let writtenCount = $derived(
    (loaded?.pages ?? []).filter((p) => p.text.trim().length > 0).length,
  );
  let illustratedCount = $derived(
    (loaded?.pages ?? []).filter((p) => Boolean(p.image_file)).length,
  );
  let narratedCount = $derived(
    narrationStatuses.length > 0
      ? narrationStatuses.filter((s) => s.has_audio).length
      : (loaded?.pages ?? []).filter((p) => Boolean(p.audio_file)).length,
  );
  let currentNarrationStatus = $derived(
    selectedPage
      ? (narrationStatuses.find((s) => s.page_id === selectedPage.id) ?? null)
      : null,
  );
  let progressPct = $derived(
    pageCount > 0 ? Math.round((writtenCount / pageCount) * 100) : 0,
  );

  let isDirty = $derived(
    selectedPage !== null &&
      (draft !== selectedPage.text ||
        textAlign !== selectedPage.text_align ||
        fontSize !== selectedPage.font_size ||
        pageLayout !== selectedPage.layout ||
        imageFit !== (selectedPage.image_fit ?? "contain") ||
        imageAlt !== selectedPage.image_alt ||
        imageCaption !== (selectedPage.caption ?? "")),
  );

  // Clear green "Saved ✓" badge as soon as the user modifies anything.
  $effect(() => {
    if (isDirty && justSaved) {
      clearJustSaved();
    }
  });

  // Load current page's illustration data URI (CSP-safe).
  $effect(() => {
    const book = loaded;
    const page = selectedPage;
    if (!book || !page || !page.image_file) {
      imageUri = null;
      return;
    }
    let active = true;
    readPageImage(book.book.id, page.id)
      .then((uri) => {
        if (active) imageUri = uri;
      })
      .catch(() => {
        if (active) imageUri = null;
      });
    return () => {
      active = false;
    };
  });

  // Load current page's read-aloud narration audio data URI (CSP-safe).
  $effect(() => {
    const book = loaded;
    const page = selectedPage;
    stopRecording(true);
    if (!book || !page || !page.audio_file) {
      audioUri = null;
      return;
    }
    let active = true;
    readPageAudio(book.book.id, page.id)
      .then((uri) => {
        if (active) audioUri = uri;
      })
      .catch(() => {
        if (active) audioUri = null;
      });
    return () => {
      active = false;
    };
  });

  // Always stop microphone tracks on unmount.
  $effect(() => {
    return () => {
      stopRecording(true);
    };
  });

  // Discover local voices; a backend failure is not evidence of zero voices.
  // Each retry owns its response. Unmounted or superseded results are ignored.
  $effect(() => {
    void voiceDiscoveryAttempt;
    let active = true;
    voiceDiscovery = "loading";
    offlineVoices = [];
    Promise.resolve()
      .then(() => listOfflineVoices())
      .then((voices) => {
        if (!active) return;
        if (!Array.isArray(voices)) throw new Error("Invalid voice discovery response");
        offlineVoices = voices;
        if (!voices.some(voice => voice.name === selectedVoice)) {
          selectedVoice = voices[0]?.name ?? "";
        }
        voiceDiscovery = voices.length > 0 ? "available" : "empty";
      })
      .catch(() => {
        if (!active) return;
        offlineVoices = [];
        selectedVoice = "";
        voiceDiscovery = "error";
      });
    return () => {
      active = false;
    };
  });

  async function refreshNarrationStatuses(id: string) {
    try {
      const fn = listNarrationStatus;
      if (typeof fn === "function") {
        narrationStatuses = (await fn(id)) ?? [];
      }
    } catch {
      narrationStatuses = [];
    }
  }

  // Load studio config, scene prompts, and narration status whenever the book changes.
  $effect(() => {
    const book = loaded;
    if (!book) {
      narrationStatuses = [];
      scenePrompts = [];
      return;
    }
    const id = book.book.id;
    let active = true;
    if (typeof listNarrationStatus === "function") {
      listNarrationStatus(id)
        .then((rows) => {
          if (active) narrationStatuses = rows ?? [];
        })
        .catch(() => {
          if (active) narrationStatuses = [];
        });
    }
    if (typeof getStudioConfig === "function") {
      getStudioConfig(id)
        .then((cfg) => {
          if (active && cfg) studioConfig = cfg;
        })
        .catch(() => {});
    }
    if (typeof listScenePrompts === "function") {
      listScenePrompts(id)
        .then((rows) => {
          if (active) scenePrompts = rows ?? [];
        })
        .catch(() => {
          if (active) scenePrompts = [];
        });
    }
    return () => {
      active = false;
    };
  });

  // Sync current page scene prompt & optional isolated-review scene references.
  $effect(() => {
    const book = loaded;
    const page = selectedPage;
    if (!book || !page) {
      currentScenePrompt = "";
      sceneRefBoard = null;
      return;
    }
    const key = `page:${page.id}`;
    currentScenePrompt = scenePrompts.find((n) => n.target_key === key)?.prompt_text ?? "";
    let active = true;
    if (typeof reviewSceneReferenceBoard === "function") {
      reviewSceneReferenceBoard(book.book.id, page.id)
        .then((b) => {
          if (active) sceneRefBoard = b ?? null;
        })
        .catch(() => {
          if (active) sceneRefBoard = null;
        });
    } else {
      sceneRefBoard = null;
    }
    return () => {
      active = false;
    };
  });

  async function handleSaveStudioConfig() {
    if (!loaded || studioBusy || isSample) return;
    studioBusy = true;
    studioError = null;
    studioEstimate = null;
    try {
      const saved = await saveStudioConfig({
        id: loaded.book.id,
        enabled: studioConfig.enabled,
        provider: studioConfig.provider,
        model: studioConfig.model,
        character_sheet: studioConfig.character_sheet,
        default_rights: studioConfig.default_rights,
        content_notice: studioConfig.content_notice,
      });
      studioConfig = saved;
      toastSuccess("Saved art direction & provider settings.");
    } catch (e: unknown) {
      studioError = e instanceof Error ? e.message : String(e);
      toastError(studioError);
    } finally {
      studioBusy = false;
    }
  }

  async function handleSaveScenePrompt() {
    if (!loaded || !selectedPage || studioBusy || isSample) return;
    studioBusy = true;
    studioError = null;
    try {
      const saved = await saveScenePrompt(loaded.book.id, selectedPage.id, currentScenePrompt);
      const rest = scenePrompts.filter((n) => n.target_key !== saved.target_key);
      scenePrompts = saved.prompt_text ? [...rest, saved] : rest;
      toastSuccess(`Saved visual scene note for Page ${selectedPage.position}.`);
    } catch (e: unknown) {
      studioError = e instanceof Error ? e.message : String(e);
      toastError(studioError);
    } finally {
      studioBusy = false;
    }
  }

  async function handlePreviewEstimate() {
    if (!loaded || studioBusy) return;
    studioBusy = true;
    studioError = null;
    try {
      studioEstimate = await estimateIllustrationJob(loaded.book.id, 1);
    } catch (e: unknown) {
      studioEstimate = null;
      studioError = e instanceof Error ? e.message : String(e);
      toastError(studioError);
    } finally {
      studioBusy = false;
    }
  }

  // Load book cover image data URI independently.
  $effect(() => {
    const book = loaded?.book;
    if (!book || !book.cover_image) {
      coverUri = null;
      return;
    }
    let active = true;
    readCoverImage(book.id)
      .then((uri) => {
        if (active) coverUri = uri;
      })
      .catch(() => {
        if (active) coverUri = null;
      });
    return () => {
      active = false;
    };
  });

  // Keep Rust informed of dirty state for native OS window close guard.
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
    if (busy || exporting || coverBusy) return;
    if (isDirty) {
      pendingLeaveAction = action;
      return;
    }
    action();
  }

  function discardAndProceed() {
    syncDraftFromPage(selectedPage);
    clearJustSaved();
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
      const target = loaded?.pages.find((p) => p.id === pageId) ?? null;
      if (!target) return;
      selectedPageId = target.id;
      syncDraftFromPage(target);
      confirmingDelete = false;
      clearJustSaved();
    });
  }

  function goPrev() {
    if (loaded && selectedIndex > 0) {
      selectPage(loaded.pages[selectedIndex - 1].id);
    }
  }

  function goNext() {
    if (loaded && selectedIndex >= 0 && selectedIndex < loaded.pages.length - 1) {
      selectPage(loaded.pages[selectedIndex + 1].id);
    }
  }

  function openCoverModal() {
    if (!loaded || isSample) return;
    bookTitle = loaded.book.title;
    bookAuthor = loaded.book.author;
    bookAgeBand = loaded.book.age_band;
    bookTrim = loaded.book.trim || FIXED_TRIM_ID;
    bookCoverColor = loaded.book.cover_color || DEFAULT_COVER_COLOR;
    bookCoverAlt = loaded.book.cover_alt;
    bookDedication = loaded.book.dedication ?? "";
    bookCredits = loaded.book.credits ?? "";
    coverErrors = {};
    coverSaved = false;
    showCoverModal = true;
    requestAnimationFrame(() => coverTitleEl?.focus());
  }

  function closeCoverModal() {
    if (coverBusy) return;
    showCoverModal = false;
    requestAnimationFrame(() => coverTriggerEl?.focus());
  }

  async function handleSaveCoverSettings(event?: SubmitEvent) {
    event?.preventDefault();
    if (!loaded || isSample || coverBusy) return;
    const input: UpdateBookInput = {
      id: loaded.book.id,
      title: bookTitle.trim(),
      author: bookAuthor.trim(),
      age_band: bookAgeBand,
      trim: bookTrim,
      cover_color: bookCoverColor,
      cover_alt: bookCoverAlt.trim(),
      dedication: bookDedication.trim(),
      credits: bookCredits.trim(),
    };
    const errors = validateUpdateBookInput(input);
    coverErrors = errors;
    if (Object.keys(errors).length > 0) {
      toastError("Please fix the highlighted cover settings before saving.");
      if (errors.title) coverTitleEl?.focus();
      else if (errors.author) coverAuthorEl?.focus();
      else if (errors.cover_alt) coverAltEl?.focus();
      return;
    }

    coverBusy = true;
    try {
      const updated = await updateBook(input);
      loaded = { ...loaded, book: updated };
      bookTitle = updated.title;
      bookAuthor = updated.author;
      bookAgeBand = updated.age_band;
      bookTrim = updated.trim;
      bookCoverColor = updated.cover_color;
      bookCoverAlt = updated.cover_alt;
      bookDedication = updated.dedication ?? "";
      bookCredits = updated.credits ?? "";
      coverSaved = true;
      toastSuccess("Cover and book settings saved.");
    } catch (e: unknown) {
      const msg = e instanceof Error ? e.message : String(e);
      toastError(`Could not save cover settings: ${msg}`);
    } finally {
      coverBusy = false;
    }
  }

  async function handlePickCoverImage() {
    if (!loaded || isSample || coverBusy) return;
    coverBusy = true;
    try {
      const updated = await pickCoverImage(loaded.book.id);
      if (updated) {
        loaded = { ...loaded, book: updated };
        coverUri = await readCoverImage(updated.id);
        toastSuccess("Updated cover image.");
      }
    } catch (e: unknown) {
      toastError(e instanceof Error ? e.message : String(e));
    } finally {
      coverBusy = false;
    }
  }

  async function handleRemoveCoverImage() {
    if (!loaded || isSample || coverBusy || !loaded.book.cover_image) return;
    coverBusy = true;
    try {
      const updated = await removeCoverImage(loaded.book.id);
      loaded = { ...loaded, book: updated };
      coverUri = null;
      toastSuccess("Removed cover image.");
    } catch (e: unknown) {
      toastError(e instanceof Error ? e.message : String(e));
    } finally {
      coverBusy = false;
    }
  }

  async function saveCurrentPage() {
    if (!loaded || !selectedPage || busy || isSample) return;
    fieldError = null;
    altError = null;

    if (!draft.trim()) {
      fieldError = `Page ${selectedPage.position} is empty. Write your story text before saving.`;
      toastError(fieldError);
      editorRef?.focus();
      return;
    }
    if (containsMarkup(draft)) {
      fieldError = "Use plain text (no HTML tags or executable links). Formatting buttons are safe.";
      toastError(fieldError);
      editorRef?.focus();
      return;
    }
    if ([...imageAlt.trim()].length > IMAGE_ALT_MAX_CHARS) {
      altError = `Image description must be ${IMAGE_ALT_MAX_CHARS} characters or fewer.`;
      toastError(altError);
      return;
    }
    if (containsMarkup(imageAlt)) {
      altError = "Image description must be plain text.";
      toastError(altError);
      return;
    }
    const capErr = validateCaption(imageCaption);
    if (capErr) {
      captionError = capErr;
      toastError(capErr);
      return;
    }

    busy = true;
    try {
      const saved = await savePage({
        id: loaded.book.id,
        page_id: selectedPage.id,
        original_text: selectedPage.text,
        text: draft,
        text_align: textAlign,
        font_size: fontSize,
        layout: pageLayout,
        image_alt: imageAlt.trim(),
        caption: imageCaption.trim(),
        image_fit: imageFit,
      });
      const pages = loaded.pages.map((p) => (p.id === saved.id ? saved : p));
      const newWritten = pages.filter((p) => p.text.trim().length > 0).length;
      loaded = {
        book: { ...loaded.book, written_pages: newWritten },
        pages,
      };
      draft = saved.text;
      textAlign = saved.text_align;
      fontSize = saved.font_size;
      pageLayout = saved.layout;
      imageFit = saved.image_fit ?? "contain";
      imageAlt = saved.image_alt;
      imageCaption = saved.caption ?? "";
      justSaved = true;
      if (saveResetTimer) clearTimeout(saveResetTimer);
      saveResetTimer = setTimeout(() => {
        justSaved = false;
      }, 3000);
      void refreshNarrationStatuses(loaded.book.id);
      toastSuccess(`Page ${saved.position} saved.`);
    } catch (e: unknown) {
      const msg = e instanceof Error ? e.message : String(e);
      fieldError = msg;
      toastError(`Could not save Page ${selectedPage.position}: ${msg}`);
    } finally {
      busy = false;
    }
  }

  async function handlePickImage() {
    if (!loaded || !selectedPage || busy || isSample) return;
    busy = true;
    try {
      const updated = await pickPageImage(loaded.book.id, selectedPage.id);
      if (updated) {
        loaded = {
          ...loaded,
          pages: loaded.pages.map((p) => (p.id === updated.id ? updated : p)),
        };
        const uri = await readPageImage(loaded.book.id, updated.id);
        imageUri = uri;
        toastSuccess(`Added illustration to Page ${updated.position}.`);
      }
    } catch (e: unknown) {
      const msg = e instanceof Error ? e.message : String(e);
      toastError(msg);
    } finally {
      busy = false;
    }
  }

  async function handleRemoveImage() {
    if (!loaded || !selectedPage || busy || isSample || !selectedPage.image_file) return;
    busy = true;
    try {
      const updated = await removePageImage(loaded.book.id, selectedPage.id);
      loaded = {
        ...loaded,
        pages: loaded.pages.map((p) => (p.id === updated.id ? updated : p)),
      };
      imageUri = null;
      toastSuccess(`Removed illustration from Page ${updated.position}.`);
    } catch (e: unknown) {
      const msg = e instanceof Error ? e.message : String(e);
      toastError(msg);
    } finally {
      busy = false;
    }
  }

  function formatDuration(secs: number): string {
    const m = Math.floor(secs / 60);
    const s = secs % 60;
    return `${m}:${String(s).padStart(2, "0")}`;
  }

  function stopRecording(discard = false) {
    if (recordTimer) {
      clearInterval(recordTimer);
      recordTimer = null;
    }
    if (discard) {
      recordAborted = true;
    }
    if (mediaRecorder && mediaRecorder.state !== "inactive") {
      try {
        mediaRecorder.stop();
      } catch {
        // Ignore stop errors during teardown.
      }
    }
    if (mediaStream) {
      for (const track of mediaStream.getTracks()) {
        track.stop();
      }
      mediaStream = null;
    }
    isRecording = false;
  }

  function blobToBase64(blob: Blob): Promise<string> {
    return new Promise((resolve, reject) => {
      const reader = new FileReader();
      reader.onload = () => {
        const result = typeof reader.result === "string" ? reader.result : "";
        const comma = result.indexOf(",");
        resolve(comma >= 0 ? result.slice(comma + 1) : result);
      };
      reader.onerror = () => reject(new Error("Could not read recorded audio."));
      reader.readAsDataURL(blob);
    });
  }

  async function handleToggleRecord() {
    if (!loaded || !selectedPage || busy || audioBusy || isSample) return;
    if (isRecording) {
      stopRecording(false);
      return;
    }
    if (
      typeof navigator === "undefined" ||
      !navigator.mediaDevices?.getUserMedia ||
      typeof MediaRecorder === "undefined"
    ) {
      toastError("Microphone recording is not available on this device. Use Import Audio instead.");
      return;
    }
    const targetBookId = loaded.book.id;
    const targetPageId = selectedPage.id;
    const targetPosition = selectedPage.position;
    try {
      const stream = await navigator.mediaDevices.getUserMedia({ audio: true });
      mediaStream = stream;
      recordChunks = [];
      recordAborted = false;
      recordSeconds = 0;

      const preferred = ["audio/webm;codecs=opus", "audio/webm", "audio/ogg;codecs=opus"];
      const mimeType = preferred.find((m) =>
        typeof MediaRecorder.isTypeSupported === "function"
          ? MediaRecorder.isTypeSupported(m)
          : false,
      );
      const recorder = mimeType
        ? new MediaRecorder(stream, { mimeType })
        : new MediaRecorder(stream);
      mediaRecorder = recorder;

      recorder.ondataavailable = (ev: BlobEvent) => {
        if (ev.data && ev.data.size > 0) recordChunks.push(ev.data);
      };
      recorder.onstop = async () => {
        if (mediaStream) {
          for (const track of mediaStream.getTracks()) track.stop();
          mediaStream = null;
        }
        mediaRecorder = null;
        isRecording = false;
        if (recordTimer) {
          clearInterval(recordTimer);
          recordTimer = null;
        }
        if (recordAborted || recordChunks.length === 0) {
          recordChunks = [];
          return;
        }
        const blob = new Blob(recordChunks, {
          type: recorder.mimeType || mimeType || "audio/webm",
        });
        recordChunks = [];
        audioBusy = true;
        try {
          const b64 = await blobToBase64(blob);
          const updated = await savePageAudioBytes(targetBookId, targetPageId, b64);
          if (loaded && loaded.book.id === targetBookId) {
            loaded = {
              ...loaded,
              pages: loaded.pages.map((p) => (p.id === updated.id ? updated : p)),
            };
            void refreshNarrationStatuses(targetBookId);
          }
          if (selectedPageId === targetPageId && loaded?.book.id === targetBookId) {
            const nextUri = await readPageAudio(targetBookId, targetPageId);
            if (selectedPageId === targetPageId && loaded?.book.id === targetBookId) {
              audioUri = nextUri;
            }
          }
          toastSuccess(`Saved narration for Page ${targetPosition}.`);
        } catch (e: unknown) {
          toastError(e instanceof Error ? e.message : String(e));
        } finally {
          audioBusy = false;
        }
      };

      recorder.start();
      isRecording = true;
      recordTimer = setInterval(() => {
        recordSeconds += 1;
      }, 1000);
    } catch {
      stopRecording(true);
      toastError("Microphone access denied or unavailable. Use Import Audio instead.");
    }
  }

  async function handlePickAudio() {
    if (!loaded || !selectedPage || busy || audioBusy || isSample) return;
    audioBusy = true;
    try {
      const updated = await pickPageAudio(loaded.book.id, selectedPage.id);
      if (updated) {
        loaded = {
          ...loaded,
          pages: loaded.pages.map((p) => (p.id === updated.id ? updated : p)),
        };
        audioUri = await readPageAudio(loaded.book.id, updated.id);
        void refreshNarrationStatuses(loaded.book.id);
        toastSuccess(`Added narration audio to Page ${updated.position}.`);
      }
    } catch (e: unknown) {
      toastError(e instanceof Error ? e.message : String(e));
    } finally {
      audioBusy = false;
    }
  }

  async function handleRemoveAudio() {
    if (!loaded || !selectedPage || busy || audioBusy || isSample || !selectedPage.audio_file) {
      return;
    }
    audioBusy = true;
    try {
      const updated = await removePageAudio(loaded.book.id, selectedPage.id);
      loaded = {
        ...loaded,
        pages: loaded.pages.map((p) => (p.id === updated.id ? updated : p)),
      };
      audioUri = null;
      void refreshNarrationStatuses(loaded.book.id);
      toastSuccess(`Removed narration audio from Page ${updated.position}.`);
    } catch (e: unknown) {
      toastError(e instanceof Error ? e.message : String(e));
    } finally {
      audioBusy = false;
    }
  }

  async function handleGenerateVoice() {
    if (!loaded || !selectedPage || busy || audioBusy || isRecording || isSample) return;
    if (isDirty) {
      toastError("Save your page text first before generating narration.");
      return;
    }
    if (!selectedPage.text.trim()) {
      toastError(`Page ${selectedPage.position} is empty. Write and save story text first.`);
      return;
    }
    const targetBookId = loaded.book.id;
    const targetPageId = selectedPage.id;
    audioBusy = true;
    try {
      const updated = await generatePageTts(
        targetBookId,
        targetPageId,
        selectedVoice || null,
        voiceRate,
      );
      if (loaded && loaded.book.id === targetBookId) {
        loaded = {
          ...loaded,
          pages: loaded.pages.map((p) => (p.id === updated.id ? updated : p)),
        };
        void refreshNarrationStatuses(targetBookId);
      }
      if (selectedPageId === targetPageId && loaded?.book.id === targetBookId) {
        const nextUri = await readPageAudio(targetBookId, updated.id);
        if (selectedPageId === targetPageId && loaded?.book.id === targetBookId) {
          audioUri = nextUri;
        }
      }
      toastSuccess(`Generated offline narration for Page ${updated.position}.`);
    } catch (e: unknown) {
      toastError(e instanceof Error ? e.message : String(e));
    } finally {
      audioBusy = false;
    }
  }

  async function handleAddPage() {
    if (!loaded || busy || isSample || pageCount >= PAGE_COUNT_MAX) return;
    guardNavigation(async () => {
      if (!loaded) return;
      busy = true;
      try {
        const updated = await addPage(loaded.book.id);
        loaded = updated;
        const added = updated.pages[updated.pages.length - 1] ?? null;
        selectedPageId = added?.id ?? null;
        syncDraftFromPage(added);
        clearJustSaved();
        toastSuccess(`Added Page ${updated.pages.length}.`);
      } catch (e: unknown) {
        toastError(e instanceof Error ? e.message : String(e));
      } finally {
        busy = false;
      }
    });
  }

  async function handleReorder(direction: "up" | "down") {
    if (!loaded || !selectedPage || busy || isSample) return;
    const pid = selectedPage.id;
    guardNavigation(async () => {
      if (!loaded) return;
      busy = true;
      try {
        const updated = await reorderPage(loaded.book.id, pid, direction);
        loaded = updated;
        const cur = updated.pages.find((p) => p.id === pid) ?? null;
        syncDraftFromPage(cur);
        toastSuccess(direction === "up" ? "Moved page left." : "Moved page right.");
      } catch (e: unknown) {
        toastError(e instanceof Error ? e.message : String(e));
      } finally {
        busy = false;
      }
    });
  }

  async function handleMovePage(pageId: string, targetPosition: number) {
    if (!loaded || busy || isSample) return;
    guardNavigation(async () => {
      if (!loaded) return;
      busy = true;
      try {
        const updated = await movePage(loaded.book.id, pageId, targetPosition);
        loaded = updated;
        selectedPageId = pageId;
        const cur = updated.pages.find((p) => p.id === pageId) ?? null;
        syncDraftFromPage(cur);
        toastSuccess(`Moved to Page ${targetPosition}.`);
      } catch (e: unknown) {
        toastError(e instanceof Error ? e.message : String(e));
      } finally {
        busy = false;
      }
    });
  }

  function handleIntakeUpdated(updated: BookWithPages) {
    loaded = updated;
    const keep =
      updated.pages.find((p) => p.id === selectedPageId) ?? updated.pages[0] ?? null;
    selectedPageId = keep?.id ?? null;
    syncDraftFromPage(keep);
  }

  function handleDeletePage() {
    if (!loaded || !selectedPage || busy || isSample || pageCount <= PAGE_COUNT_MIN) return;
    const pid = selectedPage.id;
    guardNavigation(async () => {
      if (!loaded) return;
      confirmingDelete = false;
      busy = true;
      try {
        const updated = await deletePage(loaded.book.id, pid);
        loaded = updated;
        const nextSelected =
          updated.pages[Math.min(selectedIndex, updated.pages.length - 1)] ??
          updated.pages[0] ??
          null;
        selectedPageId = nextSelected?.id ?? null;
        syncDraftFromPage(nextSelected);
        clearJustSaved();
        toastSuccess("Page deleted.");
      } catch (e: unknown) {
        toastError(e instanceof Error ? e.message : String(e));
      } finally {
        busy = false;
      }
    });
  }

  async function runPdfPreflight(includeBleed: boolean) {
    if (!loaded) return;
    includePdfBleed = includeBleed;
    preflightBusy = true;
    try {
      pdfPreflight = await preflightPdf(loaded.book.id, includeBleed);
    } catch (e: unknown) {
      const msg = e instanceof Error ? e.message : String(e);
      pdfPreflight = null;
      fieldError = msg;
      toastError(msg);
    } finally {
      preflightBusy = false;
    }
  }

  function jumpToPreflightPage(position: number) {
    if (!loaded) return;
    const target = loaded.pages.find((p) => p.position === position);
    if (!target) return;
    selectedPageId = target.id;
    syncDraftFromPage(target);
    requestAnimationFrame(() => editorRef?.focus());
  }

  async function confirmSavePdf() {
    if (!loaded || busy || exporting || preflightBusy || !pdfPreflight?.ok_to_export) return;
    exporting = "pdf";
    try {
      const fileName = await exportPdf(loaded.book.id, includePdfBleed);
      if (fileName) {
        showPdfPreflight = false;
        toastSuccess(`Exported PDF: ${fileName}`);
      }
    } catch (e: unknown) {
      const msg = e instanceof Error ? e.message : String(e);
      fieldError = msg;
      toastError(msg);
    } finally {
      exporting = null;
    }
  }

  async function handleExport(kind: "pdf" | "epub" | "backup") {
    if (!loaded || busy || exporting) return;
    if (isDirty) {
      fieldError = "Save or discard your changes on this page before exporting.";
      toastError(fieldError);
      return;
    }
    const firstBlank = loaded.pages.find((p) => p.text.trim().length === 0);
    if (firstBlank) {
      selectedPageId = firstBlank.id;
      syncDraftFromPage(firstBlank);
      fieldError = `Page ${firstBlank.position} is empty. Write story text before exporting.`;
      toastError(fieldError);
      requestAnimationFrame(() => editorRef?.focus());
      return;
    }

    if (kind === "pdf") {
      showPdfPreflight = true;
      await runPdfPreflight(includePdfBleed);
      return;
    }

    exporting = kind;
    try {
      const fileName =
        kind === "epub"
          ? await exportEpub(loaded.book.id)
          : await exportBackup(loaded.book.id);
      if (fileName) {
        const label = kind === "backup" ? "BACKUP" : kind.toUpperCase();
        const suffix =
          kind === "backup"
            ? " (excludes studio settings, scene references, artwork provenance & narration metadata)"
            : "";
        toastSuccess(`Exported ${label}: ${fileName}${suffix}`);
      }
    } catch (e: unknown) {
      const msg = e instanceof Error ? e.message : String(e);
      fieldError = msg;
      toastError(msg);
    } finally {
      exporting = null;
    }
  }

  const BUILDER_TABS: BuilderTab[] = ["spread", "studio", "narration"];

  function setBuilderTab(next: BuilderTab, focusTab = false) {
    activeTab = next;
    if (focusTab) {
      requestAnimationFrame(() => tabRefs[next]?.focus());
    }
  }

  function handleToolTabKeydown(event: KeyboardEvent, current: BuilderTab) {
    const idx = BUILDER_TABS.indexOf(current);
    if (idx < 0) return;
    let next: BuilderTab | null = null;
    if (event.key === "ArrowRight") next = BUILDER_TABS[(idx + 1) % BUILDER_TABS.length];
    else if (event.key === "ArrowLeft") next = BUILDER_TABS[(idx - 1 + BUILDER_TABS.length) % BUILDER_TABS.length];
    else if (event.key === "Home") next = BUILDER_TABS[0];
    else if (event.key === "End") next = BUILDER_TABS[BUILDER_TABS.length - 1];
    if (next) {
      event.preventDefault();
      setBuilderTab(next, true);
    }
  }

  function handlePageChipKeydown(event: KeyboardEvent, idx: number) {
    if (!loaded || loaded.pages.length === 0) return;
    let targetIdx: number | null = null;
    if (event.key === "ArrowRight") targetIdx = Math.min(loaded.pages.length - 1, idx + 1);
    else if (event.key === "ArrowLeft") targetIdx = Math.max(0, idx - 1);
    else if (event.key === "Home") targetIdx = 0;
    else if (event.key === "End") targetIdx = loaded.pages.length - 1;
    if (targetIdx !== null && targetIdx !== idx) {
      event.preventDefault();
      selectPage(loaded.pages[targetIdx].id);
    }
  }

  function handleKeydown(event: KeyboardEvent) {
    if ((event.ctrlKey || event.metaKey) && event.key.toLowerCase() === "s") {
      event.preventDefault();
      if (showIntakeModal) {
        return;
      }
      if (showCoverModal) {
        void handleSaveCoverSettings();
      } else {
        void saveCurrentPage();
      }
      return;
    }
    if (event.altKey && !event.ctrlKey && !event.metaKey && !showIntakeModal && !showCoverModal) {
      if (event.key === "ArrowRight") {
        event.preventDefault();
        goNext();
        return;
      }
      if (event.key === "ArrowLeft") {
        event.preventDefault();
        goPrev();
        return;
      }
      if (event.key === "1") {
        event.preventDefault();
        setBuilderTab("spread", true);
        return;
      }
      if (event.key === "2") {
        event.preventDefault();
        setBuilderTab("studio", true);
        return;
      }
      if (event.key === "3") {
        event.preventDefault();
        setBuilderTab("narration", true);
        return;
      }
    }
    if (event.key !== "Escape" || event.defaultPrevented) return;
    if (showPdfPreflight) {
      showPdfPreflight = false;
      return;
    }
    if (showIntakeModal) {
      showIntakeModal = false;
      return;
    }
    if (showCoverModal) {
      closeCoverModal();
      return;
    }
    if (pendingLeaveAction) {
      cancelLeave();
      return;
    }
    if (activeTab !== "spread") {
      setBuilderTab("spread", true);
      return;
    }
    guardNavigation(onBack);
  }
</script>

<svelte:window onbeforeunload={handleBeforeUnload} onkeydown={handleKeydown} />

<div class="builder-shell">
  <!-- Zone 1: Top Studio Bar with progress indicator, cover settings & exporters -->
  <header class="builder-topbar">
    <div class="builder-topbar-left">
      <button
        type="button"
        class="btn btn-secondary btn-compact"
        onclick={() => guardNavigation(onBack)}
        disabled={busy || exporting !== null || coverBusy}
      >
        &larr; Library
      </button>
      {#if loaded}
        <span
          class="topbar-cover-swatch"
          style={`background: ${loaded.book.cover_color}`}
          aria-hidden="true"
        ></span>
        <h2 class="builder-title" tabindex="-1" bind:this={headingEl}>
          {loaded.book.title}
        </h2>
      {/if}
    </div>

    {#if loaded}
      <div class="builder-progress">
        <div
          class="progress-track"
          role="progressbar"
          aria-valuenow={writtenCount}
          aria-valuemin={0}
          aria-valuemax={pageCount}
          aria-label="Book completion progress"
        >
          <div
            class="progress-fill"
            class:is-complete={progressPct === 100}
            style={`width: ${progressPct}%`}
          ></div>
        </div>
        <div class="progress-metrics">
          <span class="progress-label">
            {writtenCount}/{pageCount} pages ({progressPct}%)
          </span>
          <span class="progress-pill" aria-label={`${illustratedCount} of ${pageCount} pages illustrated`}>
            {illustratedCount}/{pageCount} art
          </span>
          <span class="progress-pill" aria-label={`${narratedCount} of ${pageCount} pages narrated`}>
            {narratedCount}/{pageCount} audio
          </span>
          {#if currentNarrationStatus?.freshness === "unverified"}
            <button
              type="button"
              class="progress-pill progress-pill-warn"
              onclick={() => setBuilderTab("narration", true)}
            >
              ! Unverified audio
            </button>
          {:else if currentNarrationStatus?.is_stale}
            <button
              type="button"
              class="progress-pill progress-pill-warn"
              onclick={() => setBuilderTab("narration", true)}
            >
              ! Stale audio
            </button>
          {/if}
        </div>
      </div>

      <div class="builder-topbar-actions">
        {#if !isSample}
          <button
            type="button"
            class="btn btn-secondary btn-compact"
            onclick={() => guardNavigation(() => (showIntakeModal = true))}
            disabled={busy || exporting !== null || coverBusy}
          >
            Import Story &amp; Art
          </button>
          <button
            bind:this={coverTriggerEl}
            type="button"
            class="btn btn-secondary btn-compact"
            onclick={openCoverModal}
            disabled={busy || exporting !== null || coverBusy}
          >
            Cover &amp; Settings
          </button>
        {/if}
        <button
          type="button"
          class="btn btn-secondary btn-compact"
          onclick={() => guardNavigation(onRead)}
          disabled={busy || exporting !== null || coverBusy}
        >
          Read
        </button>
        <button
          type="button"
          class="btn btn-secondary btn-compact"
          onclick={() => handleExport("pdf")}
          disabled={busy || exporting !== null || pageCount === 0}
        >
          {exporting === "pdf" ? "Exporting…" : "Export PDF"}
        </button>
        <button
          type="button"
          class="btn btn-secondary btn-compact"
          onclick={() => handleExport("epub")}
          disabled={busy || exporting !== null || pageCount === 0}
        >
          {exporting === "epub" ? "Exporting…" : "Export EPUB"}
        </button>
        <button
          type="button"
          class="btn btn-secondary btn-compact"
          onclick={() => handleExport("backup")}
          disabled={busy || exporting !== null || pageCount === 0}
          title="Export .pagemaster backup (book, media & private notes; excludes studio settings, scene references, artwork provenance & narration metadata)"
        >
          {exporting === "backup" ? "…" : "Backup"}
        </button>
      </div>
    {/if}
  </header>

  {#if showPdfPreflight && loaded}
    <div
      class="pdf-preflight-bar"
      role="region"
      aria-label="Print PDF Preflight"
    >
      <div class="preflight-header">
        <div>
          <strong>Print PDF Preflight</strong>
          <span class="preflight-meta">
            {trimLabel(loaded.book.trim)} &middot; Safe margin 0.75 in
          </span>
        </div>
        <label class="preflight-bleed-toggle">
          <input
            type="checkbox"
            checked={includePdfBleed}
            disabled={preflightBusy || exporting !== null}
            onchange={(e) => runPdfPreflight((e.currentTarget as HTMLInputElement).checked)}
          />
          <span>Include 0.125 in print bleed</span>
        </label>
      </div>

      {#if preflightBusy}
        <p class="preflight-status">Checking text overflow, margins, and image DPI&hellip;</p>
      {:else if pdfPreflight}
        {#if pdfPreflight.overflow_errors.length > 0}
          <ul class="preflight-list preflight-errors" role="alert">
            {#each pdfPreflight.overflow_errors as issue}
              <li>
                <span>{issue.message}</span>
                {#if issue.page_position !== null}
                  <button
                    type="button"
                    class="btn btn-secondary btn-compact"
                    onclick={() => jumpToPreflightPage(issue.page_position!)}
                  >
                    Go to Page {issue.page_position}
                  </button>
                {/if}
              </li>
            {/each}
          </ul>
        {/if}

        {#if pdfPreflight.warnings.length > 0}
          <ul class="preflight-list preflight-warnings">
            {#each pdfPreflight.warnings as warn}
              <li>{warn.message}</li>
            {/each}
          </ul>
        {:else if pdfPreflight.ok_to_export}
          <p class="preflight-status preflight-ok">
            Ready for print (300 DPI &amp; margins checked)
          </p>
        {/if}
      {/if}

      <div class="preflight-actions">
        <button
          type="button"
          class="btn btn-primary btn-compact"
          onclick={confirmSavePdf}
          disabled={!pdfPreflight?.ok_to_export || exporting !== null || preflightBusy}
        >
          {exporting === "pdf" ? "Exporting…" : "Save Print PDF"}
        </button>
        <button
          type="button"
          class="btn btn-secondary btn-compact"
          onclick={() => (showPdfPreflight = false)}
          disabled={exporting !== null}
        >
          Close
        </button>
      </div>
    </div>
  {/if}

  {#if pendingLeaveAction}
    <div
      class="status status-error builder-banner"
      role="alert"
      tabindex="-1"
      bind:this={leaveAlertEl}
    >
      <p><strong>Unsaved changes on Page {selectedPage?.position}.</strong></p>
      <div class="form-actions">
        <button type="button" class="btn btn-danger btn-compact" onclick={discardAndProceed}>
          Discard &amp; continue
        </button>
        <button type="button" class="btn btn-secondary btn-compact" onclick={cancelLeave}>
          Keep editing
        </button>
      </div>
    </div>
  {/if}

  {#if loadError}
    <div class="status status-error" role="alert">
      <p><strong>Could not open book builder.</strong> {loadError}</p>
    </div>
  {:else if !loaded}
    <p class="builder-loading">Loading book builder&hellip;</p>
  {:else if isSample}
    <div class="status" role="status">
      <p>The sample book is read-only. Create a new book to edit pages, add art, and export.</p>
      <button type="button" class="btn btn-primary" onclick={onRead}>Open Reader</button>
    </div>
  {:else if selectedPage}
    <!-- Compact Workspace Tool Tabs (fixed 48px row, zero vertical bloat) -->
    <div class="builder-tool-tabs" role="tablist" aria-label="Builder workspace tools">
      <button
        id="builder-tab-spread"
        bind:this={tabRefs.spread}
        type="button"
        role="tab"
        aria-selected={activeTab === "spread"}
        aria-controls="builder-panel-spread"
        tabindex={activeTab === "spread" ? 0 : -1}
        class="builder-tab-btn"
        class:is-active={activeTab === "spread"}
        onclick={() => setBuilderTab("spread")}
        onkeydown={(e) => handleToolTabKeydown(e, "spread")}
      >
        Write &amp; Spread
        {#if isDirty}
          <span class="tab-badge tab-badge-warn" aria-label="Unsaved changes">*</span>
        {/if}
      </button>
      <button
        id="builder-tab-studio"
        bind:this={tabRefs.studio}
        type="button"
        role="tab"
        aria-selected={activeTab === "studio"}
        aria-controls="builder-panel-studio"
        tabindex={activeTab === "studio" ? 0 : -1}
        class="builder-tab-btn"
        class:is-active={activeTab === "studio"}
        onclick={() => setBuilderTab("studio")}
        onkeydown={(e) => handleToolTabKeydown(e, "studio")}
      >
        Scene &amp; Studio
        {#if sceneRefBoard && sceneRefBoard.slots.length > 0}
          <span class="tab-badge">{sceneRefBoard.slots.length}</span>
        {/if}
      </button>
      <button
        id="builder-tab-narration"
        bind:this={tabRefs.narration}
        type="button"
        role="tab"
        aria-selected={activeTab === "narration"}
        aria-controls="builder-panel-narration"
        tabindex={activeTab === "narration" ? 0 : -1}
        class="builder-tab-btn"
        class:is-active={activeTab === "narration"}
        onclick={() => setBuilderTab("narration")}
        onkeydown={(e) => handleToolTabKeydown(e, "narration")}
      >
        Narration
        <span class="tab-badge">{narratedCount}/{pageCount}</span>
        {#if currentNarrationStatus?.freshness === "unverified" || currentNarrationStatus?.is_stale}
          <span class="tab-badge tab-badge-warn" aria-label="Needs narration review">!</span>
        {/if}
      </button>
    </div>

    <!-- Zone 2A: Viewport-locked Book Spread (4 live layouts) -->
    <div
      id="builder-panel-spread"
      role="tabpanel"
      aria-labelledby="builder-tab-spread"
      hidden={activeTab !== "spread"}
      class="builder-tabpanel"
    >
    <div class={`builder-spread layout-${pageLayout}`}>
      <!-- Illustration Panel -->
      <section class="spread-pane art-pane" aria-label="Page illustration">
        <div class="pane-header">
          <span class="pane-label">Page {selectedPage.position} Illustration</span>
          <div class="pane-actions">
            <button
              type="button"
              class="btn btn-secondary btn-compact"
              class:is-pressed={showStudioPanel}
              aria-expanded={showStudioPanel}
              onclick={() => (activeTab = activeTab === "studio" ? "spread" : "studio")}
              disabled={busy}
            >
              Art Direction &amp; Provider
            </button>
            <button
              type="button"
              class="btn btn-secondary btn-compact"
              onclick={handlePickImage}
              disabled={busy}
            >
              {imageUri ? "Replace" : "+ Add image"}
            </button>
            {#if imageUri}
              <div class="view-toggle" role="group" aria-label="Image fit">
                <button
                  type="button"
                  class="btn btn-secondary btn-compact"
                  class:is-pressed={imageFit === "contain"}
                  aria-pressed={imageFit === "contain"}
                  onclick={() => (imageFit = "contain")}
                  disabled={busy}
                >
                  Fit
                </button>
                <button
                  type="button"
                  class="btn btn-secondary btn-compact"
                  class:is-pressed={imageFit === "cover"}
                  aria-pressed={imageFit === "cover"}
                  onclick={() => (imageFit = "cover")}
                  disabled={busy}
                >
                  Fill
                </button>
              </div>
              <button
                type="button"
                class="btn btn-danger btn-compact"
                onclick={handleRemoveImage}
                disabled={busy}
              >
                Remove
              </button>
            {/if}
          </div>
        </div>

        <div class="art-frame">
          {#if imageUri}
            <img
              src={imageUri}
              class={imageFit === "cover" ? "fit-cover" : "fit-contain"}
              alt={imageAlt || `Page ${selectedPage.position} illustration`}
            />
          {:else}
            <button type="button" class="art-placeholder" onclick={handlePickImage} disabled={busy}>
              <span class="art-placeholder-title">Add an illustration</span>
              <span class="art-placeholder-hint">PNG, JPG, or WebP &middot; stays local on this PC</span>
            </button>
          {/if}
        </div>

        <div class="art-meta-fields" role="group" aria-label="Illustration descriptions">
          <div class="alt-field">
            <label for="page-image-alt">Image description (alt text)</label>
            <input
              id="page-image-alt"
              type="text"
              bind:value={imageAlt}
              disabled={busy}
              placeholder="Describe this picture for screen readers"
              aria-invalid={altError ? "true" : undefined}
              aria-describedby={altError ? "alt-error" : undefined}
              oninput={() => (altError = null)}
            />
            {#if altError}
              <p class="field-error-text" id="alt-error" role="alert">{altError}</p>
            {/if}
          </div>

          <div class="alt-field">
            <label for="page-caption">Visible caption (optional)</label>
            <input
              id="page-caption"
              type="text"
              maxlength={CAPTION_MAX_CHARS}
              bind:value={imageCaption}
              disabled={busy}
              placeholder="Printed below the illustration (separate from alt text)"
              aria-invalid={captionError ? "true" : undefined}
              aria-describedby={captionError ? "caption-error" : undefined}
              oninput={() => (captionError = null)}
            />
            {#if captionError}
              <p class="field-error-text" id="caption-error" role="alert">{captionError}</p>
            {/if}
          </div>
        </div>

        {#if sceneRefBoard && sceneRefBoard.slots.length > 0}
          <div class="scene-ref-strip" role="region" aria-label="Attached scene references">
            <span>References:</span>
            {#each sceneRefBoard.slots as slot (slot.role)}
              <span class="scene-ref-pill">{slot.role}: {slot.label}</span>
            {/each}
          </div>
        {/if}
      </section>

      <!-- Formatted WYSIWYG Story Editor Panel -->
      <section class="spread-pane text-pane" aria-label="Page story editor">
        <div class="format-toolbar" role="toolbar" aria-label="Text formatting and layout">
          <div class="tool-group" role="group" aria-label="History">
            <button
              type="button"
              class="tool-btn tool-btn-icon"
              onmousedown={(e) => e.preventDefault()}
              onclick={() => editorRef?.undo()}
              title="Undo (Ctrl+Z)"
              aria-label="Undo"
              disabled={busy || !historyState.canUndo}
            >
              &#8630;
            </button>
            <button
              type="button"
              class="tool-btn tool-btn-icon"
              onmousedown={(e) => e.preventDefault()}
              onclick={() => editorRef?.redo()}
              title="Redo (Ctrl+Y)"
              aria-label="Redo"
              disabled={busy || !historyState.canRedo}
            >
              &#8631;
            </button>
          </div>

          <div class="tool-group">
            <button
              type="button"
              class="tool-btn"
              class:is-active={formatState.bold}
              aria-pressed={formatState.bold}
              onmousedown={(e) => e.preventDefault()}
              onclick={() => editorRef?.toggleBold()}
              title="Bold"
              aria-label="Bold"
              disabled={busy}
            >
              <strong>B</strong>
            </button>
            <button
              type="button"
              class="tool-btn"
              class:is-active={formatState.italic}
              aria-pressed={formatState.italic}
              onmousedown={(e) => e.preventDefault()}
              onclick={() => editorRef?.toggleItalic()}
              title="Italic"
              aria-label="Italic"
              disabled={busy}
            >
              <em>I</em>
            </button>
            <button
              type="button"
              class="tool-btn"
              class:is-active={formatState.heading}
              aria-pressed={formatState.heading}
              onmousedown={(e) => e.preventDefault()}
              onclick={() => editorRef?.toggleHeading()}
              title="Heading"
              aria-label="Toggle heading"
              disabled={busy}
            >
              H
            </button>
          </div>

          <div class="tool-group" role="group" aria-label="Font size">
            <span class="tool-caption" aria-hidden="true">Size</span>
            {#each ["sm", "md", "lg"] as size (size)}
              <button
                type="button"
                class="tool-btn"
                class:is-active={fontSize === size}
                aria-pressed={fontSize === size}
                onmousedown={(e) => e.preventDefault()}
                onclick={() => (fontSize = size as FontSize)}
                title={`Text size: ${size.toUpperCase()}`}
                disabled={busy}
              >
                {size === "sm" ? "S" : size === "md" ? "M" : "L"}
              </button>
            {/each}
          </div>

          <div class="tool-group" role="group" aria-label="Text alignment">
            <span class="tool-caption" aria-hidden="true">Align</span>
            {#each ["left", "center", "right"] as align (align)}
              <button
                type="button"
                class="tool-btn"
                class:is-active={textAlign === align}
                aria-pressed={textAlign === align}
                onmousedown={(e) => e.preventDefault()}
                onclick={() => (textAlign = align as TextAlign)}
                title={`Align ${align}`}
                disabled={busy}
              >
                {align === "left" ? "L" : align === "center" ? "C" : "R"}
              </button>
            {/each}
          </div>

          <div class="tool-group layout-control">
            <label for="page-layout">Layout</label>
            <select
              id="page-layout"
              class="layout-select"
              bind:value={pageLayout}
              disabled={busy}
              aria-label="Page layout"
            >
              {#each PAGE_LAYOUTS as layoutOption (layoutOption)}
                <option value={layoutOption}>{LAYOUT_LABELS[layoutOption]}</option>
              {/each}
            </select>
          </div>
        </div>

        <div class="editor-body">
          <WysiwygEditor
            bind:this={editorRef}
            id="storyboard-draft"
            pageId={selectedPage.id}
            value={draft}
            className={`align-${textAlign} size-${fontSize}`}
            invalid={fieldError !== null}
            disabled={busy}
            placeholder={`Write Page ${selectedPage.position} here… (Ctrl+S to save)`}
            ariaLabel={`Page ${selectedPage.position} story text`}
            ariaDescribedby={fieldError ? "story-field-error" : undefined}
            onChange={(nextValue) => {
              draft = nextValue;
              if (fieldError && nextValue.trim()) fieldError = null;
            }}
            onFormatState={(state) => (formatState = state)}
            onHistoryState={(state) => (historyState = state)}
          />
        </div>

        {#if fieldError}
          <p class="field-error-text" id="story-field-error" role="alert">{fieldError}</p>
        {/if}

        <div class="editor-footer">
          <span class="save-hint">
            {#if isDirty}
              <span class="dot dot-dirty" aria-hidden="true"></span> Unsaved changes
            {:else if justSaved}
              <span class="dot dot-saved" aria-hidden="true"></span> Saved to this computer
            {:else if draft.trim()}
              <span class="dot dot-saved" aria-hidden="true"></span> Up to date
            {:else}
              <span class="dot dot-empty" aria-hidden="true"></span> Empty page
            {/if}
          </span>
          <div class="form-actions">
            {#if isDirty}
              <button
                type="button"
                class="btn btn-secondary btn-compact"
                onclick={() => syncDraftFromPage(selectedPage)}
                disabled={busy}
              >
                Discard
              </button>
            {/if}
            <button
              type="button"
              class="btn btn-compact"
              class:btn-primary={!justSaved || isDirty}
              class:btn-saved={justSaved && !isDirty}
              onclick={saveCurrentPage}
              disabled={busy}
            >
              {#if busy}
                Saving…
              {:else if justSaved && !isDirty}
                Saved &#10003;
              {:else}
                Save page
              {/if}
            </button>
          </div>
        </div>
      </section>
    </div>

    </div>

    <!-- Zone 2B: Bounded Scene, Character & Optional Provider Panel -->
    <div
      id="builder-panel-studio"
      role="tabpanel"
      aria-labelledby="builder-tab-studio"
      hidden={activeTab !== "studio"}
      class="builder-tabpanel builder-tabpanel-scroll"
    >
      <section class="studio-panel" aria-label="Art Direction and Provider Settings">
        <div class="pane-header">
          <span class="pane-label">Art Direction &amp; Optional Illustration Provider</span>
          <button
            type="button"
            class="btn btn-secondary btn-compact"
            onclick={() => (activeTab = "spread")}
          >
            Hide
          </button>
        </div>

        <p class="narration-disclosure">
          Story text is always human-authored and never sent or rewritten. Offline local image import works with generation disabled.
        </p>

        {#if studioError}
          <p class="field-error-text" role="alert">{studioError}</p>
        {/if}

        <div class="field">
          <label for="page-scene-prompt">Page {selectedPage.position} visual scene note (reference only)</label>
          <textarea
            id="page-scene-prompt"
            class="quiet-notes-input"
            rows="2"
            maxlength={1000}
            bind:value={currentScenePrompt}
            disabled={studioBusy}
            placeholder="Lighting, setting, props, character pose (never changes story text)"
          ></textarea>
          <div class="form-actions">
            <button
              type="button"
              class="btn btn-secondary btn-compact"
              onclick={handleSaveScenePrompt}
              disabled={studioBusy}
            >
              Save scene note
            </button>
          </div>
        </div>

        <div class="studio-panel-grid">
          <label class="preflight-bleed-toggle">
            <input
              type="checkbox"
              bind:checked={studioConfig.enabled}
              disabled={studioBusy}
            />
            <span>Enable optional illustration provider (default off)</span>
          </label>
          <div class="field">
            <label for="studio-provider">Provider</label>
            <select
              id="studio-provider"
              class="layout-select"
              bind:value={studioConfig.provider}
              disabled={studioBusy}
            >
              <option value="disabled">Disabled (offline import only)</option>
              <option value="local-deterministic-preview">Local Deterministic Preview ($0.00 offline)</option>
              <option value="user-byok-fenced">External Cloud Provider (Fenced — owner key pending)</option>
            </select>
          </div>
          <div class="field">
            <label for="studio-model">Model label</label>
            <input
              id="studio-model"
              type="text"
              maxlength={120}
              bind:value={studioConfig.model}
              disabled={studioBusy}
              placeholder="e.g. deterministic-preview-v1"
            />
          </div>
          <div class="field">
            <label for="studio-rights">Default rights classification</label>
            <select
              id="studio-rights"
              class="layout-select"
              bind:value={studioConfig.default_rights}
              disabled={studioBusy}
            >
              <option value="unverified-private">Unverified / private (default)</option>
              <option value="author-original">Author original</option>
              <option value="licensed-asset">Licensed asset</option>
              <option value="ai-assisted-owner-consent">AI-assisted (owner consent)</option>
              <option value="legacy-private-sample-unverified">Legacy private sample (unverified)</option>
              <option value="synthetic-preview-not-for-publication">Synthetic preview (not for publication)</option>
            </select>
          </div>
        </div>

        <div class="studio-panel-grid">
          <div class="field">
            <label for="studio-characters">Shared character &amp; style notes</label>
            <textarea
              id="studio-characters"
              class="quiet-notes-input"
              rows="2"
              maxlength={1000}
              bind:value={studioConfig.character_sheet}
              disabled={studioBusy}
              placeholder="Consistent clothing, palette, age range, style rules"
            ></textarea>
          </div>
          <div class="field">
            <label for="studio-notice">Content &amp; rights notice</label>
            <textarea
              id="studio-notice"
              class="quiet-notes-input"
              rows="2"
              maxlength={400}
              bind:value={studioConfig.content_notice}
              disabled={studioBusy}
              placeholder="Optional provenance or private review status"
            ></textarea>
          </div>
        </div>

        <div class="form-actions">
          <button
            type="button"
            class="btn btn-primary btn-compact"
            onclick={handleSaveStudioConfig}
            disabled={studioBusy}
          >
            Save provider settings
          </button>
          <button
            type="button"
            class="btn btn-secondary btn-compact"
            onclick={handlePreviewEstimate}
            disabled={studioBusy || !studioConfig.enabled || studioConfig.provider === "disabled"}
          >
            Preview usage estimate
          </button>
        </div>

        {#if studioEstimate}
          <p class="studio-estimate-box" role="status">
            <strong>{studioEstimate.provider}</strong> ({studioEstimate.model}): {studioEstimate.summary}
            <br />{studioEstimate.consent_label}
          </p>
        {/if}

        {#if sceneRefBoard && sceneRefBoard.slots.length > 0}
          <div class="studio-ref-detail" role="region" aria-label="Attached scene and character references">
            <span class="pane-label">Attached Character &amp; Scene References ({sceneRefBoard.slots.length})</span>
            <ul class="studio-ref-list">
              {#each sceneRefBoard.slots as slot (slot.role)}
                <li>
                  <strong>{slot.role}:</strong> {slot.label}
                  {#if slot.source_note}
                    <span class="narration-hint"> &middot; {slot.source_note}</span>
                  {/if}
                  <span class="narration-hint"> ({slot.provenance})</span>
                </li>
              {/each}
            </ul>
          </div>
        {/if}
      </section>
    </div>

    <!-- Zone 2C: Bounded Read-Aloud Narration Panel -->
    <div
      id="builder-panel-narration"
      role="tabpanel"
      aria-labelledby="builder-tab-narration"
      hidden={activeTab !== "narration"}
      class="builder-tabpanel builder-tabpanel-scroll"
    >
    <section class="narration-bar" aria-label={`Page ${selectedPage.position} read-aloud narration`}>
      <span class="pane-label">
        Read-Aloud Narration (Page {selectedPage.position} &middot; {narratedCount}/{pageCount} narrated)
      </span>
      <div class="narration-controls">
        <button
          type="button"
          class="btn btn-compact"
          class:btn-danger={isRecording}
          class:btn-secondary={!isRecording}
          onclick={handleToggleRecord}
          disabled={busy || audioBusy}
        >
          {#if isRecording}
            &#9632; Stop ({formatDuration(recordSeconds)})
          {:else}
            &#9679; Record
          {/if}
        </button>
        <button
          type="button"
          class="btn btn-secondary btn-compact"
          onclick={handlePickAudio}
          disabled={busy || audioBusy || isRecording}
        >
          Import Audio
        </button>
        {#if voiceDiscovery === "available" && offlineVoices.length > 0}
          <select
            class="layout-select"
            aria-label="Offline voice"
            bind:value={selectedVoice}
            disabled={busy || audioBusy || isRecording}
          >
            {#each offlineVoices as v (v.name)}
              <option value={v.name}>{v.name.replace("Microsoft ", "").replace(" Desktop", "")}</option>
            {/each}
          </select>
          <select
            class="layout-select"
            aria-label="Narration speed"
            bind:value={voiceRate}
            disabled={busy || audioBusy || isRecording}
          >
            <option value={-2}>Slow</option>
            <option value={-1}>Relaxed</option>
            <option value={0}>Normal</option>
            <option value={1}>Brisk</option>
            <option value={2}>Fast</option>
          </select>
          <button
            type="button"
            class="btn btn-secondary btn-compact"
            onclick={handleGenerateVoice}
            disabled={busy || audioBusy || isRecording}
          >
            {audioBusy ? "Generating…" : "Generate Voice"}
          </button>
        {:else if !isRecording}
          {#if voiceDiscovery === "loading"}
            <span class="narration-hint" role="status">Checking offline system voices… Record and Import Audio remain available.</span>
          {:else if voiceDiscovery === "error"}
            <span class="narration-hint" role="alert">Could not check offline system voices. Retry or use Record or Import Audio.</span>
          {:else if voiceDiscovery === "empty"}
            <span class="narration-hint" role="status">No offline system voices detected — use Record or Import Audio.</span>
          {/if}
          {#if voiceDiscovery === "error" || voiceDiscovery === "empty"}
            <button type="button" class="btn btn-secondary btn-compact" disabled={busy || audioBusy || isRecording} onclick={() => voiceDiscoveryAttempt += 1}>Retry voices</button>
          {/if}
        {/if}
        {#if audioUri}
          <audio controls src={audioUri} aria-label="Page narration preview"></audio>
          <button
            type="button"
            class="btn btn-danger btn-compact"
            onclick={handleRemoveAudio}
            disabled={busy || audioBusy || isRecording}
          >
            Remove Audio
          </button>
        {:else if !isRecording}
          <span class="narration-hint">WAV, MP3, OGG, M4A, or WebM &middot; stays local</span>
        {/if}
      </div>
      {#if currentNarrationStatus?.freshness === "unverified"}
        <p class="narration-stale-alert" role="alert">
          Narration status is unverified (missing or mismatched narration metadata — provenance is not confirmed current).
        </p>
      {:else if currentNarrationStatus?.is_stale}
        <p class="narration-stale-alert" role="alert">
          Narration may be out of date (page text changed since audio was attached).
        </p>
      {/if}
      <p class="narration-disclosure">
        Audio stays local &amp; in .pagemaster backups &middot; PDF &amp; standard EPUB are visual-only.
      </p>
    </section>
    </div>

    <!-- Zone 3: Fixed Bottom Page Navigation & Progress Strip -->
    <footer class="builder-dock" aria-label="Page navigation">
      <div class="dock-nav">
        <button
          type="button"
          class="btn btn-secondary btn-compact"
          onclick={goPrev}
          disabled={busy || selectedIndex <= 0}
          aria-label="Previous page"
        >
          &larr; Prev
        </button>

        <div class="page-strip" role="tablist" aria-label="Book pages">
          {#each loaded.pages as page, pageIdx (page.id)}
            {@const isCurrent = page.id === selectedPageId}
            {@const isFilled = page.text.trim().length > 0}
            {@const hasArt = Boolean(page.image_file)}
            {@const hasAudio = Boolean(page.audio_file)}
            <button
              type="button"
              role="tab"
              aria-selected={isCurrent}
              draggable={!busy && !isDirty}
              class="page-chip"
              class:is-current={isCurrent}
              class:is-written={isFilled}
              class:is-dirty={isCurrent && isDirty}
              class:is-drop-target={dropTargetPageId === page.id && draggedPageId !== page.id}
              onclick={() => selectPage(page.id)}
              onkeydown={(e) => handlePageChipKeydown(e, pageIdx)}
              ondragstart={(e) => {
                draggedPageId = page.id;
                e.dataTransfer?.setData("text/plain", page.id);
              }}
              ondragover={(e) => {
                if (!draggedPageId || draggedPageId === page.id) return;
                e.preventDefault();
                dropTargetPageId = page.id;
              }}
              ondragleave={() => {
                if (dropTargetPageId === page.id) dropTargetPageId = null;
              }}
              ondrop={(e) => {
                e.preventDefault();
                const sourceId = draggedPageId ?? e.dataTransfer?.getData("text/plain") ?? null;
                draggedPageId = null;
                dropTargetPageId = null;
                if (sourceId && sourceId !== page.id) {
                  void handleMovePage(sourceId, page.position);
                }
              }}
              ondragend={() => {
                draggedPageId = null;
                dropTargetPageId = null;
              }}
              disabled={busy}
              title={`Page ${page.position} (${isFilled ? "written" : "empty"}${hasArt ? ", illustrated" : ""}${hasAudio ? ", narrated" : ""}; drag to reorder)`}
            >
              <span>{page.position}</span>
              <span
                class="chip-dot"
                class:dot-dirty={isCurrent && isDirty}
                class:dot-saved={!(isCurrent && isDirty) && isFilled}
                class:dot-empty={!(isCurrent && isDirty) && !isFilled}
                aria-hidden="true"
              ></span>
            </button>
          {/each}
        </div>

        <button
          type="button"
          class="btn btn-secondary btn-compact"
          onclick={goNext}
          disabled={busy || selectedIndex < 0 || selectedIndex >= pageCount - 1}
          aria-label="Next page"
        >
          Next &rarr;
        </button>
      </div>

      <div class="dock-manage">
        <button
          type="button"
          class="btn btn-secondary btn-compact"
          onclick={() => handleReorder("up")}
          disabled={busy || selectedIndex <= 0}
          aria-label="Move current page left"
        >
          Move &larr;
        </button>
        <button
          type="button"
          class="btn btn-secondary btn-compact"
          onclick={() => handleReorder("down")}
          disabled={busy || selectedIndex < 0 || selectedIndex >= pageCount - 1}
          aria-label="Move current page right"
        >
          Move &rarr;
        </button>
        <button
          type="button"
          class="btn btn-secondary btn-compact"
          onclick={handleAddPage}
          disabled={busy || pageCount >= PAGE_COUNT_MAX}
        >
          + Page
        </button>
        {#if confirmingDelete}
          <button
            type="button"
            class="btn btn-danger btn-compact"
            onclick={handleDeletePage}
            disabled={busy}
          >
            Confirm
          </button>
          <button
            type="button"
            class="btn btn-secondary btn-compact"
            onclick={() => (confirmingDelete = false)}
            disabled={busy}
          >
            Cancel
          </button>
        {:else}
          <button
            type="button"
            class="btn btn-danger btn-compact"
            onclick={() => (confirmingDelete = true)}
            disabled={busy || pageCount <= PAGE_COUNT_MIN}
          >
            Delete
          </button>
        {/if}
      </div>
    </footer>
  {/if}
</div>

{#if showIntakeModal && loaded && !isSample}
  <GuidedIntakeModal
    bookId={loaded.book.id}
    pages={loaded.pages}
    hasCoverImage={loaded.book.cover_image !== null}
    disabled={busy || exporting !== null || coverBusy}
    onBookUpdated={handleIntakeUpdated}
    onClose={() => (showIntakeModal = false)}
  />
{/if}

{#if showCoverModal && loaded && !isSample}
  <div
    class="cover-modal-backdrop"
    role="presentation"
    onclick={(e) => {
      if (e.target === e.currentTarget) closeCoverModal();
    }}
  >
    <div
      class="cover-modal"
      role="dialog"
      aria-modal="true"
      aria-labelledby="cover-modal-title"
    >
      <div class="cover-modal-header">
        <h3 id="cover-modal-title">Cover &amp; Book Settings</h3>
        <button
          type="button"
          class="btn btn-secondary btn-compact"
          onclick={closeCoverModal}
          disabled={coverBusy}
          aria-label="Close cover settings"
        >
          Close
        </button>
      </div>

      <form class="cover-modal-form" onsubmit={handleSaveCoverSettings} novalidate>
        <div class="cover-modal-grid">
          <div class="cover-modal-fields">
            <div class="field">
              <label for="cover-book-title">Title</label>
              <input
                bind:this={coverTitleEl}
                id="cover-book-title"
                type="text"
                bind:value={bookTitle}
                disabled={coverBusy}
                aria-invalid={coverErrors.title ? "true" : undefined}
                aria-describedby={coverErrors.title ? "cover-title-error" : undefined}
                oninput={() => {
                  coverSaved = false;
                  if (coverErrors.title) coverErrors = { ...coverErrors, title: undefined };
                }}
              />
              {#if coverErrors.title}
                <p class="error" id="cover-title-error" role="alert">{coverErrors.title}</p>
              {/if}
            </div>

            <div class="field">
              <label for="cover-book-author">Author</label>
              <input
                bind:this={coverAuthorEl}
                id="cover-book-author"
                type="text"
                bind:value={bookAuthor}
                disabled={coverBusy}
                aria-invalid={coverErrors.author ? "true" : undefined}
                aria-describedby={coverErrors.author ? "cover-author-error" : undefined}
                oninput={() => {
                  coverSaved = false;
                  if (coverErrors.author) coverErrors = { ...coverErrors, author: undefined };
                }}
              />
              {#if coverErrors.author}
                <p class="error" id="cover-author-error" role="alert">{coverErrors.author}</p>
              {/if}
            </div>

            <div class="field">
              <label for="cover-book-age">Age band</label>
              <select
                id="cover-book-age"
                bind:value={bookAgeBand}
                disabled={coverBusy}
                onchange={() => (coverSaved = false)}
              >
                {#each AGE_BANDS as band (band)}
                  <option value={band}>{ageBandLabel(band)}</option>
                {/each}
              </select>
            </div>

            <div class="field">
              <label for="cover-book-trim">Trim size</label>
              <select
                id="cover-book-trim"
                bind:value={bookTrim}
                disabled={coverBusy}
                onchange={() => {
                  coverSaved = false;
                  if (coverErrors.trim) coverErrors = { ...coverErrors, trim: undefined };
                }}
              >
                {#each TRIM_OPTIONS as opt (opt.id)}
                  <option value={opt.id}>{opt.label}</option>
                {/each}
              </select>
              {#if coverErrors.trim}
                <p class="error" role="alert">{coverErrors.trim}</p>
              {/if}
            </div>

            <div class="field">
              <span class="field-group-label" id="cover-color-label">Cover color</span>
              <div class="swatch-row" role="group" aria-labelledby="cover-color-label">
                {#each COVER_COLORS as swatch (swatch)}
                  <button
                    type="button"
                    class="color-swatch"
                    class:is-selected={bookCoverColor.toLowerCase() === swatch}
                    style={`background: ${swatch}`}
                    aria-pressed={bookCoverColor.toLowerCase() === swatch}
                    aria-label={`${SWATCH_NAMES[swatch] ?? swatch} (${swatch})`}
                    disabled={coverBusy}
                    onclick={() => {
                      bookCoverColor = swatch;
                      coverSaved = false;
                      if (coverErrors.cover_color) {
                        coverErrors = { ...coverErrors, cover_color: undefined };
                      }
                    }}
                  >
                    {#if bookCoverColor.toLowerCase() === swatch}
                      <span aria-hidden="true">&#10003;</span>
                    {/if}
                  </button>
                {/each}
              </div>
              {#if coverErrors.cover_color}
                <p class="error" role="alert">{coverErrors.cover_color}</p>
              {/if}
            </div>
          </div>

          <div class="cover-modal-art">
            <div
              class="cover-preview-card"
              style={`--cover-color: ${bookCoverColor}; --trim-aspect: ${trimAspectRatio(bookTrim)}`}
            >
              <div class="cover-preview-band" aria-hidden="true"></div>
              {#if coverUri}
                <img
                  src={coverUri}
                  alt={bookCoverAlt || `${bookTitle || loaded.book.title} cover`}
                />
              {:else}
                <div class="cover-cloth-preview">
                  <span class="cover-cloth-title">{bookTitle || loaded.book.title}</span>
                  <span class="cover-cloth-author">by {bookAuthor || loaded.book.author}</span>
                </div>
              {/if}
            </div>

            <div class="form-actions">
              <button
                type="button"
                class="btn btn-secondary btn-compact"
                onclick={handlePickCoverImage}
                disabled={coverBusy}
              >
                {coverUri ? "Replace cover image" : "+ Pick cover image"}
              </button>
              {#if coverUri || loaded.book.cover_image}
                <button
                  type="button"
                  class="btn btn-danger btn-compact"
                  onclick={handleRemoveCoverImage}
                  disabled={coverBusy}
                >
                  Remove cover image
                </button>
              {/if}
            </div>

            <div class="field">
              <label for="cover-image-alt">Cover image description (alt text)</label>
              <input
                bind:this={coverAltEl}
                id="cover-image-alt"
                type="text"
                bind:value={bookCoverAlt}
                disabled={coverBusy}
                placeholder="Describe the cover illustration for screen readers"
                aria-invalid={coverErrors.cover_alt ? "true" : undefined}
                aria-describedby={coverErrors.cover_alt ? "cover-alt-error" : undefined}
                oninput={() => {
                  coverSaved = false;
                  if (coverErrors.cover_alt) {
                    coverErrors = { ...coverErrors, cover_alt: undefined };
                  }
                }}
              />
              {#if coverErrors.cover_alt}
                <p class="error" id="cover-alt-error" role="alert">{coverErrors.cover_alt}</p>
              {/if}
            </div>

            <div class="field">
              <label for="cover-dedication">Dedication (optional)</label>
              <textarea
                id="cover-dedication"
                class="quiet-notes-input"
                rows="2"
                maxlength={DEDICATION_MAX_CHARS}
                bind:value={bookDedication}
                disabled={coverBusy}
                placeholder="For example: For Hannah, who loves bedtime stories."
                aria-invalid={coverErrors.dedication ? "true" : undefined}
                aria-describedby={coverErrors.dedication ? "cover-dedication-error" : undefined}
                oninput={() => {
                  coverSaved = false;
                  if (coverErrors.dedication) {
                    coverErrors = { ...coverErrors, dedication: undefined };
                  }
                }}
              ></textarea>
              {#if coverErrors.dedication}
                <p class="error" id="cover-dedication-error" role="alert">{coverErrors.dedication}</p>
              {/if}
            </div>

            <div class="field">
              <label for="cover-credits">Credits (optional)</label>
              <textarea
                id="cover-credits"
                class="quiet-notes-input"
                rows="2"
                maxlength={CREDITS_MAX_CHARS}
                bind:value={bookCredits}
                disabled={coverBusy}
                placeholder="For example: Story and drawings by Grandma."
                aria-invalid={coverErrors.credits ? "true" : undefined}
                aria-describedby={coverErrors.credits ? "cover-credits-error" : undefined}
                oninput={() => {
                  coverSaved = false;
                  if (coverErrors.credits) {
                    coverErrors = { ...coverErrors, credits: undefined };
                  }
                }}
              ></textarea>
              {#if coverErrors.credits}
                <p class="error" id="cover-credits-error" role="alert">{coverErrors.credits}</p>
              {/if}
            </div>
          </div>
        </div>

        <div class="cover-modal-footer">
          <button
            type="button"
            class="btn btn-secondary"
            onclick={closeCoverModal}
            disabled={coverBusy}
          >
            Close
          </button>
          <button
            type="submit"
            class="btn"
            class:btn-primary={!coverSaved}
            class:btn-saved={coverSaved}
            disabled={coverBusy}
          >
            {#if coverBusy}
              Saving…
            {:else if coverSaved}
              Saved &#10003;
            {:else}
              Save settings
            {/if}
          </button>
        </div>
      </form>
    </div>
  </div>
{/if}


<style>
  .progress-metrics {
    display: flex;
    flex-wrap: wrap;
    align-items: center;
    gap: 0.35rem;
  }

  .progress-pill {
    display: inline-flex;
    align-items: center;
    padding: 0.12rem 0.5rem;
    border-radius: 999px;
    border: 1px solid var(--border);
    background: var(--cream);
    color: var(--ink-soft);
    font-size: 0.74rem;
    font-weight: 700;
    line-height: 1.25;
  }

  .progress-pill-warn {
    cursor: pointer;
    border-color: var(--amber);
    background: #fdf6e7;
    color: #6f4800;
    min-height: 32px;
  }

  .builder-tool-tabs {
    display: flex;
    flex-wrap: wrap;
    gap: 0.4rem;
    flex-shrink: 0;
    border-bottom: 2px solid var(--border);
    padding-bottom: 0.3rem;
  }

  .builder-tab-btn {
    font: inherit;
    font-size: 0.84rem;
    font-weight: 700;
    min-height: 48px;
    min-width: 48px;
    padding: 0.3rem 0.85rem;
    border-radius: 10px 10px 6px 6px;
    border: 2px solid var(--border);
    background: var(--cream);
    color: var(--ink-soft);
    cursor: pointer;
    display: inline-flex;
    align-items: center;
    gap: 0.4rem;
    transition: background-color 0.12s ease, border-color 0.12s ease, color 0.12s ease;
  }

  .builder-tab-btn:hover {
    color: var(--ink);
    border-color: var(--ink-soft);
  }

  .builder-tab-btn.is-active {
    background: var(--card);
    color: var(--ink);
    border-color: var(--accent);
    box-shadow: inset 0 -3px 0 var(--accent);
  }

  .builder-tab-btn:focus-visible,
  .progress-pill-warn:focus-visible {
    outline: 3px solid var(--focus);
    outline-offset: 2px;
  }

  .tab-badge {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    padding: 0.05rem 0.42rem;
    border-radius: 999px;
    background: var(--cream-deep);
    color: var(--ink);
    font-size: 0.72rem;
    font-weight: 700;
  }

  .tab-badge-warn {
    background: #fdf6e7;
    color: #6f4800;
    border: 1px solid var(--amber);
  }

  .builder-tabpanel {
    flex: 1;
    min-height: 0;
    display: flex;
    flex-direction: column;
    overflow: hidden;
  }

  .builder-tabpanel[hidden] {
    display: none !important;
  }

  .builder-tabpanel-scroll {
    overflow-y: auto;
    padding-right: 0.15rem;
  }

  .studio-ref-detail {
    display: flex;
    flex-direction: column;
    gap: 0.35rem;
    padding-top: 0.5rem;
    border-top: 1px solid var(--border);
  }

  .studio-ref-list {
    margin: 0;
    padding-left: 1.25rem;
    font-size: 0.85rem;
    display: flex;
    flex-direction: column;
    gap: 0.25rem;
  }

  @media (max-width: 40rem) {
    .builder-tool-tabs {
      display: grid;
      grid-template-columns: 1fr;
    }

    .builder-tab-btn {
      justify-content: space-between;
      border-radius: 8px;
    }
  }

  @media (prefers-reduced-motion: reduce) {
    .builder-tab-btn {
      transition: none;
    }
  }
</style>
