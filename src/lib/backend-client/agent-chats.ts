/**
 * Typed client for the Agent space's conversation list and reader: the
 * list and its counts, one conversation's header, info panel and windows
 * of rows, its branches and children, one record's or attachment's bytes,
 * and the marks a person puts on a conversation (star, put away, trash,
 * rename).
 *
 * Responsible for: command names, request envelopes, the wire shapes and
 * the change event's name and payload. Not responsible for: caching or
 * keeping answers current (`src/lib/queries/agent-chats.ts`), or any copy.
 *
 * Source of truth: `docs/architecture/desktop-command-surface.md`
 * (Conversation list and reader) and the recorded exchange in
 * `src-tauri/tests/fixtures/agent-chats.json`. Times are UTC epoch
 * milliseconds, durations milliseconds, sizes bytes, money USD. IDs,
 * publications, cursors and view tokens are opaque strings. A `null`
 * metric means nothing was recorded, which is not zero.
 */
import type { ProjectKind } from './agent-projects'
import type { AgentToolId } from './data-kinds'
import { call } from './shared'

/**
 * What the list and search can narrow to: the Agent tools, with Cowork
 * apart from Claude Code. The backup reads both as Claude Code (one format,
 * `harness`); to the person they are two tools (user, 2026-12-23).
 * `claude-code` here means without Cowork.
 */
export const CHAT_TOOLS = [
  'claude-code',
  'cowork',
  'codex',
  'pi',
  'deepseek',
  'antigravity',
  'devin',
] as const
export type ChatToolId = (typeof CHAT_TOOLS)[number]

/** `user`: the person renamed it; `tool`: the tool named it; `firstPrompt`: the first thing typed. */
export type TitleSource = 'user' | 'tool' | 'firstPrompt' | 'unknown'

/**
 * The project a conversation's working folder belongs to: an issued id
 * (the Projects commands', `src/lib/backend-client/agent-projects.ts`),
 * its display name, and whether it is a repository, a plain folder or the
 * loose folders. Their `label` is empty until the person names them
 * (`chatProjectName` has the words).
 */
export interface ChatProject {
  id: string
  label: string
  kind: ProjectKind
}

/** One conversation (a root) as the list and the reader's header show it. */
export interface ChatSummary {
  id: string
  /** The reader publication this summary was read from. */
  publication: string
  harness: AgentToolId
  /** What the row says and the filter goes by: `cowork`, or its `harness`. */
  tool: ChatToolId
  title: string | null
  titleSource: TitleSource
  project: ChatProject | null
  startedAt: number | null
  lastActivityAt: number | null
  /** The last backup that saved this conversation's files. */
  lastSavedAt: number | null
  messages: number
  turns: number
  /** Subagents and their subagents. */
  childCount: number
  /**
   * Agent work time by the clock, its subagents' included; `null` when no
   * turn has a known duration.
   */
  agentMs: number | null
  /** Agent-hours: each agent's time added up, each subagent on its own. */
  summedAgentMs: number | null
  /** Its own turns' time, without its subagents. */
  ownAgentMs: number | null
  /** The four kinds of tokens, its subagents' included; `null` without usage. */
  tokensTotal: number | null
  sourceBytes: number
  starred: boolean
  archived: boolean
  trashed: boolean
  /** Every file of it is gone from the tool's own folder. */
  onlyInPathKeep: boolean
  /** Its local day, in day groups: `YYYY-MM-DD`, or `null` when undated. */
  day?: string | null
}

export type ChatFlag =
  | 'starred'
  | 'onlyInPathKeep'
  | 'hasPr'
  | 'hasSubagents'
  | 'hasEdits'
  | 'noUsage'
  /** Its tool recorded no working folder, so it is in no project. */
  | 'noFolder'
  /** A part search couldn't read; put-away conversations count too. */
  | 'partlyRead'
  | 'archived'
  | 'trash'

export type ChatSort =
  'lastActivity' | 'started' | 'agentTime' | 'tokens' | 'turns'
export type ChatGroup = 'day' | 'project' | 'none'
export type ChatRange = 'all' | 'today' | '7d' | '30d' | '90d' | '1y'

