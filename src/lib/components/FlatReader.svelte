<script lang="ts">
  import { tick, untrack } from "svelte";
  import {
    getReaderState,
    readCoverImage,
    readPageAudio,
    readPageImage,
    saveReaderState,
  } from "../api";
  import {
    clearInk,
    COVER_PAGE_ID,
    INK_ALPHA,
    INK_COLOR,
    INK_WIDTH,
    loadInk,
    normalizePoint,
    parse as parseInk,
    saveInk,
    serialize as serializeInk,
    type InkPoint,
    type InkStrokes,
  } from "../ink";
  import {
    clampTypeScale,
    DESK_THEMES,
    loadSettings,
    saveSettings,
    TYPE_SCALE_STEP,
    type DeskTheme,
  } from "../readerSettings";
  import { parseStoryBlocks } from "../richtext";
  import { inkCanvasBackingSize } from "../readerCanvasLayout";
  import { ageBandLabel, trimLabel, type Publication } from "../types";
  import {
    collectPageWords,
    countSentences,
    countWords,
    splitRunPreservingSpaces,
    spokenTextFrom,
    type RunPart,
  } from "../wordNarration";

  interface Props {
    publication: Publication;
    onBack: () => void;
    onEdit?: () => void;
    /** Page to open on (cover = 0); lets the parent preserve position across reader modes. */
    initialIndex?: number;
    onIndexChange?: (index: number) => void;
  }

  let { publication, onBack, onEdit, initialIndex = 0, onIndexChange }: Props = $props();

  function clampIndex(i: number): number {
    return Math.min(Math.max(0, i), publication.pages.length);
  }

  let flow = $state<HTMLDivElement | null>(null);
  let viewWidth = $state(0);
  let spread = $state(0);
  let spreads = $state(1);
  let wrapArt = $state(false);
  function measureFlow() {
    if (!flow) return;
    const w = flow.clientWidth;
    if (w <= 0) return;
    viewWidth = w;
    spreads = Math.max(1, Math.ceil((flow.scrollWidth + 24) / (w + 24) - 0.01));
    spread = Math.min(spreads-1, Math.round(flow.scrollLeft / (w + 24)));
  }
  function moveSpread(delta: number) {
    if (!flow) return;
    flow.scrollLeft = Math.max(0, Math.min(spreads-1, spread+delta)) * (viewWidth+24);
    measureFlow();
  }
  $effect(() => {
    const el=flow; void index; void imageUri; void readerSettings.typeScale; void annotating; void wrapArt;
    if (!el) return;
    const obs=typeof ResizeObserver === "undefined"?null:new ResizeObserver(measureFlow);
    obs?.observe(el); if(el.firstElementChild) obs?.observe(el.firstElementChild);
    const mutation=typeof MutationObserver==="undefined"?null:new MutationObserver(measureFlow);
    mutation?.observe(el,{childList:true,subtree:true});
    el.addEventListener("load",measureFlow,true);
    void tick().then(measureFlow);
    return () => {obs?.disconnect();mutation?.disconnect();el.removeEventListener("load",measureFlow,true);};
  });
  let headingEl = $state<HTMLHeadingElement | null>(null);
  let sheetEl = $state<HTMLDivElement | null>(null);
  // initialIndex is intentionally initial-only: later turns report via onIndexChange.
  let index = $state(untrack(() => clampIndex(initialIndex)));
  let readerSettings = $state(untrack(() => loadSettings()));
  let annotating = $state(false);
  let inkStrokes = $state<InkStrokes>([]);
  let speaking = $state(false);
  let notesOpen = $state(false);
  let notesText = $state("");
  let canvasEl = $state<HTMLCanvasElement | null>(null);
  let pageStateMap = $state<Record<string, { note_text: string; ink_json: string }>>({});
  let noteSaveTimer: ReturnType<typeof setTimeout> | null = null;
  let dirtyNoteTarget: { pageKey: string; note: string; ink: string } | null = null;

  function flushPendingReaderState() {
    if (noteSaveTimer) {
      clearTimeout(noteSaveTimer);
      noteSaveTimer = null;
    }
    if (!dirtyNoteTarget) return;
    const pending = dirtyNoteTarget;
    dirtyNoteTarget = null;
    persistReaderState(pending.pageKey, pending.note, pending.ink);
  }

  function persistReaderState(targetKey: string, note: string, inkJson: string) {
    pageStateMap = {
      ...pageStateMap,
      [targetKey]: { note_text: note, ink_json: inkJson },
    };
    void saveReaderState(publication.id, targetKey, note, inkJson).catch(() => {
      // Keep localStorage fallback if backend storage is unavailable (e.g., jsdom tests).
    });
  }

  function setIndex(nextIdx: number) {
    const clamped = clampIndex(nextIdx);
    if (clamped === index) return;
    flushPendingReaderState();
    stopSpeaking();
    index = clamped;
    onIndexChange?.(clamped);
    spread = 0;
    void tick().then(() => { if(flow) {flow.scrollLeft=0;flow.scrollTop=0;} measureFlow(); });
  }
  let coverUri = $state<string | null>(null);
  let imageUri = $state<string | null>(null);
  let audioUri = $state<string | null>(null);
  let audioEl = $state<HTMLAudioElement | null>(null);
  let isPlaying = $state(false);
  let autoAdvance = $state(false);
  let pendingAutoPlay = false;
  let touchStartX = $state<number | null>(null);
  let touchStartY = $state<number | null>(null);
  let drawing = false;
  let currentStroke: InkPoint[] | null = null;

  let pageCount = $derived(publication.pages.length);
  let isCover = $derived(index === 0);
  let current = $derived(index > 0 ? (publication.pages[index - 1] ?? null) : null);
  let blocks = $derived(current ? parseStoryBlocks(current.text) : []);
  let pageId = $derived(isCover ? COVER_PAGE_ID : (current?.id ?? COVER_PAGE_ID));
  let pageWords = $derived(collectPageWords(blocks));
  let plainText = $derived(
    blocks.map((b) => b.runs.map((r) => r.text).join("")).join(" "),
  );
  let wordCount = $derived(countWords(plainText));
  let sentenceCount = $derived(countSentences(plainText));
  let avgWords = $derived(
    sentenceCount > 0 ? Math.round((wordCount / sentenceCount) * 10) / 10 : 0,
  );
  let notesKey = $derived(`pagemaster.notes.v1.${publication.id}.${pageId}`);
  let hasPageArt = $derived(
    !isCover && !!current?.image_file && current.layout !== "text-only",
  );
  let artworkNote = $derived.by(() => {
    if (isCover) {
      if (!publication.cover_image) return "No artwork on this page";
      return publication.cover_alt || `${publication.title} cover illustration`;
    }
    if (!hasPageArt) return "No artwork on this page";
    return current?.image_alt || "Page illustration";
  });
  let hasRecorded = $derived(!isCover && !!current?.audio_file);
  let hasAnyBookAudio = $derived(publication.pages.some((p) => Boolean(p.audio_file)));

  interface RenderRun {
    kind: "plain" | "bold" | "italic";
    parts: RunPart[];
  }
  interface RenderBlock {
    type: "heading" | "paragraph";
    runs: RenderRun[];
  }
  // Global word index across the page so a tap can speak from that word on.
  let renderBlocks = $derived.by((): RenderBlock[] => {
    let next = 0;
    return blocks.map((b) => ({
      type: b.type,
      runs: b.runs.map((r) => {
        const parts = splitRunPreservingSpaces(r.text, next);
        for (const p of parts) {
          if (p.kind === "word") next += 1;
        }
        return { kind: r.kind, parts };
      }),
    }));
  });

  $effect(() => {
    void publication.id;
    // Opening a (different) book starts at the requested page; untrack keeps
    // later page turns from re-running this effect and stealing focus.
    index = untrack(() => clampIndex(initialIndex));
    headingEl?.focus();
  });

  // Load cover illustration independently of page images.
  $effect(() => {
    const pubId = publication.id;
    if (!publication.cover_image) {
      coverUri = null;
      return;
    }
    let active = true;
    readCoverImage(pubId)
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

  // Load story page illustration (suppressed for text-only pages).
  $effect(() => {
    const page = current;
    if (!page || !page.image_file || page.layout === "text-only") {
      imageUri = null;
      return;
    }
    let active = true;
    readPageImage(publication.id, page.id)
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

  // Load story page narration audio and reset playback on page turn.
  $effect(() => {
    const page = current;
    isPlaying = false;
    if (audioEl) {
      audioEl.pause();
      audioEl.currentTime = 0;
    }
    if (!page || !page.audio_file) {
      audioUri = null;
      pendingAutoPlay = false;
      return;
    }
    let active = true;
    readPageAudio(publication.id, page.id)
      .then((uri) => {
        if (!active) return;
        audioUri = uri;
        if (uri && pendingAutoPlay) {
          pendingAutoPlay = false;
          requestAnimationFrame(() => {
            void audioEl?.play().catch(() => {});
          });
        }
      })
      .catch(() => {
        if (active) {
          audioUri = null;
          pendingAutoPlay = false;
        }
      });
    return () => {
      active = false;
    };
  });

  // Load durable private reader ink/notes from SQLite once per opened book.
  $effect(() => {
    const bookId = publication.id;
    let active = true;
    pageStateMap = {};
    getReaderState(bookId)
      .then((rows) => {
        if (!active) return;
        const next: Record<string, { note_text: string; ink_json: string }> = {};
        for (const r of rows) {
          next[r.page_key] = { note_text: r.note_text, ink_json: r.ink_json };
        }
        pageStateMap = next;
      })
      .catch(() => {
        // Non-fatal fallback to localStorage if backend state cannot be read.
      });
    return () => {
      active = false;
      flushPendingReaderState();
    };
  });

  // Reload per-page ink (prefer durable SQLite row, fall back non-destructively to localStorage).
  $effect(() => {
    const bookId = publication.id;
    const pid = pageId;
    const dbEntry = pageStateMap[pid];
    drawing = false;
    currentStroke = null;
    inkStrokes = dbEntry ? parseInk(dbEntry.ink_json) : loadInk(bookId, pid);
    requestAnimationFrame(() => redrawInk());
  });

  // Redraw ink when the sheet resizes (ResizeObserver) with DPR scaling.
  // The canvas lives inside the scrolling sheet content so ink scrolls with text.
  $effect(() => {
    const canvas = canvasEl;
    if (!canvas) return;
    redrawInk();
    if (typeof ResizeObserver === "undefined") return;
    const ro = new ResizeObserver(() => redrawInk());
    ro.observe(canvas);
    return () => ro.disconnect();
  });

  // Artwork loads after the page renders and changes sheet height.
  $effect(() => {
    void imageUri;
    void coverUri;
    requestAnimationFrame(() => redrawInk());
  });

  // Load private notes (prefer durable SQLite row, fall back non-destructively to localStorage).
  $effect(() => {
    const key = notesKey;
    const dbEntry = pageStateMap[pageId];
    if (dbEntry) {
      notesText = dbEntry.note_text;
      return;
    }
    try {
      notesText = localStorage.getItem(key) ?? "";
    } catch {
      notesText = "";
    }
  });

  // Cancel device voice speech on mode exit or unmount.
  $effect(() => {
    return () => {
      try {
        window.speechSynthesis?.cancel();
      } catch {
        // Speech is optional; ignore missing API.
      }
    };
  });

  function stopSpeaking() {
    speaking = false;
    try {
      window.speechSynthesis?.cancel();
    } catch {
      // Speech is optional; ignore missing API.
    }
  }

  function speakFromWord(fromIndex: number) {
    stopSpeaking();
    const text = spokenTextFrom(pageWords, fromIndex);
    if (!text) return;
    try {
      const synth = window.speechSynthesis;
      if (!synth) return;
      const utter = new SpeechSynthesisUtterance(text);
      utter.onend = () => {
        speaking = false;
      };
      utter.onerror = () => {
        speaking = false;
      };
      speaking = true;
      synth.speak(utter);
    } catch {
      speaking = false;
    }
  }

  function handleWordClick(wordIndex: number) {
    if (annotating) return;
    speakFromWord(wordIndex);
  }

  function redrawInk() {
    const canvas = canvasEl;
    if (!canvas) return;
    const rect = canvas.getBoundingClientRect();
    if (!(rect.width > 0) || !(rect.height > 0)) return;
    const backing = inkCanvasBackingSize(rect.width, rect.height, window.devicePixelRatio || 1);
    const bw = backing.width;
    const bh = backing.height;
    if (canvas.width !== bw || canvas.height !== bh) {
      canvas.width = bw;
      canvas.height = bh;
    }
    const ctx = canvas.getContext("2d");
    if (!ctx) return;
    ctx.setTransform(bw / rect.width, 0, 0, bh / rect.height, 0, 0);
    ctx.clearRect(0, 0, rect.width, rect.height);
    ctx.strokeStyle = INK_COLOR;
    ctx.fillStyle = INK_COLOR;
    ctx.globalAlpha = INK_ALPHA;
    ctx.lineWidth = INK_WIDTH;
    ctx.lineCap = "round";
    ctx.lineJoin = "round";
    const all: InkStrokes =
      currentStroke && currentStroke.length > 0
        ? [...inkStrokes, { points: currentStroke }]
        : inkStrokes;
    for (const stroke of all) {
      if (stroke.points.length === 1) {
        const p = stroke.points[0];
        ctx.beginPath();
        ctx.arc(p.x * rect.width, p.y * rect.height, INK_WIDTH / 2, 0, Math.PI * 2);
        ctx.fill();
      } else if (stroke.points.length > 1) {
        ctx.beginPath();
        ctx.moveTo(stroke.points[0].x * rect.width, stroke.points[0].y * rect.height);
        for (let i = 1; i < stroke.points.length; i += 1) {
          ctx.lineTo(stroke.points[i].x * rect.width, stroke.points[i].y * rect.height);
        }
        ctx.stroke();
      }
    }
  }

  function inkPosition(event: PointerEvent): InkPoint | null {
    const canvas = canvasEl;
    if (!canvas) return null;
    const rect = canvas.getBoundingClientRect();
    return normalizePoint(
      event.clientX,
      event.clientY,
      rect.left,
      rect.top,
      rect.width,
      rect.height,
    );
  }

  function onInkDown(event: PointerEvent) {
    if (!annotating) return;
    event.preventDefault();
    try {
      canvasEl?.setPointerCapture(event.pointerId);
    } catch {
      // Capture is optional.
    }
    const point = inkPosition(event);
    if (!point) return;
    drawing = true;
    currentStroke = [point];
    redrawInk();
  }

  function onInkMove(event: PointerEvent) {
    if (!annotating || !drawing || !currentStroke) return;
    event.preventDefault();
    const point = inkPosition(event);
    if (!point) return;
    currentStroke.push(point);
    redrawInk();
  }

  function endInkStroke() {
    if (!annotating || !drawing) return;
    if (currentStroke && currentStroke.length > 0) {
      inkStrokes = [...inkStrokes, { points: currentStroke }];
      saveInk(publication.id, pageId, inkStrokes);
      persistReaderState(pageId, notesText, serializeInk(inkStrokes));
    }
    drawing = false;
    currentStroke = null;
    redrawInk();
  }

  function undoInkStroke() {
    if (inkStrokes.length === 0) return;
    inkStrokes = inkStrokes.slice(0, -1);
    saveInk(publication.id, pageId, inkStrokes);
    persistReaderState(pageId, notesText, serializeInk(inkStrokes));
    requestAnimationFrame(() => redrawInk());
  }

  function clearPageInk() {
    inkStrokes = [];
    clearInk(publication.id, pageId);
    persistReaderState(pageId, notesText, "[]");
    requestAnimationFrame(() => redrawInk());
  }

  function toggleAnnotating() {
    annotating = !annotating;
    if (annotating) stopSpeaking();
  }

  function changeTypeScale(delta: number) {
    const next = clampTypeScale(
      Math.round((readerSettings.typeScale + delta) * 10) / 10,
    );
    readerSettings = { ...readerSettings, typeScale: next };
    saveSettings(readerSettings);
  }

  function setDeskTheme(theme: DeskTheme) {
    readerSettings = { ...readerSettings, deskTheme: theme };
    saveSettings(readerSettings);
  }

  function saveNotesInput(value: string) {
    notesText = value;
    try {
      localStorage.setItem(notesKey, value);
    } catch {
      // Private mode: notes stay in memory for this session.
    }
    const targetKey = pageId;
    const inkJson = serializeInk(inkStrokes);
    dirtyNoteTarget = { pageKey: targetKey, note: value, ink: inkJson };
    if (noteSaveTimer) clearTimeout(noteSaveTimer);
    noteSaveTimer = setTimeout(() => {
      flushPendingReaderState();
    }, 250);
  }

  function stopAudio() {
    pendingAutoPlay = false;
    if (audioEl) {
      audioEl.pause();
      audioEl.currentTime = 0;
    }
    isPlaying = false;
  }

  function togglePlay() {
    if (!audioEl) return;
    if (audioEl.paused) {
      void audioEl.play().catch(() => {});
    } else {
      audioEl.pause();
    }
  }

  function handleAudioEnded() {
    isPlaying = false;
    if (autoAdvance && index < pageCount) {
      pendingAutoPlay = true;
      setIndex(index + 1);
    }
  }

  function goToPage(target: number) {
    stopAudio();
    setIndex(target);
  }

  function prev() {
    if (index > 0) {
      stopAudio();
      setIndex(index - 1);
    }
  }

  function next() {
    if (index < pageCount) {
      stopAudio();
      setIndex(index + 1);
    }
  }

  function goBack() {
    stopAudio();
    stopSpeaking();
    onBack();
  }

  function handleKeydown(event: KeyboardEvent) {
    if (event.defaultPrevented) return;
    if (event.key === "Escape") {
      if (notesOpen) {
        notesOpen = false;
        return;
      }
      stopAudio();
      stopSpeaking();
      onBack();
      return;
    }
    const target = event.target as HTMLElement | null;
    if (
      target &&
      (target.tagName === "TEXTAREA" ||
        target.tagName === "INPUT" ||
        target.tagName === "SELECT" ||
        target.isContentEditable)
    ) {
      return;
    }
    if (event.key === "ArrowLeft" || event.key === "ArrowRight") {
      event.preventDefault();
      if (!isCover && !annotating && event.key === "ArrowLeft" && spread > 0) moveSpread(-1);
      else if (!isCover && !annotating && event.key === "ArrowRight" && spread + 1 < spreads) moveSpread(1);
      else if (event.key === "ArrowLeft") prev();
      else next();
    }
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
    // Native horizontal scroll owns swipes on split screens.
    if (!isCover && !annotating && spreads > 1) return;
    if (dx <= -48) next();
    else if (dx >= 48) prev();
  }
</script>

<svelte:window onkeydown={handleKeydown} />

<section class="quiet-reader-shell">
<div class="toolbar">
  <button type="button" class="btn btn-secondary" onclick={goBack} aria-label="Back to library">
    &larr; Library
  </button>
  <h2 tabindex="-1" bind:this={headingEl}>{publication.title}</h2>
  {#if onEdit}
    <button type="button" class="btn btn-secondary" onclick={onEdit}>Open Builder</button>
  {/if}
</div>

<p class="byline">by {publication.author} &middot; {ageBandLabel(publication.age_band)}</p>

{#if pageCount === 0}
  <p>This book has no pages yet.</p>
{:else}
  <nav class="reader-nav" aria-label="Reader pages">
    <button type="button" class="btn btn-secondary" onclick={prev} disabled={index === 0} title="Previous source page">
      &larr; Previous
    </button>
    <span class="reader-count" role="status" aria-live="polite">
      {index === 0 ? "Cover" : `Page ${index} of ${pageCount}`}
    </span>
    <button
      type="button"
      class="btn btn-secondary"
      onclick={next}
      title="Next source page"
      disabled={index === pageCount}
    >
      Next &rarr;
    </button>
  </nav>

  <div class="quiet-tools" role="toolbar" aria-label="Quiet page tools">
    <div class="quiet-tool-group" role="group" aria-label="Annotation">
      <button
        type="button"
        class="btn btn-secondary btn-compact"
        class:is-pressed={annotating}
        aria-pressed={annotating}
        onclick={toggleAnnotating}
      >
        Annotate
      </button>
      {#if annotating}
        <button
          type="button"
          class="btn btn-secondary btn-compact"
          onclick={undoInkStroke}
          disabled={inkStrokes.length === 0}
        >
          Undo stroke
        </button>
        <button
          type="button"
          class="btn btn-secondary btn-compact"
          onclick={clearPageInk}
          disabled={inkStrokes.length === 0}
        >
          Clear ink
        </button>
      {/if}
    </div>
    <div class="quiet-tool-group" role="group" aria-label="Study notes">
      <button
        type="button"
        class="btn btn-secondary btn-compact"
        aria-expanded={notesOpen}
        aria-controls="quiet-study-panel"
        onclick={() => (notesOpen = !notesOpen)}
      >
        Notes
      </button>
    </div>
    <div class="quiet-tool-group" role="group" aria-label="Type size">
      <button
        type="button"
        class="btn btn-secondary btn-compact"
        aria-label="Decrease text size"
        onclick={() => changeTypeScale(-TYPE_SCALE_STEP)}
        disabled={readerSettings.typeScale <= 0.9}
      >
        A-
      </button>
      <span class="quiet-scale-label" aria-live="polite">
        {Math.round(readerSettings.typeScale * 100)}%
      </span>
      <button
        type="button"
        class="btn btn-secondary btn-compact"
        aria-label="Increase text size"
        onclick={() => changeTypeScale(TYPE_SCALE_STEP)}
        disabled={readerSettings.typeScale >= 1.4}
      >
        A+
      </button>
    </div>
    <div class="quiet-tool-group" role="group" aria-label="Desk theme">
      {#each DESK_THEMES as theme (theme.id)}
        <button
          type="button"
          class="btn btn-secondary btn-compact"
          class:is-pressed={readerSettings.deskTheme === theme.id}
          aria-pressed={readerSettings.deskTheme === theme.id}
          onclick={() => setDeskTheme(theme.id)}
        >
          {theme.label}
        </button>
      {/each}
    </div>
    {#if speaking}
      <div class="quiet-tool-group" role="group" aria-label="Device voice">
        <button
          type="button"
          class="btn btn-secondary btn-compact"
          onclick={stopSpeaking}
          aria-label="Stop reading aloud"
        >
          Stop reading
        </button>
      </div>
    {/if}
  </div>

  {#if !isCover && pageWords.length > 0 && !annotating}
    <p class="quiet-voice-hint">
      Tap a word to hear the page read from there (device voice).
    </p>
  {/if}
  {#if annotating}
    <p class="quiet-voice-hint" role="status">
      Annotating original page: draw with mouse, touch, or pen. Scroll inside the page if needed; ink keeps its original page coordinates.
    </p>
  {/if}

  {#if !isCover && !annotating}
    <nav class="text-spread-nav" aria-label="Reading screen pages">
      <button type="button" class="btn btn-secondary btn-compact" onclick={()=>moveSpread(-1)} disabled={spread===0}>Previous text</button>
      <span role="status">Screen {spread+1} / {spreads}</span>
      <button type="button" class="btn btn-secondary btn-compact" onclick={()=>moveSpread(1)} disabled={spread>=spreads-1}>Next text</button>
      {#if hasPageArt && viewWidth>=560}<button type="button" class="btn btn-secondary btn-compact" aria-pressed={wrapArt} onclick={()=>wrapArt=!wrapArt}>{wrapArt?"Center art":"Wrap text around art"}</button>{/if}
    </nav>
  {/if}
  <div class={`quiet-desk desk-${readerSettings.deskTheme}`} class:annotation-mode={annotating}>
    <nav class="quiet-markers" aria-label="Page markers">
      <button
        type="button"
        class="quiet-marker"
        class:is-current={index === 0}
        aria-label="Go to cover"
        aria-current={index === 0 ? "page" : undefined}
        onclick={() => goToPage(0)}
      >
        Cover
      </button>
      {#each publication.pages as page, i (page.id)}
        <button
          type="button"
          class="quiet-marker"
          class:is-current={index === i + 1}
          aria-label={`Go to page ${i + 1}`}
          aria-current={index === i + 1 ? "page" : undefined}
          onclick={() => goToPage(i + 1)}
        >
          {i + 1}
        </button>
      {/each}
    </nav>

    {#if isCover}
      <div
        bind:this={sheetEl}
        class="reader-page reader-cover quiet-sheet"
        style={`--cover-color: ${publication.cover_color || "#8c3f1d"}; --quiet-scale: ${readerSettings.typeScale}`}
        role="region"
        aria-label="Book cover"
        ontouchstart={handleTouchStart}
        ontouchend={handleTouchEnd}
      >
        <div class="quiet-cover-body">
          <div class="reader-cover-accent" aria-hidden="true"></div>
          {#if coverUri}
            <figure class="reader-cover-art">
              <img
                src={coverUri}
                alt={publication.cover_alt || `${publication.title} cover illustration`}
              />
            </figure>
          {/if}
          <div class="reader-cover-meta">
            <h3 class="reader-cover-title">{publication.title}</h3>
            <p class="reader-cover-author">by {publication.author}</p>
            <p class="reader-cover-age">{ageBandLabel(publication.age_band)}</p>
            {#if publication.dedication.trim()}
              <p class="reader-cover-dedication"><em>{publication.dedication}</em></p>
            {/if}
          </div>
          <canvas
            class="quiet-ink"
            class:is-live={annotating}
            bind:this={canvasEl}
            aria-hidden="true"
            onpointerdown={onInkDown}
            onpointermove={onInkMove}
            onpointerup={endInkStroke}
            onpointercancel={endInkStroke}
          ></canvas>
        </div>
      </div>
    {:else if current}
      <div
        bind:this={sheetEl}
        class={`reader-page reader-layout-${current.layout} quiet-sheet`}
        class:has-art={imageUri !== null && current.layout !== "text-only"}
        class:screen-page={!annotating}
        class:wrap-art={wrapArt && viewWidth>=560}
        style={`--quiet-scale: ${readerSettings.typeScale}`}
        role="region"
        aria-label={`Page ${index} of ${pageCount}`}
        ontouchstart={handleTouchStart}
        ontouchend={handleTouchEnd}
      >
        <div class="screen-flow" bind:this={flow} onscroll={measureFlow} style:--screen-width={viewWidth+"px"}><div class="quiet-sheet-body">
          <canvas
            class="quiet-ink"
            class:is-live={annotating}
            bind:this={canvasEl}
            aria-hidden="true"
            onpointerdown={onInkDown}
            onpointermove={onInkMove}
            onpointerup={endInkStroke}
            onpointercancel={endInkStroke}
          ></canvas>
          {#if imageUri && current.layout !== "text-only"}
            <figure class="reader-art quiet-plate">
              <img
                src={imageUri}
                class={current.image_fit === "cover" ? "fit-cover" : "fit-contain"}
                alt={current.image_alt || "Page illustration"}
              />
              {#if current.caption.trim()}
                <figcaption>{current.caption}</figcaption>
              {/if}
            </figure>
          {/if}

          <div class="reader-text-block quiet-text-column">
            {#if renderBlocks.length > 0}
              <div
                class={`story-render align-${current.text_align} size-${current.font_size}`}
              >
                {#snippet wordSpan(part: { word: string; index: number })}
                  <!-- svelte-ignore a11y_click_events_have_key_events, a11y_no_static_element_interactions: word taps are pointer-only by design so tabs and screen readers treat story text as plain text -->
                  <span
                    class="quiet-word"
                    data-word-index={part.index}
                    title="Read from here (device voice)"
                    onclick={() => handleWordClick(part.index)}>{part.word}</span>
                {/snippet}
                {#each renderBlocks as block, bi (bi)}
                  {#if block.type === "heading"}
                    <h3>
                      {#each block.runs as run, ri (ri)}
                        {#if run.kind === "bold"}<strong
                            >{#each run.parts as part, pi (pi)}{#if part.kind === "word"}{@render wordSpan(part)}{:else}{part.text}{/if}{/each}</strong
                          >{:else if run.kind === "italic"}<em
                            >{#each run.parts as part, pi (pi)}{#if part.kind === "word"}{@render wordSpan(part)}{:else}{part.text}{/if}{/each}</em
                          >{:else}{#each run.parts as part, pi (pi)}{#if part.kind === "word"}{@render wordSpan(part)}{:else}{part.text}{/if}{/each}{/if}
                      {/each}
                    </h3>
                  {:else}
                    <p>
                      {#each block.runs as run, ri (ri)}
                        {#if run.kind === "bold"}<strong
                            >{#each run.parts as part, pi (pi)}{#if part.kind === "word"}{@render wordSpan(part)}{:else}{part.text}{/if}{/each}</strong
                          >{:else if run.kind === "italic"}<em
                            >{#each run.parts as part, pi (pi)}{#if part.kind === "word"}{@render wordSpan(part)}{:else}{part.text}{/if}{/each}</em
                          >{:else}{#each run.parts as part, pi (pi)}{#if part.kind === "word"}{@render wordSpan(part)}{:else}{part.text}{/if}{/each}{/if}
                      {/each}
                    </p>
                  {/if}
                {/each}
              </div>
            {:else}
              <p class="page-empty">This page has no story text yet.</p>
            {/if}
          </div>
        </div></div>
      </div>
    {/if}
  </div>

  {#if !isCover && audioUri}
    <div class="reader-audio-bar" role="region" aria-label="Read-aloud narration">
      <button type="button" class="btn btn-primary btn-compact" onclick={togglePlay}>
        {isPlaying ? "Pause" : "Play"}
      </button>
      <audio
        bind:this={audioEl}
        controls
        src={audioUri}
        aria-label={`Narration for page ${index}`}
        onplay={() => (isPlaying = true)}
        onpause={() => (isPlaying = false)}
        onended={handleAudioEnded}
      ></audio>
      <button
        type="button"
        class="btn btn-secondary btn-compact"
        class:is-pressed={autoAdvance}
        aria-pressed={autoAdvance}
        onclick={() => (autoAdvance = !autoAdvance)}
      >
        Auto-turn pages
      </button>
    </div>
  {:else if !isCover && hasAnyBookAudio}
    <p class="reader-audio-missing" role="status">
      No recorded narration attached to Page {index}.
    </p>
  {/if}

  {#if notesOpen}
    <aside
      id="quiet-study-panel"
      class="quiet-notes"
      aria-label="Study and author notes"
    >
      <div class="quiet-notes-header">
        <h3>Study notes</h3>
        <button
          type="button"
          class="btn btn-secondary btn-compact"
          aria-label="Close notes"
          onclick={() => (notesOpen = false)}
        >
          Close
        </button>
      </div>
      <section aria-label="Book details">
        <h4>Book</h4>
        <dl class="quiet-facts">
          <div><dt>Title</dt><dd>{publication.title}</dd></div>
          <div><dt>Author</dt><dd>{publication.author}</dd></div>
          <div><dt>Audience</dt><dd>{ageBandLabel(publication.age_band)}</dd></div>
          <div><dt>Trim</dt><dd>{trimLabel(publication.trim)}</dd></div>
          {#if publication.dedication.trim()}
            <div><dt>Dedication</dt><dd>{publication.dedication}</dd></div>
          {/if}
          {#if publication.credits.trim()}
            <div><dt>Credits</dt><dd>{publication.credits}</dd></div>
          {/if}
        </dl>
      </section>
      <section aria-label="Current page details">
        <h4>Page</h4>
        <dl class="quiet-facts">
          <div>
            <dt>Position</dt>
            <dd>{isCover ? "Cover" : `Page ${index} of ${pageCount}`}</dd>
          </div>
          <div><dt>Layout</dt><dd>{isCover ? "Cover" : (current?.layout ?? "-")}</dd></div>
          <div><dt>Artwork</dt><dd>{artworkNote}</dd></div>
          <div>
            <dt>Narration</dt>
            <dd>
              {hasRecorded
                ? "Recorded narration ready."
                : "No recorded narration for this page."}
            </dd>
          </div>
        </dl>
      </section>
      <section aria-label="Sources">
        <h4>Sources</h4>
        <ul class="quiet-sources">
          <li>Story text: the author's original text</li>
          <li>
            Artwork: {isCover
              ? publication.cover_image
                ? "cover image"
                : "no image"
              : hasPageArt
                ? "page image"
                : "no image on this page"}
          </li>
          <li>Narration: {hasRecorded ? "recorded audio" : "device voice"}</li>
        </ul>
      </section>
      <section aria-label="Private notes">
        <h4><label for="quiet-notes-input">My notes for this page</label></h4>
        <p class="quiet-private-note">Private local notes, saved on this device only.</p>
        <textarea
          id="quiet-notes-input"
          class="quiet-notes-input"
          rows="5"
          value={notesText}
          oninput={(e) => saveNotesInput(e.currentTarget.value)}
          placeholder="Write what you noticed on this page."
        ></textarea>
      </section>
      <section aria-label="Reading help">
        <h4>Reading help</h4>
        {#if isCover || wordCount === 0}
          <p class="quiet-private-note">No story text on the cover.</p>
        {:else}
          <dl class="quiet-facts">
            <div><dt>Words</dt><dd>{wordCount}</dd></div>
            <div><dt>Sentences</dt><dd>{sentenceCount}</dd></div>
            <div><dt>Avg words per sentence</dt><dd>{avgWords}</dd></div>
          </dl>
        {/if}
      </section>
    </aside>
  {/if}
{/if}
</section>
