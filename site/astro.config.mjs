// @ts-check
/**
 * PathKeep's public site: static pages only, built by Astro.
 * Port 4391 because 4321 is often taken by other local servers.
 *
 * GitHub Pages serves the site from the repository's folder on the owner's
 * address, https://t41372.github.io/PathKeep/, so every page and file sits
 * under `base`. Addresses the page writes go through `src/content/address.ts`
 * to carry it; the checks in `hero-lab/` read it from here.
 */
import { defineConfig } from 'astro/config'

export default defineConfig({
  site: 'https://t41372.github.io',
  base: '/PathKeep',
  trailingSlash: 'always',
  build: { format: 'directory' },
  server: { host: '127.0.0.1', port: 4391 },
  devToolbar: { enabled: false },
})
