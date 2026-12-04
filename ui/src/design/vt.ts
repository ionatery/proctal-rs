import { tick } from 'svelte';

/**
 * Run a state change inside a same-document view transition when supported; plain otherwise.
 * Resolves once the DOM update has been applied (not when the animation ends), so callers can
 * `await` it before touching new elements (e.g. focusing an input that the update renders).
 */
export async function transition(update: () => void): Promise<void> {
  const doc = document as Document & {
    startViewTransition?: (cb: () => Promise<void>) => { updateCallbackDone: Promise<void> };
  };
  const reduced = matchMedia('(prefers-reduced-motion: reduce)').matches;
  if (!doc.startViewTransition || reduced) {
    update();
    await tick();
    return;
  }
  await doc.startViewTransition(async () => {
    update();
    await tick();
  }).updateCallbackDone;
}
