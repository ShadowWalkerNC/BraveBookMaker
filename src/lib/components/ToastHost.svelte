<script lang="ts">
  import { dismissToast, getToasts } from "../toast.svelte";

  const items = getToasts();
</script>

{#if items.length > 0}
  <div class="toast-region" aria-label="Notifications">
    {#each items as toast (toast.id)}
      <div
        class="toast"
        class:toast-success={toast.kind === "success"}
        class:toast-error={toast.kind === "error"}
        role={toast.kind === "error" ? "alert" : "status"}
      >
        <span class="toast-icon" aria-hidden="true">
          {toast.kind === "success" ? "✓" : "!"}
        </span>
        <span class="toast-message">{toast.message}</span>
        <button
          type="button"
          class="toast-dismiss"
          onclick={() => dismissToast(toast.id)}
          aria-label="Dismiss notification"
        >
          &times;
        </button>
      </div>
    {/each}
  </div>
{/if}
