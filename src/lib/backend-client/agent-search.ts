/**
 * Typed shapes for searching saved conversations (Records search, by words
 * or by meaning) and for finding inside one conversation (the reader's find
 * bar). All answer at once with a stream id and then stream frames; the
 * transport is `src/lib/ipc/agent-read-stream.ts`.
 *
 * Responsible for: the request and frame shapes. Not responsible for:
 * delivering frames or holding results (`features/agent-search`,
 * `features/agent-reader/use-find.ts`).
 *
 * Source of truth: `docs/architecture/desktop-command-surface.md`
 * (Records search and reader find; "Agent conversation AI access" for the
 * semantic mode). Text ranges are UTF-8 byte offsets; `utf8ToIndex` in
 * `src/lib/utf8-range.ts` turns them into string indexes.
 */
import type { AgentToolId } from './data-kinds'
import type {
  ChatFlag,
  ChatProject,
  ChatRange,
  ChatToolId,
} from './agent-chats'

/**
 * What Records search reads besides titles, which it always does: what was
 * said. Tool input and output are not searched (`agent-history.md` §3.4);
 * find in one conversation still finds them.
 */
export type SearchRole = 'user' | 'agent' | 'thinking'
export const SEARCH_ROLES: readonly SearchRole[] = ['user', 'agent', 'thinking']

/** What a part of a record is: what was said, or a tool's input or output. */
export type PartRole = SearchRole | 'tool'

/** The list's filters a search keeps: never a sort, group or cursor. */
export interface SearchFilters {
  harnesses?: ChatToolId[]
  projectId?: string
  range?: ChatRange
  day?: string
  timeZone?: string
  flags?: ChatFlag[]
}

/** Results by last activity, or the ones with the exact words first. */
export type SearchOrder = 'lastActivity' | 'relevance'

export interface SearchRequest {
  /**
   * Words, `OR`, `-word`, "a phrase", `intitle:`, `after:` and `before:`,
   * all judged within one record, or one /regular expression/.
   */
  query: string
  roles: SearchRole[]
  filters: SearchFilters
  /** A regular expression has only `lastActivity`, the default. */
  order?: SearchOrder
}

/**
 * A word nothing has, and the words near it that were searched instead.
 * Find takes them from the search it was opened from; it corrects nothing
 * by itself.
 */
export interface SpellingChange {
  from: string
  to: string[]
}

/** What the query was read as, each text as typed. */
export interface UnderstoodQuery {
  excluded: string[]
  title: string[]
  /** `YYYY-MM-DD` or the shorter form typed. */
  after: string | null
  before: string | null
}

export interface FindRequest {
  id: string
  query: string
  /** A Pi leaf: find on the line through it, not the one the tool used last. */
  leaf?: number
  spellings?: SpellingChange[]
}

/** Where an occurrence is: a record of the searched conversation or a subagent's. */
export interface MatchAddress {
  conversationId: string
  publication: string
  sourceId: string
  ordinal: number
  nativeId?: string | null
}

/** A snippet on a search card, or one occurrence in find. */
export interface SearchMatch {
  /** `title` for a subagent's title in find. */
  role: PartRole | 'title'
  /** Whitespace collapsed and clipped around the match. */
  text: string
  /** Byte range of the match in `text`. */
  highlight: [number, number]
  /** A search card's snippets: every match inside `text`, `highlight` too. */
  highlights?: [number, number][]
  /** Byte range in the whole readable part (or the title). */
  range: [number, number]
  part: number | null
  /** A search card's snippets: 1-based, in the conversation's order. */
  occurrence?: number
  /** Which match of its record this is, from 0: the same in find. */
  recordOccurrence?: number
  /**
   * Find: where the occurrence is in the conversation's order, compared
   * number by number. Find sends what was said first and scans the backup
   * after, so occurrences arrive out of order and some twice; the same
   * occurrence always has the same position.
   */
  position?: number[]
  address: MatchAddress | null
  subagentId: string | null
  /** Subagents from the searched conversation down to the one that has it. */
  path: string[]
  /** The fold to open: a tool call, thinking, or a group of subagents. */
  fold: 'tool' | 'thinking' | 'subagent' | null
}

