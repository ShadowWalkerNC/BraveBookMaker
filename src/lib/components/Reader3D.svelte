<script lang="ts">
  import { untrack } from "svelte";
  import * as THREE from "three";
  import { readCoverImage, readPageAudio, readPageImage } from "../api";
  import { flipLeafFor, spreadFor, type SpreadLeaf } from "../pageSpread";
  import { canvasPageLines, canvasPreviewIssue, wrapCanvasLines, loadExpectedArtwork, type TextMeasurer } from "../readerCanvasLayout";
  import { ageBandLabel, type Publication, type PublicationPage } from "../types";
  import { isWebGLAvailable, prefersReducedMotion } from "../webgl";
  import FlatReader from "./FlatReader.svelte";

  interface Props {
    publication: Publication;
    onBack: () => void;
    onEdit?: () => void;
    onSwitchFlat?: () => void;
    /** Page to open on (cover = 0); lets the parent preserve position across reader modes. */
    initialIndex?: number;
    onIndexChange?: (index: number) => void;
  }

  let { publication, onBack, onEdit, onSwitchFlat, initialIndex = 0, onIndexChange }: Props = $props();

  function clampIndex(i: number): number {
    return Math.min(Math.max(0, i), publication.pages.length);
  }

  // initialIndex is intentionally initial-only: later turns report via onIndexChange.
  let index = $state(untrack(() => clampIndex(initialIndex)));

  function setIndex(nextIdx: number) {
    const clamped = clampIndex(nextIdx);
    if (clamped === index) return;
    index = clamped;
    onIndexChange?.(clamped);
  }
  let hostEl = $state<HTMLDivElement | null>(null);
  let webglFailed = $state(false);
  let audioUri = $state<string | null>(null);
  let audioEl = $state<HTMLAudioElement | null>(null);
  let isPlaying = $state(false);
  let autoAdvance = $state(false);
  let pendingAutoPlay = false;

  const reducedMotion = prefersReducedMotion();
  let renderFidelityFailed = $state(false);
  let artFidelityFailed = $state(false);
  let artReady = $state(false);
  function canvasMeasure(ctx: CanvasRenderingContext2D): TextMeasurer {
    return (font, text) => { ctx.font = font; return ctx.measureText(text).width; };
  }
  let fidelityIssue = $derived.by(() => {
    if (artFidelityFailed) return "Declared artwork could not be loaded completely for 3D.";
    if (renderFidelityFailed) return "The page cannot be drawn completely.";
    if (reducedMotion || webglFailed || !isWebGLAvailable()) return null;
    const ctx = document.createElement("canvas").getContext("2d");
    return ctx ? canvasPreviewIssue(publication, canvasMeasure(ctx)) : "The canvas cannot measure page text.";
  });
  const canUse3D = $derived(!reducedMotion && !webglFailed && !fidelityIssue && isWebGLAvailable());

  let pageCount = $derived(publication.pages.length);
  let isCover = $derived(index === 0);
  let current = $derived(index > 0 ? (publication.pages[index - 1] ?? null) : null);

  let decodedArt = $state<Record<string, HTMLImageElement>>({});

  function decodeImage(uri: string): Promise<HTMLImageElement> {
    return new Promise((resolve, reject) => {
      const image = new Image();
      const timer = setTimeout(() => fail(), 15000);
      function cleanup() {
        clearTimeout(timer);
        image.onload = null;
        image.onerror = null;
      }
      function fail() { cleanup(); reject(new Error("Declared artwork decode failed.")); }
      image.onerror = fail;
      image.onload = () => {
        cleanup();
        if (!image.naturalWidth || !image.naturalHeight) {
          reject(new Error("Declared artwork has invalid dimensions."));
          return;
        }
        resolve(image);
      };
      image.src = uri;
    });
  }

  // Do not display a partial 3D book while declared art is still loading.
  $effect(() => {
    if (!canUse3D) return;
    const pub = publication;
    let active = true;
    artReady = false;
    const requests: { key: string; read: () => Promise<string | null> }[] = [];
    if (pub.cover_image) requests.push({ key: "cover:", read: () => readCoverImage(pub.id) });
    for (const page of pub.pages) {
      if (page.image_file && page.layout !== "text-only") {
        requests.push({ key: `page:${page.id}`, read: () => readPageImage(pub.id, page.id) });
      }
    }
    loadExpectedArtwork(requests, decodeImage, () => active)
      .then((images) => {
        if (!active) return;
        decodedArt = images;
        artReady = true;
      })
      .catch(() => { if (active) artFidelityFailed = true; });
    return () => { active = false; };
  });

  // Load narration audio for current page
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

  function drawCoverCanvas(pub: Publication, img?: HTMLImageElement): HTMLCanvasElement {
    const c = document.createElement("canvas");
    c.width = 640;
    c.height = 800;
    const ctx = c.getContext("2d")!;
    ctx.fillStyle = pub.cover_color || "#8c3f1d";
    ctx.fillRect(0, 0, 640, 800);
    if (img) {
      // Keep the original cover completely visible; metadata uses its own area.
      const scale = Math.min(640 / img.width, 580 / img.height);
      const dw = img.width * scale;
      const dh = img.height * scale;
      ctx.drawImage(img, (640 - dw) / 2, (580 - dh) / 2, dw, dh);
    } else {
      ctx.fillStyle = "rgba(255,253,248,0.4)";
      ctx.fillRect(96, 92, 448, 10);
      ctx.fillRect(96, 698, 448, 10);
    }
    ctx.fillStyle = "#fffdf8";
    ctx.textAlign = "center";
    const titleFont = "bold 42px Georgia, serif";
    const lines = wrapCanvasLines(canvasMeasure(ctx), titleFont, pub.title, 520);
    if (!lines || lines.length > 2) { renderFidelityFailed = true; return c; }
    ctx.font = titleFont;
    const y0 = img ? 640 : 340;
    lines.forEach((l, i) => ctx.fillText(l, 320, y0 + i * 50));
    ctx.font = "600 26px system-ui, sans-serif";
    ctx.fillStyle = "rgba(255,253,248,0.9)";
    ctx.fillText(`by ${pub.author}`, 320, img ? 765 : 550);
    return c;
  }

  function drawPageCanvas(page: PublicationPage | null, pageNum: number, img?: HTMLImageElement): HTMLCanvasElement {
    const c = document.createElement("canvas");
    c.width = 640;
    c.height = 800;
    const ctx = c.getContext("2d")!;
    ctx.fillStyle = "#fffdf8";
    ctx.fillRect(0, 0, 640, 800);
    ctx.strokeStyle = "#dfd2bc";
    ctx.lineWidth = 4;
    ctx.strokeRect(2, 2, 636, 796);
    if (!page) {
      return c;
    }

    const hasArt = !!img && page.layout !== "text-only";
    if (img && hasArt) {
      const boxW = 544;
      const boxH = 380;
      const bx = 48;
      const by = 48;
      ctx.fillStyle = "#f4ecdc";
      ctx.fillRect(bx, by, boxW, boxH);
      const scale =
        page.image_fit === "cover"
          ? Math.max(boxW / img.width, boxH / img.height)
          : Math.min(boxW / img.width, boxH / img.height);
      const dw = img.width * scale;
      const dh = img.height * scale;
      ctx.save();
      ctx.beginPath();
      ctx.rect(bx, by, boxW, boxH);
      ctx.clip();
      ctx.drawImage(img, bx + (boxW - dw) / 2, by + (boxH - dh) / 2, dw, dh);
      ctx.restore();
    }
    const lines = canvasPageLines(page, canvasMeasure(ctx), hasArt);
    if (lines === null) { renderFidelityFailed = true; return c; }
    ctx.fillStyle = "#261d15";
    ctx.textAlign = page.text_align === "center" ? "center" : page.text_align === "right" ? "right" : "left";
    const xAnchor = page.text_align === "center" ? 320 : page.text_align === "right" ? 588 : 52;
    for (const line of lines) {
      ctx.font = line.font;
      ctx.fillText(line.text, xAnchor, line.y);
    }

    ctx.textAlign = "center";
    ctx.font = "600 20px system-ui, sans-serif";
    ctx.fillStyle = "#7b6c5a";
    ctx.fillText(`${pageNum}`, 320, 764);
    return c;
  }

  let triggerFlip: ((dir: "next" | "prev") => void) | null = null;

  $effect(() => {
    if (!canUse3D || !artReady || !hostEl) return;
    const container = hostEl;
    const pub = publication;
    const loadedImgs = decodedArt;

    let renderer: THREE.WebGLRenderer;
    try {
      renderer = new THREE.WebGLRenderer({ antialias: true });
    } catch {
      webglFailed = true;
      return;
    }

    const scene = new THREE.Scene();
    scene.background = new THREE.Color(0xf1e7d5);

    const w = Math.max(320, container.clientWidth || 860);
    const h = Math.max(300, container.clientHeight || 460);
    const camera = new THREE.PerspectiveCamera(34, w / h, 0.1, 40);
    camera.position.set(0, 0.15, 5.2);
    camera.lookAt(0, 0, 0);

    renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
    renderer.setSize(w, h);
    renderer.domElement.className = "reader3d-canvas";
    renderer.domElement.setAttribute("aria-label", `3D page-flip reader for ${pub.title}`);
    container.replaceChildren(renderer.domElement);

    scene.add(new THREE.AmbientLight(0xfffaf0, 1.55));
    const key = new THREE.DirectionalLight(0xffffff, 0.9);
    key.position.set(2.5, 4, 5);
    scene.add(key);

    const bookCoverBacking = new THREE.Mesh(
      new THREE.BoxGeometry(4.56, 2.94, 0.08),
      new THREE.MeshStandardMaterial({ color: pub.cover_color || "#8c3f1d", roughness: 0.78 }),
    );
    bookCoverBacking.position.set(0, 0, -0.06);
    scene.add(bookCoverBacking);

    const pageGeo = new THREE.PlaneGeometry(2.2, 2.75);
    const leftMat = new THREE.MeshStandardMaterial({ color: 0xfbf5e8, roughness: 0.92 });
    const rightMat = new THREE.MeshStandardMaterial({ color: 0xfffdf8, roughness: 0.92 });
    const leafFrontMat = new THREE.MeshStandardMaterial({ color: 0xfffdf8, roughness: 0.9, side: THREE.FrontSide });
    const leafBackMat = new THREE.MeshStandardMaterial({ color: 0xfbf5e8, roughness: 0.9, side: THREE.BackSide });

    const leftMesh = new THREE.Mesh(pageGeo, leftMat);
    leftMesh.position.set(-1.1, 0, 0);
    scene.add(leftMesh);

    const rightMesh = new THREE.Mesh(pageGeo, rightMat);
    rightMesh.position.set(1.1, 0, 0);
    scene.add(rightMesh);

    const pivot = new THREE.Group();
    pivot.position.set(0, 0, 0.02);
    const leafFront = new THREE.Mesh(pageGeo, leafFrontMat);
    leafFront.position.set(1.1, 0, 0);
    const leafBack = new THREE.Mesh(pageGeo, leafBackMat);
    leafBack.position.set(1.1, 0, 0);
    pivot.add(leafFront, leafBack);
    pivot.visible = false;
    scene.add(pivot);

    const texCache: THREE.CanvasTexture[] = [];
    let disposed = false;

    function textureForPageIdx(pageIdx: number): THREE.CanvasTexture {
      let canvas: HTMLCanvasElement;
      if (pageIdx <= 0) {
        canvas = drawCoverCanvas(pub, loadedImgs["cover:"]);
      } else {
        const p = pub.pages[pageIdx - 1] ?? null;
        canvas = drawPageCanvas(p, pageIdx, p ? loadedImgs[`page:${p.id}`] : undefined);
      }
      const tex = new THREE.CanvasTexture(canvas);
      tex.colorSpace = THREE.SRGBColorSpace;
      texCache.push(tex);
      return tex;
    }

    function blankTexture(): THREE.CanvasTexture {
      const bt = new THREE.CanvasTexture(drawPageCanvas(null, 0));
      bt.colorSpace = THREE.SRGBColorSpace;
      texCache.push(bt);
      return bt;
    }

    function textureForLeaf(leaf: SpreadLeaf): THREE.CanvasTexture {
      if (leaf.kind === "blank") return blankTexture();
      return textureForPageIdx(leaf.kind === "cover" ? 0 : leaf.page);
    }

    // Cover is its own spread (see pageSpread.ts): it never sits beside page 1.
    function refreshSpread() {
      const spread = spreadFor(index);
      rightMat.map = textureForLeaf(spread.right);
      rightMat.needsUpdate = true;
      leftMat.map = textureForLeaf(spread.left);
      leftMat.needsUpdate = true;
    }

    let flipping = false;
    let flipStart = 0;
    let flipDir: "next" | "prev" = "next";
    const flipMs = 450;

    triggerFlip = (dir) => {
      if (flipping) return;
      flipDir = dir;
      flipping = true;
      flipStart = performance.now();
      pivot.visible = true;
      // The leaf is the page being turned (see pageSpread.ts).
      const leaf = flipLeafFor(index, dir);
      leafFrontMat.map = textureForLeaf(leaf.front);
      leafFrontMat.needsUpdate = true;
      leafBackMat.map = textureForLeaf(leaf.back);
      leafBackMat.needsUpdate = true;
    };

    // Click/drag page turns: click right side = next, left side = previous;
    // a horizontal drag past the threshold turns in the drag direction.
    const DRAG_THRESHOLD_PX = 40;
    let pressX: number | null = null;
    let pressY: number | null = null;

    function onCanvasPointerDown(e: PointerEvent) {
      pressX = e.clientX;
      pressY = e.clientY;
    }

    function onCanvasPointerUp(e: PointerEvent) {
      if (pressX === null || pressY === null) return;
      const dx = e.clientX - pressX;
      const dy = e.clientY - pressY;
      pressX = null;
      pressY = null;
      if (Math.abs(dx) >= DRAG_THRESHOLD_PX && Math.abs(dx) > Math.abs(dy) * 1.5) {
        if (dx < 0) next();
        else prev();
        return;
      }
      if (Math.hypot(dx, dy) > 12) return;
      const rect = renderer.domElement.getBoundingClientRect();
      if (e.clientX - rect.left >= rect.width / 2) next();
      else prev();
    }

    function onCanvasPointerCancel() {
      pressX = null;
      pressY = null;
    }

    renderer.domElement.addEventListener("pointerdown", onCanvasPointerDown);
    renderer.domElement.addEventListener("pointerup", onCanvasPointerUp);
    renderer.domElement.addEventListener("pointercancel", onCanvasPointerCancel);

    refreshSpread();

    const ro = new ResizeObserver(() => {
      if (disposed) return;
      const nw = Math.max(320, container.clientWidth || 860);
      const nh = Math.max(300, container.clientHeight || 460);
      camera.aspect = nw / nh;
      camera.updateProjectionMatrix();
      renderer.setSize(nw, nh);
    });
    ro.observe(container);

    let lastRenderedIdx = index;
    let rafId = 0;
    function animate(now: number) {
      if (disposed) return;
      if (flipping) {
        const t = Math.min(1, (now - flipStart) / flipMs);
        const eased = 0.5 - Math.cos(t * Math.PI) * 0.5;
        pivot.rotation.y = flipDir === "next" ? -Math.PI * eased : -Math.PI * (1 - eased);
        if (t >= 1) {
          flipping = false;
          pivot.visible = false;
          pivot.rotation.y = 0;
          lastRenderedIdx = index;
          refreshSpread();
        }
      } else if (lastRenderedIdx !== index) {
        lastRenderedIdx = index;
        refreshSpread();
      }
      renderer.render(scene, camera);
      rafId = requestAnimationFrame(animate);
    }
    rafId = requestAnimationFrame(animate);

    return () => {
      disposed = true;
      triggerFlip = null;
      cancelAnimationFrame(rafId);
      ro.disconnect();
      renderer.domElement.removeEventListener("pointerdown", onCanvasPointerDown);
      renderer.domElement.removeEventListener("pointerup", onCanvasPointerUp);
      renderer.domElement.removeEventListener("pointercancel", onCanvasPointerCancel);
      for (const tex of texCache) tex.dispose();
      pageGeo.dispose();
      leftMat.dispose();
      rightMat.dispose();
      leafFrontMat.dispose();
      leafBackMat.dispose();
      bookCoverBacking.geometry.dispose();
      (bookCoverBacking.material as THREE.Material).dispose();
      renderer.dispose();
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

  function prev() {
    if (index > 0) {
      stopAudio();
      triggerFlip?.("prev");
      setIndex(index - 1);
    }
  }

  function next() {
    if (index < pageCount) {
      stopAudio();
      triggerFlip?.("next");
      setIndex(index + 1);
    }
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
      triggerFlip?.("next");
      setIndex(index + 1);
    }
  }

  function handleKeydown(event: KeyboardEvent) {
    if (!canUse3D || event.defaultPrevented) return;
    if (event.key === "Escape") {
      stopAudio();
      onBack();
    } else if (event.key === "ArrowLeft") prev();
    else if (event.key === "ArrowRight") next();
  }
</script>

<svelte:window onkeydown={handleKeydown} />

{#if !canUse3D}
  <p class="shelf3d-fallback-note" role="status">
    {#if reducedMotion}
      Showing Quiet Page because reduced motion is enabled.
    {:else if fidelityIssue}
      {fidelityIssue} Showing the complete accessible Quiet Page instead.
    {:else}
      3D WebGL is unavailable on this display; showing the accessible Quiet Page.
    {/if}
  </p>
  <FlatReader
    {publication}
    {onBack}
    {onEdit}
    initialIndex={index}
    onIndexChange={(i) => {
      index = i;
      onIndexChange?.(i);
    }}
  />
{:else}
  <div class="toolbar">
    <button type="button" class="btn btn-secondary" onclick={() => { stopAudio(); onBack(); }}>
      &larr; Library
    </button>
    <h2>{publication.title}</h2>
    <div class="form-actions">
      {#if onEdit}
        <button type="button" class="btn btn-secondary" onclick={() => { stopAudio(); onEdit?.(); }}>
          Open Builder
        </button>
      {/if}
    </div>
  </div>

  <p class="byline">by {publication.author} &middot; {ageBandLabel(publication.age_band)}</p>

  <nav class="reader-nav" aria-label="Reader pages">
    <button type="button" class="btn btn-secondary" onclick={prev} disabled={index === 0}>
      &larr; Previous
    </button>
    <span class="reader-count" role="status" aria-live="polite">
      {index === 0 ? "Cover" : `Page ${index} of ${pageCount}`}
    </span>
    <button type="button" class="btn btn-secondary" onclick={next} disabled={index === pageCount}>
      Next &rarr;
    </button>
  </nav>

  {#if artReady}
    <div class="reader3d-frame">
      <div class="reader3d-stage" bind:this={hostEl}></div>
      <p class="reader3d-hint" role="note">Click or drag to turn the page</p>
    </div>
  {:else}
    <p role="status">Checking the book's original artwork before showing 3D&hellip;</p>
    {#if onSwitchFlat}
      <button type="button" class="btn btn-secondary" onclick={onSwitchFlat}>Read Quiet Page now</button>
    {/if}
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
{/if}
