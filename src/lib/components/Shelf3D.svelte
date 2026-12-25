<script lang="ts">
  import * as THREE from "three";
  import {
    clamp01,
    easeInOutCubic,
    easeOutBack,
    easeOutCubic,
    moveToward,
    shelfTargets,
    SHELF_HOVER_SECONDS,
    SHELF_PULL_SECONDS,
    SHELF_ROT_SECONDS,
    SHELF_SHIFT_SECONDS,
  } from "../shelfMotion";
  import { ageBandLabel, trimAspectRatio, trimLabel, type Book } from "../types";
  import { isWebGLAvailable, prefersReducedMotion } from "../webgl";
  import SpineShelf from "./SpineShelf.svelte";

  interface Props {
    books: Book[];
    coverUris?: Record<string, string | null>;
    deletingId: string | null;
    exportingId: string | null;
    onOpen: (book: Book) => void;
    onEdit: (book: Book) => void;
    onExportPdf: (book: Book) => void;
    onExportEpub: (book: Book) => void;
    onDelete: (book: Book) => void;
  }

  let {
    books,
    coverUris = {},
    deletingId,
    exportingId,
    onOpen,
    onEdit,
    onExportPdf,
    onExportEpub,
    onDelete,
  }: Props = $props();

  let selectedId = $state<string | null>(null);
  let confirmingDeleteId = $state<string | null>(null);
  let hostEl = $state<HTMLDivElement | null>(null);
  let webglFailed = $state(false);

  const reducedMotion = prefersReducedMotion();
  const canUse3D = $derived(!reducedMotion && !webglFailed && isWebGLAvailable());

  // Idle state: no selection until the user explicitly picks a book.
  let selectedBook = $derived(books.find((b) => b.id === selectedId) ?? null);

  // Non-reactive lookup so the animation loop reads latest selection immediately.
  let activeBookId = "";
  let hoveredBookId = "";
  $effect(() => {
    activeBookId = selectedBook?.id ?? "";
  });

  function reshelve() {
    selectedId = null;
    confirmingDeleteId = null;
  }

  function handleKeydown(event: KeyboardEvent) {
    if (event.defaultPrevented) return;
    // Escape reshelves the selected book (App-level Escape only acts on the "new" view).
    if (event.key === "Escape" && selectedId !== null) {
      reshelve();
    }
  }

  function pct(book: Book): number {
    return book.page_count > 0
      ? Math.round((book.written_pages / book.page_count) * 100)
      : 0;
  }

  function wrapLines(
    ctx: CanvasRenderingContext2D,
    text: string,
    maxWidth: number,
    maxLines: number,
  ): string[] {
    const words = text.split(/\s+/).filter(Boolean);
    const lines: string[] = [];
    let current = "";
    for (const word of words) {
      const candidate = current ? `${current} ${word}` : word;
      if (ctx.measureText(candidate).width <= maxWidth) {
        current = candidate;
      } else {
        if (current) lines.push(current);
        current = word;
        if (lines.length === maxLines - 1) break;
      }
    }
    if (current && lines.length < maxLines) lines.push(current);
    return lines;
  }

  function makeSpineTexture(book: Book): THREE.CanvasTexture {
    const canvas = document.createElement("canvas");
    canvas.width = 256;
    canvas.height = 768;
    const ctx = canvas.getContext("2d")!;
    const base = book.cover_color || "#8c3f1d";
    ctx.fillStyle = base;
    ctx.fillRect(0, 0, 256, 768);

    // Subtle cloth spine shadow bands
    const grad = ctx.createLinearGradient(0, 0, 256, 0);
    grad.addColorStop(0, "rgba(0,0,0,0.22)");
    grad.addColorStop(0.2, "rgba(255,255,255,0.08)");
    grad.addColorStop(0.8, "rgba(255,255,255,0.03)");
    grad.addColorStop(1, "rgba(0,0,0,0.26)");
    ctx.fillStyle = grad;
    ctx.fillRect(0, 0, 256, 768);

    // Top & bottom decorative bands
    ctx.fillStyle = "rgba(255,253,248,0.42)";
    ctx.fillRect(28, 56, 200, 12);
    ctx.fillRect(28, 700, 200, 12);

    // Title
    ctx.fillStyle = "#fffdf8";
    ctx.textAlign = "center";
    ctx.textBaseline = "middle";
    ctx.font = "bold 40px Georgia, serif";
    const lines = wrapLines(ctx, book.title, 208, 4);
    const startY = 330 - ((lines.length - 1) * 48) / 2;
    lines.forEach((line, idx) => ctx.fillText(line, 128, startY + idx * 48));

    // Author
    ctx.font = "600 28px system-ui, sans-serif";
    ctx.fillStyle = "rgba(255,253,248,0.88)";
    ctx.fillText(book.author.slice(0, 16), 128, 550);

    // Progress pill
    ctx.fillStyle = "rgba(0,0,0,0.28)";
    ctx.beginPath();
    ctx.roundRect(68, 608, 120, 48, 24);
    ctx.fill();
    ctx.fillStyle = "#fffdf8";
    ctx.font = "bold 24px system-ui, sans-serif";
    ctx.fillText(`${book.written_pages}/${book.page_count}`, 128, 633);

    const tex = new THREE.CanvasTexture(canvas);
    tex.colorSpace = THREE.SRGBColorSpace;
    return tex;
  }

  function makeCoverTexture(book: Book, img?: HTMLImageElement): THREE.CanvasTexture {
    const canvas = document.createElement("canvas");
    canvas.width = 512;
    canvas.height = 680;
    const ctx = canvas.getContext("2d")!;
    const base = book.cover_color || "#8c3f1d";
    ctx.fillStyle = base;
    ctx.fillRect(0, 0, 512, 680);

    if (img) {
      const scale = Math.min(512 / img.width, 680 / img.height);
      const dw = img.width * scale;
      const dh = img.height * scale;
      ctx.drawImage(img, (512 - dw) / 2, (680 - dh) / 2, dw, dh);
    } else {
      ctx.fillStyle = "rgba(0,0,0,0.16)";
      ctx.fillRect(0, 0, 34, 680);
      ctx.fillStyle = "rgba(255,253,248,0.4)";
      ctx.fillRect(84, 72, 344, 10);
      ctx.fillRect(84, 598, 344, 10);
      ctx.fillStyle = "#fffdf8";
      ctx.textAlign = "center";
      ctx.textBaseline = "middle";
      ctx.font = "bold 56px Georgia, serif";
      const lines = wrapLines(ctx, book.title, 390, 4);
      const startY = 290 - ((lines.length - 1) * 64) / 2;
      lines.forEach((line, idx) => ctx.fillText(line, 270, startY + idx * 64));
      ctx.font = "600 32px system-ui, sans-serif";
      ctx.fillStyle = "rgba(255,253,248,0.88)";
      ctx.fillText(book.cover_image ? "Cover unavailable" : "No cover artwork", 270, 500);
    }

    const tex = new THREE.CanvasTexture(canvas);
    tex.colorSpace = THREE.SRGBColorSpace;
    return tex;
  }

  $effect(() => {
    if (!canUse3D || !hostEl) return;
    const container = hostEl;
    const currentBooks = books;
    const currentCovers = coverUris;

    let renderer: THREE.WebGLRenderer;
    try {
      renderer = new THREE.WebGLRenderer({ antialias: true, alpha: false });
    } catch {
      webglFailed = true;
      return;
    }

    const scene = new THREE.Scene();
    scene.background = new THREE.Color(0xf1e7d5);

    const width = Math.max(320, container.clientWidth || 800);
    const height = Math.max(260, container.clientHeight || 360);
    const camera = new THREE.PerspectiveCamera(36, width / height, 0.1, 60);
    camera.position.set(0, 1.05, 5.9);
    camera.lookAt(0, 0.25, 0);

    renderer.setPixelRatio(Math.min(window.devicePixelRatio || 1, 2));
    renderer.setSize(width, height);
    renderer.domElement.className = "shelf3d-canvas";
    renderer.domElement.setAttribute("aria-label", "Interactive 3D bookshelf");
    container.replaceChildren(renderer.domElement);

    const disposables: Array<{ dispose: () => void }> = [];
    const track = <T extends { dispose: () => void }>(item: T): T => {
      disposables.push(item);
      return item;
    };

    // Warm studio lighting
    scene.add(new THREE.AmbientLight(0xfff8ee, 1.45));
    const keyLight = new THREE.DirectionalLight(0xffffff, 1.3);
    keyLight.position.set(4, 6, 6);
    scene.add(keyLight);
    const fillLight = new THREE.DirectionalLight(0xffe2be, 0.65);
    fillLight.position.set(-5, 2, 4);
    scene.add(fillLight);

    // Subtle wooden shelf ledge & warm back wall
    const wallGeo = track(new THREE.PlaneGeometry(24, 10));
    const wallMat = track(new THREE.MeshStandardMaterial({ color: 0xeae0cc, roughness: 0.96 }));
    const wall = new THREE.Mesh(wallGeo, wallMat);
    wall.position.set(0, 1.6, -1.35);
    scene.add(wall);

    const shelfWidth = Math.max(5.8, currentBooks.length * 0.85 + 2.4);
    const shelfGeo = track(new THREE.BoxGeometry(shelfWidth, 0.22, 2.1));
    const shelfMat = track(new THREE.MeshStandardMaterial({ color: 0x8a5a33, roughness: 0.65 }));
    const shelf = new THREE.Mesh(shelfGeo, shelfMat);
    shelf.position.set(0, -0.78, -0.05);
    scene.add(shelf);

    const lipGeo = track(new THREE.BoxGeometry(shelfWidth, 0.08, 0.14));
    const lipMat = track(new THREE.MeshStandardMaterial({ color: 0x6b4222, roughness: 0.6 }));
    const lip = new THREE.Mesh(lipGeo, lipMat);
    lip.position.set(0, -0.85, 0.98);
    scene.add(lip);

    // Shared page-edge material
    const pageMat = track(new THREE.MeshStandardMaterial({ color: 0xf7f0e0, roughness: 0.9 }));

    interface BookEntry {
      id: string;
      mesh: THREE.Mesh;
      baseX: number;
      baseY: number;
      baseZ: number;
      tiltZ: number;
      /** 0 = shelved flush, 1 = pulled fully out (chases pullTarget). */
      pull: number;
      /** 0 = spine facing out, 1 = rotated to cover (chases rotTarget). */
      rot: number;
      /** 0..1 hover/focus glow amount. */
      hoverT: number;
      /** Lateral nudge so a rotating neighbor never occludes this book. */
      shift: number;
      /** Per-book materials safe to brighten on hover (never the shared pageMat). */
      glowMats: THREE.MeshStandardMaterial[];
    }

    // Pose targets; timing/sequencing live in shelfMotion.ts (unit-tested).
    const OUT_Z = 1.15;
    const OUT_LIFT = 0.06;
    const HOVER_OUT = 0.08;
    const HOVER_LIFT = 0.03;
    const NEIGHBOR_SHIFT = 0.24;
    const COVER_ANGLE = Math.PI * 0.44;

    const entries: BookEntry[] = [];
    const spacing = 0.68;
    const totalW = Math.max(0, (currentBooks.length - 1) * spacing);
    const bookGeo = track(new THREE.BoxGeometry(0.46, 1.72, 1.28));

    let disposed = false;

    currentBooks.forEach((book, idx) => {
      const spineTex = track(makeSpineTexture(book));
      const coverTex = track(makeCoverTexture(book));
      const coverMat = track(new THREE.MeshStandardMaterial({ map: coverTex, roughness: 0.72 }));
      const backMat = track(
        new THREE.MeshStandardMaterial({ color: book.cover_color || "#8c3f1d", roughness: 0.82 }),
      );
      const spineMat = track(new THREE.MeshStandardMaterial({ map: spineTex, roughness: 0.7 }));

      // BoxGeometry faces: +x right (front cover), -x left (back), +y top, -y bottom, +z front (spine), -z back (pages)
      const mesh = new THREE.Mesh(bookGeo, [
        coverMat,
        backMat,
        pageMat,
        pageMat,
        spineMat,
        pageMat,
      ]);
      const baseX = -totalW / 2 + idx * spacing;
      const heightVar = (idx % 3 === 1 ? -0.04 : 0);
      const baseY = 0.19 + heightVar;
      const baseZ = -0.18;
      const tiltZ = ((idx % 2 === 0 ? 1 : -1) * 0.015);
      mesh.position.set(baseX, baseY, baseZ);
      mesh.rotation.z = tiltZ;
      mesh.userData.bookId = book.id;
      scene.add(mesh);
      entries.push({
        id: book.id,
        mesh,
        baseX,
        baseY,
        baseZ,
        tiltZ,
        pull: 0,
        rot: 0,
        hoverT: 0,
        shift: 0,
        glowMats: [coverMat, backMat, spineMat],
      });

      // Async load cover art texture if present
      const uri = currentCovers[book.id];
      if (uri) {
        const img = new Image();
        img.onload = () => {
          if (disposed) return;
          const artTex = track(makeCoverTexture(book, img));
          coverMat.map = artTex;
          coverMat.needsUpdate = true;
        };
        img.src = uri;
      }
    });

    // Camera distance adapts gently to shelf count
    camera.position.z = Math.max(5.6, currentBooks.length * 0.55 + 3.4);

    const raycaster = new THREE.Raycaster();
    const pointer = new THREE.Vector2();
    const meshes = entries.map((e) => e.mesh);

    function hitBookId(clientX: number, clientY: number): string {
      const rect = renderer.domElement.getBoundingClientRect();
      pointer.x = ((clientX - rect.left) / rect.width) * 2 - 1;
      pointer.y = -((clientY - rect.top) / rect.height) * 2 + 1;
      raycaster.setFromCamera(pointer, camera);
      const hits = raycaster.intersectObjects(meshes, false);
      return hits.length > 0 ? String(hits[0].object.userData.bookId ?? "") : "";
    }

    function onPointerMove(e: PointerEvent) {
      hoveredBookId = hitBookId(e.clientX, e.clientY);
      renderer.domElement.style.cursor = hoveredBookId ? "pointer" : "default";
    }

    function onPointerDown(e: PointerEvent) {
      const id = hitBookId(e.clientX, e.clientY);
      if (id) {
        selectedId = id;
        confirmingDeleteId = null;
      } else {
        // Clicking/tapping empty shelf space reshelves.
        reshelve();
      }
    }

    function onDoubleClick(e: MouseEvent) {
      const id = hitBookId(e.clientX, e.clientY);
      const found = currentBooks.find((b) => b.id === id);
      if (found && deletingId !== found.id) onOpen(found);
    }

    renderer.domElement.addEventListener("pointermove", onPointerMove);
    renderer.domElement.addEventListener("pointerdown", onPointerDown);
    renderer.domElement.addEventListener("dblclick", onDoubleClick);

    const resizeObserver = new ResizeObserver(() => {
      if (disposed) return;
      const w = Math.max(320, container.clientWidth || 800);
      const h = Math.max(260, container.clientHeight || 360);
      camera.aspect = w / h;
      camera.updateProjectionMatrix();
      renderer.setSize(w, h);
    });
    resizeObserver.observe(container);

    let rafId = 0;
    let prevFrameMs = -1;
    function animate(nowMs: number) {
      if (disposed) return;
      const dt = prevFrameMs < 0 ? 1 / 60 : Math.min(0.05, (nowMs - prevFrameMs) / 1000);
      prevFrameMs = nowMs;

      // Neighbors ease aside only while the selected book is actually rotating.
      const selIdx = activeBookId ? entries.findIndex((e) => e.id === activeBookId) : -1;
      const selRotEased = selIdx >= 0 ? easeInOutCubic(clamp01(entries[selIdx].rot)) : 0;

      for (let i = 0; i < entries.length; i++) {
        const entry = entries[i];
        const isSelected = entry.id === activeBookId;
        const isHovered = entry.id === hoveredBookId && !isSelected;

        // Sequence: pull straight out first (~250ms ease-out), then rotate to
        // cover (~300ms ease-in-out) once mostly out. Reshelve reverses it:
        // rotate back to spine first, then slide into the slot flush.
        const { pullTarget, rotTarget } = shelfTargets(entry.pull, entry.rot, isSelected);
        entry.pull = moveToward(entry.pull, pullTarget, dt / SHELF_PULL_SECONDS);
        entry.rot = moveToward(entry.rot, rotTarget, dt / SHELF_ROT_SECONDS);
        entry.hoverT = moveToward(entry.hoverT, isHovered ? 1 : 0, dt / SHELF_HOVER_SECONDS);

        let shiftTarget = 0;
        if (!isSelected && selIdx >= 0 && Math.abs(i - selIdx) === 1) {
          shiftTarget = (i < selIdx ? -1 : 1) * NEIGHBOR_SHIFT * selRotEased;
        }
        entry.shift = moveToward(entry.shift, shiftTarget, dt / SHELF_SHIFT_SECONDS);

        const pullEased = easeOutBack(clamp01(entry.pull));
        const rotEased = easeInOutCubic(clamp01(entry.rot));
        const hoverEased = easeOutCubic(clamp01(entry.hoverT));

        entry.mesh.position.z = entry.baseZ + (OUT_Z - entry.baseZ) * pullEased + HOVER_OUT * hoverEased;
        entry.mesh.position.y = entry.baseY + OUT_LIFT * pullEased + HOVER_LIFT * hoverEased;
        entry.mesh.position.x = entry.baseX + entry.shift;
        // Hover/focus never rotates; only an explicit selection turns the book.
        entry.mesh.rotation.y = -COVER_ANGLE * rotEased;
        entry.mesh.rotation.z = entry.tiltZ * (1 - rotEased);
        for (const mat of entry.glowMats) {
          mat.emissive.setScalar(0.07 * hoverEased);
        }
      }
      renderer.render(scene, camera);
      rafId = requestAnimationFrame(animate);
    }
    rafId = requestAnimationFrame(animate);

    return () => {
      disposed = true;
      cancelAnimationFrame(rafId);
      resizeObserver.disconnect();
      renderer.domElement.removeEventListener("pointermove", onPointerMove);
      renderer.domElement.removeEventListener("pointerdown", onPointerDown);
      renderer.domElement.removeEventListener("dblclick", onDoubleClick);
      for (const d of disposables) d.dispose();
      renderer.dispose();
    };
  });
