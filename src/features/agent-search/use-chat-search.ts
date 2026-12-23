/**
 * One running Records search (`agent-history.md` §3.4): it streams every
 * matching conversation, never capped, and this hook keeps them in arrival
 * order while the screen stays responsive however many arrive.
 *
 * Responsibilities: starting the search for a request (or when asked to
 * search again) and stopping the one before (a new query, other filters,
 * leaving the page); keeping the previous search's cards, dimmed, until the
 * new one has its first card or ends; keeping the cards outside React state
 * and showing them once per frame; the numbers while it runs and when it
 * ends; stopping on request (the cards so far stay). It never starts over
 * by itself: when the conversations change under it (`stale_cursor`) or it
 * fails partway, the cards so far stay and the screen offers to search
 * again; when a backup saves conversations after it answered, or ends while
 * the answer left out conversations the index didn't have yet, it says so
 * (`newer`).
 * Not responsible for: drawing, or any copy.
 */
import { useCallback, useEffect, useRef, useState } from 'react'
import type {
  SearchCard,
  SearchFrame,
  SearchPhase as SearchStage,
  SearchRequest,
  SpellingChange,
  UnderstoodQuery,
} from '@/lib/backend-client/agent-search'
import {
  openConversationSearch,
  type AgentReadStream,
} from '@/lib/ipc/agent-read-stream'
import { describeError } from '@/lib/errors'
import { commandErrorCode } from '@/lib/ipc/command-error'
import { subscribeToAgentConversations } from '@/lib/ipc/agent-chats-events'

/** The cards in arrival order, and each by its id. */
export interface SearchCards {
  order: string[]
  byId: Map<string, SearchCard>
}

/**
 * `halted`: it ended partway on its own (the conversations changed under
 * it, or a read failed); `error` says why and the cards so far stay.
 * `failed`: it ended before showing anything.
 */
export type SearchPhase =
  'starting' | 'searching' | 'done' | 'stopped' | 'halted' | 'failed'

export interface SearchState {
  phase: SearchPhase
  /** What the running search is doing: making the index, or looking for words or near ones. */
  stage: SearchStage | null
  /** While it makes the index: how far that is, when the total is known. */
  indexing: number | null
  /** What the words were read as, once it started. */
  understood: UnderstoodQuery | null
  /** Nothing has the words as typed: what it looked for instead. */
  spellings: SpellingChange[]
  /** Conversations the search looks through (after filters). */
  total: number | null
  /** Conversations the index has not caught up with (a backup is running). */
  indexLag: number
  /**
   * Whether the finished search read every conversation in full; null until
   * it finishes. False with no index lag: some conversation has parts that
   * couldn't be read (a cut-off line, a newer format), and words only there
   * aren't found.
   */
  complete: boolean | null
  /** What it couldn't read, once it finished: see the `finished` frame. */
  partlyRead: { conversations: number; folders: number } | null
  scanned: number
  conversations: number
  hits: number
  filtered: boolean
  /** A stable error code, or a sentence when the call itself failed. */
  error: { code: string; message: string } | null
  /** The matching conversations so far, in arrival order. */
  cards: SearchCards
  /** The previous search's cards, shown dimmed until this one has its own. */
  held: SearchCards | null
  /** Conversations were saved after this answered: searching again finds more. */
  newer: boolean
}

const initial: SearchState = {
  phase: 'starting',
  stage: null,
  indexing: null,
  understood: null,
  spellings: [],
  total: null,
  indexLag: 0,
  complete: null,
  partlyRead: null,
  scanned: 0,
  conversations: 0,
  hits: 0,
  filtered: false,
  error: null,
  cards: { order: [], byId: new Map() },
  held: null,
  newer: false,
}

const ENDED = new Set<SearchPhase>(['done', 'stopped', 'halted', 'failed'])

/**
 * @param rerun bumps when the person asks for the same search again (Enter on
 *   the words on screen): the search starts over, its cards dimmed meanwhile.
 */
