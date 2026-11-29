<script lang="ts">
  /**
   * Badge Component
   * 
   * Small label for status, categories, or counts.
   * Follows Linear/Vercel/Stripe design principles.
   * 
   * @prop {string} variant - Badge style: 'default' | 'primary' | 'success' | 'warning' | 'error'
   * @prop {string} size - Badge size: 'sm' | 'md'
   */
  export let variant: 'default' | 'primary' | 'success' | 'warning' | 'error' = 'default';
  export let size: 'sm' | 'md' = 'md';
</script>

<span class="badge badge-{variant} badge-{size}">
  <slot />
</span>

<style>
  .badge {
    display: inline-flex;
    align-items: center;
    gap: var(--space-1);
    font-weight: var(--font-weight-medium);
    border-radius: var(--radius-full);
    white-space: nowrap;
  }

  /* Sizes */
  .badge-sm {
    padding: var(--space-1) var(--space-2);
    font-size: var(--font-size-xs);
  }

  .badge-md {
    padding: var(--space-1) var(--space-3);
    font-size: var(--font-size-sm);
  }

  /* Variants */
  .badge-default {
    background: var(--color-neutral-100);
    color: var(--color-neutral-700);
  }

  .badge-primary {
    background: var(--color-primary-100);
    color: var(--color-primary-700);
  }

  .badge-success {
    background: var(--color-success-100);
    color: var(--color-success-700);
  }

  .badge-warning {
    background: var(--color-warning-100);
    color: var(--color-warning-700);
  }

  .badge-error {
    background: var(--color-error-100);
    color: var(--color-error-700);
  }
</style>
