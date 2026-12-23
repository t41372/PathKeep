/**
 * The reader's find (`agent-history.md` §4.4, §4.6): the bar's text, the
 * query it finds, which occurrence is current, and going there: into the
 * subagents on its path (the side sheet), to its record on the line shown
 * (a Pi branch through it when it is on another branch; a subagent Devin
 * keeps inside the conversation, in the side sheet, when it is on that
 * subagent's line; the raw records when it is on no line), with its fold
 * opened and its words lit.
 *
 * Opened from a search (`find`, `near`, `at`), it finds the search's words
 * (in the spellings the search went by) and goes to the match the snippet
 * showed as soon as it arrives. Opened at a
 * record with no words (`at` alone: a semantic search result, an Ask
 * citation), it goes to that record once the header is read and marks it.
 *
 * Typing finds nothing: Enter (or the bar's search button, or next and
 * previous) finds what the bar holds, since every find reads the whole
 * conversation and its backup (`ux-principles.md`「搜尋什麼時候開始」).
 * Emptying the bar stops finding at once.
 *
 * Responsible for: that state and those moves. Not responsible for: the
 * stream (`use-find.ts`), painting (`find-paint.ts`) or drawing the bar.
 */
import {
  useCallback,
  useEffect,
  useMemo,
  useRef,
  useState,
  type MutableRefObject,
} from 'react'
import {
  agentChatsClient,
  type ChatChildCard,
  type ChatHeader,
} from '@/lib/backend-client/agent-chats'
import type {
  MatchAddress,
  SpellingChange,
} from '@/lib/backend-client/agent-search'
import { toast } from 'sonner'
import { describeError } from '@/lib/errors'
import { useI18n } from '@/lib/i18n'
import { commandErrorCode } from '@/lib/ipc/command-error'
import { queryClient, queryKeys } from '@/lib/query'
import {
  CHILDREN_PAGE,
  type InSessionSubagent,
} from '@/lib/queries/agent-chats'
import { writeAt, type RecordAt } from '@/features/agent-chats/chats-params'
import { clearFind, paintFind } from './find-paint'
import type { FindTarget } from './find-target'
import type { ScrollRequest } from './transcript'
import {
  matchKey,
  partToken,
  positionIndex,
  useFind,
  type FindState,
} from './use-find'
import type { SearchMatch } from '@/lib/backend-client/agent-search'

type RecordAddress = Pick<
  MatchAddress,
  'conversationId' | 'publication' | 'sourceId' | 'ordinal'
>

/** Where a record is on a line: its rank, or `null` when it is not on it. */
async function rankOf(
  address: RecordAddress,
  view: 'visible' | 'raw',
  leaf: number | null,
  onStale: () => void,
  branch: string | null = null,
) {
  const line = `${branch === null ? '' : `${branch}:`}${leaf === null ? 'current' : `leaf:${leaf}`}`
  try {
    return await queryClient.fetchQuery({
      queryKey: [
        ...queryKeys.agentChatRank(
          address.conversationId,
          address.publication,
          `${view}:${line}`,
          address.sourceId,
          address.ordinal,
        ),
      ],
      queryFn: async () =>
        (
          await agentChatsClient.window({
            id: address.conversationId,
            publication: address.publication,
            view,
            ...(branch === null ? {} : { branch }),
            ...(leaf === null ? {} : { leaf }),
            anchor: {
              kind: 'record',
              sourceId: address.sourceId,
              ordinal: address.ordinal,
            },
            before: 0,
            limit: 1,
          })
        ).first,
      staleTime: Infinity,
      retry: false,
    })
  } catch (error) {
    if (commandErrorCode(error) === 'stale_cursor') onStale()
    return null
  }
}

/**
 * The cards of the subagents on `path`, outermost first. A card the reader
 * hasn't read (a later page of the conversation's subagents, or the first
 * before it arrives) is read from its parent's pages, so the side sheet
 * still says what kind of agent it is and its model. `rootId` is the
 * conversation shown, the first level's parent.
 */
