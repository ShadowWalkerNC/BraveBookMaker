<script lang="ts">
  import { onMount } from "svelte";
  import ArtworkLibrary from "./lib/components/ArtworkLibrary.svelte";
  import Shelf from "./lib/components/Shelf.svelte";
  import Reader from "./lib/components/Reader.svelte";
  import LongformReader from "./lib/components/LongformReader.svelte";
  import Storyboard from "./lib/components/Storyboard.svelte";
  import NewBookForm from "./lib/components/NewBookForm.svelte";
  import ToastHost from "./lib/components/ToastHost.svelte";
  import type { Book, BookWithPages } from "./lib/types";

  type View =
    | { name: "shelf" }
    | { name: "reader"; bookId: string }
    | { name: "storyboard"; bookId: string }
    | { name: "new" }
    | { name: "artwork" }
    | { name: "longform" };

  let view = $state<View>({ name: "shelf" });
  let viewMode = $state<"spine" | "3d" | "list">("spine");
  let shelfKey = $state(0);

  const REDUCE_MOTION_KEY="pagemaster.reduceMotion.v1";
  function loadMotionPreference():boolean {
    try {return localStorage.getItem(REDUCE_MOTION_KEY)==="true";}catch{return false;}
  }
  let reduceMotionPreference=$state(loadMotionPreference());
  let systemReduced=$state(false);
  let reduceMotion=$derived(reduceMotionPreference||systemReduced);
  onMount(()=>{
    if(typeof window.matchMedia!=="function")return;
    const media=window.matchMedia("(prefers-reduced-motion: reduce)");
    const update=()=>{systemReduced=media.matches;};
    update();media.addEventListener?.("change",update);
    return ()=>media.removeEventListener?.("change",update);
  });
  function toggleMotion(){
    if(systemReduced)return;
    reduceMotionPreference=!reduceMotionPreference;
    try{localStorage.setItem(REDUCE_MOTION_KEY,String(reduceMotionPreference));}catch{/* use in-session preference */}
  }

  function openBook(book: Book) {
    view = { name: "reader", bookId: book.id };
  }

  function editBook(book: Book) {
    view = { name: "storyboard", bookId: book.id };
  }

  function goShelf() {
    shelfKey += 1;
    view = { name: "shelf" };
  }

  function handleKeydown(event: KeyboardEvent) {
    if (event.key === "Escape" && view.name === "new") goShelf();
  }

  function handleCreated(created: BookWithPages) {
    shelfKey += 1;
    view = { name: "storyboard", bookId: created.book.id };
  }
</script>

<svelte:window onkeydown={handleKeydown} />

<div class="app-shell" class:is-library={view.name === "shelf"} class:is-longform={view.name === "longform"} class:is-reader={view.name === "reader"} class:is-builder={view.name === "storyboard"} class:reduce-motion={reduceMotion}>
  <a class="skip-link" href="#main">Skip to main content</a>
  <header class="app-header">
    <div class="header-inner">
      <button type="button" class="brand-btn" onclick={goShelf} disabled={view.name==="storyboard"} title={view.name==="storyboard"?"Use Builder Back to leave safely":"Return to your library"} aria-label="Pagemaster home">
        <span class="brand-mark" aria-hidden="true">PM</span>
        <span class="brand-text">
          <span class="brand-title">Pagemaster</span>
          <span class="brand-sub">Offline Book Studio</span>
        </span>
      </button>
      <div class="header-pill">Local &amp; Private &middot; No Cloud</div>
    </div>
  </header>

  <main id="main" class="app-main" class:app-main-wide={view.name === "storyboard"} class:reader-enter={view.name === "reader" || view.name === "longform"} tabindex="-1">
    {#if view.name === "artwork"}
      <ArtworkLibrary onBack={goShelf} />
    {:else if view.name === "shelf"}
      <nav class="library-links" aria-label="Other library views">
        <button type="button" class="btn btn-secondary" onclick={()=>{view={name:"artwork"};}}>Illustrations library (review)</button>
        <button type="button" class="btn btn-secondary" onclick={()=>{view={name:"longform"};}}>Long-form library / read EPUB</button>
      </nav>
      {#key shelfKey}
        <Shelf
          {viewMode}
          {reduceMotion}
          {systemReduced}
          onToggleMotion={toggleMotion}
          onViewModeChange={(mode) => (viewMode = mode)}
          onOpen={openBook}
          onEdit={editBook}
          onNew={() => (view = { name: "new" })}
        />
      {/key}
    {:else if view.name === "longform"}
      <LongformReader onBack={goShelf} />
    {:else if view.name === "reader"}
      <Reader
        bookId={view.bookId}
        onBack={goShelf}
        onEdit={() => {
          if (view.name === "reader") {
            view = { name: "storyboard", bookId: view.bookId };
          }
        }}
      />
    {:else if view.name === "storyboard"}
      <Storyboard
        bookId={view.bookId}
        onBack={goShelf}
        onRead={() => {
          if (view.name === "storyboard") {
            view = { name: "reader", bookId: view.bookId };
          }
        }}
      />
    {:else}
      <NewBookForm onCreated={handleCreated} onCancel={goShelf} />
    {/if}
  </main>

  <ToastHost />
</div>
