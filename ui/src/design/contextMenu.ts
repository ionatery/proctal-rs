import { showContextMenu } from '../ipc';

/**
 * Native-feel: the web view's own right-click menu (Back, Reload, Inspect) never shows.
 * Right-click on selectable text opens the native Copy / Select all menu (Tauri menu API,
 * built in Rust); editable fields keep the system edit menu. Returns the cleanup function.
 */
export function installContextMenu(): () => void {
  const onContext = (e: MouseEvent) => {
    const t = e.target instanceof Element ? e.target : null;
    if (t?.closest('input, textarea, [contenteditable]')) return;
    e.preventDefault();
    const scope = t?.closest<HTMLElement>('.selectable, .selectable-text');
    if (!scope) return;
    (window as unknown as { __ctxTarget?: Element }).__ctxTarget = scope;
    void showContextMenu((getSelection()?.toString() ?? '') !== '');
  };
  window.addEventListener('contextmenu', onContext);
  return () => window.removeEventListener('contextmenu', onContext);
}