async function stackOf(
  path: string[],
  rootCards: ChatChildCard[],
  rootId: string,
) {
  const stack: ChatChildCard[] = []
  let cards = rootCards
  for (const [depth, id] of path.entries()) {
    let card = cards.find((item) => item.id === id)
    if (!card) {
      const parent = depth === 0 ? rootId : path[depth - 1]
      // As the parent is now, even the conversation shown: find reads the
      // conversation as it is now, and a backup can have saved it again
      // since the reader read it (it hears so only when the backup ends).
      const { publication } = await agentChatsClient.header(parent)
      let after: string | undefined
      do {
        const page = await agentChatsClient.branches({
          id: parent,
          publication,
          limit: CHILDREN_PAGE,
          ...(after ? { childrenAfter: after } : {}),
        })
        card = page.children.find((item) => item.id === id)
        after = page.childrenAfter ?? undefined
      } while (!card && after)
    }
    if (!card) {
      // Not listed under its parent: show it from its own header.
      const header = await agentChatsClient.header(id)
      card = { ...header.summary, launch: null, agentType: null, model: null }
    }
    stack.push(card)
    cards = []
  }
  return stack
}

export interface ReaderFind {
  open: boolean
  draft: string
  /** What is being found; `null` before anything is sent. */
  query: string | null
  /** The bar holds words that aren't found yet: Enter finds them. */
  pending: boolean
  state: FindState
  /** Index into `state.matches.items`. */
  current: number | null
  /** Changes when the bar should take focus and select its text (⌘F). */
  focusNonce: number
  /** The last `focusNonce` a bar selected its text for: drawn again (in the sheet), it only takes focus. */
  selectedRef: MutableRefObject<number>
  target: FindTarget | null
  rootScroll: ScrollRequest | null
  sheetScroll: SheetScroll | null
  /** The raw records at this rank: the occurrence is on no line. */
  rawRank: number | null
  show: () => void
  type: (text: string) => void
  next: () => void
  previous: () => void
  close: () => void
}

/** A rank in one subagent's transcript (the sheet shows one at a time). */
export interface SheetScroll extends ScrollRequest {
  /** A child conversation's id, or `inSessionSheetId` of a subagent kept inside one. */
  id: string
}

/** The sheet's name for a subagent kept inside the conversation, in a `SheetScroll`. */
export function inSessionSheetId(subagent: InSessionSubagent) {
  return `in-session:${subagent.target.id}:${subagent.agentId}`
}

type Wanted = { kind: 'first' } | { kind: 'at'; at: RecordAt } | null

