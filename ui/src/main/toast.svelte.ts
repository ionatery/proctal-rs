export type ToastKind = 'ok' | 'err';
export interface Toast { id: number; text: string; kind: ToastKind; leaving: boolean }

let seq = 0;
/** Transient confirmations and errors. Rendered by Toaster.svelte. */
export const toasts = $state<{ items: Toast[] }>({ items: [] });

export function dismissToast(id: number): void {
  const t = toasts.items.find((x) => x.id === id);
  if (!t || t.leaving) return;
  t.leaving = true;
  setTimeout(() => (toasts.items = toasts.items.filter((x) => x.id !== id)), 200);
}

export function toast(text: string, kind: ToastKind = 'ok', ms = kind === 'err' ? 6000 : 2800): void {
  const id = ++seq;
  toasts.items = [...toasts.items.slice(-2), { id, text, kind, leaving: false }];
  setTimeout(() => dismissToast(id), ms);
}
