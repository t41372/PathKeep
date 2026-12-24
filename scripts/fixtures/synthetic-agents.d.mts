/** The tool names PathKeep's agent-history library uses (`--source <tool>=<root>`). */
export type AgentTool = 'claude-code' | 'codex' | 'pi' | 'deepseek'

export const AGENT_TOOLS: readonly AgentTool[]

/**
 * The folders the library reads under a home: one per tool, plus
 * `claude-desktop`, the Claude desktop app's data folder (`Claude` beneath the
 * home under `CHB_AGENT_TOOLS_HOME`), which holds Claude Code conversations too.
 */
export type AgentRoot = AgentTool | 'claude-desktop'

/** A file the generator wrote under a root folder. */
export interface AgentFile {
  path: string
  /**
   * `conversation`: a transcript, rollout or session generation that holds a
   * conversation (Codex continuation rollouts and DeepSeek's older generation
   * included); `subagent`: a Claude Code subagent transcript;
   * `subagent-meta`: its `.meta.json`; `tool-output`: a tool output Claude
   * Code kept in `tool-results/`; `empty`: the empty transcript;
   * `session-card`: a Claude desktop app session card; `audit`: a Cowork
   * task's audit log; `output`: a file a Cowork task produced;
   * `attachment`: a file the person attached, as the tool keeps it
   * (DeepSeek Harness's `attachments/v1/file-objects`).
   */
  kind:
    | 'conversation'
    | 'subagent'
    | 'subagent-meta'
    | 'tool-output'
    | 'empty'
    | 'session-card'
    | 'audit'
    | 'output'
    | 'attachment'
  bytes: number
  /** Milliseconds; the generator sets it to the file's last record. */
  modifiedAt: number
}

export interface AgentToolFacts {
  root: string
  /** Paths of the files of kind `conversation`. */
  conversationFiles: string[]
  /** Paths of the files of kind `subagent`. */
  subagentFiles: string[]
  /** Every file under the root. */
  files: AgentFile[]
  totalBytes: number
  /** The oldest `modifiedAt` among `files`. */
  earliestFileDate: number
}

/** Tokens as the tool recorded them, summed over its responses. */
export interface AgentUsage {
  input: number
  output: number
  cacheRead: number
  cacheWrite: number
  /** pi only: the dollars it recorded on each reply, summed. */
  cost?: number
}

/**
 * A subagent: a Claude Code `<session>/subagents/agent-<agentId>.jsonl`,
 * or a Codex rollout whose header names its parent thread (its `agentId`
 * is then its thread id).
 */
export interface AgentSubagent {
  agentId: string
  file: string
  /** Claude Code only: the subagent's `.meta.json`. */
  metaFile?: string
  /** Claude Code only: the parent's `Task` tool call that started it. */
  toolUseId?: string
  /**
   * Its title in the reader (`agent-history.md` §4: a name you gave it, then
   * the title its tool saved, then the description the parent wrote in the
   * `Task` call, then its first prompt). For Claude Code the `Task`
   * description; for Codex the first message in its file.
   */
  title: string
  /** The task prompt: the first message the subagent got. */
  firstUserMessage: string
  userMessages: number
  assistantMessages: number
  models: string[]
  words: string[]
}

