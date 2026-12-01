<script lang="ts">
  /**
   * Card Component
   * 
   * Clean, minimal card container with optional header and footer.
   * Follows Linear/Vercel/Stripe design principles.
   * 
   * @prop {boolean} hoverable - Add hover effect
   * @prop {boolean} clickable - Make card clickable (adds cursor pointer)
   */
  export let hoverable: boolean = false;
  export let clickable: boolean = false;

  function onKeydown(event: KeyboardEvent) {
    if (event.key === 'Enter' || event.key === ' ') {
      dispatch('click', event);
    }
  }
</script>

{#if clickable}
  <div class="card clickable" class:hoverable role="button" tabindex="0" on:click on:keydown={onKeydown}>
    <slot />
  </div>
{:else}
  <div class="card" class:hoverable>
    <slot />
  </div>
{/if}

<script context="module" lang="ts">
  import { createEventDispatcher } from 'svelte';
  const dispatch = createEventDispatcher();
</script>

<style>
  .card {
    background: var(--color-bg-secondary);
    border: 1px solid var(--color-border-primary);
    border-radius: var(--radius-xl);
    padding: var(--space-6);
    transition: all var(--transition-normal);
  }

  .card.hoverable:hover {
    border-color: var(--color-border-secondary);
    box-shadow: var(--shadow-md);
  }

  .card.clickable {
    cursor: pointer;
  }

  .card.clickable:hover {
    border-color: var(--color-accent-primary);
    box-shadow: var(--shadow-lg);
  }

  .card.clickable:focus {
    outline: 2px solid var(--color-border-focus);
    outline-offset: 2px;
  }

  .card.clickable:active {
    transform: translateY(1px);
  }

  /* Card sections */
  :global(.card-header) {
    margin-bottom: var(--space-4);
    padding-bottom: var(--space-4);
    border-bottom: 1px solid var(--color-border-primary);
  }

  :global(.card-body) {
    margin-bottom: var(--space-4);
  }

  :global(.card-footer) {
    margin-top: var(--space-4);
    padding-top: var(--space-4);
    border-top: 1px solid var(--color-border-primary);
  }
</style>
