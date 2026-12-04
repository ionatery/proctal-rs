import { type Plugin } from 'vite';
import { defineConfig } from 'vitest/config';
import { svelte } from '@sveltejs/vite-plugin-svelte';
import { resolve } from 'node:path';

/**
 * KaTeX's stylesheet lists woff2 + woff + ttf for every face. Both WebKit (macOS 14+) and
 * WebView2 read woff2, so strip the fallbacks and ship ~1/3 of the font bytes.
 */
function katexWoff2Only(): Plugin {
  return {
    name: 'proctal:katex-woff2-only',
    enforce: 'pre',
    transform(code, id) {
      if (!/katex[\/]dist[\/]katex(\.min)?\.css/.test(id.split('?')[0] ?? '')) return null;
      return code
        .replace(/,url\([^)]*\.woff\)\s*format\("woff"\)/g, '')
        .replace(/,url\([^)]*\.ttf\)\s*format\("truetype"\)/g, '');
    },
  };
}

export default defineConfig({
  plugins: [katexWoff2Only(), svelte()],
  clearScreen: false,
  resolve: process.env.VITEST ? { conditions: ['browser'] } : undefined,
  server: { port: 1420, strictPort: true, host: 'localhost' },
  build: {
    outDir: 'dist',
    emptyOutDir: true,
    target: 'safari15',
    // CSP is `font-src 'self'; img-src 'self' data: blob:`: never inline fonts as data: URIs.
    assetsInlineLimit: 0,
    // The polyfill would add inline-ish bootstrap code; both webviews support modulepreload.
    modulePreload: { polyfill: false },
    rollupOptions: {
      input: {
        index: resolve(__dirname, 'index.html'),
        overlay: resolve(__dirname, 'overlay.html'),
      },
    },
  },
  test: {
    environment: 'jsdom',
    include: ['src/**/*.test.ts'],
  },
});
