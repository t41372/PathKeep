/**
 * The space the rail shows, and switching to another.
 *
 * Responsibilities: on a space's own page the space comes from the URL, so a
 * link, a search result or ⌘K into another space switches with it; on a
 * shared screen (Ask, Settings), or on an address of a kind that is off
 * (which shows that it is off), the last space stays. A space whose kind
 * goes off while it is current gives way to the first space that is on.
 * The current space is remembered on this computer (`likelyStartSpace`) and
 * put on `<html>` as `data-space`, with `data-space-hue` and `--space-h`
 * for a space that takes its own colours (`src/index.css`). While the
 * backend hasn't said which kinds are on (it failed to), the space the window
 * stands in with is not remembered: the person didn't choose it. It stays
 * unremembered when the list comes back, until the person picks it in the
 * switcher. Following the URL into its pages doesn't count: `#/` sends the
 * window there when the list is missing, and that redirect can land after
 * the list came back.
 *
 * A switch moves the rail first: the space changes at once, its items slide
 * (`space-slide.tsx`), and the next space's page is asked for only once the
 * old items have left, so a heavy page cannot hold the slide back.
 *
 * Not responsible for: the rail, the menu or the shortcut keys
 * (`nav-rail.tsx`, `space-switcher.tsx`, `app-frame.tsx`).
 */
import {
  startTransition,
  useCallback,
  useLayoutEffect,
  useState,
  useSyncExternalStore,
} from 'react'
import { flushSync } from 'react-dom'
import { useNavigate } from 'react-router-dom'
import {
  likelyStartSpace,
  rememberSpace,
  spaceOfPath,
  spacesOn,
  spaceStartPath,
  useKindList,
  useSpacesOn,
  type Space,
} from '@/lib/spaces'

/** How long the old space's items take to slide out (`space-slide.tsx`). */
export const SPACE_LEAVE_MS = 170

// The one used last, whether or not its kind is on: the window doesn't know
// yet, and the frame gives way to the first space that is on when it mounts
// (`useSpaceFromUrl`). Only the spaces on by default, as `readLastSpace`
// sees them now, would open a shared screen (Settings, Ask) in browsing
// history after Agent conversations.
let current: Space = likelyStartSpace()
const listeners = new Set<() => void>()

function paint(space: Space) {
  const html = document.documentElement
  html.dataset.space = space.id
  if (space.baseTokens) {
    delete html.dataset.spaceHue
    html.style.removeProperty('--space-h')
  } else {
    html.dataset.spaceHue = ''
    html.style.setProperty('--space-h', String(space.hue))
  }
}
paint(current)

function setCurrent(space: Space, remember = true) {
  if (space.id === current.id) return
  current = space
  if (remember) rememberSpace(space.id)
  paint(space)
  for (const listener of listeners) listener()
}

function subscribe(listener: () => void) {
  listeners.add(listener)
  return () => void listeners.delete(listener)
}

export function useCurrentSpace(): Space {
  return useSyncExternalStore(subscribe, () => current)
}

/**
 * Follows the URL into the pages of a space that is on. Mounted once, by
 * the frame.
 */
export function useSpaceFromUrl(pathname: string) {
  const id = spaceOfPath(pathname)
  const on = useSpacesOn()
  // Without the backend's list, `on` is the kinds on by default.
  const said = useKindList() !== undefined
  // Before paint, so the rail and the page never show two spaces at once.
  // Only a change of route (or of which spaces are on) counts: a switch sets
  // the space first and changes the route a moment later, and must not be
  // undone in between.
  useLayoutEffect(() => {
    const space = on.find((item) => item.id === id)
    if (space) setCurrent(space, said)
    else if (!on.some((item) => item.id === current.id)) setCurrent(on[0], said)
  }, [id, on, said])
}

/** The path the window shows now; both of PathKeep's routers use the hash. */
function currentPathname() {
  return window.location.hash.replace(/^#/, '').split('?')[0]
}

let pendingPage: ReturnType<typeof setTimeout> | undefined

/**
 * Switches to a space, opening its first page. From a shared screen whose
 * rail already shows that space it just opens the page; on one of its own
 * pages it stays there. Either way the space is now one the person chose.
 */
export function useSwitchSpace() {
  const navigate = useNavigate()
  return useCallback(
    (space: Space) => {
      // A second switch before the first page arrived replaces it, so quick
      // ⌘1 ⌘2 presses end on the last space pressed.
      clearTimeout(pendingPage)
      // The space the window stood in with may not be remembered yet.
      if (space.id === current.id) rememberSpace(space.id)
      if (spaceOfPath(currentPathname()) === space.id) {
        // Back before the other space's page was asked for: this space's
        // page never left, so only the rail and the panel's fade turn back.
        flushSync(() => setCurrent(space))
        return
      }
      const to = spaceStartPath(space)
      if (space.id === current.id) {
        void navigate(to)
        return
      }
      flushSync(() => setCurrent(space))
      pendingPage = setTimeout(
        () => startTransition(() => void navigate(to)),
        SPACE_LEAVE_MS,
      )
    },
    [navigate],
  )
}

/**
 * Which way the rail slides: 1 when `space` comes after the one shown
 * before it in the switcher's order, -1 when before.
 */
export function useSlideDirection(space: Space) {
  const [seen, setSeen] = useState({ id: space.id, dir: 1 })
  if (seen.id === space.id) return seen.dir
  const order = spacesOn().map((item) => item.id)
  const dir = order.indexOf(space.id) >= order.indexOf(seen.id) ? 1 : -1
  setSeen({ id: space.id, dir })
  return dir
}