/** One matching conversation on the results list; later copies replace it. */
export interface SearchCard {
  id: string
  title: string | null
  harness: AgentToolId
  tool: ChatToolId
  project: ChatProject | null
  lastActivityAt: number | null
  onlyInPathKeep: boolean
  archived: boolean
  /** Every match in it and its subagents, so far. */
  hits: number
  titleHit: boolean
  /** The matches in `title`, as byte ranges. */
  titleHighlights: [number, number][]
  /** How many of `hits` the title and the snippets show. */
  shownHits: number
  /** Up to three. */
  snippets: SearchMatch[]
}

export interface StreamStarted {
  streamId: string
  viewToken: string
}

/**
 * `preparingIndex`: the first search after an update waits for the new
 * index. `similarSpellings`: nothing has the words, and it looks for near
 * ones.
 */
export type SearchPhase =
  'preparingIndex' | 'matching' | 'similarSpellings' | 'delivering'

type Frame<Type extends string, Payload> = {
  streamId: string
  sequence: string
  type: Type
  payload: Payload
}

export type SearchFrame =
  | Frame<
      'started',
      {
        total: number
        indexLag: number
        indexedThrough: number | null
        filtered: boolean
        understood: UnderstoodQuery
      }
    >
  | Frame<'spellings', { changes: SpellingChange[] }>
  | Frame<'groups', { items: SearchCard[] }>
  | Frame<'matches', { items: SearchMatch[]; hits: number }>
  | Frame<
      'progress',
      {
        scanned: number
        total: number | null
        conversations: number
        hits: number
        /** What it is doing; absent in find. */
        phase?: SearchPhase
        /** While `preparingIndex`: how much of the new index is made. */
        indexed?: number
        indexTotal?: number | null
      }
    >
  | Frame<
      'finished',
      {
        searchedCount: number
        hits: number
        conversations: number
        filtered: boolean
        indexLag: number
        complete: boolean
        similarSpellings: boolean
        /**
         * What it couldn't read: conversations it searched with a part not
         * read in full (the list's `partlyRead` filter shows them), and
         * folders or conversation files the last backup didn't read in full.
         */
        partlyRead: { conversations: number; folders: number }
      }
    >
  | Frame<'cancelled' | 'error', { code: string; message?: string }>

/**
 * A search by meaning: the same words-box text, kinds of text and filters,
 * answered from the semantic index with passages instead of cards. Each
 * request is one page of up to `pageSize` (100) passages; the next page is
 * the same request with the last page's `nextCursor`. There is no minimum
 * score, so reading every page reaches every indexed passage the kinds of
 * text and the filters allow. A limit, or a cursor inside `filters`, is
 * refused.
 */
export interface SemanticSearchRequest extends SearchRequest {
  mode: 'semantic'
  /** The `nextCursor` of the page before; absent for the first page. */
  cursor?: string
}

/**
 * One passage a search by meaning found: up to 1,024 characters of
 * one record's readable part, with the conversation it belongs to. It has
 * no highlight; nothing in it need match the words literally.
 */
export interface SemanticPassage {
  /** The conversation on the list: the searched one, also for a subagent's record. */
  id: string
  title: string | null
  harness: AgentToolId
  tool: ChatToolId
  lastActivityAt: number | null
  archived: boolean
  onlyInPathKeep: boolean
  /** The record; its `conversationId` differs from `id` for a subagent's. */
  address: MatchAddress
  role: PartRole
  /** Which span of what was said in the record (its position among them). */
  part: number
  /** Where the passage starts in that span, in Unicode scalars. */
  start: number
  text: string
  /** Which passage of the record, counted from its start. */
  chunk: number
  /**
   * Cosine similarity to the search; zero and below count too. Pages run
   * highest first, then by record and chunk.
   */
  score: number
}

/**
 * One page's frames. `error` carries a typed AI refusal
 * (`lib/backend-client/ai-refusals.ts`), `stale_cursor` (the index, the
 * conversations or their marks changed: start again from the first page),
 * `invalid-cursor`, or another failure.
 */
export type SemanticSearchFrame =
  | Frame<'started', { mode: 'semantic'; pageSize: number }>
  | Frame<'passages', { items: SemanticPassage[] }>
  | Frame<
      'finished',
      {
        /** Passages on this page. */
        hits: number
        generation: string
        /** Conversations changed after the index this answered from was built. */
        stale: boolean
        /** The next page's `cursor`; `null` when this was the last page. */
        nextCursor: string | null
      }
    >
  | Frame<'cancelled' | 'error', { code: string; message?: string }>
