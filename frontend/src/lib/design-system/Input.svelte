<script lang="ts">
  /**
   * Input Component
   * 
   * Clean, minimal text input with label and error states.
   * Follows Linear/Vercel/Stripe design principles.
   * 
   * @prop {string} type - Input type: 'text' | 'email' | 'password' | 'number' | 'tel' | 'url'
   * @prop {string} value - Input value (bindable)
   * @prop {string} placeholder - Placeholder text
   * @prop {string} label - Optional label text
   * @prop {string} error - Error message (shows red border when present)
   * @prop {boolean} disabled - Disabled state
   * @prop {string} size - Input size: 'sm' | 'md' | 'lg'
   */
  export let type: 'text' | 'email' | 'password' | 'number' | 'tel' | 'url' = 'text';
  export let value: string = '';
  export let placeholder: string = '';
  export let label: string = '';
  export let error: string = '';
  export let disabled: boolean = false;
  export let size: 'sm' | 'md' | 'lg' = 'md';
</script>

<label class="input-wrapper">
  {#if label}
    <span class="input-label">
      {label}
    </span>
  {/if}
  
  <input
    class="input input-{size}"
    class:input-error={error}
    class:input-disabled={disabled}
    {type}
    {placeholder}
    {disabled}
    bind:value
    on:input
    on:change
    on:focus
    on:blur
    on:keydown
  />
  
  {#if error}
    <p class="input-error-message">
      {error}
    </p>
  {/if}
</label>

<style>
  .input-wrapper {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
  }

  .input-label {
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-medium);
    color: var(--color-text-primary);
  }

  .input {
    width: 100%;
    background: var(--color-bg-secondary);
    border: 1px solid var(--color-border-primary);
    border-radius: var(--radius-lg);
    color: var(--color-text-primary);
    font-family: var(--font-family-sans);
    transition: all var(--transition-fast);
  }

  .input::placeholder {
    color: var(--color-text-tertiary);
  }

  /* Sizes */
  .input-sm {
    padding: var(--space-2) var(--space-3);
    font-size: var(--font-size-sm);
  }

  .input-md {
    padding: var(--space-3) var(--space-4);
    font-size: var(--font-size-base);
  }

  .input-lg {
    padding: var(--space-4) var(--space-5);
    font-size: var(--font-size-lg);
  }

  /* States */
  .input:hover:not(:disabled):not(.input-error) {
    border-color: var(--color-border-secondary);
  }

  .input:focus {
    outline: none;
    border-color: var(--color-border-focus);
    box-shadow: 0 0 0 3px rgba(59, 130, 246, 0.1);
  }

  .input-error {
    border-color: var(--color-error-500);
  }

  .input-error:focus {
    border-color: var(--color-error-500);
    box-shadow: 0 0 0 3px rgba(239, 68, 68, 0.1);
  }

  .input-disabled {
    opacity: 0.5;
    cursor: not-allowed;
  }

  .input-error-message {
    font-size: var(--font-size-sm);
    color: var(--color-error-600);
    margin: 0;
  }
</style>
