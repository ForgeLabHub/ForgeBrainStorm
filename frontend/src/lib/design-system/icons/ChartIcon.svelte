<script lang="ts">
  /**
   * Chart Icon
   * 
   * Minimalist icon for statistics or analytics.
   * Replaces 📊 emoji in UI chrome.
   * 
   * @prop {number} size - Icon size in pixels (default: 24)
   * @prop {string} color - Icon color (default: currentColor)
   * @prop {string} strokeWidth - Stroke width (default: 2)
   */
  export let size: number = 24;
  export let color: string = 'currentColor';
  export let strokeWidth: number = 2;
</script>

<svg
  width={size}
  height={size}
  viewBox="0 0 24 24"
  fill="none"
  xmlns="http://www.w3.org/2000/svg"
  stroke={color}
  stroke-width={strokeWidth}
  stroke-linecap="round"
  stroke-linejoin="round"
  aria-hidden="true"
>
  <line x1="18" x2="18" y1="20" y2="10" />
  <line x1="12" x2="12" y1="20" y2="4" />
  <line x1="6" x2="6" y1="20" y2="14" />
</svg>

<style>
  svg {
    display: inline-block;
    vertical-align: middle;
  }
</style>