export interface AgentConversation {
  /** The fixture's name for it, e.g. `claude-subagents` or `codex-03`. */
  key: string
  tool: AgentTool
  /** The root its files are under: its tool's, or `claude-desktop` for a Cowork task. */
  root: AgentRoot
  /**
   * The id the tool gave it: the Claude Code session id (the file name), the
   * Codex thread id, the pi or DeepSeek session id.
   */
  nativeId: string
  /** The working folder the tool recorded (absolute, symlinks resolved). */
  projectFolder: string
  /** Its files, oldest first; the last is the one its tool writes to now. */
  files: string[]
  /** What the person typed first. */
  firstUserMessage: string
  /**
   * The name the tool recorded for it (Claude Code `custom-title`, DeepSeek
   * `session/title`), else `firstUserMessage`. All are under 160 characters,
   * so nothing is cut.
   */
  title: string
  /**
   * Messages the person typed. Tool results are not counted, even where the
   * tool stores them as user records (Claude Code); neither is Codex's second
   * copy of each prompt (it records a prompt both as a model input item and
   * as a completed `UserMessage`; count one of the two).
   */
  userMessages: number
  /**
   * Replies with text for the person. A message that only calls a tool,
   * tool results and thinking are not counted. Claude Code writes each
   * content block as its own record, so its text records are what counts;
   * Codex writes replies as completed `AgentMessage` items.
   */
  assistantMessages: number
  models: string[]
  subagents: AgentSubagent[]
  /**
   * Made-up words that occur in this conversation and nowhere else in the
   * fixture, in text a reader of the conversation sees.
   */
  words: string[]
  /**
   * Made-up words that are in its files but not in that text: a turn Codex
   * reverted, the end of an output Claude Code spilled to `tool-results/`,
   * a file in a format version newer than the library reads.
   */
  unreadWords: string[]
  /** Milliseconds: its first record (Claude Code) or its header's time. */
  startedAt: number
  /** Milliseconds: its last record. */
  updatedAt: number
  usage: AgentUsage
  /** How many turns `appendAgentTurns` has added. */
  appendedTurns: number
  /**
   * The session format version in its header, when a newer version of the
   * tool wrote it (`addAgentConversation`'s `formatVersion`); absent for the
   * format the tool writes today.
   */
  formatVersion?: number
  /** The path of the pasted image its first prompt names and that is gone. */
  goneImage?: string
  /**
   * Records of a kind no reader knows that `changeAgentFormat` appended:
   * their lines in the file (0-based) and their types (the record type, or
   * for Codex the `response_item` payload type).
   */
  newerRecords?: { line: number; type: string }[]
}

/**
 * The kinds of text a conversation file can hold: what the person typed,
 * the agent's reply, its thinking, the command line of the tool's own shell
 * tool, a command line the person ran themselves (pi's `!`), another tool
 * call's input (file contents it was asked to write), a
 * tool's output, text a tool, hook or the system put in, an attachment, and
 * a field only the tool's metadata has.
 */
export type TextKind =
  | 'person'
  | 'assistant'
  | 'thinking'
  | 'shellCommand'
  | 'personCommand'
  | 'toolInput'
  | 'toolOutput'
  | 'injected'
  | 'attachment'
  | 'metadata'

/**
 * One search-scope conversation: a word of its own in each kind of text its
 * format has (an empty list where the format has no such text). Only the
 * person's, the assistant's and the thinking words are also in the
 * conversation's `words`.
 */
export interface SearchScopeConversation {
  conversation: string
  words: Record<TextKind, string[]>
}

export interface AgentProject {
  key: string
  folder: string
  /** False for the folder a conversation names that no longer exists. */
  exists: boolean
  git: {
    kind: 'repository' | 'worktree'
    branch: string
    /** `.git` of the repository, or the worktree's folder under `.git/worktrees`. */
    gitDir: string
    commonDir: string
    /** As written in `config`, one of them scp-style (`git@host:path`). */
    remotes: { name: string; url: string }[]
  } | null
}

/**
 * Named situations, each pointing at its conversation by `key`. A scene
 * describes its conversation as first written: the mutators update
 * `conversations` and `tools`, not the numbers here.
 */
