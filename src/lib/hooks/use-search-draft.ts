/**
 * The text of a search box that searches the archive, kept apart from the
 * search that runs.
 *
 * Responsibilities: hold what is typed; send it on Enter (never while an
 * input method is composing, where Enter picks a candidate) or the search
 * button; search again on Enter or the button when the box holds the words
 * already searched (results never refresh by themselves); return to the
 * list without a search at once when the box is cleared (Esc, the clear
 * button, or deleting every character); show the words of a search started
 * from outside the screen (Back, a link, the palette) in the box.
 * Not responsible for: running the search or where it is stored (the URL,
 * local state); the caller does that in `onSubmit` and `onAgain`.
 *
 * Every search reads the whole archive, so typing never starts one
 * (`ux-principles.md`「搜尋什麼時候開始」). `pending` says the box holds
 * words that haven't been searched: the results on screen still belong to
 * `submitted`.
 *
 * A search the screen starts (the box's Enter, or `show` for a tag or an
 * example) reaches `submitted` later, after the router's transition. What
 * was typed meanwhile stays when it lands; only a search the screen didn't
 * start replaces the box's text.
 */
import { useCallback, useState, type KeyboardEvent } from 'react'

/** Enter or Esc while an input method composes belongs to the input method. */
export function isComposing(event: KeyboardEvent) {
  // WebKit sends the Enter that ends a composition after compositionend, as 229.
  return event.nativeEvent.isComposing || event.keyCode === 229
}

export interface SearchDraft {
  /** What the box shows. */
  draft: string
  /** The box holds words the results on screen aren't for. */
  pending: boolean
  /** The box changed. Emptying it returns to the list without a search. */
  type: (value: string) => void
  /**
   * Search for what the box holds; the words already searched are searched
   * again. An empty box with no search does nothing.
   */
  send: () => void
  /** Empty the box and return to the list. */
  clear: () => void
  /** Enter sends, Esc clears; returns true when it handled the key. */
  onKeyDown: (event: KeyboardEvent<HTMLInputElement>) => boolean
  /**
   * The screen itself starts this search (a tag, an example) or none: show
   * its words now, and keep what is typed next when the URL catches up.
   */
  show: (text: string) => void
}

/**
 * @param submitted the search that runs now; '' when none.
 * @param onSubmit start a search for `text`, or return to the list for ''.
 * @param onAgain search for `submitted` again.
 */
export function useSearchDraft(
  submitted: string,
  onSubmit: (text: string) => void,
  onAgain: () => void,
): SearchDraft {
  const [draft, setDraft] = useState(submitted)
  const [shown, setShown] = useState(submitted)
  // Searches this screen started that `submitted` hasn't reached yet.
  const [started, setStarted] = useState<string[]>([])
  if (shown !== submitted) {
    setShown(submitted)
    const own = started.lastIndexOf(submitted)
    if (own === -1) {
      // From outside the screen: show its words.
      setDraft(submitted)
      setStarted([])
    } else {
      setStarted(started.slice(own + 1))
    }
  }

  const start = (text: string) => {
    if (text !== submitted) setStarted((list) => [...list, text])
  }
  const go = (text: string) => {
    if (text === submitted.trim()) {
      if (text !== '') onAgain()
      return
    }
    start(text)
    onSubmit(text)
  }
  const send = () => go(draft.trim())
  const clear = () => {
    setDraft('')
    go('')
  }
  const type = (value: string) => {
    setDraft(value)
    if (value.trim() === '' && submitted.trim() !== '') go('')
  }
  const show = useCallback(
    (text: string) => {
      setDraft(text)
      if (text !== submitted) setStarted((list) => [...list, text])
    },
    [submitted],
  )
  const onKeyDown = (event: KeyboardEvent<HTMLInputElement>) => {
    if (isComposing(event)) return false
    if (event.key === 'Enter') {
      event.preventDefault()
      send()
      return true
    }
    if (event.key === 'Escape' && draft !== '') {
      // Only the search: whatever surrounds the box (a reader, a panel) stays.
      event.preventDefault()
      event.stopPropagation()
      clear()
      return true
    }
    return false
  }

  return {
    draft,
    pending: draft.trim() !== submitted.trim(),
    type,
    send,
    clear,
    onKeyDown,
    show,
  }
}
