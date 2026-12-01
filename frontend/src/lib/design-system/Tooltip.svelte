<script lang="ts">
  /**
   * Tooltip Component
   * 
   * Tooltip that appears on hover or focus.
   * Follows Linear/Vercel/Stripe design principles.
   * 
   * @prop {string} text - Tooltip text
   * @prop {string} position - Tooltip position: 'top' | 'bottom' | 'left' | 'right'
   * @prop {boolean} disabled - Disable tooltip
   */
  export let text: string = '';
  export let position: 'top' | 'bottom' | 'left' | 'right' = 'top';
  export let disabled: boolean = false;

  let visible = false;

  function show() {
    if (!disabled && text) {
      visible = true;
    }
  }

  function hide() {
    visible = false;
  }
</script>

<!-- svelte-ignore a11y-mouse-events-have-key-events -->
<span
  role="group"
  class="tooltip-wrapper"
  on:mouseenter={show}
  on:mouseleave={hide}
  on:focus={show}
  on:blur={hide}
>
  <slot />

  {#if visible && text}
    <div 
      class="tooltip tooltip-{position}" 
      role="tooltip"
      aria-hidden={!visible}
    >
      {text}
      <div class="tooltip-arrow"></div>
    </div>
  {/if}
</span>

<style>
  .tooltip-wrapper {
    position: relative;
    display: inline-flex;
  }

  .tooltip {
    position: absolute;
    z-index: var(--z-tooltip);
    padding: var(--space-2) var(--space-3);
    background: var(--color-bg-inverse);
    color: var(--color-text-inverse);
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-medium);
    border-radius: var(--radius-md);
    white-space: nowrap;
    pointer-events: none;
    animation: fadeIn 0.15s ease-out;
  }

  .tooltip-arrow {
    position: absolute;
    width: 8px;
    height: 8px;
    background: var(--color-bg-inverse);
    transform: rotate(45deg);
  }

  /* Positions */
  .tooltip-top {
    bottom: 100%;
    left: 50%;
    transform: translateX(-50%);
    margin-bottom: 8px;
  }

  .tooltip-top .tooltip-arrow {
    bottom: -4px;
    left: 50%;
    transform: translateX(-50%) rotate(45deg);
  }

  .tooltip-bottom {
    top: 100%;
    left: 50%;
    transform: translateX(-50%);
    margin-top: 8px;
  }

  .tooltip-bottom .tooltip-arrow {
    top: -4px;
    left: 50%;
    transform: translateX(-50%) rotate(45deg);
  }

  .tooltip-left {
    right: 100%;
    top: 50%;
    transform: translateY(-50%);
    margin-right: 8px;
  }

  .tooltip-left .tooltip-arrow {
    right: -4px;
    top: 50%;
    transform: translateY(-50%) rotate(45deg);
  }

  .tooltip-right {
    left: 100%;
    top: 50%;
    transform: translateY(-50%);
    margin-left: 8px;
  }

  .tooltip-right .tooltip-arrow {
    left: -4px;
    top: 50%;
    transform: translateY(-50%) rotate(45deg);
  }

  @keyframes fadeIn {
    from {
      opacity: 0;
    }
    to {
      opacity: 1;
    }
  }
</style>