export interface AgentScenes {
  /** Claude Code: three subagents started by three parallel `Task` calls. */
  subagents: { conversation: string; words: string[] }
  /**
   * pi: the person went back and asked the second question again, so one
   * reply (`parentId`) has two user messages under it, each with its word.
   * The reply to the second is a long run of checks; its last record, the
   * newer version's end, holds `lastWord`.
   */
  branch: {
    conversation: string
    parentId: string
    childIds: [string, string]
    words: [string, string]
    lastWord: string
  }
  /**
   * Codex: a thread whose last turn was reverted twice. Codex wrote the rest
   * to new rollouts named `<thread>_<rollout id>` that inherit the kept part
   * of the previous one through `history_base`, so one conversation has three
   * files. The reverted turns stay in the files (`revertedWords`); they are
   * not part of the conversation's line.
   */
  codexResumed: {
    conversation: string
    files: [string, string, string]
    rolloutIds: [string, string, string]
    revertedWords: [string, string]
  }
  /** Codex: an archived thread, `archived_sessions/rollout-….jsonl.zst`. */
  codexArchived: { conversation: string; file: string }
  /** pi: usage and cost on every reply. */
  piUsage: {
    conversation: string
    usage: AgentUsage
    assistantMessages: number
  }
  /**
   * DeepSeek Harness: a session started under format v3 and continued under
   * v4. The v4 file is zstd frames (a header frame, then one per turn); the
   * v3 file stays beside it as the older generation.
   */
  deepseekCurrent: {
    conversation: string
    file: string
    olderGeneration: string
    frames: number
  }
  /** DeepSeek Harness: an older format (v3), written without compression. */
  deepseekPlain: { conversation: string; file: string; version: 3 }
  /** Claude Code: about 2 MB of benchmark runs; words at the first, middle and last turn. */
  large: {
    conversation: string
    bytes: number
    turns: number
    firstWord: string
    middleWord: string
    lastWord: string
  }
  /**
   * Claude Code: a pasted screenshot (inline PNG), a tool output of about
   * 15 KB in the transcript, and one Claude Code spilled to `tool-results/`
   * leaving a 2 KB preview; its last word is only in the spilled file.
   */
  attachments: {
    conversation: string
    image: { mediaType: string; bytes: number; width: number; height: number }
    longOutput: { toolUseId: string; bytes: number }
    spilledOutput: {
      toolUseId: string
      file: string
      bytes: number
      word: string
    }
  }
  /** Claude Code: record types no reader knows, at these lines (0-based). */
  unknownEvents: {
    conversation: string
    records: { line: number; type: string; record: Record<string, unknown> }[]
  }
  /** Codex: a line cut off in the middle of the rollout (0-based). */
  malformed: { conversation: string; file: string; line: number }
  /** Claude Code: a transcript of 0 bytes. It is no conversation. */
  emptyFile: { file: string }
  /** DeepSeek Harness: a file in format v5, newer than the library reads. */
  newerVersion: { conversation: string; file: string; version: 5 }
  /** Project keys: a git repository and a linked worktree of it. */
  git: { repository: string; worktree: string }
  /** Claude Code: a conversation whose folder was deleted. */
  missingFolder: { conversation: string; folder: string }
  /** Claude Code: a conversation renamed with `/rename`. */
  customTitle: { conversation: string; title: string }
  /**
   * The Claude desktop app's folder: a Desktop Code session card for a
   * session it adopted from the command line (`desktopCode.conversation`,
   * whose transcript stays in `.claude`), and a local Cowork task: its card,
   * which names the folder the person picked (the `project` key), its
   * folder with the transcript under `.claude/projects` (entrypoint
   * `local-agent`, run in the task's `outputs` folder), an audit log and an
   * output file. The cards and the audit log carry only keys the docs name;
   * the cards have no title.
   */
  claudeDesktop: {
    desktopCode: { card: string; conversation: string }
    cowork: {
      conversation: string
      card: string
      body: string
      transcript: string
      audit: string
      output: string
      project: string
    }
  }
  /**
   * One conversation per tool with a word in every kind of text its format
   * has, in the native fields: Claude Code thinking with its signature, a
   * Bash call (`input.command`) and its result (also in `toolUseResult`), a
   * Write call's `content`, a system reminder (`isMeta`), a hook's `system`
   * record, lines selected in the IDE (`attachment` record), `gitBranch`;
   * Codex developer permissions and an AGENTS.md user item before the first
   * prompt, a reasoning item (summary and `encrypted_content`) with its
   * `agent_reasoning` mirror, a shell call (`arguments.command`) and its
   * output, an apply_patch call's patch, `session_meta.git.branch`; pi a
   * thinking block, a bash call (`arguments.command`) and its result, a
   * write call's `arguments.content`, a `bashExecution` (its `command` and
   * its `output`), a `custom_message` and a `custom` entry; DeepSeek Harness
   * an attached CSV (`file` block and its object), a `developer/message`, a
   * `user/message` from `runtime-context`, a `reasoning` block, a bash call
   * (`arguments.command`) and its result, a write call's
   * `arguments.content`, the header's `agentPreset`.
   */
  searchScope: Record<AgentTool, SearchScopeConversation>
  /**
   * Two plain-file conversations, Claude Code and Codex, that
   * `changeAgentFormat` appends records of a newer format to.
   */
  formatChange: { claude: string; codex: string }
  /**
   * Codex Desktop: one conversation of three tasks, days apart, in a
   * project only it works in.
   */
  codexDesktopTasks: CodexDesktopTasksScene
  /** Claude desktop app: one turn whose stretches are days apart. */
  claudeDesktopWakes: ClaudeDesktopWakesScene
  /** Claude Code CLI: one turn of three loops, each timed by the CLI. */
  claudeCliLoops: ClaudeCliLoopsScene
  /** Forks, a subagent and a resumed transcript that copy earlier records. */
  copies: CopiesScene
  /** Responses that each need their own price. */
  pricing: PricingScene
  /**
   * Messages sent while the agent worked, the time spent reading a reply,
   * and conversations a program started, each in a project of its own.
   */
  turnsAndPresence: TurnsAndPresenceScene
  /** Cowork sessions and the folders the person picked for them. */
  cowork: CoworkScene
  /** Conversations whose subagents' time counts with theirs. */
  subagentTime: SubagentTimeScene
  /** pi: an edit that failed, then the retry that worked. */
  failedEdit: FailedEditScene
  /**
   * Two conversations for how Records search shows what it found (their
   * `key`s). `exact` (Codex) has 說話 once, far down a message that starts
   * with 說說說; `backups` in three messages and both `backups` and
   * `backup` in a fourth; and `rm -rf target`. `longer` (Claude Code), a
   * day newer, has only `backups`.
   */
  searchWords: { exact: string; longer: string }
  /** Written by `addGiantCodexConversation`, once a spec has called it. */
  giantFrame?: GiantFrameScene
}

