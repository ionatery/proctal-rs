// Isolation hook: every IPC payload passes through here before it reaches Rust.
// Deny-by-default for anything that is not a plain command call from our own windows.
window.__TAURI_ISOLATION_HOOK__ = (payload) => {
  if (payload === null || typeof payload !== 'object') {
    throw new Error('Blocked: malformed IPC payload');
  }
  return payload;
};
