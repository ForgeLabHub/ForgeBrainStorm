<script lang="ts">
  /**
   * Skeleton Component
   * 
   * Skeleton loading placeholder.
   * Follows Linear/Vercel/Stripe design principles.
   * 
   * @prop {string} variant - Skeleton variant: 'text' | 'circular' | 'rectangular'
   * @prop {string} width - Width (CSS value)
   * @prop {string} height - Height (CSS value)
   * @prop {number} lines - Number of text lines (for text variant)
   */
  export let variant: 'text' | 'circular' | 'rectangular' = 'text';
  export let width: string = '100%';
  export let height: string = '';
  export let lines: number = 1;
</script>

{#if variant === 'text'}
  <div class="skeleton-wrapper">
    {#each Array(lines) as _, index}
      <div 
        class="skeleton skeleton-text"
        style="width: {index === lines - 1 ? '80%' : width}; height: {height || '1em'}"
      ></div>
    {/each}
  </div>
{:else if variant === 'circular'}
  <div 
    class="skeleton skeleton-circular"
    style="width: {width}; height: {height || width}"
  ></div>
{:else}
  <div 
    class="skeleton skeleton-rectangular"
    style="width: {width}; height: {height || '100px'}"
  ></div>
{/if}

<style>
  .skeleton-wrapper {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .skeleton {
    background: linear-gradient(
      90deg,
      var(--color-bg-tertiary) 0%,
      var(--color-neutral-200) 50%,
      var(--color-bg-tertiary) 100%
    );
    background-size: 200% 100%;
    animation: shimmer 1.5s infinite;
    border-radius: var(--radius-md);
  }

  .skeleton-text {
    height: 1em;
  }

  .skeleton-circular {
    border-radius: var(--radius-full);
  }

  .skeleton-rectangular {
    border-radius: var(--radius-lg);
  }

  @keyframes shimmer {
    0% {
      background-position: 200% 0;
    }
    100% {
      background-position: -200% 0;
    }
  }
</style>