/** What the list holds; the cursor is bound to every other field. */
export interface ChatListQuery {
  harnesses?: ChatToolId[]
  projectId?: string
  flags?: ChatFlag[]
  sort?: ChatSort
  group?: ChatGroup
  range?: ChatRange
  /** `YYYY-MM-DD`; instead of `range`. */
  day?: string
  /** IANA zone the days are in. */
  timeZone?: string
  cursor?: string
  /** 1–200; rows, or groups when grouped by project. */
  limit?: number
}

/** A day group on a page: the whole filtered day's count. */
export interface ChatDayGroup {
  day: string | null
  count: number
}

/** A project group: its count, up to three rows, and how many more. */
export interface ChatProjectGroup {
  project: ChatProject | null
  count: number
  remaining: number
  items: ChatSummary[]
}

export interface ChatListPage {
  /** Empty when grouped by project. */
  items: ChatSummary[]
  groups: ChatDayGroup[] | ChatProjectGroup[]
  nextCursor: string | null
  viewToken: string
}

export interface ChatCounts {
  /** Conversations the filters match, and their subagents. */
  matchingRoots: number
  matchingChildren: number
  /** Conversations not in the trash (put away included), for the switcher. */
  spaceRoots: number
  spaceOnlyInPathKeep: number
  /** Everything saved, the trash included. */
  savedRoots: number
  savedChildren: number
  savedOnlyInPathKeep: number
  /** Working folders of conversations not in the trash. */
  folderCount: number
  /** Tools with a conversation not in the trash, in `CHAT_TOOLS` order. */
  tools: ChatToolId[]
  viewToken: string
}

export type FolderState = 'present' | 'gone' | 'worktreeGone'

/** The reader's header for one conversation. */
export interface ChatHeader {
  summary: ChatSummary
  publication: string
  /** The source of the line the tool last used. */
  currentSource: string
  parentId: string | null
  parentStatus: 'none' | 'resolved' | 'unresolved'
  parent: ChatSummary | null
  folderState: FolderState | null
  nativeSessionId: string | null
  /** `null` until a command is confirmed for the tool's version. */
  resumeCommand: string | null
  physicalRecords: number
  /** Rows of the selected line. */
  visibleRecords: number
  /** Prompts of the selected line (the outline's length). */
  promptCount: number
  /** Records that could not be read as JSON or framed. */
  unparsedRecords: number
  coverage: { complete: boolean; reason: string | null }
  attachmentsNotKept: number
  viewToken: string
}

export interface TokenKinds {
  input: number
  cacheWrite: number
  cacheRead: number
  output: number
}

export interface PullRequest {
  repository: string | null
  number: number | null
  url: string | null
}

/** What a stretch of work did. Usage and money fields are `null` when nothing was recorded. */
export interface ChatFacts {
  messages: number
  turns: number
  calls: number
  failedCalls: number
  addedLines: number
  removedLines: number
  editedFileCount: number
  unknownEditCounts: number
  pullRequests: PullRequest[]
  compactions: number
  apiErrors: number
  tokens: TokenKinds | null
  reasoningTokens: number | null
  usageResponses: number
  ownershipPartial: boolean
  unpricedResponses: number
  recordedUsd?: number | null
  estimatedUsd?: number | null
  /** Work time; by the clock in a conversation's `own` and `total`. */
  agentMs: number | null
  /** A conversation's agent-hours, in its `own` and `total` only. */
  summedAgentMs?: number | null
  recordedTurns: number
  derivedTurns: number
  unknownDurationTurns: number
}

/** What the backup read from `.git` in the working folder. */
export interface ChatGit {
  topLevel: string | null
  commonDir: string | null
  branch: string | null
  /** Remote URLs. */
  remotes: string[] | null
}

export interface ChatInfo {
  publication: string
  /** This conversation's own work, abandoned branches included. */
  own: ChatFacts
  /** With its subagents. */
  total: ChatFacts
  currentLineTokens: TokenKinds | null
  subagentTokens: number | null
  usageCoverage: { known: number; conversations: number }
  models: { model: string; outputTokens: number | null }[]
  primaryModel: string | null
  timeSource: 'recorded' | 'derived' | 'mixed' | 'unknown' | (string & {})
  nativeSessionId: string | null
  launchOrigin: string | null
  toolVersion: string | null
  folder: string | null
  folderState: FolderState | null
  folderObservation: {
    path: string
    exists: boolean
    observedAt: number
  } | null
  git: ChatGit | null
  startCommit: string | null
  permissionMode: string | null
  effort: string | null
  agentType: string | null
  allErrorsRetried: boolean | null
  sourcePath: string | null
  sourceBytes: number
  sourceCount: number
  subagentSourceCount: number
  lastSavedAt: number | null
  physicalRecords: number
  visibleRecords: number
  hiddenRecords: number
  unparsedRecords: number
  editedFileCount: number
  resumeCommand: string | null
  /** The price table estimates came from; absent with estimates off. */
  priceTable?: string | null
}