/**
 * One turn of `CodexDesktopTasksScene` and its time, by the rule of
 * `agent-history.md` §1.4: a task is one turn, messages the person sent
 * while it ran included. It starts at the first message; the task's end
 * record (`task_complete`, `turn_aborted`) ends it, records after that do
 * not move it, and its time is Codex's `duration_ms`.
 */
export interface CodexDesktopTurn {
  /** Milliseconds: the person's first message in the task. */
  startedAt: number
  /** Milliseconds: `completed_at`. */
  endedAt: number
  /**
   * Codex's `duration_ms`. The first message is at most a second after
   * `started_at`, so the turn's day is the same either way.
   */
  durationMs: number
  source: 'recorded'
  /** The person's messages in it. */
  messages: number
  /** What the person sent in it, in order. */
  prompts: string[]
}
export interface FailedEditScene {
  conversation: string
  /** The file both edits change. */
  path: string
  /** What pi said when the first edit's old text didn't match. */
  error: string
  /** The old text the failed edit asked to replace. */
  asked: string
  /** The old text the retry replaced. */
  retried: string
}

export interface CodexDesktopTasksScene {
  conversation: string
  /** The project key (`AgentProject.key`); no other conversation is in it. */
  project: string
  file: string
  /** Codex's own window of each task, in milliseconds. */
  tasks: {
    startedAt: number
    completedAt: number
    durationMs: number
    end: 'task_complete' | 'turn_aborted'
    /** Starts with the two records about the app's open page. */
    appsPage: boolean
  }[]
  /** Oldest first, one per task. */
  turns: CodexDesktopTurn[]
  /** From one task's `completedAt` to the next task's `startedAt`. */
  idle: { from: number; to: number }[]
  /** Agent work time: the turns' spans joined, overlaps counted once. */
  agentWorkMs: number
  /** Agent-hours: every turn's `durationMs` added up. */
  summedMs: number
  /** How many of `turns` the tool recorded. */
  recordedTurns: number
  /**
   * The message with a pasted screenshot: its bytes are in the model input
   * only, and the temporary file Codex saved it to is gone.
   */
  pasted: { prompt: string; bytes: number; width: number; height: number }
  /**
   * The last task's two commands, run through Codex's exec tool: `listed`
   * ends while its call waits, `served` (exit 130 after `seconds`) after its
   * call has answered. `before` is the reply between them.
   */
  commands: {
    before: string
    listed: { line: string; output: string }
    served: { line: string; output: string; seconds: number }
  }
}

/** Tokens in the four kinds PathKeep counts (`agent-history.md` §1.7). */
export interface AgentTokens {
  input: number
  cacheWrite: number
  cacheRead: number
  output: number
}

/** A stretch of work, in milliseconds. */
export interface WorkPiece {
  start: number
  end: number
}

/**
 * What one conversation of a scene should count as its own, worked out
 * from what the scene wrote (each scene states its rule), not from
 * PathKeep.
 */
export interface ExpectedConversation {
  conversation: string
  /**
   * One per message that opens a turn, the person's or a program's; a
   * message sent while the agent worked stays in its turn.
   */
  turns: number
  /** Tool calls, where the scene counts them (Claude Code); else null. */
  calls: number | null
  /** The stretches of work its Agent work time is made of, oldest first. */
  pieces: WorkPiece[]
  /** The pieces added up: its own Agent work time. */
  agentMs: number
  /** `recorded`: the tool timed every turn; `derived`: none. */
  source: 'recorded' | 'derived'
  /**
   * Its own responses. Records it copied from another conversation count
   * where they were first written.
   */
  tokens: AgentTokens
  /** Its own responses at the list prices of the price table; 0 for pi. */
  estimatedUsd: number
  /** What pi recorded its own replies cost; 0 for the other tools. */
  recordedUsd: number
}

