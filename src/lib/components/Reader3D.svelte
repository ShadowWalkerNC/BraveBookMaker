<script lang="ts">
  import * as THREE from "three";
  import { readCoverImage, readPageAudio, readPageImage } from "../api";
  import { parseStoryBlocks } from "../richtext";
  import type { Publication, PublicationPage } from "../types";
  import { isWebGLAvailable, prefersReducedMotion } from "../webgl";
  import FlatReader from "./FlatReader.svelte";

  interface Props {
    publication: Publication;
    onBack: () => void;
    onEdit?: () => void;
    onSwitchFlat?: () => void;
  }

  let { publication, onBack, onEdit, onSwitchFlat }: Props = $props();

  let index = $state(0);
  let hostEl = $state<HTMLDivElement | null>(null);
  let webglFailed = $state(false);
  let audioUri = $state<string | null>(null);
  let audioEl = $state<HTMLAudioElement | null>(null);
  let isPlaying = $state(false);
  let autoAdvance = $state(false);
  let pendingAutoPlay = false;

  const reducedMotion = prefersReducedMotion();
  const canUse3D = $derived(!reducedMotion && !webglFailed && isWebGLAvailable());

  let pageCount = $derived(publication.pages.length);
  let isCover = $derived(index === 0);
  let current = $derived(index > 0 ? (publication.pages[index - 1] ?? null) : null);

  let coverUri = $state<string | null>(null);
  let pageUris = $state<Record<string, string>>({});

  // Preload cover & story illustrations as local data URIs for crisp 3D canvas textures.
  $effect(() => {
    const pub = publication;
    let active = true;
    if (pub.cover_image) {
      readCoverImage(pub.id)
        .then((u) => {
          if (active) coverUri = u;
        })
        .catch(() => {});
    } else {
      coverUri = null;
    }
    const withArt = pub.pages.filter((p) => p.image_file && p.layout !== "text-only");
    Promise.all(
      withArt.map(async (p) => {
        try {
          const u = await readPageImage(pub.id, p.id);
          return u ? ([p.id, u] as const) : null;
        } catch {
          return null;
        }
      }),
    ).then((pairs) => {
      if (!active) return;
      const map: Record<string, string> = {};
      for (const pair of pairs) {
        if (pair) map[pair[0]] = pair[1];
      }
      pageUris = map;
    });
    return () => {
      active = false;
    };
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

  function wrapLines(ctx: CanvasRenderingContext2D, text: string, maxW: number): string[] {
    const words = text.split(/\s+/).filter(Boolean);
    const lines: string[] = [];
    let cur = "";
    for (const w of words) {
      const next = cur ? `${cur} ${w}` : w;
      if (ctx.measureText(next).width <= maxW) {
        cur = next;
      } else {
        if (cur) lines.push(cur);
        cur = w;
      }
    }
    if (cur) lines.push(cur);
    return lines;
  }

  function drawCoverCanvas(pub: Publication, img?: HTMLImageElement): HTMLCanvasElement {
    const c = document.createElement("canvas");
    c.width = 640;
    c.height = 800;
    const ctx = c.getContext("2d")!;
    ctx.fillStyle = pub.cover_color || "#8c3f1d";
    ctx.fillRect(0, 0, 640, 800);
    if (img) {
      const scale = Math.max(640 / img.width, 800 / img.height);
      const dw = img.width * scale;
      const dh = img.height * scale;
      ctx.drawImage(img, (640 - dw) / 2, (800 - dh) / 2, dw, dh);
      ctx.fillStyle = "rgba(24,18,12,0.58)";
      ctx.fillRect(0, 600, 640, 200);
    } else {
      ctx.fillStyle = "rgba(255,253,248,0.4)";
      ctx.fillRect(96, 92, 448, 10);
      ctx.fillRect(96, 698, 448, 10);
    }
    ctx.fillStyle = "#fffdf8";
    ctx.textAlign = "center";
    ctx.font = "bold 54px Georgia, serif";
    const lines = wrapLines(ctx, pub.title, 520).slice(0, 3);
    const y0 = img ? 672 : 340;
    lines.forEach((l, i) => ctx.fillText(l, 320, y0 + i * 62));
    ctx.font = "600 30px system-ui, sans-serif";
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

    let textTop = 86;
    if (img && page.layout !== "text-only") {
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
      textTop = 472;
    }

    const blocks = parseStoryBlocks(page.text);
    const fontSize = page.font_size === "lg" ? 34 : page.font_size === "sm" ? 24 : 28;
    ctx.fillStyle = "#261d15";
    ctx.textAlign = page.text_align === "center" ? "center" : page.text_align === "right" ? "right" : "left";
    const xAnchor = page.text_align === "center" ? 320 : page.text_align === "right" ? 588 : 52;
    let y = textTop;
    for (const block of blocks) {
      const plain = block.runs.map((r) => r.text).join("");
      ctx.font = block.type === "heading" ? `bold ${fontSize + 8}px Georgia, serif` : `${fontSize}px Georgia, serif`;
      const lines = wrapLines(ctx, plain, 536);
      for (const line of lines) {
        if (y > 720) break;
        ctx.fillText(line, xAnchor, y);
        y += fontSize * 1.45;
      }
      y += fontSize * 0.45;
    }

    ctx.textAlign = "center";
    ctx.font = "600 20px system-ui, sans-serif";
    ctx.fillStyle = "#7b6c5a";
    ctx.fillText(`${pageNum}`, 320, 764);
    return c;
  }

  let triggerFlip: ((dir: "next" | "prev") => void) | null = null;

  $effect(() => {
    if (!canUse3D || !hostEl) return;
    const container = hostEl;
    const pub = publication;
    const cUri = coverUri;
    const pUris = pageUris;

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

    const loadedImgs: Record<string, HTMLImageElement> = {};
    const texCache: THREE.CanvasTexture[] = [];
    let disposed = false;

    function textureForPageIdx(pageIdx: number): THREE.CanvasTexture {
      let canvas: HTMLCanvasElement;
      if (pageIdx <= 0) {
        canvas = drawCoverCanvas(pub, loadedImgs["__cover"]);
      } else {
        const p = pub.pages[pageIdx - 1] ?? null;
        canvas = drawPageCanvas(p, pageIdx, p ? loadedImgs[p.id] : undefined);
      }
      const tex = new THREE.CanvasTexture(canvas);
      tex.colorSpace = THREE.SRGBColorSpace;
      texCache.push(tex);
      return tex;
    }

    function refreshSpread() {
      const idx = index;
      const rightTex = textureForPageIdx(idx);
      rightMat.map = rightTex;
      rightMat.needsUpdate = true;

      if (idx > 0) {
        const leftTex = textureForPageIdx(idx - 1);
        leftMat.map = leftTex;
      } else {
        const blank = drawPageCanvas(null, 0);
        const bt = new THREE.CanvasTexture(blank);
        bt.colorSpace = THREE.SRGBColorSpace;
        texCache.push(bt);
        leftMat.map = bt;
      }
      leftMat.needsUpdate = true;
    }

    if (cUri) {
      const img = new Image();
      img.onload = () => {
        if (disposed) return;
        loadedImgs["__cover"] = img;
        refreshSpread();
      };
      img.src = cUri;
    }
    for (const [pid, uri] of Object.entries(pUris)) {
      const img = new Image();
      img.onload = () => {
        if (disposed) return;
        loadedImgs[pid] = img;
        refreshSpread();
      };
      img.src = uri;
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
      const frontTex = textureForPageIdx(dir === "next" ? index : Math.min(pub.pages.length, index + 1));
      const backTex = textureForPageIdx(dir === "next" ? Math.min(pub.pages.length, index + 1) : index);
      leafFrontMat.map = frontTex;
      leafFrontMat.needsUpdate = true;
      leafBackMat.map = backTex;
      leafBackMat.needsUpdate = true;
    };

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
      index -= 1;
    }
  }

  function next() {
    if (index < pageCount) {
      stopAudio();
      triggerFlip?.("next");
      index += 1;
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
</script>

<svelte:window onkeydown={handleKeydown} />

{#if !canUse3D}
  <p class="shelf3d-fallback-note" role="status">
    {#if reducedMotion}
      Showing Flat Reader because reduced motion is enabled.
    {:else}
      3D WebGL is unavailable on this display; showing the accessible Flat Reader.
    {/if}
  </p>
  <FlatReader {publication} {onBack} {onEdit} />
{:else}
  <div class="toolbar">
    <button type="button" class="btn btn-secondary" onclick={() => { stopAudio(); onBack(); }}>
      &larr; Library
    </button>
    <h2>{publication.title}</h2>
    <div class="form-actions">
      {#if onSwitchFlat}
        <button type="button" class="btn btn-secondary" onclick={() => { stopAudio(); onSwitchFlat?.(); }}>
          Flat Reader
        </button>
      {/if}
      {#if onEdit}
        <button type="button" class="btn btn-secondary" onclick={() => { stopAudio(); onEdit?.(); }}>
          Open Builder
        </button>
      {/if}
    </div>
  </div>

  <p class="byline">by {publication.author} &middot; Ages {publication.age_band}</p>

  <div class="reader3d-stage" bind:this={hostEl}></div>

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
    <button type="button" class="btn btn-secondary" onclick={next} disabled={index === pageCount}>
      Next &rarr;
    </button>
  </nav>
{/if}
