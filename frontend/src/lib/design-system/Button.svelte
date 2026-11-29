<script lang="ts">
  /**
   * Button Component
   * 
   * Clean, minimal button with multiple variants.
   * Follows Linear/Vercel/Stripe design principles.
   * 
   * @prop {string} variant - Button style: 'primary' | 'secondary' | 'ghost' | 'danger'
   * @prop {string} size - Button size: 'sm' | 'md' | 'lg'
   * @prop {boolean} disabled - Disabled state
   * @prop {boolean} loading - Loading state with spinner
   */
  export let variant: 'primary' | 'secondary' | 'ghost' | 'danger' = 'primary';
  export let size: 'sm' | 'md' | 'lg' = 'md';
  export let disabled: boolean = false;
  export let loading: boolean = false;
</script>

<button
  class="btn btn-{variant} btn-{size}"
  {disabled}
  disabled={disabled || loading}
  on:click
>
  {#if loading}
    <svg class="spinner" width="16" height="16" viewBox="0 0 16 16" fill="none">
      <circle cx="8" cy="8" r="7" stroke="currentColor" stroke-width="2" opacity="0.25" />
      <path d="M8 1a7 7 0 0 1 7 7" stroke="currentColor" stroke-width="2" stroke-linecap="round" />
    </svg>
  {/if}
  <slot />
</button>

<style>
  .btn {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    gap: var(--space-2);
    font-weight: var(--font-weight-medium);
    border-radius: var(--radius-lg);
    border: 1px solid transparent;
    cursor: pointer;
    transition: all var(--transition-fast);
    font-family: var(--font-family-sans);
    white-space: nowrap;
  }

  .btn:disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }

  /* Sizes */
  .btn-sm {
    padding: var(--space-2) var(--space-3);
    font-size: var(--font-size-sm);
  }

  .btn-md {
    padding: var(--space-3) var(--space-4);
    font-size: var(--font-size-base);
  }

  .btn-lg {
    padding: var(--space-4) var(--space-6);
    font-size: var(--font-size-lg);
  }

  /* Variants */
  .btn-primary {
    background: var(--color-accent-primary);
    color: white;
    border-color: var(--color-accent-primary);
  }

  .btn-primary:hover:not(:disabled) {
    background: var(--color-accent-hover);
    border-color: var(--color-accent-hover);
  }

  .btn-primary:active:not(:disabled) {
    background: var(--color-accent-active);
    border-color: var(--color-accent-active);
  }

  .btn-secondary {
    background: var(--color-bg-secondary);
    color: var(--color-text-primary);
    border-color: var(--color-border-primary);
  }

  .btn-secondary:hover:not(:disabled) {
    background: var(--color-bg-tertiary);
    border-color: var(--color-border-secondary);
  }

  .btn-ghost {
    background: transparent;
    color: var(--color-text-primary);
    border-color: transparent;
  }

  .btn-ghost:hover:not(:disabled) {
    background: var(--color-bg-tertiary);
  }

  .btn-danger {
    background: var(--color-error-500);
    color: white;
    border-color: var(--color-error-500);
  }

  .btn-danger:hover:not(:disabled) {
    background: var(--color-error-600);
    border-color: var(--color-error-600);
  }

  /* Spinner */
  .spinner {
    animation: spin 1s linear infinite;
  }

  @keyframes spin {
    from {
      transform: rotate(0deg);
    }
    to {
      transform: rotate(360deg);
    }
  }
</style>