/**
 * What a conversation with subagents should show for itself, its
 * subagents' work in it.
 */
export interface ExpectedFamily {
  /** Its pieces and its subagents', joined, oldest first. */
  pieces: WorkPiece[]
  /** By the clock: the pieces' time. */
  agentMs: number
  /** Agent-hours: its own time and each subagent's, added up. */
  summedAgentMs: number
  /** Its own turns' time, without its subagents. */
  ownAgentMs: number
}

/** What Insights filtered to a scene's project should count. */
export interface ExpectedProject {
  /** The project key (`AgentProject.key`); no other conversation is in it. */
  project: string
  conversations: number
  subagents: number
  /**
   * Agent work time: the pieces of every conversation and every subagent
   * joined, overlaps once.
   */
  agentWorkMs: number
  /** Agent-hours: each conversation's and each subagent's time, added up. */
  summedMs: number
  /** Conversations every turn of which the tool timed. */
  recordedConversations: number
  /** The conversations' tokens and their subagents'. */
  tokens: AgentTokens
  estimatedUsd: number
  recordedUsd: number
}

/**
 * A Claude desktop app conversation (no `turn_duration`) of one turn in
 * four stretches over a week: the person's message and a short answer; a
 * task notification three days later and the work it woke; an `isMeta`
 * record later that day after which the agent did nothing; four days
 * later a message whose `promptSource` the prompt rule doesn't know, and
 * work in which a `Write` call waited more than three hours for the
 * person's approval. The days between and the wait count nothing.
 */
export interface ClaudeDesktopWakesScene extends ExpectedProject {
  conversation: string
  file: string
  /** The conversation's own numbers: its one turn. */
  turn: ExpectedConversation
  /**
   * Between one piece and the next: two gaps of days, then the wait for
   * the approval.
   */
  gaps: { from: number; to: number }[]
}

/**
 * A Claude Code CLI conversation of one turn in three loops on one day,
 * each followed by the CLI's `turn_duration`: a little under the first
 * loop; counted from the person's message for the second, so far longer
 * than the loop; and for the third, which waited most of an hour on
 * `AskUserQuestion`, a little under its unpaused time.
 */
export interface ClaudeCliLoopsScene extends ExpectedProject {
  conversation: string
  file: string
  /** The conversation's own numbers: its one turn. */
  turn: ExpectedConversation
  /**
   * Each loop: the CLI's clock, the loop's time without the wait for the
   * person, and what counts, the CLI's clock cut at that time.
   */
  loops: { clockMs: number; unpausedMs: number; countedMs: number }[]
}

/**
 * Conversations that copy earlier records, in one project: a Codex
 * Desktop thread, a fork of it (`forked_from_id`, the origin's first task
 * written again within two seconds after the header) and a subagent it
 * started (`subagent_history_start_ordinal` after the history it was
 * handed); a Claude Code transcript in which a resumed session wrote the
 * first turn's records again with their `uuid` and `timestamp`; a pi
 * session and a fork of it (`parentSession`, the copied entries older
 * than the header). Copies count once, where they were first written.
 */
export interface CopiesScene extends ExpectedProject {
  codex: {
    origin: ExpectedConversation & { file: string }
    fork: ExpectedConversation & {
      file: string
      /** Records after the header that copy the origin's first task. */
      copiedRecords: number
      /** The origin's first message, which the fork's copy holds too. */
      copiedPrompt: string
    }
    /**
     * The subagent the origin started: its own task, inside the origin's
     * second; the history it was handed counts nowhere.
     */
    subagent: {
      thread: string
      file: string
      /** The line (0-based) of its first record of its own. */
      firstOwnRecord: number
      /** Its own task's time, as Codex recorded it. */
      pieces: WorkPiece[]
      agentMs: number
      tokens: AgentTokens
      estimatedUsd: number
      recordedUsd: number
    }
    /** The origin with its subagent. */
    family: ExpectedFamily
  }
  claude: ExpectedConversation & {
    file: string
    /** Lines in the file, the copies included. */
    records: number
    /** Each copy's line (0-based) and the line it repeats. */
    replayed: { line: number; of: number }[]
    prompts: [string, string]
    replies: [string, string]
  }
  pi: {
    origin: ExpectedConversation & { file: string }
    fork: ExpectedConversation & { file: string; copiedPrompt: string }
  }
}

/** One response's tokens and its cost at list prices. */
export interface PricedResponse {
  tokens: AgentTokens
  usd: number
}

