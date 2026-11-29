<script lang="ts">
  /**
   * Alert Component
   * 
   * Alert messages for success, error, warning, and info states.
   * Follows Linear/Vercel/Stripe design principles.
   * 
   * @prop {string} variant - Alert variant: 'info' | 'success' | 'warning' | 'error'
   * @prop {string} title - Optional title text
   * @prop {boolean} dismissible - Whether the alert can be dismissed
   */
  import { createEventDispatcher } from 'svelte';

  export let variant: 'info' | 'success' | 'warning' | 'error' = 'info';
  export let title: string = '';
  export let dismissible: boolean = false;

  const dispatch = createEventDispatcher();

  let visible = true;

  function dismiss() {
    visible = false;
    dispatch('dismiss');
  }

  const icons = {
    info: `<svg width="20" height="20" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="2">
      <circle cx="10" cy="10" r="8" />
      <path d="M10 14v-4M10 6h.01" />
    </svg>`,
    success: `<svg width="20" height="20" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="2">
      <circle cx="10" cy="10" r="8" />
      <path d="M7 10l2 2 4-4" />
    </svg>`,
    warning: `<svg width="20" height="20" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="2">
      <path d="M10 2l8 16H2L10 2z" />
      <path d="M10 8v4M10 14h.01" />
    </svg>`,
    error: `<svg width="20" height="20" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="2">
      <circle cx="10" cy="10" r="8" />
      <path d="M13 7l-6 6M7 7l6 6" />
    </svg>`
  };
</script>

{#if visible}
  <div class="alert alert-{variant}" role="alert">
    <div class="alert-icon">
      {@html icons[variant]}
    </div>
    
    <div class="alert-content">
      {#if title}
        <div class="alert-title">{title}</div>
      {/if}
      <div class="alert-message">
        <slot />
      </div>
    </div>

    {#if dismissible}
      <button class="alert-dismiss" on:click={dismiss} aria-label="Dismiss alert">
        <svg width="16" height="16" viewBox="0 0 16 16" fill="none" stroke="currentColor" stroke-width="2">
          <path d="M12 4L4 12M4 4l8 8" />
        </svg>
      </button>
    {/if}
  </div>
{/if}

<style>
  .alert {
    display: flex;
    align-items: flex-start;
    gap: var(--space-3);
    padding: var(--space-4);
    border: 1px solid;
    border-radius: var(--radius-lg);
    animation: slideIn 0.3s ease-out;
  }

  .alert-info {
    background: rgba(59, 130, 246, 0.1);
    border-color: rgba(59, 130, 246, 0.3);
    color: rgb(59, 130, 246);
  }

  .alert-success {
    background: rgba(34, 197, 94, 0.1);
    border-color: rgba(34, 197, 94, 0.3);
    color: rgb(34, 197, 94);
  }

  .alert-warning {
    background: rgba(245, 158, 11, 0.1);
    border-color: rgba(245, 158, 11, 0.3);
    color: rgb(245, 158, 11);
  }

  .alert-error {
    background: rgba(239, 68, 68, 0.1);
    border-color: rgba(239, 68, 68, 0.3);
    color: rgb(239, 68, 68);
  }

  .alert-icon {
    flex-shrink: 0;
    margin-top: 2px;
  }

  .alert-content {
    flex: 1;
    min-width: 0;
  }

  .alert-title {
    font-weight: var(--font-weight-semibold);
    margin-bottom: var(--space-1);
  }

  .alert-message {
    font-size: var(--font-size-sm);
    line-height: var(--line-height-normal);
  }

  .alert-dismiss {
    flex-shrink: 0;
    display: flex;
    align-items: center;
    justify-content: center;
    width: 24px;
    height: 24px;
    padding: 0;
    background: transparent;
    border: none;
    border-radius: var(--radius-md);
    color: currentColor;
    cursor: pointer;
    opacity: 0.7;
    transition: all var(--transition-fast);
  }

  .alert-dismiss:hover {
    opacity: 1;
    background: rgba(0, 0, 0, 0.1);
  }

  .alert-dismiss:focus {
    outline: 2px solid currentColor;
    outline-offset: 2px;
  }

  @keyframes slideIn {
    from {
      opacity: 0;
      transform: translateY(-10px);
    }
    to {
      opacity: 1;
      transform: translateY(0);
    }
  }
</style>
