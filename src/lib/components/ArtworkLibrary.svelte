<script lang="ts">
  import { invoke } from "@tauri-apps/api/core";
  import { onMount } from "svelte";
  import type { Book,BookWithPages } from "../types";
  import {REFERENCE_ROLES,isReferenceRole,referenceReplacementRequired,type ReferenceRole} from "../referenceRoles";
  type Asset = { id:string; role:string; label:string; metadata:string; provenance:string; bytes_len:number };
  let { onBack }: {onBack:()=>void} = $props();
  const roles = ["cover","page","character","avatar","scenery","scene"];
  let records = $state<Asset[]>([]);
  let thumbs = $state<Record<string,string>>({});
  let page = $state(0);
  let role = $state("page");
  let label = $state("");
  let metadata = $state("");
  let selected = $state<string|null>(null);
  let busy = $state(false);
  let error = $state("");
  let notice = $state("");
  type Target = {book_id:string;page_id:string|null;revision:string;current_image:string|null;assignment:{sha256:string;label:string;role:string;source_note:string;provenance:string}|null};
  let targetAsset=$state<Asset|null>(null);
  let books=$state<Book[]>([]);
  let bookChoice=$state("");
  let pageChoice=$state("");
  let targetBook=$state<BookWithPages|null>(null);
  let target=$state<Target|null>(null);
  let replacement=$state(false);
  type SceneReference = {asset_id:string;sha256:string;role:ReferenceRole;label:string;source_note:string;provenance:string};
  type SceneBoard = {target:Target;revision:string;slots:SceneReference[]};
  let referenceMode=$state(false);
  let board=$state<SceneBoard|null>(null);
  let boardThumbs=$state<Record<string,string|null>>({});
  let confirmRemoveRole=$state<ReferenceRole|null>(null);
  let replacementRequired=$derived(referenceReplacementRequired(board?.slots.find(slot=>slot.role===targetAsset?.role),targetAsset?.id??""));
  let generation=0;
  let mounted=false;
  let visible = $derived(records.slice(page*12,page*12+12));
  async function loadThumbs() {
    if(!mounted)return;
    const token=++generation;
    thumbs={};
    for(const asset of visible) {
      try {
        const uri=await invoke<string>("thumbnail_review_artwork",{id:asset.id});
        if(!mounted||token!==generation)return;
        thumbs={...thumbs,[asset.id]:uri};
      } catch(e) {
        if(!mounted||token!==generation)return;
        error="Some artwork previews could not be opened.";
      }
    }
  }
  async function refresh(showAssetId?:string) {
    if(!mounted)return;
    const next=await invoke<Asset[]>("list_review_artwork");
    if(!mounted)return;
    records=next;
    const index=showAssetId ? records.findIndex(item=>item.id===showAssetId) : -1;
    if(index>=0) page=Math.floor(index/12);
    else if(page*12>=records.length) page=0;
    await loadThumbs();
  }
  onMount(()=>{
    mounted=true;
    void (async()=>{busy=true;try{await refresh();}catch(e){if(mounted)error=String(e);}finally{if(mounted)busy=false;}})();
    return()=>{mounted=false;generation++;};
  });
  async function importImage() {
    if(!mounted||busy)return;
    busy=true;error="";notice="";
    try {
      const requested={role,label,metadata};
      const record=await invoke<Asset|null>("import_review_artwork",requested);
      // The native import may have completed after navigation. Do not cancel
      // or delete it; only the detached view's completion work is suppressed.
      if(!mounted)return;
      if(record){
        // Exact-hash import is idempotent and returns the existing record without
        // changing role or metadata. Do not claim a new asset or a silent retag.
        const alreadyPresent=records.some(item=>item.id===record.id)
          || record.role!==requested.role || record.label!==requested.label
          || record.metadata!==requested.metadata;
        notice=alreadyPresent
          ? `Already in artwork library: ${record.label} (${record.role}). Existing ID: ${record.id}. Existing role and source details were kept. Choose existing artwork or select a different image. Rights remain unverified.`
          : `Artwork available in library: ${record.label} (${record.role}). Rights remain unverified.`;
        label="";metadata="";
        await refresh(record.id);
      }
    }catch(e){if(mounted)error=String(e);}finally{if(mounted)busy=false;}
  }
  function edit(asset:Asset) {selected=asset.id;label=asset.label;metadata=asset.metadata;}
  async function saveEdit() {
    if(!selected)return;
    busy=true;error="";notice="";
    try {await invoke("edit_review_artwork",{id:selected,label,metadata});selected=null;label="";metadata="";notice="Artwork details saved.";await refresh();}
    catch(e){error=String(e);}finally{busy=false;}
  }
  async function chooseTarget(asset:Asset|null,asReference=false) {
    if(asReference&&asset&&!isReferenceRole(asset.role)){error="Choose a character, avatar, scenery or scene reference.";return;}
    busy=true;error="";notice="";targetAsset=asset;referenceMode=asReference;target=null;board=null;targetBook=null;bookChoice="";pageChoice="";replacement=false;confirmRemoveRole=null;boardThumbs={};
    try {books=(await invoke<Book[]>("list_books")).filter(book=>!book.is_sample);}
    catch(e){error=String(e);}finally{busy=false;}
  }
  async function loadBoardThumbs(){
    boardThumbs={};
    for(const slot of board?.slots??[]){
      try{boardThumbs={...boardThumbs,[slot.asset_id]:await invoke<string>("thumbnail_review_artwork",{id:slot.asset_id})};}
      catch{boardThumbs={...boardThumbs,[slot.asset_id]:null};}
    }
  }
  async function fetchTarget(bookId:string,pageId:string|null){
    if(referenceMode){
      board=await invoke<SceneBoard>("review_scene_reference_board",{bookId,pageId});
      if(board.target.book_id!==bookId || board.target.page_id!==pageId){board=null;throw new Error("Reference target did not match the selected book/page.");}
      await loadBoardThumbs();
    }else{
      target=await invoke<Target>("review_artwork_target",{bookId,pageId});
    }
  }
  async function loadBook(id:string){
    busy=true;error="";target=null;board=null;targetBook=null;bookChoice=id;pageChoice="";replacement=false;confirmRemoveRole=null;boardThumbs={};
    try {
      if(!id)return;
      targetBook=await invoke<BookWithPages>("get_book",{id});
      await fetchTarget(id,null);
    } catch(e){error=String(e);}finally{busy=false;}
  }
  async function loadTarget(id:string){
    busy=true;error="";pageChoice=id;replacement=false;target=null;board=null;confirmRemoveRole=null;boardThumbs={};
    try {await fetchTarget(bookChoice,id||null);}
    catch(e){error=String(e);}finally{busy=false;}
  }
  async function assignTarget(){
    if(referenceMode||!targetAsset||!target||target.current_image&&!replacement)return;
    busy=true;error="";notice="";
    try {
      target=await invoke<Target>("assign_gallery_artwork",{assetId:targetAsset.id,expected:target,replace:replacement});
      notice="Artwork assigned. Source provenance saved privately. Rights remain unverified.";
      replacement=false;
    }catch(e){error=String(e);target=null;replacement=false;}
    finally{busy=false;}
  }
  async function saveReference(){
    if(!referenceMode||!board||!targetAsset||!isReferenceRole(targetAsset.role)||(replacementRequired&&!replacement))return;
    busy=true;error="";notice="";
    try{
      const next=await invoke<SceneBoard>("save_scene_reference",{assetId:targetAsset.id,expected:board,replace:replacement});
      if(next.target.book_id!==bookChoice||next.target.page_id!==(pageChoice||null)){throw new Error("Saved reference target did not match.");}
      board=next;replacement=false;confirmRemoveRole=null;
      notice="Reference saved locally. It is not generated artwork and does not change the book illustration.";
      await loadBoardThumbs();
    }catch(e){error=String(e);board=null;replacement=false;}
    finally{busy=false;}
  }
  async function removeReference(role:ReferenceRole){
    if(!board||confirmRemoveRole!==role)return;
    busy=true;error="";notice="";
    try{
      const next=await invoke<SceneBoard>("remove_scene_reference",{expected:board,role,confirm:true});
      if(next.target.book_id!==bookChoice||next.target.page_id!==(pageChoice||null)){throw new Error("Reference removal target did not match.");}
      board=next;confirmRemoveRole=null;
      notice="Reference removed from this target. Original artwork remains in your library.";
      await loadBoardThumbs();
    }catch(e){error=String(e);board=null;confirmRemoveRole=null;}
    finally{busy=false;}
  }
  function closeTarget(){
    targetAsset=null;referenceMode=false;board=null;target=null;targetBook=null;replacement=false;confirmRemoveRole=null;boardThumbs={};
  }
  async function changePage(delta:number) {page+=delta;busy=true;await loadThumbs();busy=false;}