/**
 * A Claude Code conversation and a Codex Desktop thread whose responses
 * each need their own price, with the price table their costs come from.
 */
export interface PricingScene extends ExpectedProject {
  /** The price table the expected costs are worked out with. */
  priceTable: string
  claude: ExpectedConversation & {
    file: string
    /** Fast mode on US-only inference; an hour's cache writes; an advisor. */
    responses: [PricedResponse, PricedResponse, PricedResponse]
    /** The advisor that answered inside the last response, and its tokens. */
    advisor: { model: string; tokens: AgentTokens }
  }
  codex: ExpectedConversation & {
    file: string
    /** The priority tier, then a prompt past 272,000 tokens. */
    responses: [PricedResponse, PricedResponse]
  }
}

/**
 * What Insights filtered to a scene's project should count of the time the
 * person was there (`agent-history.md` §1.6), worked out from what it
 * wrote: the person's messages, mid-turn ones included and a program's
 * left out, as stretches, and the time they spent reading a reply.
 */
export interface ExpectedPresence {
  /** The person's messages, all with a time. */
  messages: number
  presentMs: number
}

/**
 * Codex Desktop: a thread of two tasks. Ten minutes into the first, the
 * person sent another message while it ran; six minutes after Codex ended
 * it, more than 15 minutes after that message, they started the second.
 */
export interface CodexFollowUpScene extends ExpectedProject, ExpectedPresence {
  conversation: string
  file: string
  /** One per task, each a turn Codex timed. */
  turns: {
    /** The person's messages in it, the one sent while it ran included. */
    messages: string[]
    /** Codex's `duration_ms`. */
    durationMs: number
    /** The task's last reply. */
    reply: string
  }[]
}

/**
 * Claude Code CLI: one turn in which, nine minutes in and after a tool
 * result, the person typed a message Claude Code queued
 * (`attachment` `queued_command`); the agent replied 21 minutes after the
 * first message.
 */
export interface ClaudeQueuedScene extends ExpectedProject, ExpectedPresence {
  conversation: string
  file: string
  prompt: string
  queued: string
  /** Milliseconds: the queued record's time. */
  queuedAt: number
}

/** A reply and the person's answer to it, and the time the person was there. */
export interface ReadingConversation {
  conversation: string
  /** Milliseconds: the agent's reply after more than 15 minutes of work. */
  settledAt: number
  /** Milliseconds: the person's answer. */
  repliedAt: number
  /** Of this conversation alone. */
  presentMs: number
}

/**
 * Claude Code CLI: two conversations on different days. The person
 * answered one reply six minutes after it (`answered`: the six minutes
 * count, spent reading) and the other forty minutes after (`late`: the gap
 * counts nothing).
 */
export interface ReadingScene extends ExpectedProject, ExpectedPresence {
  answered: ReadingConversation
  late: ReadingConversation
}

/**
 * Five conversations a program started, on different days: `codex exec`,
 * Codex run by Claude Code, `claude -p`, a scheduled Cowork task (`card`)
 * in a folder the person picked, and a `claude -p` session the person went
 * on with in the CLI, followed by a program's message five minutes after
 * the agent's reply. Only the CLI message is the person's.
 */
export interface ProgramRunsScene extends ExpectedProject, ExpectedPresence {
  runs: {
    conversation: string
    file: string
    /** The scheduled Cowork task's card. */
    card?: string
    /** What the person and the program sent, in order: each opens a turn. */
    sent: { person: string[]; program: string[] }
    /** The person's messages in it. */
    messages: number
    turns: number
    agentMs: number
  }[]
}

export interface TurnsAndPresenceScene {
  codexFollowUp: CodexFollowUpScene
  claudeQueued: ClaudeQueuedScene
  reading: ReadingScene
  programs: ProgramRunsScene
}

/**
 * Local Cowork sessions in the Claude desktop app, each run in its own
 * `outputs` folder, and the folders the person picked for them (the card's
 * `userSelectedFolders`). `repository` (a git repository, with a `docs`
 * folder) has a Codex conversation (`inRepository`), and `plain` (no
 * repository) a Claude Code CLI one (`inPlain`).
 */
export interface CoworkScene {
  /** Project keys. */
  repository: string
  plain: string
  inRepository: { conversation: string }
  inPlain: { conversation: string }
  /**
   * `docs` inside the repository; `plain` and the repository; none; and a
   * session without a card (`picked` and `card` null). `project` is the
   * project key the session belongs in, null for the loose folders.
   */
  sessions: {
    conversation: string
    transcript: string
    card: string | null
    picked: string[] | null
    project: string | null
  }[]
  /**
   * The session that picked both folders suggests adding `from`'s folder
   * to `into`'s project (project keys); `sessions` picked both.
   */
  suggestion: { from: string; into: string; sessions: number }
}

