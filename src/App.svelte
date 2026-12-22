<script lang="ts">
  import Shelf from "./lib/components/Shelf.svelte";
  import Reader from "./lib/components/Reader.svelte";
  import Storyboard from "./lib/components/Storyboard.svelte";
  import NewBookForm from "./lib/components/NewBookForm.svelte";
  import type { Book, BookWithPages } from "./lib/types";

  type View =
    | { name: "shelf" }
    | { name: "reader"; bookId: string }
    | { name: "storyboard"; bookId: string }
    | { name: "new" };

  let view = $state<View>({ name: "shelf" });
  let viewMode = $state<"spine" | "list">("spine");
  // Bumped whenever we return to the shelf so it reloads from disk.
  let shelfKey = $state(0);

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

<div class="app-shell">
  <a class="skip-link" href="#main">Skip to main content</a>
  <header class="app-header">
    <h1>Pagemaster</h1>
    <p>Your stories live on this device. No account, no uploads.</p>
  </header>

  <main id="main" class="app-main" tabindex="-1">
    {#if view.name === "shelf"}
      {#key shelfKey}
        <Shelf
          {viewMode}
          onViewModeChange={(mode) => (viewMode = mode)}
          onOpen={openBook}
          onEdit={editBook}
          onNew={() => (view = { name: "new" })}
        />
      {/key}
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
</div>
