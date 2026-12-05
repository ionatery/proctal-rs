/**
 * Text-size preferences, shared by both windows.
 *
 * Interface scale is CSS `zoom` on `#app` (see base.css), not a root font-size: the UI is
 * sized in px throughout, so a rem scale would need every length rewritten, while `zoom`
 * scales text, borders, KaTeX and icons together and re-rasterises at the final size, which
 * keeps glyphs crisp and the math baselines aligned. WebView2 (Chromium) and WebKit both
 * support it. `#app` gets `height: calc(100vh / scale)` so the zoomed box still fills the window.
 *
 * Rust pushes `proctal:prefs` to both windows after every save (see `shell::notify_prefs`).
 */
export const ANSWER_PX = { min: 13, max: 24, def: 17 } as const;
export const CAPTION_PX = { min: 11, max: 18, def: 13 } as const;
export const UI_SCALE = { min: 90, max: 130, def: 100 } as const;

export type TextPrefs = { answer_font_px: number; caption_font_px: number; ui_scale_pct: number };

export const clampInt = (v: number, min: number, max: number, fallback: number) =>
  Number.isFinite(v) ? Math.min(max, Math.max(min, Math.round(v))) : fallback;

export const clampAnswerPx = (v: number) => clampInt(v, ANSWER_PX.min, ANSWER_PX.max, ANSWER_PX.def);
export const clampCaptionPx = (v: number) => clampInt(v, CAPTION_PX.min, CAPTION_PX.max, CAPTION_PX.def);
export const clampScalePct = (v: number) => clampInt(v, UI_SCALE.min, UI_SCALE.max, UI_SCALE.def);

/** Applies the interface scale to this window; returns the clamped percentage. */
export function applyScale(pct: number): number {
  const p = clampScalePct(pct);
  document.documentElement.style.setProperty('--ui-scale', String(p / 100));
  return p;
}

/** Calls `cb` whenever Rust (or the mock) reports saved text-size prefs. */
export function onTextPrefs(cb: (p: TextPrefs) => void): () => void {
  const h = (e: Event) => cb((e as CustomEvent<TextPrefs>).detail);
  window.addEventListener('proctal:prefs', h);
  return () => window.removeEventListener('proctal:prefs', h);
}

export function announceTextPrefs(p: TextPrefs) {
  window.dispatchEvent(
    new CustomEvent<TextPrefs>('proctal:prefs', {
      detail: { answer_font_px: p.answer_font_px, caption_font_px: p.caption_font_px, ui_scale_pct: p.ui_scale_pct },
    }),
  );
}