/**
 * A subagent of `SubagentTimeScene`: what it should count as its own
 * (`conversation` is its agent ID, or its thread for Codex), and its file.
 */
export interface ExpectedSubagent extends ExpectedConversation {
  file: string
}

/** A conversation of `SubagentTimeScene` with its subagents, in its project alone. */
export interface SubagentFamilyScene extends ExpectedProject {
  conversation: string
  file: string
  /** Its own turn. */
  parent: ExpectedConversation
  family: ExpectedFamily
}

/**
 * A Claude Code CLI turn from 10:00 to 11:00 that sends three subagents
 * in one response at 10:10, each working until 10:50: by the clock the
 * hour once, in Agent-hours the hour and each subagent's 40 minutes.
 */
export interface ParallelSubagentsScene extends SubagentFamilyScene {
  /** Each with its title, the description of the `Task` call that sent it. */
  children: (ExpectedSubagent & { title: string })[]
}

/**
 * A Claude Code CLI conversation whose subagent, sent to work in the
 * background, writes that it is waiting (a reply with no `stop_reason`)
 * and then nothing for 30 hours, until a task notification wakes it for
 * two more minutes of work; then its parent is told and answers. The
 * subagent's time is its two stretches.
 */
export interface UnsettledSubagentScene extends SubagentFamilyScene {
  subagent: ExpectedSubagent & {
    title: string
    /** Its last record before the 30 hours, and the notification after. */
    stoppedAt: number
    wokenAt: number
  }
}

/**
 * A Codex Desktop thread whose one task (ten minutes) starts a subagent a
 * minute in (`source.subagent.thread_spawn`); the subagent's task (24
 * minutes) ends long after the thread's.
 */
export interface CodexOutlivingSubagentScene extends SubagentFamilyScene {
  subagent: ExpectedSubagent
}

/**
 * Conversations whose subagents' work counts with theirs, each alone in
 * its project: by the clock once where they overlap, in Agent-hours each
 * on its own.
 */
export interface SubagentTimeScene {
  parallel: ParallelSubagentsScene
  unsettled: UnsettledSubagentScene
  codex: CodexOutlivingSubagentScene
}

/**
 * A Codex conversation whose rollout is one zstd frame of more than 32 MiB
 * decoded: the reader shows it from pages built at backup, not by
 * replaying the backup. Each word is in one kind of text only.
 */
export interface GiantFrameScene {
  /** The conversation's `key`. */
  conversation: string
  /** Every call: the `logs` shell calls, then the edit. */
  calls: number
  /** Shell calls, each `cat logs/export-<n>.log` printing about 1 MiB. */
  logs: number
  /** The last call, an `apply_patch` that adds `file` with these lines. */
  edit: { file: string; lines: string[] }
  /** Every word below, so no later conversation draws one. */
  words: string[]
  prompt: string
  reply: string
  /** In the second of the reasoning summary's two sections (and its `agent_reasoning` event). */
  thinking: string
  /** In the output of call number `toolOutputCall` (1-based). */
  toolOutput: string
  toolOutputCall: number
  /** In the AGENTS.md text Codex puts in as a user item. */
  injected: string
}

export interface SyntheticAgents {
  /** The home folder with symlinks resolved (on macOS `/var` is `/private/var`). */
  home: string
  now: number
  seed: number
  roots: Record<AgentRoot, string>
  tools: Record<AgentRoot, AgentToolFacts>
  projects: AgentProject[]
  /** Oldest first. */
  conversations: AgentConversation[]
  /** Conversations `deleteAgentConversation` removed from the tools' folders. */
  removed: AgentConversation[]
  /** Roots `setAgentToolReadable` made unreadable. */
  unreadable: AgentRoot[]
  /**
   * Files `writeUnreadableAgentFile` wrote: no record in them is of a kind
   * PathKeep knows, so they belong to no conversation. `word` is in them
   * only.
   */
  unreadableFiles?: { tool: AgentTool; file: string; word: string }[]
  scenes: AgentScenes
}

/**
 * What presentable data holds: the facts of default data, less the scenes
 * it leaves out and the older DeepSeek generation.
 */
