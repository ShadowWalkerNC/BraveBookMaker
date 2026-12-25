<script lang="ts">
  import { onDestroy, untrack } from "svelte";
  type Marker = { resource_id: number; after_text_blocks: number; alt: string | null };
  type Raster = { data_uri: string; width: number; height: number; source_width: number; source_height: number; source_sha256: string; edition_sha256: string };
  let { marker, session, sha, chapter, load, selected, onSelect }: {
    marker: Marker; session: string; sha: string; chapter: number; selected: boolean; onSelect:()=>void;
    load: (session:string,sha:string,chapter:number,resourceId:number,active:()=>boolean)=>Promise<Raster>;
  } = $props();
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
  <button type="button" class="btn" aria-expanded={selected} onclick={onSelect}>{selected ? "Hide original artwork" : "View original artwork"}{marker.alt ? " - " + marker.alt : ""}</button>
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
  .original-art {margin:1.4rem auto;max-width:100%;text-align:center;color:#4e3b22}
  img {display:block;max-width:100%;height:auto;margin:auto;border-radius:4px;object-fit:contain}
  figcaption {font: .9rem/1.5 system-ui;padding:8px;overflow-wrap:anywhere}
  details {text-align:left;margin:5px auto;max-width:60ch}
  details span {display:block}
  .hash {font: .7rem monospace;overflow-wrap:anywhere}
</style>

