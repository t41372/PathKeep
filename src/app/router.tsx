/**
 * Routes. Each screen is code-split so the first paint only loads the shell.
 * A space's pages live under `#/<space>/<page>` and come from the registry
 * (`src/lib/spaces`); every address of a space goes through its kind's
 * state first (`kind-gate.tsx`), so a kind that is off says so at any of
 * its addresses. Ask, background tasks and Settings are shared and carry
 * no space.
 */
import { lazy, Suspense, type ComponentType } from 'react'
import { createHashRouter, Navigate, type RouteObject } from 'react-router-dom'
import {
  hasPages,
  likelyStartSpace,
  readLastSpace,
  spaces,
  spaceStartPath,
  type Space,
} from '@/lib/spaces'
import { AppFrame } from './shell/app-frame'
import { KindGate } from './shell/kind-gate'
import { RouteError } from './shell/route-error'
import { ScreenFallback } from './shell/screen-fallback'

type ScreenModule = { default: ComponentType }
type ScreenLoad = () => Promise<ScreenModule>

/** Screens already read: one of these renders at once, without its fallback. */
const loaded = new Map<ScreenLoad, ScreenModule>()
/** Every screen the routes can show, read ahead one at a time when idle. */
const screens: ScreenLoad[] = []

function read(load: ScreenLoad) {
  return load().then((module) => {
    loaded.set(load, module)
    return module
  })
}

/**
 * Reads `first`, then every other screen one at a time when the window is
 * idle, so going to a screen for the first time doesn't wait either.
 */
async function readAhead(first: ScreenLoad) {
  if (!loaded.has(first)) await read(first).catch(() => undefined)
  for (const load of screens) {
    if (loaded.has(load)) continue
    await new Promise<void>((resolve) => {
      if ('requestIdleCallback' in window) requestIdleCallback(() => resolve())
      else setTimeout(resolve, 50)
    })
    await read(load).catch(() => undefined)
  }
}

function screen(load: ScreenLoad) {
  screens.push(load)
  // A screen not read yet shows its fallback, and React 19 then keeps the
  // fallback up to 300 ms after it appeared before showing the screen
  // (2026-12-13: Home's reads waited 0.23 s for that after an unlock). A
  // screen already read is handed over at once: a thenable that answers in
  // the same call lets `lazy` resolve without suspending.
  const Screen = lazy(() => {
    const module = loaded.get(load)
    if (!module) return read(load)
    const ready = {
      then: (resolve: (value: ScreenModule) => void) => resolve(module),
    }
    return ready as unknown as Promise<ScreenModule>
  })
  return (
    <Suspense fallback={<ScreenFallback />}>
      <Screen />
    </Suspense>
  )
}

function pageRoutes(space: Space): RouteObject[] {
  return space.pages.flatMap((page) => {
    const children = 'children' in page ? (page.children ?? []) : []
    const elsewhere = 'elsewhere' in page ? (page.elsewhere ?? []) : []
    return [
      { path: page.id, element: screen(page.screen) },
      ...children.map((child) => ({
        path: `${page.id}/${child.path}`,
        element: screen(child.screen),
      })),
      ...elsewhere.map((other) => ({
        path: other.path,
        element: screen(other.screen),
      })),
    ]
  })
}

function spaceRoutes(): RouteObject[] {
  return spaces.map((space) => ({
    path: space.id,
    element: <KindGate space={space} />,
    children: [
      ...(hasPages(space) ? pageRoutes(space) : []),
      // `#/<space>` alone, or a page it does not have: the last space.
      { index: true, element: <Navigate to="/" replace /> },
      { path: '*', element: <Navigate to="/" replace /> },
    ],
  }))
}

function OpenLastSpace() {
  return <Navigate to={spaceStartPath(readLastSpace())} replace />
}

export function createAppRouter() {
  const router = createHashRouter([
    {
      element: <AppFrame />,
      // The frame itself failed: the error takes the window.
      errorElement: <RouteError />,
      children: [
        {
          // One screen failed: the error takes its place in the frame, the
          // navigation stays, and going to another screen clears it.
          errorElement: <RouteError />,
          children: [
            // `#/` opens the space the user was last in.
            { index: true, element: <OpenLastSpace /> },
            ...spaceRoutes(),
            {
              path: 'ask',
              element: screen(() => import('@/features/ask/ask-page')),
            },
            {
              path: 'tasks',
              element: screen(() => import('@/features/tasks/tasks-page')),
            },
            {
              path: 'settings/:section?',
              element: screen(
                () => import('@/features/settings/settings-page'),
              ),
            },
            { path: '*', element: <Navigate to="/" replace /> },
          ],
        },
      ],
    },
  ])
  // The screen the window opens on, should `readStartAhead` have guessed
  // another, then the others.
  void readAhead(readLastSpace().pages[0].screen)
  return router
}

/**
 * Reads the screen the window will most likely open on while it asks for
 * the password or opens the archive, a second or more on the target
 * machine, so the screen shows without its fallback once the archive is
 * open (`screen`). The router, made only then, reads the others.
 */
export function readStartAhead() {
  void read(likelyStartSpace().pages[0].screen).catch(() => undefined)
}

export function createOnboardingRouter() {
  return createHashRouter([
    {
      path: '*',
      element: screen(() => import('@/features/onboarding/onboarding-page')),
      errorElement: <RouteError />,
    },
  ])
}
