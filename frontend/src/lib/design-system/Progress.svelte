<script lang="ts">
  /**
   * Progress Component
   * 
   * Progress bar with label and percentage.
   * Follows Linear/Vercel/Stripe design principles.
   * 
   * @prop {number} value - Current value (0-100)
   * @prop {string} label - Optional label text
   * @prop {boolean} showPercentage - Show percentage text
   * @prop {string} size - Progress bar size: 'sm' | 'md' | 'lg'
   * @prop {string} variant - Progress variant: 'primary' | 'success' | 'warning' | 'error'
   */
  export let value: number = 0;
  export let label: string = '';
  export let showPercentage: boolean = false;
  export let size: 'sm' | 'md' | 'lg' = 'md';
  export let variant: 'primary' | 'success' | 'warning' | 'error' = 'primary';

  $: clampedValue = Math.max(0, Math.min(100, value));
  $: percentage = Math.round(clampedValue);
</script>

<div class="progress-wrapper">
  {#if label || showPercentage}
    <div class="progress-header">
      {#if label}
        <span class="progress-label">{label}</span>
      {/if}
      {#if showPercentage}
        <span class="progress-percentage">{percentage}%</span>
      {/if}
    </div>
  {/if}

  <div 
    class="progress progress-{size}" 
    role="progressbar"
    aria-valuenow={clampedValue}
    aria-valuemin="0"
    aria-valuemax="100"
    aria-label={label || `Progress: ${percentage}%`}
  >
    <div 
      class="progress-bar progress-bar-{variant}" 
      style="width: {clampedValue}%"
    ></div>
  </div>
</div>

<style>
  .progress-wrapper {
    display: flex;
    flex-direction: column;
    gap: var(--space-2);
    width: 100%;
  }

  .progress-header {
    display: flex;
    align-items: center;
    justify-content: space-between;
    gap: var(--space-3);
  }

  .progress-label {
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-medium);
    color: var(--color-text-primary);
  }

  .progress-percentage {
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-semibold);
    color: var(--color-text-secondary);
  }

  .progress {
    width: 100%;
    background: var(--color-bg-tertiary);
    border-radius: var(--radius-full);
    overflow: hidden;
  }

  /* Sizes */
  .progress-sm {
    height: 4px;
  }

  .progress-md {
    height: 8px;
  }

  .progress-lg {
    height: 12px;
  }

  .progress-bar {
    height: 100%;
    border-radius: var(--radius-full);
    transition: width 0.3s ease-out;
  }

  /* Variants */
  .progress-bar-primary {
    background: var(--color-primary-500);
  }

  .progress-bar-success {
    background: var(--color-success-500);
  }

  .progress-bar-warning {
    background: var(--color-warning-500);
  }

  .progress-bar-error {
    background: var(--color-error-500);
  }
</style>