export type ChatView = 'visible' | 'raw' | 'prompts'

export type ChatAnchor =
  | { kind: 'start' }
  | { kind: 'end' }
  | { kind: 'rank'; rank: number }
  | { kind: 'record'; sourceId: string; ordinal: number }
  | { kind: 'native'; sourceId: string; nativeId: string }

export interface ChatWindowQuery {
  id: string
  publication: string
  view?: ChatView
  /** A source other than the current line. */
  branch?: string
  /** A Pi leaf: the line that ends there. */
  leaf?: number
  anchor?: ChatAnchor
  /** Rows before an address anchor; it is centred by default. */
  before?: number
  /** 1–200. */
  limit?: number
  /** A fresh UUID, to cancel with `cancel_agent_read`. */
  requestId?: string
  showCost?: boolean
  estimateCost?: boolean
  /**
   * Read every row from the backed-up records, never from the reader's
   * pages: what a part left out of a very large conversation's pages
   * (`omitted`) holds. Slower, so only for what the person opened.
   */
  fromEvidence?: boolean
}

/** A part a very large conversation's pages leave to the backed-up records. */
export interface ChatPartOmitted {
  bytes: number
  /** A call's one-line argument: a path, command or pattern. */
  label: string | null
}

export interface ChatPart {
  kind: 'text' | 'thinking' | 'callInput' | 'callResult'
  /** Empty when `omitted`. */
  text: string
  /** Not in this row; reading the row `fromEvidence` gives it. */
  omitted?: ChatPartOmitted | null
}

export interface ChatEdit {
  files: string[]
  /** `null`: a write that replaced a file of unknown length. */
  addedLines: number | null
  removedLines: number | null
  diff: string | null
  truncated: boolean
}

export type ChatOperation =
  | {
      kind: 'call'
      name: string
      callId: string | null
      /**
       * A command Codex ran, a step of its own: drawn as a call, but not
       * one the agent made, so a group's count of tool calls leaves it out.
       */
      command?: boolean
      resultOrdinal?: number | null
      status?: 'ok' | 'error' | 'denied' | null
      durationMs?: number | null
      edit?: ChatEdit
    }
  | {
      kind: 'result'
      callId: string | null
      status: 'ok' | 'error' | 'denied' | null
      durationMs?: number | null
      agentId?: string
    }
  | { kind: 'thinking'; durationMs: number }

export interface ChatAttachment {
  /** Native tool call that produced an inline result image. */
  toolCallId?: string | null
  sourceId: string
  ordinal: number
  key: string
  /** `inline`/`retained`: PathKeep has the bytes; `missing`: it does not (`reason`). */
  availability: 'inline' | 'retained' | 'missing' | (string & {})
  name?: string | null
  kind?: string | null
  mimeType?: string | null
  bytes?: number | null
  /** damaged means the DeepSeek object bytes did not match its native SHA-256 name. */
  reason?: 'damaged' | (string & {}) | null
}

export interface ChatNotice {
  ordinal: number
  code: 'interrupted' | 'retry' | 'apiError' | (string & {})
  tone: 'info' | 'warning' | 'error' | (string & {})
  at: number | null
}

export interface ChatResponse {
  ordinal: number
  at: number | null
  tokens: TokenKinds | null
  reasoningTokens: number | null
  recordedUsd?: number | null
  estimatedUsd?: number | null
  durationMs: number | null
  model: string | null
}

export interface ChatTurnFooter {
  ordinal: number
  lastOrdinal: number
  footerOrdinal: number
  prompt: string | null
  startedAt: number | null
  endedAt: number | null
  endReason: 'completed' | 'interrupted' | 'nextPrompt' | 'open' | (string & {})
  durationSource: 'recorded' | 'derived' | 'unknown' | (string & {})
  model: string | null
  facts: ChatFacts
}

