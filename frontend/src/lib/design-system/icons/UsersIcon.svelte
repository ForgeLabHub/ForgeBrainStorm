<script lang="ts">
  /**
   * Users Icon
   * 
   * Minimalist icon for multiplayer or team features.
   * Replaces 👥 emoji in UI chrome.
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
  <path d="M16 21v-2a4 4 0 0 0-4-4H6a4 4 0 0 0-4 4v2" />
  <circle cx="9" cy="7" r="4" />
  <path d="M22 21v-2a4 4 0 0 0-3-3.87" />
  <path d="M16 3.13a4 4 0 0 1 0 7.75" />
</svg>

<style>
  svg {
    display: inline-block;
    vertical-align: middle;
  }
</style>
