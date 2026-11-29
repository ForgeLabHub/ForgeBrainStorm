<script lang="ts">
  /**
   * Avatar Component
   * 
   * User avatar with image or initials fallback.
   * Follows Linear/Vercel/Stripe design principles.
   * 
   * @prop {string} src - Image URL (optional)
   * @prop {string} alt - Alt text for image
   * @prop {string} name - User name (for initials fallback)
   * @prop {string} size - Avatar size: 'sm' | 'md' | 'lg' | 'xl'
   * @prop {string} color - Background color for initials (CSS color)
   */
  export let src: string = '';
  export let alt: string = '';
  export let name: string = '';
  export let size: 'sm' | 'md' | 'lg' | 'xl' = 'md';
  export let color: string = 'var(--color-primary-500)';

  let imageError = false;

  function getInitials(name: string): string {
    if (!name) return '?';
    
    const parts = name.trim().split(/\s+/);
    if (parts.length === 1) {
      return parts[0][0].toUpperCase();
    }
    
    return (parts[0][0] + parts[parts.length - 1][0]).toUpperCase();
  }

  function handleError() {
    imageError = true;
  }

  $: showImage = src && !imageError;
  $: initials = getInitials(name);
</script>

<div class="avatar avatar-{size}" style="background-color: {showImage ? 'transparent' : color}">
  {#if showImage}
    <img 
      {src} 
      {alt} 
      class="avatar-image" 
      on:error={handleError}
    />
  {:else}
    <span class="avatar-initials">{initials}</span>
  {/if}
</div>

<style>
  .avatar {
    display: inline-flex;
    align-items: center;
    justify-content: center;
    border-radius: var(--radius-full);
    overflow: hidden;
    font-weight: var(--font-weight-semibold);
    color: white;
    flex-shrink: 0;
  }

  /* Sizes */
  .avatar-sm {
    width: 32px;
    height: 32px;
    font-size: var(--font-size-xs);
  }

  .avatar-md {
    width: 40px;
    height: 40px;
    font-size: var(--font-size-sm);
  }

  .avatar-lg {
    width: 56px;
    height: 56px;
    font-size: var(--font-size-lg);
  }

  .avatar-xl {
    width: 80px;
    height: 80px;
    font-size: var(--font-size-2xl);
  }

  .avatar-image {
    width: 100%;
    height: 100%;
    object-fit: cover;
  }

  .avatar-initials {
    user-select: none;
  }
</style>
