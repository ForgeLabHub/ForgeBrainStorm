<script lang="ts">
  import { onMount } from 'svelte';
  import { confirmState, settleConfirm } from '$lib/confirm';

  let dialog = $state({ open: false, title: '', body: '', confirmLabel: 'Подтвердить', cancelLabel: 'Отмена', danger: false });
  let cancelButton: HTMLButtonElement | undefined = $state();

  $effect(() => {
    const unsubscribe = confirmState.subscribe((next) => {
      dialog = {
        open: next.open,
        title: next.title,
        body: next.body ?? '',
        confirmLabel: next.confirmLabel ?? 'Подтвердить',
        cancelLabel: next.cancelLabel ?? 'Отмена',
        danger: next.danger ?? false
      };
    });
    return unsubscribe;
  });

  $effect(() => {
    if (dialog.open) cancelButton?.focus();
  });

  function onKeydown(event: KeyboardEvent) {
    if (!dialog.open) return;
    if (event.key === 'Escape') settleConfirm(false);
  }

  onMount(() => {
    window.addEventListener('keydown', onKeydown);
    return () => window.removeEventListener('keydown', onKeydown);
  });
</script>

{#if dialog.open}
  <div
    class="fixed inset-0 z-[60] flex items-end justify-center bg-ink-950/80 p-4 backdrop-blur-sm sm:items-center"
    role="presentation"
    onclick={(event) => {
      if (event.target === event.currentTarget) settleConfirm(false);
    }}
  >
    <div
      role="alertdialog"
      aria-modal="true"
      aria-labelledby="confirm-title"
      aria-describedby={dialog.body ? 'confirm-body' : undefined}
      class="w-full max-w-md rounded-2xl border border-line bg-ink-850 p-5 shadow-2xl sm:p-6"
    >
      <h2 id="confirm-title" class="font-display text-lg leading-snug text-chalk">{dialog.title}</h2>
      {#if dialog.body}
        <p id="confirm-body" class="mt-2 text-sm leading-relaxed text-dim">{dialog.body}</p>
      {/if}

      <div class="mt-5 flex flex-col-reverse gap-2 sm:flex-row sm:justify-end">
        <button
          bind:this={cancelButton}
          type="button"
          onclick={() => settleConfirm(false)}
          class="min-h-11 rounded-xl border border-line bg-ink-800 px-4 text-sm font-medium text-chalk transition hover:bg-ink-700"
        >
          {dialog.cancelLabel}
        </button>
        <button
          type="button"
          onclick={() => settleConfirm(true)}
          class="min-h-11 rounded-xl px-4 text-sm font-semibold text-ink-950 transition {dialog.danger
            ? 'bg-coral hover:brightness-110'
            : 'bg-amber hover:bg-amber-600'}"
        >
          {dialog.confirmLabel}
        </button>
      </div>
    </div>
  </div>
{/if}
