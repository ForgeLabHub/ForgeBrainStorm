<script lang="ts">
  /**
   * Target/Dartboard Icon
   * 
   * Minimalist icon for game modes or objectives.
   * Replaces 🎯 emoji in UI chrome.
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
  <circle cx="12" cy="12" r="10" />
  <circle cx="12" cy="12" r="6" />
  <circle cx="12" cy="12" r="2" />
  <line x1="12" y1="2" x2="12" y2="4" />
  <line x1="12" y1="20" x2="12" y2="22" />
  <line x1="2" y1="12" x2="4" y2="12" />
  <line x1="20" y1="12" x2="22" y2="12" />
</svg>

<style>
  svg {
    display: inline-block;
    vertical-align: middle;
  }
</style>
