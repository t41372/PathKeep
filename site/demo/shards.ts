/**
 * Where in the recording a call lives. What the screens need loads with the
 * demo (`recording/index.json`); the pages a visitor opens one at a time
 * live in files of their own, fetched when one is opened: a month of days
 * per file, a site per file, a conversation (or subagent) per file. Every
 * day, every site and every conversation is recorded, so any one a visitor
 * picks is there.
 *
 * `record.ts` files calls by this; `backend.ts` looks them up by it, and
 * both key a call by `canonical`.
 */

/** What a day's page in Insights asks for. */
const dayCommands = new Set([
  'get_day_insights',
  'get_sessions',
  'get_search_queries',
  'get_compare_sets',
])

/** What the reader asks about one conversation or subagent, by its id. */
export const chatCommands = new Set([
  'get_agent_conversation',
  'get_agent_conversation_info',
  'read_agent_conversation_window',
  'list_agent_conversation_branches',
  'read_agent_record',
  'read_agent_attachment',
])

/**
 * The id the walk opens to record how the backend answers an address that
 * names no conversation; the demo answers every id it does not hold so.
 */
export const noSuchConversation = 'no-such-conversation'

type Request = {
  id?: string
  date?: string
  dateRange?: { start?: string; end?: string }
  registrableDomain?: string
}

const isDay = (value: unknown): value is string =>
  typeof value === 'string' && /^\d{4}-\d{2}-\d{2}$/.test(value)

/**
 * The file a call belongs in (`days/2026-04`, `site/strava.com`,
 * `chat/<id>`), or null for the main one.
 */
export function shardOf(command: string, args: unknown): string | null {
  const request = (args as { request?: Request } | null)?.request
  if (!request) return null
  if (dayCommands.has(command)) {
    const range = request.dateRange
    const day =
      request.date ?? (range?.start === range?.end ? range?.start : undefined)
    if (isDay(day)) return `days/${day.slice(0, 7)}`
  }
  if (command === 'get_domain_deep_dive' && request.registrableDomain)
    return `site/${encodeURIComponent(request.registrableDomain)}`
  if (chatCommands.has(command) && typeof request.id === 'string')
    return `chat/${encodeURIComponent(request.id)}`
  return null
}

/**
 * Fields the app fills with a fresh UUID on every call (so it can cancel
 * that one read): they say nothing about what is asked, and are left out
 * of the keys.
 */
const fresh = new Set(['requestId'])

/** JSON with object keys sorted, so equal arguments give equal keys. */
export function canonical(value: unknown): string {
  if (Array.isArray(value)) return `[${value.map(canonical).join(',')}]`
  if (value && typeof value === 'object')
    return `{${Object.keys(value)
      .filter(
        (k) =>
          (value as Record<string, unknown>)[k] !== undefined && !fresh.has(k),
      )
      .sort()
      .map(
        (k) =>
          `${JSON.stringify(k)}:${canonical((value as Record<string, unknown>)[k])}`,
      )
      .join(',')}}`
  return JSON.stringify(value ?? null)
}