export function useChatSearch(request: SearchRequest | null, rerun = 0) {
  const key = request ? JSON.stringify(request) : null
  const [state, setState] = useState<SearchState>(initial)
  const stream = useRef<AgentReadStream | null>(null)
  /** The conversations as this search read them. */
  const viewToken = useRef<string | null>(null)
  const [attempt, setAttempt] = useState(0)
  // The answer on screen skips conversations a backup is still saving.
  const behind = useRef(false)
  const answered = useRef(false)
  useEffect(() => {
    behind.current = state.indexLag > 0
    answered.current = state.phase !== 'starting' && state.phase !== 'failed'
  }, [state.indexLag, state.phase])

  // A backup's end can bring conversations this answer doesn't have: say
  // so, and leave searching again to the person.
  useEffect(() => {
    let stopped = false
    let unsubscribe: (() => void) | undefined
    void subscribeToAgentConversations((event) => {
      if (!answered.current || event.id !== null) return
      const saved =
        event.runRef !== undefined && event.viewToken !== viewToken.current
      if (behind.current || saved)
        setState((previous) =>
          previous.newer ? previous : { ...previous, newer: true },
        )
    }).then((stop) => {
      if (stopped) stop()
      else unsubscribe = stop
    })
    return () => {
      stopped = true
      unsubscribe?.()
    }
  }, [])

  useEffect(() => {
    if (!key) {
      // A cleared search is gone: it never comes back dimmed under the next one.
      // eslint-disable-next-line react-hooks/set-state-in-effect -- clearing ends the search's state with it
      setState((previous) =>
        previous.cards.order.length > 0 || previous.held ? initial : previous,
      )
      return
    }
    const wanted = JSON.parse(key) as SearchRequest
    let live = true
    let frame = 0
    let pending: Partial<SearchState> = {}
    // Filled as frames arrive; the screen gets a copy of the order once a frame.
    const local: SearchCards = { order: [], byId: new Map() }
    viewToken.current = null
    // A new search starts from nothing; what was on screen stays, dimmed,
    // until it has its first card or ends.
    setState((previous) => ({
      ...initial,
      held: previous.cards.order.length > 0 ? previous.cards : previous.held,
    }))
    const flush = () => {
      frame = 0
      if (!live) return
      const next = pending
      pending = {}
      setState((previous) => {
        const ended = next.phase !== undefined && ENDED.has(next.phase)
        return {
          ...previous,
          ...next,
          cards: { order: local.order.slice(), byId: local.byId },
          held: local.order.length > 0 || ended ? null : previous.held,
        }
      })
    }
    const schedule = (change: Partial<SearchState>) => {
      pending = { ...pending, ...change }
      if (!frame) frame = requestAnimationFrame(flush)
    }
    const onFrame = (event: SearchFrame) => {
      if (!live) return
      switch (event.type) {
        case 'started':
          schedule({
            phase: 'searching',
            total: event.payload.total,
            indexLag: event.payload.indexLag,
            filtered: event.payload.filtered,
            understood: event.payload.understood,
          })
          break
        case 'spellings':
          schedule({ spellings: event.payload.changes })
          break
        case 'groups': {
          const { order, byId } = local
          for (const card of event.payload.items) {
            if (!byId.has(card.id)) order.push(card.id)
            byId.set(card.id, card)
          }
          schedule({})
          break
        }
        case 'progress': {
          const { phase: stage = null, indexed, indexTotal } = event.payload
          schedule({
            stage,
            indexing:
              stage === 'preparingIndex' && indexed !== undefined && indexTotal
                ? Math.min(1, indexed / indexTotal)
                : null,
            scanned: event.payload.scanned,
            // Unknown until the pool is: keep what `started` said.
            ...(event.payload.total === null
              ? {}
              : { total: event.payload.total }),
            conversations: event.payload.conversations,
            hits: event.payload.hits,
          })
          break
        }
        case 'finished':
          schedule({
            phase: 'done',
            total: event.payload.searchedCount,
            scanned: event.payload.searchedCount,
            conversations: event.payload.conversations,
            hits: event.payload.hits,
            filtered: event.payload.filtered,
            indexLag: event.payload.indexLag,
            complete: event.payload.complete,
            partlyRead: event.payload.partlyRead,
          })
          stream.current = null
          break
        case 'cancelled':
          break
        case 'error':
          stream.current = null
          // Marks or visibility changed while it ran (`stale_cursor`), or a
          // read failed partway: what it found so far stays.
          schedule({
            phase:
              local.order.length > 0 || event.payload.code === 'stale_cursor'
                ? 'halted'
                : 'failed',
            error: {
              code: event.payload.code,
              message: event.payload.message ?? event.payload.code,
            },
          })
          break
        default:
          break
      }
    }
    openConversationSearch(wanted, onFrame).then(
      (started) => {
        if (!live) {
          started.close()
          return
        }
        viewToken.current = started.viewToken
        stream.current = started
      },
      (error: unknown) => {
        if (!live) return
        schedule({
          phase: 'failed',
          error: {
            code: commandErrorCode(error) ?? 'failed',
            message: describeError(error),
          },
        })
      },
    )
    return () => {
      live = false
      if (frame) cancelAnimationFrame(frame)
      stream.current?.close()
      stream.current = null
    }
  }, [key, attempt, rerun])

  /** Stops it where it is; the cards so far stay. */
  const stop = useCallback(() => {
    stream.current?.close()
    stream.current = null
    setState((previous) =>
      previous.phase === 'searching' || previous.phase === 'starting'
        ? { ...previous, phase: 'stopped', held: null }
        : previous,
    )
  }, [])

  /** The same search from its start; its cards stay, dimmed, until new ones come. */
  const retry = useCallback(() => setAttempt((n) => n + 1), [])

  return { state, stop, retry }
}