export function useReaderFind({
  header,
  leaf,
  rootCards,
  inSession,
  find,
  near,
  at,
  onStale,
  onFind,
  onSheet,
  onInSession,
  onLine,
  onRaw,
}: {
  header: ChatHeader | undefined
  leaf: number | null
  rootCards: ChatChildCard[]
  /**
   * The subagents the tool keeps inside the conversation (Devin), `null` until all of them
   * are read: a search can open a record of one before they are.
   */
  inSession: InSessionSubagent[] | null
  /** From a search: find these words… */
  find: string | null
  /** …spelled this way where nothing has them as typed… */
  near: SpellingChange[]
  /** …and go to the occurrence at this record. */
  at: RecordAt | null
  onStale: () => void
  /** The words found changed (or `null`: closed), for the address. */
  onFind?: (find: string | null) => void
  onSheet: (stack: ChatChildCard[]) => void
  /** Shows a subagent kept inside the conversation in the side sheet. */
  onInSession: (subagent: InSessionSubagent) => void
  onLine: (leaf: number) => void
  onRaw: (raw: boolean) => void
}): ReaderFind {
  const { t } = useI18n()
  const id = header?.summary.id ?? ''
  const [open, setOpen] = useState(find !== null)
  const [draft, setDraft] = useState(find ?? '')
  const [query, setQuery] = useState<string | null>(find)
  // Only for the words they came with: typing others in the bar drops them.
  const [spellings, setSpellings] = useState(near)
  // The current occurrence itself, not its number: what was said arrives
  // first, so occurrences found later by the scan can come before it.
  const [currentMatch, setCurrent] = useState<SearchMatch | null>(null)
  const [wanted, setWanted] = useState<Wanted>(
    find === null ? null : at ? { kind: 'at', at } : { kind: 'first' },
  )
  const [record, setRecord] = useState<RecordAt | null>(
    find === null ? at : null,
  )
  const [focusNonce, setFocusNonce] = useState(0)
  const [target, setTarget] = useState<FindTarget | null>(null)
  const [rootScroll, setRootScroll] = useState<ScrollRequest | null>(null)
  const [sheetScroll, setSheetScroll] = useState<SheetScroll | null>(null)
  const [rawRank, setRawRank] = useState<number | null>(null)
  const moves = useRef(0)
  const revealed = useRef<string | null>(null)
  const whenInSession = useWhenKnown(inSession)
  const selectedRef = useRef(0)

  // Another search hit in this same conversation: its words, its record.
  // The words this bar sent coming back through the address are not one.
  const askedKey = `${find ?? ''}\n${at ? writeAt(at) : ''}`
  const [asked, setAsked] = useState(askedKey)
  const [sent, setSent] = useState<string | null | undefined>(undefined)
  if (asked !== askedKey) {
    setAsked(askedKey)
    if (find !== null && !(find === sent && at === null)) {
      setOpen(true)
      setDraft(find)
      setQuery(find)
      setSpellings(near)
      setCurrent(null)
      setWanted(at ? { kind: 'at', at } : { kind: 'first' })
    } else if (find === null && at !== null) setRecord(at)
  }

  const state = useFind(id, header ? query : null, leaf, spellings, onStale)
  const items = state.matches.items
  const current = useMemo(() => {
    if (!currentMatch) return null
    const index = positionIndex(items, currentMatch)
    return items[index] && matchKey(items[index]) === matchKey(currentMatch)
      ? index
      : null
  }, [items, currentMatch])

  const commit = useCallback(
    (text: string) => {
      const next = text.trim() ? text : null
      setQuery(next)
      setSpellings([])
      setCurrent(null)
      setTarget(null)
      setWanted(next === null ? null : { kind: 'first' })
      setSent(next)
      onFind?.(next)
    },
    [onFind],
  )

  /**
   * Shows a record of the conversation shown: on the line shown, on the Pi
   * branch through it when it is on another, or in the raw records when it
   * is on no line. False when it is not in the conversation at all.
   */
  const reach = useCallback(
    async (address: RecordAddress, move: number, mark: boolean) => {
      if (!header) return true
      let rank = await rankOf(address, 'visible', leaf, onStale)
      if (rank === null && header.summary.harness === 'pi') {
        // Another branch of a Pi conversation: the line through this record.
        onLine(address.ordinal)
        rank = await rankOf(address, 'visible', address.ordinal, onStale)
      }
      if (move !== moves.current) return true
      // A subagent Devin keeps inside the conversation: on its line, in the sheet. A record
      // on the conversation's own line never waits for them to be read.
      const inSession = rank === null ? await whenInSession() : []
      if (move !== moves.current) return true
      if (rank === null && inSession.length > 0) {
        const ranks = await Promise.all(
          inSession.map((subagent) =>
            rankOf(
              address,
              'visible',
              subagent.target.leaf,
              onStale,
              subagent.target.branch,
            ),
          ),
        )
        if (move !== moves.current) return true
        const index = ranks.findIndex((found) => found !== null)
        const found = index < 0 ? null : ranks[index]
        if (found !== null && found !== undefined) {
          setRawRank(null)
          onRaw(false)
          onInSession(inSession[index])
          setSheetScroll({
            id: inSessionSheetId(inSession[index]),
            rank: found,
            nonce: move,
            mark,
          })
          return true
        }
      }
      if (rank === null) {
        // On no line (an earlier source, unresolved parentage): the raw records.
        const raw = await rankOf(address, 'raw', null, onStale)
        if (move !== moves.current) return true
        if (raw === null) return false
        setRawRank(raw)
        onRaw(true)
        return true
      }
      setRawRank(null)
      onRaw(false)
      setRootScroll({ rank, nonce: move, mark })
      return true
    },
    [header, leaf, whenInSession, onStale, onInSession, onLine, onRaw],
  )

  const go = useCallback(
    async (index: number) => {
      const match = items[index]
      if (!match || !header) return
      const move = ++moves.current
      setCurrent(match)
      setTarget({ key: matchKey(match), token: partToken(match) })
      revealed.current = null
      try {
        if (match.path.length > 0) {
          const stack = await stackOf(match.path, rootCards, header.summary.id)
          if (move !== moves.current) return
          onRaw(false)
          onSheet(stack)
          if (match.address) {
            const rank = await rankOf(match.address, 'visible', null, onStale)
            if (move === moves.current && rank !== null)
              setSheetScroll({
                id: match.address.conversationId,
                rank,
                nonce: move,
              })
          }
          return
        }
        onSheet([])
        if (!match.address) return
        if (!(await reach(match.address, move, false))) {
          // Found by find, so it is there: show the raw records' top.
          setRawRank(null)
          onRaw(true)
        }
      } catch (error) {
        // It stays current and counted; only showing it failed.
        if (move === moves.current)
          toast.error(t('agentReader.find.cantShow'), {
            description: describeError(error),
          })
      }
    },
    [items, header, rootCards, onStale, onSheet, onRaw, reach, t],
  )

  // The record asked for with no words to find, once the header is read.
  useEffect(() => {
    if (!record || !header) return
    // eslint-disable-next-line react-hooks/set-state-in-effect -- going there once the header exists
    setRecord(null)
    const move = ++moves.current
    onSheet([])
    reach(
      {
        conversationId: header.summary.id,
        publication: header.publication,
        ...record,
      },
      move,
      true,
    )
      .then((found) => {
        if (!found && move === moves.current)
          toast.error(t('agentReader.recordMissing'))
      })
      .catch((error: unknown) => {
        if (move === moves.current)
          toast.error(t('agentReader.find.cantShow'), {
            description: describeError(error),
          })
      })
  }, [record, header, reach, onSheet, t])

  // The occurrence asked for, once it has arrived (or the first, once the
  // record asked for turned out to have none).
  useEffect(() => {
    if (!wanted || items.length === 0) return
    let index = 0
    if (wanted.kind === 'at') {
      const { sourceId, ordinal, match = 0 } = wanted.at
      const there = (item: SearchMatch) =>
        item.address?.sourceId === sourceId && item.address.ordinal === ordinal
      index = items.findIndex(
        (item) => there(item) && (item.recordOccurrence ?? 0) === match,
      )
      if (index < 0) {
        if (state.phase !== 'done') return
        // The conversation has changed since: the record, or its start.
        index = Math.max(0, items.findIndex(there))
      }
    }
    // eslint-disable-next-line react-hooks/set-state-in-effect -- moving there once the occurrence exists
    setWanted(null)
    void go(index)
  }, [wanted, items, state.phase, go])

  // Light what is drawn now, and again whenever the page changes.
  useEffect(() => {
    if (!open || items.length === 0) {
      clearFind()
      return
    }
    let frame = 0
    const paint = () => {
      frame = 0
      const range = paintFind(
        [document.body],
        state.matches,
        current === null ? null : items[current],
      )
      const key = current === null ? null : matchKey(items[current])
      if (range && key !== null && revealed.current !== key) {
        revealed.current = key
        range.startContainer.parentElement?.scrollIntoView({
          block: 'center',
        })
      }
    }
    const schedule = () => {
      if (!frame) frame = requestAnimationFrame(paint)
    }
    schedule()
    const observer = new MutationObserver(schedule)
    observer.observe(document.body, {
      childList: true,
      subtree: true,
      characterData: true,
    })
    return () => {
      observer.disconnect()
      if (frame) cancelAnimationFrame(frame)
    }
  }, [open, items, current, state.matches])

  useEffect(() => () => clearFind(), [])

  const show = useCallback(() => {
    setOpen(true)
    setFocusNonce((n) => n + 1)
  }, [])

  const pending = (draft.trim() || null) !== query
  const type = useCallback(
    (text: string) => {
      setDraft(text)
      // An empty bar finds nothing: no need to wait for Enter.
      if (!text.trim() && query !== null) commit('')
    },
    [commit, query],
  )

  const step = useCallback(
    (by: number) => {
      if (pending) {
        commit(draft)
        return
      }
      if (items.length === 0) return
      const next =
        current === null
          ? by > 0
            ? 0
            : items.length - 1
          : (current + by + items.length) % items.length
      void go(next)
    },
    [pending, draft, items.length, current, commit, go],
  )
  const next = useCallback(() => step(1), [step])
  const previous = useCallback(() => step(-1), [step])

  const close = useCallback(() => {
    moves.current += 1
    setOpen(false)
    setQuery(null)
    setDraft('')
    setCurrent(null)
    setTarget(null)
    setWanted(null)
    setSent(null)
    clearFind()
    onFind?.(null)
  }, [onFind])

  return {
    open,
    draft,
    query,
    pending,
    state,
    current,
    focusNonce,
    selectedRef,
    target,
    rootScroll,
    sheetScroll,
    rawRank,
    show,
    type,
    next,
    previous,
    close,
  }
}

/**
 * The latest `value` once it is known (not `null`): at once when it is, else when a later
 * render brings it. A request it no longer serves checks `moves` after waiting.
 */
function useWhenKnown<T>(value: T | null): () => Promise<T> {
  const latest = useRef(value)
  const waiting = useRef<((value: T) => void)[]>([])
  useEffect(() => {
    latest.current = value
    if (value === null) return
    for (const resolve of waiting.current.splice(0)) resolve(value)
  }, [value])
  return useCallback(() => {
    const known = latest.current
    return known === null
      ? new Promise<T>((resolve) => waiting.current.push(resolve))
      : Promise.resolve(known)
  }, [])
}