export interface ChatBoundary {
  kind: 'compaction' | 'context_edit' | 'unresolved_parent' | (string & {})
  tokens_before?: number | null
}

/**
 * Who wrote a `user` row that isn't a tool's result: the person; a program
 * that started or drove the run (`codex exec`, `claude -p`, a scheduled
 * Cowork task); or the tool itself (context and instructions it gave the
 * model, notifications). The same rule counts the person's messages.
 */
export type ChatSender = 'person' | 'program' | 'tool'

/** One row of the conversation as the reader shows it. */
export interface ChatRow {
  sourceId: string
  ordinal: number
  nativeId: string | null
  parentId: string | null
  /** The tool's own record type. */
  kind: string
  role: string | null
  /** Set on `user` rows that aren't a tool's result; null on the rest. */
  sender: ChatSender | null
  at: number | null
  parts: ChatPart[]
  notices: ChatNotice[]
  bytes: number
  truncated: boolean
  boundary: ChatBoundary | null
  turnOrdinal: number | null
  turnNumber: number | null
  /** Versions of this prompt (rewritten and asked again). */
  versionCount: number | null
  footer: ChatTurnFooter | null
  response: ChatResponse | null
  operations: ChatOperation[]
  attachments: ChatAttachment[]
}

/** One row of the outline: a prompt. */
export interface ChatPromptRow {
  /** One-based. */
  turn: number
  sourceId: string
  ordinal: number
  visibleRank: number
  preview: string
}

/** One physical record, as the raw view lists it. */
export interface ChatRawRow {
  sourceId: string
  ordinal: number
  nativeId: string | null
  /** The tool's own record type. */
  kind: string
  role: string | null
  at: number | null
  bytes: number
  /**
   * How the bytes framed and read: `Object` is a record read into the
   * conversation, `Blank` an empty line; `Opaque`, `Malformed` and
   * `ResourceLimited` are records PathKeep could not read, and the rest say
   * what was there instead of a record.
   */
  coverage: string
  /** It feeds a row of the conversation, at `visibleRank`. */
  visible: boolean
  visibleRank: number | null
  /** A second copy of this earlier record. */
  mirrorOfOrdinal: number | null
}

export interface ChatWindow<Row> {
  publication: string
  first: number
  total: number
  previous: number | null
  next: number | null
  rows: Row[]
}

export interface ChatChildCard extends ChatSummary {
  /** Where in this conversation it was sent off, when the call says. */
  launch: { sourceId: string; ordinal: number; callId: string } | null
  agentType: string | null
  model: string | null
}

/**
 * A subagent the tool keeps inside the conversation that sent it (Devin):
 * not a conversation of its own but a line of this one, ending at its last
 * record. Read it with `window` at `target`, with the `publication` of the
 * response that listed it.
 */
export interface ChatInSessionSubagent {
  /** The tool's own name for it: the only name the tool records. */
  agentId: string
  /** `id` is this conversation; `branch` its source; `leaf` the line's end. */
  target: { id: string; branch: string; leaf: number }
}

export interface ChatVersion {
  ordinal: number
  nativeId: string
  leaf: number
  preview: string | null
}

export interface ChatBranches {
  publication: string
  sources: unknown[]
  sourcesAfter: string | null
  children: ChatChildCard[]
  childrenAfter: string | null
  /** In-session subagents of the line asked for (`sourceId`, else the current one). */
  inSessionSubagents: ChatInSessionSubagent[]
  /** Their own cursor, apart from `childrenAfter`. */
  inSessionSubagentsAfter: string | null
  versions: { count: number; items: ChatVersion[]; next: number | null } | null
  leaves: { ordinals: number[]; total: number; latestRecorded: number | null }
  leafNext: number | null
}

export interface ChatBranchesQuery {
  id: string
  publication?: string
  sourceId?: string
  promptOrdinal?: number
  versionAfter?: number
  childrenAfter?: string
  inSessionSubagentsAfter?: string
  limit?: number
  requestId?: string
}

export interface ChatBytes {
  bytes: number[]
  /** The next offset, `null` at the end. */
  next: number | null
  totalBytes?: number
}

export type ChatEditRequest =
  | { action: 'star' | 'archive'; id: string; on: boolean }
  | { action: 'trash' | 'restore'; id: string }
  | { action: 'rename'; id: string; title: string }