</script>

<svelte:window onkeydown={handleKeydown} />

{#if !canUse3D}
  <p class="shelf3d-fallback-note" role="status">
    {#if reducedMotion}
      Showing accessible bookshelf because reduced motion is enabled.
    {:else}
      3D WebGL is unavailable on this display; showing the accessible bookshelf.
    {/if}
  </p>
  <SpineShelf
    {books}
    {coverUris}
    {deletingId}
    {exportingId}
    {onOpen}
    {onEdit}
    {onExportPdf}
    {onExportEpub}
    {onDelete}
  />
{:else}
  <div class="shelf3d-wrap">
    <div class="shelf3d-stage" bind:this={hostEl}></div>
    <div class="shelf3d-picker" role="group" aria-label="Select a book on the 3D shelf">
      {#each books as book (book.id)}
        <button
          type="button"
          class="btn btn-secondary btn-compact"
          class:is-pressed={selectedBook?.id === book.id}
          aria-pressed={selectedBook?.id === book.id}
          disabled={deletingId === book.id}
          onkeydown={(event)=>{if(event.key==="Enter"){event.preventDefault();if(!event.repeat&&deletingId!==book.id)onOpen(book);}}}
          onclick={() => {
            selectedId = book.id;
            confirmingDeleteId = null;
          }}
          onfocus={() => {
            hoveredBookId = book.id;
          }}
          onblur={() => {
            if (hoveredBookId === book.id) hoveredBookId = "";
          }}
        >
          {book.title}
        </button>
      {/each}
    </div>
  </div>

  {#if selectedBook}
    {@const book = selectedBook}
    {@const percent = pct(book)}
    {@const selectedCoverUri = coverUris[book.id] ?? null}
    <section class="spine-details" aria-labelledby={`selected-3d-${book.id}`}>
      <div class="spine-details-main">
        <div
          class="spine-cover-thumb"
          style={`--cover-color: ${book.cover_color || "#8c3f1d"}; --trim-aspect: ${trimAspectRatio(book.trim)}`}
        >
          {#if selectedCoverUri}
            <img src={selectedCoverUri} alt={book.cover_alt || `${book.title} cover`} />
          {:else}
            <span class="cover-cloth-mini">
              <span class="cover-cloth-mini-band"></span>
              <span class="cover-cloth-mini-title">{book.cover_image ? "Cover unavailable" : "No cover artwork"}</span>
            </span>
          {/if}
        </div>

        <div class="spine-info">
          <div class="spine-title-row">
            <h3 id={`selected-3d-${book.id}`}>{book.title}</h3>
            {#if book.is_sample}
              <span class="badge">Sample &middot; Read-only</span>
            {:else if percent === 100}
              <span class="badge badge-done">Complete</span>
            {:else}
              <span class="badge badge-draft">In progress</span>
            {/if}
          </div>
          <p class="byline">
            by {book.author} &middot; {ageBandLabel(book.age_band)} &middot; {book.page_count} pages &middot;
            <span class="nowrap">{trimLabel(book.trim)}</span>
          </p>
          <div class="book-progress-row">
            <div
              class="progress-track"
              role="progressbar"
              aria-valuenow={book.written_pages}
              aria-valuemin={0}
              aria-valuemax={book.page_count}
              aria-label="Pages written"
            >
              <div
                class="progress-fill"
                class:is-complete={percent === 100}
                style={`width: ${percent}%`}
              ></div>
            </div>
            <span class="progress-label">
              {book.written_pages} / {book.page_count} written ({percent}%)
            </span>
          </div>
        </div>
      </div>

      <div class="card-actions">
        {#if !book.is_sample}
          <button
            type="button"
            class="btn btn-primary"
            onclick={() => onEdit(book)}
            disabled={deletingId === book.id}
          >
            Open Builder
          </button>
          <button
            type="button"
            class="btn btn-secondary"
            onclick={() => onOpen(book)}
            disabled={deletingId === book.id}
          >
            Read
          </button>
        {:else}
          <button
            type="button"
            class="btn btn-primary"
            onclick={() => onOpen(book)}
            disabled={deletingId === book.id}
          >
            Read Book
          </button>
        {/if}
        <button
          type="button"
          class="btn btn-secondary"
          onclick={() => onExportPdf(book)}
          disabled={exportingId === book.id || deletingId === book.id}
        >
          {exportingId === book.id ? "Exporting…" : "Export PDF"}
        </button>
        <button
          type="button"
          class="btn btn-secondary"
          onclick={() => onExportEpub(book)}
          disabled={exportingId === book.id || deletingId === book.id}
        >
          Export EPUB
        </button>
        {#if confirmingDeleteId === book.id}
          <button
            type="button"
            class="btn btn-danger"
            onclick={() => {
              confirmingDeleteId = null;
              onDelete(book);
            }}
            disabled={deletingId === book.id}
          >
            Confirm delete
          </button>
          <button
            type="button"
            class="btn btn-secondary"
            onclick={() => (confirmingDeleteId = null)}
          >
            Cancel
          </button>
        {:else}
          <button
            type="button"
            class="btn btn-danger"
            onclick={() => (confirmingDeleteId = book.id)}
            disabled={deletingId === book.id}
          >
            {deletingId === book.id ? "Deleting…" : "Delete"}
          </button>
        {/if}
      </div>
    </section>
  {:else}
    <section class="spine-details shelf3d-idle-prompt" aria-label="No book selected">
      <p role="status">Pick a book to see its details.</p>
    </section>
  {/if}
{/if}
