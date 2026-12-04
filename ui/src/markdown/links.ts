/** Link policy for untrusted answer text: https: and mailto: only, no credentials in the URL. */
export function validateLink(url: string): boolean {
  if (url.length > 2048 || /[\u0000-\u001f\u007f\s]/.test(url)) return false;
  let u: URL;
  try {
    u = new URL(url);
  } catch {
    return false;
  }
  if (u.protocol === 'mailto:') return u.pathname.length > 0;
  return u.protocol === 'https:' && u.hostname.length > 0 && u.username === '' && u.password === '';
}
