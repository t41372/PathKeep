/**
 * What a search box holds against the search that runs (`use-search-draft.ts`).
 * Responsibilities: the box's text across a search reaching the URL later
 * than it was asked for, and what Enter does with the words already searched.
 * Not responsible for: the searches themselves, proven in the real app by
 * `tests/e2e/search-on-enter.spec.ts`.
 *
 * Failure modes, written before the fix (the 2026-12-05 gate's
 * `history-tools` tag test):
 * - a search the screen itself started (a tag chip calls `show`, or the
 *   box's own Enter) reaches the URL later, in a router transition; when it
 *   lands it replaces whatever was typed in between;
 * - guarding that hides a search from outside the screen (Back, a link from
 *   Home, the palette): the box must show its words;
 * - Enter or the search button on the words already searched does nothing,
 *   though results never refresh by themselves: it must search again;
 * - an empty box with no search on screen, or an input method's Enter,
 *   starts something.
 * A router transition's timing needs a deterministic test: the hook and
 * React are real; the URL is a prop that the test moves when it chooses.
 */
import { act, type KeyboardEvent } from 'react'
import { createRoot } from 'react-dom/client'
import { afterEach, expect, it, vi } from 'vitest'
import { useSearchDraft, type SearchDraft } from './use-search-draft'

Object.assign(globalThis, { IS_REACT_ACT_ENVIRONMENT: true })

const unmounts: (() => void)[] = []
afterEach(() => {
  for (const unmount of unmounts.splice(0)) unmount()
})

function mount() {
  const onSubmit = vi.fn<(text: string) => void>()
  const onAgain = vi.fn<() => void>()
  const root = createRoot(document.createElement('div'))
  let latest: SearchDraft
  function Harness({ submitted }: { submitted: string }) {
    latest = useSearchDraft(submitted, onSubmit, onAgain)
    return null
  }
  unmounts.push(() => act(() => root.unmount()))
  return {
    onSubmit,
    onAgain,
    box: () => latest,
    /** The URL's search changes, as the router applies it. */
    url: (submitted: string) =>
      act(() => root.render(<Harness submitted={submitted} />)),
    act: (change: (box: SearchDraft) => unknown) =>
      act(() => {
        change(latest)
      }),
  }
}

function press(
  key: string,
  { composing = false, keyCode = key === 'Enter' ? 13 : 27 } = {},
) {
  return {
    key,
    keyCode,
    nativeEvent: { isComposing: composing },
    preventDefault: () => undefined,
    stopPropagation: () => undefined,
  } as unknown as KeyboardEvent<HTMLInputElement>
}

it('keeps what was typed after a search the screen started, when the URL catches up', () => {
  const view = mount()
  view.url('fts5 extension')
  // A tag chip: the screen shows the search in the box, then asks the router.
  view.act((box) => box.show('tag:"e2e fts"'))
  view.act((box) => box.type('tag:"E2E FTS"'))
  view.url('tag:"e2e fts"')
  expect(view.box().draft).toBe('tag:"E2E FTS"')
  expect(view.box().pending).toBe(true)
})

it('keeps what was typed after Enter, when the URL catches up', () => {
  const view = mount()
  view.url('')
  view.act((box) => box.type('fts5'))
  view.act((box) => box.onKeyDown(press('Enter')))
  expect(view.onSubmit).toHaveBeenCalledWith('fts5')
  view.act((box) => box.type('fts5 extension'))
  view.url('fts5')
  expect(view.box().draft).toBe('fts5 extension')
})

it('shows the words of a search from outside the screen', () => {
  const view = mount()
  view.url('tokio')
  view.act((box) => box.type('tokio runtime'))
  // Back, or a link from Home.
  view.url('rust')
  expect(view.box().draft).toBe('rust')

  // Also after a search the screen started has landed.
  view.act((box) => box.show('tag:"e2e fts"'))
  view.url('tag:"e2e fts"')
  view.url('rust')
  expect(view.box().draft).toBe('rust')
})

it('searches again on Enter or the button with the words already searched', () => {
  const view = mount()
  view.url('fts5 extension')
  view.act((box) => box.onKeyDown(press('Enter')))
  expect(view.onAgain).toHaveBeenCalledTimes(1)
  view.act((box) => box.type('  fts5 extension '))
  view.act((box) => box.send())
  expect(view.onAgain).toHaveBeenCalledTimes(2)
  expect(view.onSubmit).not.toHaveBeenCalled()
})

it('does nothing for an empty box with no search, or an input method’s Enter', () => {
  const view = mount()
  view.url('')
  view.act((box) => box.onKeyDown(press('Enter')))
  view.act((box) => box.send())
  view.act((box) => box.type('東京'))
  view.act((box) => box.onKeyDown(press('Enter', { composing: true })))
  view.act((box) => box.onKeyDown(press('Enter', { keyCode: 229 })))
  expect(view.onSubmit).not.toHaveBeenCalled()
  expect(view.onAgain).not.toHaveBeenCalled()
})
