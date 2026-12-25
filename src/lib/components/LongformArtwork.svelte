<script lang="ts">
  import { onDestroy, onMount, untrack } from "svelte";
  type Marker = { resource_id: number; after_text_blocks: number; alt: string | null };
  type Raster = { data_uri: string; width: number; height: number; source_width: number; source_height: number; source_sha256: string; edition_sha256: string };
  let { marker, session, sha, chapter, load, selected, onSelect }: {
    marker: Marker; session: string; sha: string; chapter: number; selected: boolean; onSelect:()=>void;
    load: (session:string,sha:string,chapter:number,resourceId:number,active:()=>boolean)=>Promise<Raster>;
  } = $props();
  let closeButton=$state<HTMLButtonElement|null>(null);
  onMount(()=>closeButton?.focus({preventScroll:true}));
  let art = $state<Raster | null>(null);
  let status = $state<"waiting"|"loading"|"ready"|"error">("waiting");
  let alive = true;
  let generation = 0;
  async function request(seq:number) {
    status = "loading";
    const active = () => alive && selected && seq === generation;
    try {
      const image = await load(session, sha, chapter, marker.resource_id, active);
      if (!active()) return;
      art = image;
      status = "ready";
    } catch {
      if (active()) status = "error";
    }
  }
  $effect(() => {
    const show=selected;
    untrack(() => {
      generation++;
      art=null;
      status="waiting";
      if(show) void request(generation);
    });
  });
  onDestroy(() => { alive=false; generation++; art=null; });
</script>
<figure class="original-art">
  <button bind:this={closeButton} type="button" class="btn" aria-expanded={selected} onclick={onSelect}>{selected ? "Hide original artwork" : "View original artwork"}{marker.alt ? " - " + marker.alt : ""}</button>
  {#if selected && art && status === "ready"}
    <img src={art.data_uri} alt={marker.alt || "Original illustration from the selected edition"} width={art.width} height={art.height} />
    <figcaption>
      {marker.alt || "Original illustration"}
      <details><summary>Original artwork source</summary><span>{art.source_width} × {art.source_height} original pixels; safe local raster preview.</span><span class="hash">Source SHA-256: {art.source_sha256}</span></details>
    </figcaption>
  {:else if selected && status === "error"}
    <figcaption role="status">Original artwork unavailable for safe preview. The source EPUB is unchanged.</figcaption>
  {:else if selected}
    <figcaption aria-live="polite">{status === "loading" ? "Loading original artwork…" : "Choose another illustration to close this one."}</figcaption>
  {/if}
</figure>
<style>
  /* This viewer sits outside multicolumn flow. Its definite parent height is
     apportioned to control, image and bounded attribution; no separate image fragments. */
  .original-art {margin:0;width:100%;height:100%;min-width:0;min-height:0;display:flex;flex-direction:column;gap:.25rem;align-items:center;text-align:center;color:#4e3b22}
  .original-art>.btn {flex:none;min-height:32px;padding:.25rem .65rem;white-space:normal;max-width:100%;overflow-wrap:anywhere}
  img {display:block;flex:1 1 0;min-height:0;height:0;width:100%;max-width:100%;margin:0 auto;border-radius:4px;object-fit:contain}
  figcaption {flex:0 1 auto;min-height:0;max-height:32%;overflow:auto;font: .8rem/1.25 system-ui;padding:.1rem .25rem;overflow-wrap:anywhere}
  details {text-align:left;margin:.1rem auto;max-width:60ch}
  details span {display:block}
  .hash {font: .7rem monospace;overflow-wrap:anywhere}
</style>

