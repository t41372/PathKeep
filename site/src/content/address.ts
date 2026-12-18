/**
 * Addresses the page writes for its own pages and files. GitHub Pages
 * serves the site from the repository's folder (`base` in
 * `astro.config.mjs`), so a path written from the site's root, such as
 * `/zh-tw/` or `/paintings/…`, has to carry that folder.
 *
 * Responsibilities: a path from the site's root, as the host serves it and
 * as a full address. Not responsible for: links to other sites.
 */

const base = import.meta.env.BASE_URL.replace(/\/$/, '')

/** A path from the site's root (`/zh-tw/`) as the page links to it. */
export const local = (path: string) => `${base}${path}`

/** The same path as a full address, for what leaves the page: share cards, alternates, llms.txt. */
export const absolute = (path: string, site: URL) =>
  new URL(local(path), site).href
