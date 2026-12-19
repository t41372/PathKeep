/**
 * Warnings and hints the user closed, kept on this computer the way the
 * theme is. A notice that stays on a page (Home's alerts, the notes on the
 * backup pages, the boxes in Settings) can be put away once the user has
 * read it and decided it is fine.
 *
 * Each notice has a slot, which notice it is
 * (`home:schedule:browsing:latest-attempt-incomplete`), and an occurrence,
 * what it says this time (the browsers it names, the backup it is about).
 * Closing remembers the occurrence for its slot, so a slot holds at most one
 * close. The notice stays closed while it says the same; when it says
 * something new it shows again. When it no longer applies, its close is
 * forgotten, so the problem shows again if it comes back.
 *
 * An occurrence that names several things has a line for each (a browser,
 * something a backup missed). A notice naming fewer of them than when it
 * was closed is the same problem getting smaller and stays closed; one more
 * line is something new (`closedCovers`).
 *
 * Responsibilities: the stored closes, the same answer for every component
 * that asks, and forgetting a close.
 * Not responsible for: when a notice applies or what its occurrence is
 * (each notice decides), or the button (`components/app/close-notice.tsx`).
 */
import { useCallback, useEffect, useSyncExternalStore } from 'react'

const STORAGE_KEY = 'pathkeep-closed-notices'

type Closed = Readonly<Record<string, string>>

const listeners = new Set<() => void>()
let closed: Closed = read()

function read(): Closed {
  try {
    const parsed: unknown = JSON.parse(
      localStorage.getItem(STORAGE_KEY) ?? '{}',
    )
    if (!parsed || typeof parsed !== 'object' || Array.isArray(parsed))
      return {}
    return Object.fromEntries(
      Object.entries(parsed).filter(
        (entry): entry is [string, string] => typeof entry[1] === 'string',
      ),
    )
  } catch {
    return {}
  }
}

function write(next: Closed) {
  closed = next
  try {
    localStorage.setItem(STORAGE_KEY, JSON.stringify(next))
  } catch {
    // The close still holds for this window.
  }
  for (const listener of listeners) listener()
}

function subscribe(listener: () => void) {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

function snapshot() {
  return closed
}

/** Whether a stored close already said everything the notice says now. */
export function closedCovers(stored: string | undefined, occurrence: string) {
  if (stored === undefined) return false
  if (stored === occurrence) return true
  const said = new Set(stored.split('\n'))
  return occurrence.split('\n').every((line) => said.has(line))
}

/** Every stored close, for a list of notices that decides them together. */
export function useClosedNotices(): Closed {
  return useSyncExternalStore(subscribe, snapshot)
}

export function closeNotice(slot: string, occurrence: string) {
  if (closed[slot] === occurrence) return
  write({ ...closed, [slot]: occurrence })
}

/**
 * Forgets the closes of the slots under `prefix` that are not in `live`:
 * the notices of one list that no longer apply. Call it only once the list
 * is known, never while its data loads.
 */
export function forgetClosedNotices(prefix: string, live: ReadonlySet<string>) {
  const stale = Object.keys(closed).filter(
    (slot) => slot.startsWith(prefix) && !live.has(slot),
  )
  if (stale.length === 0) return
  const next = { ...closed }
  for (const slot of stale) delete next[slot]
  write(next)
}

/**
 * One notice. `occurrence` is what it says now; `null` when it does not
 * apply, which forgets an earlier close; `undefined` while that isn't known
 * yet, which keeps it.
 */
export function useClosedNotice(
  slot: string,
  occurrence: string | null | undefined,
) {
  const stored = useSyncExternalStore(subscribe, () => closed[slot])
  useEffect(() => {
    if (occurrence !== null || stored === undefined) return
    const next = { ...closed }
    delete next[slot]
    write(next)
  }, [slot, occurrence, stored])
  const close = useCallback(() => {
    if (occurrence != null) closeNotice(slot, occurrence)
  }, [slot, occurrence])
  return {
    closed: occurrence != null && closedCovers(stored, occurrence),
    close,
  }
}
