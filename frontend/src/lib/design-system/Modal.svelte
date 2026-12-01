<script lang="ts">
  /**
   * Modal Component
   * 
   * Accessible modal dialog with backdrop, focus trap, and keyboard support.
   * Follows Linear/Vercel/Stripe design principles.
   * 
   * @prop {boolean} open - Whether the modal is open
   * @prop {string} title - Modal title
   * @prop {string} size - Modal size: 'sm' | 'md' | 'lg' | 'xl'
   * @prop {boolean} closeOnBackdrop - Close when clicking backdrop
   * @prop {boolean} closeOnEscape - Close when pressing Escape
   */
  import { onMount, onDestroy, createEventDispatcher } from 'svelte';

  export let open: boolean = false;
  export let title: string = '';
  export let size: 'sm' | 'md' | 'lg' | 'xl' = 'md';
  export let closeOnBackdrop: boolean = true;
  export let closeOnEscape: boolean = true;

  const dispatch = createEventDispatcher();

  let modalElement: HTMLDivElement;

  function handleBackdropClick() {
    if (closeOnBackdrop) {
      close();
    }
  }

  function handleKeydown(event: KeyboardEvent) {
    if (event.key === 'Escape' && closeOnEscape) {
      close();
    }
  }

  function close() {
    open = false;
    dispatch('close');
  }

  // Focus trap
  function trapFocus(event: KeyboardEvent) {
    if (event.key !== 'Tab' || !modalElement) return;

    const focusableElements = modalElement.querySelectorAll(
      'button, [href], input, select, textarea, [tabindex]:not([tabindex="-1"])'
    );
    const firstFocusable = focusableElements[0] as HTMLElement;
    const lastFocusable = focusableElements[focusableElements.length - 1] as HTMLElement;

    if (event.shiftKey) {
      if (document.activeElement === firstFocusable) {
        lastFocusable.focus();
        event.preventDefault();
      }
    } else {
      if (document.activeElement === lastFocusable) {
        firstFocusable.focus();
        event.preventDefault();
      }
    }
  }

  // Lock body scroll when modal is open
  $: if (open) {
    document.body.style.overflow = 'hidden';
  } else {
    document.body.style.overflow = '';
  }

  onMount(() => {
    if (open && modalElement) {
      const focusable = modalElement.querySelector('button, [href], input, select, textarea');
      if (focusable) {
        (focusable as HTMLElement).focus();
      }
    }
  });

  onDestroy(() => {
    document.body.style.overflow = '';
  });
</script>

<svelte:window on:keydown={handleKeydown} />

{#if open}
  <!-- svelte-ignore a11y-click-events-have-key-events -->
  <div class="modal-backdrop" on:click={handleBackdropClick} role="presentation">
    <!-- svelte-ignore a11y-no-static-element-interactions -->
    <div 
      class="modal modal-{size}" 
      bind:this={modalElement}
      role="dialog"
      tabindex="-1"
      aria-modal="true"
      aria-labelledby="modal-title"
      on:keydown={trapFocus}
    >
      {#if title}
        <div class="modal-header">
          <h2 id="modal-title" class="modal-title">{title}</h2>
          <button class="modal-close" on:click={close} aria-label="Close modal">
            <svg width="20" height="20" viewBox="0 0 20 20" fill="none" stroke="currentColor" stroke-width="2">
              <path d="M15 5L5 15M5 5l10 10" />
            </svg>
          </button>
        </div>
      {/if}
      
      <div class="modal-body">
        <slot />
      </div>

      {#if $$slots.footer}
        <div class="modal-footer">
          <slot name="footer" />
        </div>
      {/if}
    </div>
  </div>
{/if}

<style>
  .modal-backdrop {
    position: fixed;
    inset: 0;
    background: rgba(0, 0, 0, 0.5);
    backdrop-filter: blur(4px);
    display: flex;
    align-items: center;
    justify-content: center;
    z-index: var(--z-modal);
    animation: fadeIn 0.2s ease-out;
  }

  .modal {
    background: var(--color-bg-secondary);
    border: 1px solid var(--color-border-primary);
    border-radius: var(--radius-xl);
    box-shadow: var(--shadow-xl);
    max-height: 90vh;
    overflow-y: auto;
    animation: slideUp 0.3s ease-out;
  }

  .modal-sm {
    width: 400px;
    max-width: 90vw;
  }

  .modal-md {
    width: 500px;
    max-width: 90vw;
  }

  .modal-lg {
    width: 700px;
    max-width: 90vw;
  }

  .modal-xl {
    width: 900px;
    max-width: 90vw;
  }

  .modal-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    padding: var(--space-5);
    border-bottom: 1px solid var(--color-border-primary);
  }

  .modal-title {
    font-size: var(--font-size-xl);
    font-weight: var(--font-weight-semibold);
    color: var(--color-text-primary);
    margin: 0;
  }

  .modal-close {
    display: flex;
    align-items: center;
    justify-content: center;
    width: 32px;
    height: 32px;
    padding: 0;
    background: transparent;
    border: none;
    border-radius: var(--radius-md);
    color: var(--color-text-secondary);
    cursor: pointer;
    transition: all var(--transition-fast);
  }

  .modal-close:hover {
    background: var(--color-bg-tertiary);
    color: var(--color-text-primary);
  }

  .modal-close:focus {
    outline: 2px solid var(--color-border-focus);
    outline-offset: 2px;
  }

  .modal-body {
    padding: var(--space-5);
  }

  .modal-footer {
    display: flex;
    align-items: center;
    justify-content: flex-end;
    gap: var(--space-3);
    padding: var(--space-5);
    border-top: 1px solid var(--color-border-primary);
  }

  @keyframes fadeIn {
    from {
      opacity: 0;
    }
    to {
      opacity: 1;
    }
  }

  @keyframes slideUp {
    from {
      opacity: 0;
      transform: translateY(20px);
    }
    to {
      opacity: 1;
      transform: translateY(0);
    }
  }
</style>
