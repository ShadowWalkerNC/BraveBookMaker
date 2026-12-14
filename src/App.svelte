<script lang="ts">
  import Shelf from "./lib/components/Shelf.svelte";
  import Reader from "./lib/components/Reader.svelte";
  import NewBookForm from "./lib/components/NewBookForm.svelte";
  import type { Book, BookWithPages } from "./lib/types";

  type View = { name: "shelf" } | { name: "reader"; bookId: string } | { name: "new" };

  let view = $state<View>({ name: "shelf" });
  // Bumped whenever we return to the shelf so it reloads from disk.
  let shelfKey = $state(0);

  function openBook(book: Book) {
    view = { name: "reader", bookId: book.id };
  }

  function goShelf() {
    shelfKey += 1;
    view = { name: "shelf" };
  }

  function handleKeydown(event: KeyboardEvent) {
    if (event.key === "Escape" && view.name !== "shelf") goShelf();
  }

  function handleCreated(created: BookWithPages) {
    shelfKey += 1;
    view = { name: "reader", bookId: created.book.id };
  }
</script>

<svelte:window onkeydown={handleKeydown} />

<div class="app-shell">
  <a class="skip-link" href="#main">Skip to main content</a>
  <header class="app-header">
    <h1>Brave Book Maker</h1>
    <p>Your stories live on this device. No account, no uploads.</p>
  </header>

  <main id="main" class="app-main">
    {#if view.name === "shelf"}
      {#key shelfKey}
        <Shelf onOpen={openBook} onNew={() => (view = { name: "new" })} />
      {/key}
    {:else if view.name === "reader"}
      <Reader bookId={view.bookId} onBack={goShelf} />
    {:else}
      <NewBookForm onCreated={handleCreated} onCancel={goShelf} />
    {/if}
  </main>
</div>
