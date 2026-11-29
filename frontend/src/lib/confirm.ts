/**
 * Promise-based confirmation dialog.
 *
 * `await confirmAction({...})` reads like `window.confirm`, but renders the
 * app's own dialog instead of the browser's — one look on phone and desktop,
 * and the destructive action is always named in the button.
 */
import { writable } from 'svelte/store';

export type ConfirmOptions = {
  title: string;
  body?: string;
  confirmLabel?: string;
  cancelLabel?: string;
  danger?: boolean;
};

export type ConfirmState = ConfirmOptions & { open: boolean };

export const confirmState = writable<ConfirmState>({ open: false, title: '' });

let resolver: ((confirmed: boolean) => void) | null = null;

/** Ask the player; resolves `true` only when the confirm button is pressed. */
export function confirmAction(options: ConfirmOptions): Promise<boolean> {
  resolver?.(false);
  confirmState.set({ ...options, open: true });
  return new Promise<boolean>((resolve) => {
    resolver = resolve;
  });
}

/** Called by the dialog itself; closing without confirming counts as "no". */
export function settleConfirm(confirmed: boolean): void {
  confirmState.set({ open: false, title: '' });
  resolver?.(confirmed);
  resolver = null;
}