export type PresentableAgents = Omit<SyntheticAgents, 'scenes'> & {
  scenes: Omit<
    AgentScenes,
    | 'deepseekCurrent'
    | 'deepseekPlain'
    | 'unknownEvents'
    | 'malformed'
    | 'emptyFile'
    | 'newerVersion'
    | 'claudeDesktopWakes'
    | 'searchWords'
  > & {
    deepseekCurrent: Omit<AgentScenes['deepseekCurrent'], 'olderGeneration'>
  }
}

/**
 * Writes the four tools' folders (`.claude`, `.codex`, `.pi/agent`, `.dsh`),
 * the Claude desktop app's folder (`Claude`) and the project folders under
 * `home`: the layout the app resolves when `CHB_AGENT_TOOLS_HOME` is `home`.
 * Keep `home` outside any git checkout. Dates fall 1 to 120 days before the
 * local day of `now`; seed 11 by default.
 */
export function writeSyntheticAgents(
  home: string,
  options?: { now?: number; seed?: number; presentable?: false },
): SyntheticAgents
/**
 * Presentable data, for pictures people look at (the landing page's demo):
 * real words where default data has made-up ones, and each conversation
 * template once (so fewer conversations). It leaves out the scenes that
 * exist to try what the app notes on the Backup page or asks the person
 * to look at: the older DeepSeek formats (`deepseekPlain`, the v3 file of
 * `deepseekCurrent`, `newerVersion`), `unknownEvents`, `malformed`,
 * `emptyFile`, and `claudeDesktopWakes`, whose follow-up has a prompt
 * source the app doesn't know. Each word is still in one conversation
 * only, and so are all of its search terms together (a search for it
 * finds that one conversation); writing throws otherwise. Scene facts that place
 * a word at a spot in a conversation (`large.firstWord`, the search-scope
 * kinds) hold for default data only, and the mutators give made-up words.
 */
export function writeSyntheticAgents(
  home: string,
  options: { now?: number; seed?: number; presentable: true },
): PresentableAgents

/** The conversation with this key; throws if there is none. */
export function agentConversation(
  agents: SyntheticAgents,
  key: string,
): AgentConversation

/**
 * Adds follow-up turns to a conversation's current file, each with a new
 * word in `words`, timed late on the day before `now`. A compressed Codex
 * rollout cannot be appended to (Codex resumes into a plain one).
 */
export function appendAgentTurns(
  agents: SyntheticAgents,
  key: string,
  options?: { turns?: number },
): SyntheticAgents

/**
 * Writes a new conversation for `tool`, newer than every other one, in
 * `project` (a key of a project with conversations in the bank) or a project
 * that tool already uses. With `formatVersion` (pi only), its header names
 * that session format version, as a newer pi would write it; its words are
 * then in `unreadWords`, since a reader that does not know the format may
 * not show them. With `goneImage` (Codex only), its first prompt carries an
 * image pasted as that path, which is not there, as when the system has
 * emptied the temporary folder Codex keeps pasted images in.
 */
export function addAgentConversation(
  agents: SyntheticAgents,
  tool: AgentTool,
  options?: { project?: string; formatVersion?: number; goneImage?: string },
): SyntheticAgents

/**
 * Writes a Codex conversation whose rollout is one zstd frame of more than
 * 32 MiB decoded, newer than every other one (`scenes.giantFrame`). Once
 * per fixture.
 */
export function addGiantCodexConversation(
  agents: SyntheticAgents,
): SyntheticAgents

/**
 * Appends to `scenes.formatChange`'s two conversations what a newer Claude
 * Code and Codex might write: records of a kind no reader knows (their
 * words in `unreadWords`, their lines in `newerRecords`), then an ordinary
 * turn with a new word in `words`. Once per fixture.
 */
export function changeAgentFormat(agents: SyntheticAgents): SyntheticAgents

/**
 * Writes one Codex rollout in a format changed altogether: no record of a
 * kind PathKeep knows, nothing that says its thread. Listed in
 * `unreadableFiles`; no conversation is added.
 */
export function writeUnreadableAgentFile(
  agents: SyntheticAgents,
): SyntheticAgents

/** Deletes a conversation's files; its facts move to `removed`. */
export function deleteAgentConversation(
  agents: SyntheticAgents,
  key: string,
): SyntheticAgents

/**
 * Removes (or restores) every permission on one root folder. Throws on
 * Windows, where chmod does not stop reads, and when running as root.
 */
export function setAgentToolReadable(
  agents: SyntheticAgents,
  root: AgentRoot,
  readable: boolean,
): SyntheticAgents
