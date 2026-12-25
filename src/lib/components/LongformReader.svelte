<script lang="ts">
  import { onDestroy, onMount, tick } from "svelte";
  import { invoke } from "@tauri-apps/api/core";
  import LongformArtwork from "./LongformArtwork.svelte";

  type Summary = { heading: string | null; linear: boolean; blocks: number; art: number };
  type Preview = {
    session: string; sha256: string; bytes: number; title: string | null;
    creators: string[]; language: string | null; identifier: string | null;
    rights_statement: string | null; chapters: Summary[];
  };
  type ArtMarker = { resource_id: number; after_text_blocks: number; alt: string | null; internal_name: string };
  type Chunk = {
    index: number; start: number; next: number | null; total_blocks: number;
    heading: string | null; text_blocks: string[]; art: ArtMarker[];
    stripped_external_links: number;
  };
  type Raster = { data_uri: string; width: number; height: number; source_width: number; source_height: number; source_sha256: string; edition_sha256: string };
  let artQueue: Promise<void> = Promise.resolve();
  function loadArt(session:string, sha:string, chapter:number, resourceId:number, active:()=>boolean):Promise<Raster> {
    const task = artQueue.then(async () => {
      if (!active() || !alive || preview?.session !== session || chunk?.index !== chapter) throw new Error("Preview closed.");
      const result = await invoke<Raster>("longform_art", { session, chapter, resourceId });
      if (!active() || !alive || preview?.session !== session || chunk?.index !== chapter) throw new Error("Preview closed.");
      if (result.edition_sha256 !== sha || !result.data_uri.startsWith("data:image/png;base64,") || result.data_uri.length > 8_400_000) throw new Error("Unexpected artwork response.");
      return result;
    });
    artQueue = task.then(() => undefined, () => undefined);
    return task;
  }
  type SavedEdition = {sha256:string;bytes:number;title:string|null;creators:string[];language:string|null;identifier:string|null;rights_statement:string|null;age_suggestion:string|null};
  type Listing = {books:SavedEdition[];used_bytes:number;max_bytes:number;max_books:number;pending_count:number};
  let shelf = $state<Listing|null>(null);
  let shelfBusy = $state(false);
  let shelfError = $state("");
  let shelfNotice = $state("");
  let saving = $state(false);
  async function refreshShelf(){
    if(shelfBusy)return;
    shelfBusy=true;shelfError="";
    try {
      const result=await invoke<Listing>("list_longform_library");
      if(alive)shelf=result;
    }catch(e){if(alive)shelfError=String(e);}
    finally{if(alive)shelfBusy=false;}
  }
  async function addToShelf(){
    if(!preview||saving||shelfBusy||saved)return;
    const current=preview; saving=true;shelfError="";shelfNotice="";
    try{
      const result=await invoke<{sha256:string;duplicate:boolean}>("add_longform_library",{owner,session:current.session});
      if(!alive||preview?.session!==current.session)return;
      if(result.sha256!==current.sha256)throw new Error("Saved edition identity mismatch.");
      shelfNotice=result.duplicate?"Already in your local library.":"Saved exact original in your local library.";
      await refreshShelf();
    }catch(e){if(alive)shelfError=String(e);}
    finally{if(alive)saving=false;}
  }
  onMount(()=>{void refreshShelf();});
  let { onBack }: { onBack: () => void } = $props();
  let preview = $state<Preview | null>(null);
  let saved = $derived(!!preview && !!shelf?.books.some(book=>book.sha256===preview?.sha256));
  let chunk = $state<Chunk | null>(null);
  let busy = $state(false);
  let error = $state("");
  let font = $state(21);
  let activeIndex = $state(0);
  let priorStarts = $state<number[]>([]);
  let article = $state<HTMLElement | undefined>(undefined);
  const owner = crypto.randomUUID();
  let selectedArt = $state<number | null>(null);
  let alive = true;
  let request = 0;

  async function choose(id?:string) {
    if (busy || saving || (id && shelfBusy)) return;
    const seq = ++request;
    busy = true; error = ""; shelfNotice=""; preview = null; chunk = null; priorStarts = []; selectedArt = null;
    try {
      const result = id ? await invoke<Preview | null>("open_longform_library", {owner,id}) : await invoke<Preview | null>("open_longform_preview", { owner });
      if (!alive || seq !== request) return;
      if (!result) return;
      preview = result;
      await getChunk(0, 0);
    } catch (e) {
      if (alive && seq === request) error = String(e);
    } finally {
      if (alive && seq === request) busy = false;
    }
  }

  async function getChunk(index: number, start: number) {
    const current = preview;
    if (!current) return;
    const seq = ++request;
    busy = true; error = ""; selectedArt = null;
    try {
      const result = await invoke<Chunk>("longform_chapter", { session: current.session, index, start });
      if (!alive || seq !== request || preview?.session !== current.session) return;
      if (result.index !== index || result.start !== start) throw new Error("Chapter response did not match the request.");
      chunk = result; activeIndex = index;
      await tick();
      article?.scrollIntoView({ block: "start" });
    } catch (e) {
      if (alive && seq === request) error = String(e);
    } finally {
      if (alive && seq === request) busy = false;
    }
  }

  function goto(index: number) {
    if (!busy && preview && index >= 0 && index < preview.chapters.length) {
      priorStarts = [];
      void getChunk(index, 0);
    }
  }
  async function nextSection() {
    const c = chunk;
    if (!busy && c && c.next !== null) {
      const before = c.start;
      await getChunk(activeIndex, c.next);
      if (chunk?.index === c.index && chunk.start === c.next) priorStarts = [...priorStarts, before];
    }
  }
  async function previousSection() {
    if (busy || !priorStarts.length) return;
    const before = priorStarts.at(-1)!;
    await getChunk(activeIndex, before);
    if (chunk?.start === before) priorStarts = priorStarts.slice(0, -1);
  }

  onDestroy(() => {
    alive = false; request++;
    void invoke("close_longform_preview", { owner }).catch(() => { /* app may be closing */ });
  });