/**
 * A conversation's marks changed (`id`), or a backup published
 * conversations (`id: null`, with its `runRef`).
 */
export const AGENT_CONVERSATIONS_CHANGED_EVENT =
  'pathkeep://agent-conversations-changed'
export interface AgentConversationsChangedEvent {
  id: string | null
  viewToken: string
  runRef?: string
}

/**
 * What "Export ▸" writes: Markdown and HTML follow the line the reader
 * shows; JSONL is the normalized events; `originals` is a tar of the tool's
 * own files, subagents included.
 */
export type ChatExportFormat = 'markdown' | 'html' | 'jsonl' | 'originals'

export interface ChatExportRequest {
  id: string
  /** A fresh UUID from the window: its progress events and its Stop name this export. */
  exportId: string
  format: ChatExportFormat
  /** The publication the reader shows; a newer one ends the export. */
  publication?: string
  /** A Pi leaf: the line that ends there. */
  leaf?: number
  /** The window's language, for the words the file itself writes. */
  locale?: 'en' | 'zh-CN' | 'zh-TW'
  /** The zone the reader shows times in (IANA), for the times an HTML file writes. */
  timeZone?: string
}

/** Where the file went and its size (a decimal string). */
export interface ChatExportResult {
  exportId: string
  path: string
  bytes: string
}

/**
 * Sent while an export writes: the bytes written so far (decimal strings),
 * zero at first; the last one, once the file is in place, also carries
 * `totalBytes`. Nobody knows the size before it is written.
 */
export interface ChatExportProgress {
  exportId: string
  bytesWritten: string
  totalBytes?: string
}

export const AGENT_EXPORT_PROGRESS_EVENT = 'pathkeep://agent-export-progress'

export const agentChatsClient = {
  /**
   * Opens the system's save dialog, then writes the whole file there,
   * sending `AGENT_EXPORT_PROGRESS_EVENT` as it goes. `null`: the person
   * cancelled the dialog. Rejects with `cancelled` once `cancelExport`
   * was taken: no file was written and one already there is untouched.
   */
  exportConversation: (request: ChatExportRequest) =>
    call<ChatExportResult | null>('export_agent_conversation', { request }),
  /**
   * Stops an export. `cancelled: false`: too late (the file is being put in
   * place) or no such export runs; it then ends as it would have.
   */
  cancelExport: (exportId: string) =>
    call<{ exportId: string; cancelled: boolean }>('cancel_agent_export', {
      request: { exportId },
    }),
  list: (request: ChatListQuery) =>
    call<ChatListPage>('list_agent_conversations', { request }),
  counts: (request: ChatListQuery) =>
    call<ChatCounts>('get_agent_conversation_counts', { request }),
  header: (id: string) =>
    call<ChatHeader>('get_agent_conversation', { request: { id } }),
  /**
   * `costs` are the saved cost switches; the backend applies the saved
   * ones as well, so an absent switch never shows what they turned off.
   */
  info: (
    id: string,
    costs: { showCost?: boolean; estimateCost?: boolean } = {},
  ) =>
    call<ChatInfo>('get_agent_conversation_info', {
      request: { id, ...costs },
    }),
  window: <Row = ChatRow>(request: ChatWindowQuery) =>
    call<ChatWindow<Row>>('read_agent_conversation_window', { request }),
  branches: (request: ChatBranchesQuery) =>
    call<ChatBranches>('list_agent_conversation_branches', { request }),
  /** One page of a record's exact bytes; concatenate before decoding. */
  record: (request: {
    id: string
    publication: string
    sourceId: string
    ordinal: number
    offset: number
    limit: number
  }) => call<ChatBytes>('read_agent_record', { request }),
  attachment: (request: {
    id: string
    publication: string
    sourceId: string
    ordinal: number
    key: string
    offset: number
    limit: number
  }) => call<ChatBytes>('read_agent_attachment', { request }),
  /** The committed header after the change. */
  edit: (request: ChatEditRequest) =>
    call<ChatHeader>('edit_agent_conversation', { request }),
  cancel: (requestIdOrStreamId: string) =>
    call<{ state: string }>('cancel_agent_read', {
      request: { requestIdOrStreamId },
    }),
}
