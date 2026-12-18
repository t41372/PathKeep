/**
 * Where the scripts in this folder find the site: the preview server
 * (`bun run preview`, port 4391), under the folder GitHub Pages serves the
 * site from (`base` in `astro.config.mjs`).
 *
 * Responsibilities: one place that knows the local address and the base.
 * Not responsible for: starting the server.
 */
import config from '../astro.config.mjs'

const base = (config.base ?? '').replace(/\/$/, '')

/** The local address of a path on the site, written as it is from the site's root (`/zh-tw/`). */
export const preview = (path: string) => `http://127.0.0.1:4391${base}${path}`

/** How the page itself writes a path from the site's root, base included. */
export const onSite = (path: string) => `${base}${path}`

/** The site's public origin (`site` in `astro.config.mjs`). */
export const published = new URL(config.site ?? 'http://localhost').origin
