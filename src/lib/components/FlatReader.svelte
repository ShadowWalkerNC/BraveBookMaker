<script lang="ts">
  import { readCoverImage, readPageAudio, readPageImage } from "../api";
  import { parseStoryBlocks } from "../richtext";
  import type { Publication } from "../types";

  interface Props {
    publication: Publication;
    onBack: () => void;
    onEdit?: () => void;
  }

  let { publication, onBack, onEdit }: Props = $props();

  let headingEl = $state<HTMLHeadingElement | null>(null);
  let index = $state(0);
  let coverUri = $state<string | null>(null);
  let imageUri = $state<string | null>(null);
  let audioUri = $state<string | null>(null);
  let audioEl = $state<HTMLAudioElement | null>(null);
  let isPlaying = $state(false);
  let autoAdvance = $state(false);
  let pendingAutoPlay = false;
  let touchStartX = $state<number | null>(null);
  let touchStartY = $state<number | null>(null);

  let pageCount = $derived(publication.pages.length);
  let isCover = $derived(index === 0);
  let current = $derived(index > 0 ? (publication.pages[index - 1] ?? null) : null);
  let blocks = $derived(current ? parseStoryBlocks(current.text) : []);

  $effect(() => {
    void publication.id;
    index = 0;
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
      index += 1;
    }
  }

  function prev() {
    if (index > 0) {
      stopAudio();
      index -= 1;
    }
  }

  function next() {
    if (index < pageCount) {
      stopAudio();
      index += 1;
    }
  }

  function handleKeydown(event: KeyboardEvent) {
    if (event.defaultPrevented) return;
    if (event.key === "Escape") {
      stopAudio();
      onBack();
    } else if (event.key === "ArrowLeft") prev();
    else if (event.key === "ArrowRight") next();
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
    if (dx <= -48) next();
    else if (dx >= 48) prev();
  }
</script>

<svelte:window onkeydown={handleKeydown} />

<div class="toolbar">
  <button type="button" class="btn btn-secondary" onclick={onBack} aria-label="Back to library">
    &larr; Library
  </button>
  <h2 tabindex="-1" bind:this={headingEl}>{publication.title}</h2>
  {#if onEdit}
    <button type="button" class="btn btn-secondary" onclick={onEdit}>Open Builder</button>
  {/if}
</div>

<p class="byline">by {publication.author} &middot; Ages {publication.age_band}</p>

{#if pageCount === 0}
  <p>This book has no pages yet.</p>
{:else}
  {#if isCover}
    <div
      class="reader-page reader-cover"
      style={`--cover-color: ${publication.cover_color || "#8c3f1d"}`}
      role="region"
      aria-label="Book cover"
      ontouchstart={handleTouchStart}
      ontouchend={handleTouchEnd}
    >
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
        <p class="reader-cover-age">Ages {publication.age_band}</p>
      </div>
    </div>
  {:else if current}
    <div
      class={`reader-page reader-layout-${current.layout}`}
      class:has-art={imageUri !== null && current.layout !== "text-only"}
      role="region"
      aria-label={`Page ${index} of ${pageCount}`}
      ontouchstart={handleTouchStart}
      ontouchend={handleTouchEnd}
    >
      {#if imageUri && current.layout !== "text-only"}
        <figure class="reader-art">
          <img
            src={imageUri}
            class={current.image_fit === "cover" ? "fit-cover" : "fit-contain"}
            alt={current.image_alt || "Page illustration"}
          />
        </figure>
      {/if}

      <div class="reader-text-block">
        {#if blocks.length > 0}
          <div
            class={`story-render align-${current.text_align} size-${current.font_size}`}
          >
            {#each blocks as block}
              {#if block.type === "heading"}
                <h3>
                  {#each block.runs as run}
                    {#if run.kind === "bold"}<strong>{run.text}</strong>{:else if run.kind === "italic"}<em>{run.text}</em>{:else}{run.text}{/if}
                  {/each}
                </h3>
              {:else}
                <p>
                  {#each block.runs as run}
                    {#if run.kind === "bold"}<strong>{run.text}</strong>{:else if run.kind === "italic"}<em>{run.text}</em>{:else}{run.text}{/if}
                  {/each}
                </p>
              {/if}
            {/each}
          </div>
        {:else}
          <p class="page-empty">This page has no story text yet.</p>
        {/if}
      </div>
    </div>
  {/if}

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
  {/if}

  <nav class="reader-nav" aria-label="Reader pages">
    <button type="button" class="btn btn-secondary" onclick={prev} disabled={index === 0}>
      &larr; Previous
    </button>
    <span class="reader-count" role="status" aria-live="polite">
      {index === 0 ? "Cover" : `Page ${index} of ${pageCount}`}
    </span>
    <button
      type="button"
      class="btn btn-secondary"
      onclick={next}
      disabled={index === pageCount}
    >
      Next &rarr;
    </button>
  </nav>
{/if}
