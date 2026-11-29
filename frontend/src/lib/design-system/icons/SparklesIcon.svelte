<script lang="ts">
  /**
   * Sparkles Icon
   * 
   * Minimalist icon for special features or highlights.
   * Replaces ✨ emoji in UI chrome.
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
  <path d="m12 3-1.9 5.8a2 2 0 0 1-1.3 1.3L3 12l5.8 1.9a2 2 0 0 1 1.3 1.3L12 21l1.9-5.8a2 2 0 0 1 1.3-1.3L21 12l-5.8-1.9a2 2 0 0 1-1.3-1.3Z" />
  <path d="M5 3v4" />
  <path d="M19 17v4" />
  <path d="M3 5h4" />
  <path d="M17 19h4" />
</svg>

<style>
  svg {
    display: inline-block;
    vertical-align: middle;
  }
</style>