</script>

<section class="longform" aria-label="Local EPUB reader">
  <header class="lf-toolbar">
    <button type="button" class="btn" onclick={onBack}>Back to library</button>
    <button type="button" class="btn" disabled={busy || saving} onclick={()=>choose()}>{preview ? "Open another EPUB" : "Choose local EPUB"}</button>
    <label class="font-label">Text size
      <input type="range" min="16" max="32" step="1" bind:value={font} aria-label="Reading text size" />
      <span>{font}</span>
    </label>
  </header>
  <p class="privacy">Read-only preview. Original file stays unchanged. Open one original illustration at a time as a safe local raster preview. No upload, automatic import, saved reading progress, or active web links. Save an exact local copy only with Add to local library.</p>
  {#if busy}<p role="status" aria-live="polite">Opening or loading local chapter…</p>{/if}
  {#if error}<p class="lf-error" role="alert">{error}</p>{/if}
  {#if shelfError}<p class="lf-error" role="alert">{shelfError}</p>{/if}
  {#if shelfNotice}<p role="status">{shelfNotice}</p>{/if}
  {#if preview}
    <div class="lf-toolbar">
      <button type="button" class="btn" disabled={saved||saving||busy||shelfBusy} onclick={addToShelf}>{saving?"Saving original":saved?"Saved in local library":"Add to local library"}</button>
      <span>Local exact copy only; publisher rights metadata is not redistribution clearance.</span>
    </div>
    <div class="lf-layout">
      <aside class="chapter-list" aria-label="Chapters in original spine order">
        <h2>{preview.title ?? "Untitled edition"}</h2>
        {#if preview.creators.length}<p>{preview.creators.join(", ")}</p>{/if}
        <p>{preview.chapters.length} original spine entries</p>
        <label for="lf-select">Choose chapter</label>
        <select id="lf-select" value={activeIndex} disabled={busy} onchange={(e) => goto(Number(e.currentTarget.value))}>
          {#each preview.chapters as chapter, i}
            <option value={i}>{i + 1}. {chapter.heading ?? "Spine entry " + (i + 1)}{chapter.linear ? "" : " (supplement)"}</option>
          {/each}
        </select>
        <div class="lf-nav">
          <button type="button" class="btn" disabled={busy || activeIndex === 0} onclick={() => goto(activeIndex - 1)}>Previous</button>
          <button type="button" class="btn" disabled={busy || activeIndex + 1 >= preview.chapters.length} onclick={() => goto(activeIndex + 1)}>Next chapter</button>
        </div>
        <details>
          <summary>Original edition and sources</summary>
          <dl>
            <dt>Language</dt><dd>{preview.language ?? "Not supplied"}</dd>
            <dt>Identifier</dt><dd>{preview.identifier ?? "Not supplied"}</dd>
            <dt>Original bytes</dt><dd>{preview.bytes.toLocaleString()}</dd>
            <dt>SHA-256</dt><dd class="digest">{preview.sha256}</dd>
            <dt>Publisher rights text (not clearance)</dt><dd>{preview.rights_statement ?? "Not supplied"}</dd>
          </dl>
          <p>No age recommendation inferred. Original source attribution is unchanged.</p>
        </details>
      </aside>

      <article class="chapter-paper" bind:this={article} tabindex="-1" style:--lf-font={font + "px"}>
        <p class="chapter-kicker">Chapter entry {activeIndex + 1} of {preview.chapters.length}</p>
        {#if chunk}
          <h1>{chunk.heading ?? "Spine entry " + (activeIndex + 1)}</h1>
          {#if chunk.stripped_external_links > 0}
            <p class="source-note">{chunk.stripped_external_links} external link label(s) are plain text; no link is active.</p>
          {/if}
          {#if chunk.start === 0}
            {#each chunk.art.filter((a) => a.after_text_blocks === 0) as marker}
              {#key preview.session + ":" + chunk.index + ":" + chunk.start + ":" + marker.resource_id}
                <LongformArtwork marker={marker} session={preview.session} sha={preview.sha256} chapter={chunk.index} load={loadArt} selected={selectedArt === marker.resource_id} onSelect={() => selectedArt = selectedArt === marker.resource_id ? null : marker.resource_id} />
              {/key}
            {/each}
          {/if}
          {#each chunk.text_blocks as block, i}
            {#if !(chunk.start === 0 && i === 0 && block === chunk.heading)}<p class="chapter-text">{block}</p>{/if}
            {#each chunk.art.filter((a) => a.after_text_blocks === chunk!.start + i + 1) as marker}
              {#key preview.session + ":" + chunk.index + ":" + chunk.start + ":" + marker.resource_id}
                <LongformArtwork marker={marker} session={preview.session} sha={preview.sha256} chapter={chunk.index} load={loadArt} selected={selectedArt === marker.resource_id} onSelect={() => selectedArt = selectedArt === marker.resource_id ? null : marker.resource_id} />
              {/key}
            {/each}
          {/each}
          {#if chunk.total_blocks === 0 && chunk.art.length === 0}<p>No plain text in this entry.</p>{/if}
          <footer class="lf-nav">
            <button type="button" class="btn" disabled={busy || priorStarts.length === 0} onclick={previousSection}>Earlier text</button>
            <span>{chunk.total_blocks === 0 ? "Artwork entry" : "Text blocks " + (chunk.start + 1) + "–" + (chunk.start + chunk.text_blocks.length) + " of " + chunk.total_blocks}</span>
            <button type="button" class="btn" disabled={busy || chunk.next === null} onclick={nextSection}>More text</button>
            {#if chunk.next === null && activeIndex + 1 < preview.chapters.length}
              <button type="button" class="btn" disabled={busy} onclick={() => goto(activeIndex + 1)}>Next chapter</button>
            {/if}
          </footer>
        {/if}
      </article>
    </div>
  {:else if !busy}
    <div class="empty-reader"><h1>Read an EPUB</h1><p>Choose a local edition to inspect its exact source and follow its original chapter order. This reader is separate from the storybook builder.</p></div>
    <section class="local-shelf" aria-label="Saved long-form editions">
      <h2>My local library</h2>
      <p>Beta: 32 books or 512 MiB, separate from storybook projects. Listed details are stored source metadata, not a fresh verification of the original. Opening a saved edition verifies its exact original bytes again.</p>
      {#if shelfBusy}<p role="status">Loading saved edition metadata.</p>
      {:else if shelf}
        <p>{shelf.books.length} / {shelf.max_books} saved books / {(shelf.used_bytes/1048576).toFixed(1)} / {(shelf.max_bytes/1048576).toFixed(0)} MiB</p>
        {#if shelf.books.length===0}<p>No saved editions yet. Choose an EPUB and explicitly add it after previewing.</p>{/if}
        {#each shelf.books as book (book.sha256)}
          <article class="saved-edition">
            <div><h3>{book.title??"Untitled edition"}</h3><p>{book.creators.join(", ")||"Creator not supplied"}</p><p>{(book.bytes/1048576).toFixed(2)} MiB / {book.language??"Language not supplied"}</p><details><summary>Stored edition metadata (verify on open)</summary><p class="digest">{book.sha256}</p><p>{book.identifier??"Identifier not supplied"}</p><p>Publisher rights statement: {book.rights_statement??"Not supplied"} (not clearance)</p><p>Age recommendation not provided.</p></details></div>
            <button type="button" class="btn" disabled={busy||saving} onclick={()=>choose(book.sha256)}>Open saved edition</button>
          </article>
        {/each}
      {:else}<button type="button" class="btn" onclick={refreshShelf}>Retry library</button>{/if}
    </section>
  {/if}
</section>

<style>
  .longform {max-width:1200px;margin:auto;padding:clamp(12px,2vw,24px)}
  .lf-toolbar,.lf-nav {display:flex;gap:.65rem;align-items:center;flex-wrap:wrap}
  .font-label {display:flex;align-items:center;gap:.5rem;margin-inline-start:auto}
  .privacy,.source-note {font-size:.9rem;color:var(--text-muted,#525b69)}
  .lf-layout {display:grid;grid-template-columns:minmax(220px,280px) minmax(0,1fr);gap:clamp(12px,2vw,28px);align-items:start}
  .chapter-list {padding:16px;border:1px solid var(--border,#b0abaa);border-radius:12px;background:var(--surface,#faf8f2);color:#28283a}
  .chapter-list h2 {font-size:1.25rem;line-height:1.25;margin:.2rem 0}
  .chapter-list select {display:block;width:100%;min-height:40px;margin:8px 0 16px;color:inherit;background:#fff;border:1px solid #9da7ad;border-radius:6px;padding:6px}
  .chapter-list details {margin-top:20px;overflow-wrap:anywhere}
  .chapter-list dt {font-weight:600;margin-top:10px}
  .chapter-list dd {margin:2px 0}
  .digest {font-family:monospace;font-size:.75rem}
  .chapter-paper {background:#fffaf0;color:#29241d;border:1px solid #d8cbb2;border-radius:14px;padding:clamp(18px,4vw,48px);min-width:0;box-shadow:0 8px 24px #17171912;overflow-wrap:anywhere}
  .chapter-kicker {font:600 .85rem system-ui;color:#79551c}
  .chapter-paper h1 {font-family:Georgia,serif;line-height:1.15;font-size:clamp(25px,4vw,38px);margin:.5rem 0 1rem}
  .chapter-text {font-family:Georgia,serif;font-size:var(--lf-font,21px);line-height:1.72;max-width:66ch;margin:0 auto 1em;white-space:pre-line}
  .lf-error {font-weight:600;color:#b93838}
  .local-shelf {padding:16px;border:1px solid var(--border,#b0abaa);border-radius:12px}
  .saved-edition {display:flex;justify-content:space-between;align-items:start;gap:16px;padding:16px 0;border-top:1px solid var(--border,#b0abaa);overflow-wrap:anywhere}
  .saved-edition h3 {margin:0 0 6px}
  .empty-reader {padding:clamp(24px,5vw,68px);text-align:center}
  .chapter-paper footer {font-size:.9rem;border-top:1px solid #d8cbb2;padding-top:16px;margin-top:24px;justify-content:space-between}
  @media(max-width:750px){.lf-layout{grid-template-columns:1fr}.font-label{margin-inline-start:0}.chapter-list{padding:12px}.chapter-paper{padding:16px}}
</style>

