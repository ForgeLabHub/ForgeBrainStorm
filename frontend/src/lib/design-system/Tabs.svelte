<script lang="ts">
  /**
   * Tabs Component
   * 
   * Tab navigation with accessible keyboard support.
   * Follows Linear/Vercel/Stripe design principles.
   * 
   * @prop {Array<{id: string, label: string}>} tabs - Array of tab objects
   * @prop {string} activeTab - Currently active tab ID (bindable)
   */
  import { createEventDispatcher } from 'svelte';

  export let tabs: Array<{ id: string; label: string }>;
  export let activeTab: string = tabs[0]?.id || '';

  const dispatch = createEventDispatcher();

  function selectTab(tabId: string) {
    activeTab = tabId;
    dispatch('change', tabId);
  }

  function handleKeydown(event: KeyboardEvent, currentIndex: number) {
    let newIndex = currentIndex;

    if (event.key === 'ArrowRight') {
      newIndex = (currentIndex + 1) % tabs.length;
      event.preventDefault();
    } else if (event.key === 'ArrowLeft') {
      newIndex = (currentIndex - 1 + tabs.length) % tabs.length;
      event.preventDefault();
    } else if (event.key === 'Home') {
      newIndex = 0;
      event.preventDefault();
    } else if (event.key === 'End') {
      newIndex = tabs.length - 1;
      event.preventDefault();
    }

    if (newIndex !== currentIndex) {
      selectTab(tabs[newIndex].id);
      // Focus the new tab button
      const tabButtons = document.querySelectorAll('[role="tab"]');
      (tabButtons[newIndex] as HTMLElement).focus();
    }
  }
</script>

<div class="tabs">
  <div class="tabs-list" role="tablist" aria-label="Tabs">
    {#each tabs as tab, index (tab.id)}
      <button
        class="tab"
        class:tab-active={activeTab === tab.id}
        role="tab"
        aria-selected={activeTab === tab.id}
        aria-controls="tabpanel-{tab.id}"
        id="tab-{tab.id}"
        tabindex={activeTab === tab.id ? 0 : -1}
        on:click={() => selectTab(tab.id)}
        on:keydown={(e) => handleKeydown(e, index)}
      >
        {tab.label}
      </button>
    {/each}
  </div>

  {#each tabs as tab (tab.id)}
    {#if activeTab === tab.id}
      <div
        class="tabpanel"
        role="tabpanel"
        id="tabpanel-{tab.id}"
        aria-labelledby="tab-{tab.id}"
        tabindex="0"
      >
        <slot name={tab.id} />
      </div>
    {/if}
  {/each}
</div>

<style>
  .tabs {
    display: flex;
    flex-direction: column;
  }

  .tabs-list {
    display: flex;
    gap: var(--space-1);
    border-bottom: 1px solid var(--color-border-primary);
    margin-bottom: var(--space-4);
  }

  .tab {
    padding: var(--space-3) var(--space-4);
    background: transparent;
    border: none;
    border-bottom: 2px solid transparent;
    color: var(--color-text-secondary);
    font-size: var(--font-size-sm);
    font-weight: var(--font-weight-medium);
    cursor: pointer;
    transition: all var(--transition-fast);
    margin-bottom: -1px;
  }

  .tab:hover {
    color: var(--color-text-primary);
  }

  .tab:focus {
    outline: 2px solid var(--color-border-focus);
    outline-offset: -2px;
  }

  .tab-active {
    color: var(--color-text-primary);
    border-bottom-color: var(--color-accent-primary);
  }

  .tabpanel {
    animation: fadeIn 0.2s ease-out;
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