</script>
<section class="art-library">
  <button type="button" class="btn" onclick={onBack}>← Bookshelf</button>
  <h1>Illustrations library</h1>
  <p>Real local artwork and reference assets. Imported files stay private; their rights remain unverified.</p>
  <p class="hint">Review only: select files from this isolated review's files folder. Import PNG, JPEG or WebP, up to 10 MiB.</p>
  {#if error}<p role="alert" class="error">{error}</p>{/if}
  {#if notice}<p role="status">{notice}</p>{/if}
  <fieldset disabled={busy}>
    <legend>{selected ? "Edit artwork details" : "Import artwork"}</legend>
    {#if !selected}<label>Type <select bind:value={role}>{#each roles as r}<option value={r}>{r}</option>{/each}</select></label>{/if}
    <label>Name <input bind:value={label} maxlength="120" required /></label>
    <label>Source / notes <textarea bind:value={metadata} maxlength="2000" rows="3"></textarea></label>
    {#if selected}
      <button type="button" class="btn" disabled={!label.trim()} onclick={saveEdit}>Save details</button>
      <button type="button" class="btn" onclick={()=>{selected=null;label="";metadata="";}}>Cancel edit</button>
    {:else}
      <button type="button" class="btn" disabled={!label.trim()} onclick={importImage}>Choose image and import</button>
    {/if}
  </fieldset>
  <button type="button" class="btn" disabled={busy} onclick={()=>chooseTarget(null,true)}>View scene references</button>
  {#if targetAsset || referenceMode}
    <fieldset disabled={busy}>
      <legend>{referenceMode ? "Scene reference board" : "Use artwork in book"}</legend>
      {#if targetAsset}<p>Selected asset: {targetAsset.label} ({targetAsset.role})</p>{/if}
      {#if referenceMode}<p class="hint">Attach existing local character, avatar, scenery or scene artwork as a reference. This does not generate artwork, rewrite text or replace the printed illustration.</p>{/if}
      {#if !books.length}
        <p>No editable books are available. Return to the bookshelf to import or create a real book.</p>
      {:else}
        <label>Book <select value={bookChoice} onchange={event=>loadBook(event.currentTarget.value)}>
          <option value="">Choose a book</option>
          {#each books as book}<option value={book.id}>{book.title}</option>{/each}
        </select></label>
        {#if targetBook}
          <label>Destination <select value={pageChoice} onchange={event=>loadTarget(event.currentTarget.value)}>
            <option value="">Book cover</option>
            {#each targetBook.pages as page}<option value={page.id}>Page {page.position}</option>{/each}
          </select></label>
          <button type="button" onclick={()=>loadTarget(pageChoice)}>Refresh destination</button>
        {/if}
        {#if referenceMode && board}
          <div class="reference-board">
            <h3>Saved scene references ({board.slots.length}/4)</h3>
            {#each REFERENCE_ROLES as refRole}
              {@const slot=board.slots.find(item=>item.role===refRole)}
              <article>
                <h4>{refRole}</h4>
                {#if slot}
                  {#if boardThumbs[slot.asset_id]}<img src={boardThumbs[slot.asset_id]} alt={slot.label} onerror={()=>{boardThumbs={...boardThumbs,[slot.asset_id]:null};}} />
                  {:else}<p>Reference image unavailable. Refresh, replace or remove this reference.</p>{/if}
                  <p>{slot.label} · {slot.provenance}</p>
                  {#if slot.source_note}<p>{slot.source_note}</p>{/if}
                  {#if confirmRemoveRole===refRole}
                    <p>Remove this reference only? Original artwork stays in the library.</p>
                    <button type="button" class="btn" onclick={()=>removeReference(refRole)}>Confirm remove {refRole} reference</button>
                    <button type="button" class="btn" onclick={()=>{confirmRemoveRole=null}}>Cancel removal</button>
                  {:else}<button type="button" class="btn" onclick={()=>{confirmRemoveRole=refRole}}>Remove {refRole} reference</button>{/if}
                {:else}<p>No {refRole} reference saved.</p>{/if}
              </article>
            {/each}
          </div>
          {#if targetAsset}
            {#if replacementRequired}<label class="replace-confirm"><input type="checkbox" bind:checked={replacement} /> Replace existing {targetAsset.role} reference</label>{/if}
            <button type="button" class="btn" disabled={replacementRequired&&!replacement} onclick={saveReference}>Save selected scene reference</button>
          {:else}<p>Choose "Use as reference" on a role-tagged artwork card below to add or replace a reference.</p>{/if}
        {/if}
        {#if target}
          {#if target.current_image}
            <label class="replace-confirm"><input type="checkbox" bind:checked={replacement} /> Replace existing artwork on this destination</label>
          {:else}<p>This destination has no artwork.</p>{/if}
          {#if target.assignment}
            <p>Current assigned source: {target.assignment.label} · {target.assignment.provenance}{#if target.assignment.source_note}<br />{target.assignment.source_note}{/if}</p>
          {/if}
          <button type="button" class="btn" disabled={!!target.current_image&&!replacement} onclick={assignTarget}>Assign selected artwork</button>
        {/if}
      {/if}
      <button type="button" class="btn" onclick={closeTarget}>{referenceMode ? "Close reference board" : "Close assignment"}</button>
    </fieldset>
  {/if}
  <h2>Saved artwork ({records.length})</h2>
  {#if !records.length}<p>No artwork is saved. Import an original image to begin.</p>{/if}
  <div class="asset-grid">
    {#each visible as asset (asset.id)}
      <article>
        {#if thumbs[asset.id]}<img src={thumbs[asset.id]} alt={asset.label} />{:else}<p>Preview unavailable</p>{/if}
        <h3>{asset.label}</h3><p>{asset.role} · {asset.provenance}</p>
        <button type="button" class="btn" disabled={busy} onclick={()=>edit(asset)}>Edit details</button>
        <button type="button" class="btn" disabled={busy} onclick={()=>chooseTarget(asset)}>Use in book</button>
        {#if isReferenceRole(asset.role)}<button type="button" class="btn" disabled={busy} onclick={()=>chooseTarget(asset,true)}>Use as reference</button>{/if}
      </article>
    {/each}
  </div>
  {#if records.length>12}
    <nav aria-label="Artwork pages"><button type="button" disabled={busy||page===0} onclick={()=>changePage(-1)}>Previous</button> {page+1} / {Math.ceil(records.length/12)} <button type="button" disabled={busy||(page+1)*12>=records.length} onclick={()=>changePage(1)}>Next</button></nav>
  {/if}
</section>
<style>
.art-library{max-width:72rem;margin:auto;padding:1rem;line-height:1.5}
fieldset{display:flex;flex-wrap:wrap;align-items:end;gap:1rem;padding:1rem;margin-block:1rem;border:1px solid currentColor;border-radius:.5rem}
label{display:grid;gap:.3rem;min-width:12rem;flex:1}
input,select,textarea{font:inherit;padding:.45em;width:100%;box-sizing:border-box}
.asset-grid{display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,12rem),1fr));gap:1rem}
article{padding:.75rem;border:1px solid currentColor;border-radius:.5rem;overflow-wrap:anywhere}
img{width:100%;height:13rem;object-fit:contain}
h3{font-size:1rem;margin:.5rem 0}
.hint{font-size:.9rem}.error{font-weight:bold}.art-library [role="status"]{overflow-wrap:anywhere}.replace-confirm{display:flex;align-items:center;gap:.5rem}.replace-confirm input{width:auto;flex:none}
.reference-board{width:100%;display:grid;grid-template-columns:repeat(auto-fit,minmax(min(100%,10rem),1fr));gap:.7rem}
.reference-board h3{grid-column:1/-1}.reference-board img{height:8rem}.reference-board h4{text-transform:capitalize;margin:.25rem 0}
</style>