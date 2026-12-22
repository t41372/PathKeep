/**
 * How a conversation backup is put into words, the same on every screen
 * that shows one: its progress in the units it has at each moment (files
 * found, then files and size saved, then conversations once they are
 * known; never a percentage, since no total is known), how a tool's folder
 * fared, what was not saved (warnings), what was left for the next backup
 * because it kept changing (deferred), what a saved file's notes mean, a
 * format version not read yet, and what a run did.
 *
 * Responsibilities: choosing the sentence. An outcome or note this build
 * does not know is shown with its code, never left blank.
 * Not responsible for: the copy itself (`agent-tasks` and `agent-backup`
 * messages) or where it is drawn.
 */
import type {
  AgentRunSummary,
  ArchiveRun,
  DeferredCapture,
  FormatNotice,
  KindTask,
  RunTool,
  SourceAvailability,
  ToolProgress,
} from '@/lib/backend-client/agent-backup'
import type { Translator, MessageKey } from '@/lib/i18n'
import { wireNumber } from '@/lib/queries/agent-backup'
import { toolName } from '@/features/data-kinds/tools'

type Bytes = (value: number) => string

/** What a running tool has done so far, in the units it has now. */
export function toolProgressText(
  t: Translator,
  bytes: Bytes,
  progress: ToolProgress | undefined,
) {
  if (!progress) return t('agentTasks.progress.waiting')
  const found = wireNumber(progress.filesFound)
  const files = wireNumber(progress.filesCommitted)
  if (files === 0) {
    return found === 0
      ? t('agentTasks.progress.looking')
      : t('agentTasks.progress.found', { count: found })
  }
  const parts: string[] = []
  const conversations =
    wireNumber(progress.newRoots) + wireNumber(progress.updatedRoots)
  if (conversations > 0)
    parts.push(t('agentTasks.progress.conversations', { count: conversations }))
  const subagents = wireNumber(progress.newChildren)
  if (subagents > 0)
    parts.push(t('agentTasks.progress.subagents', { count: subagents }))
  parts.push(
    t('agentTasks.progress.saved', {
      files: t('agentTasks.progress.files', { count: files }),
      size: bytes(wireNumber(progress.bytesCommitted)),
    }),
  )
  return parts.join(t('agentTasks.progress.join'))
}

/** Every tool's part added up: the one line the rail and the header have room for. */
export function taskProgressText(t: Translator, bytes: Bytes, task: KindTask) {
  if (task.state === 'cancelling') return t('agentTasks.progress.stopping')
  if (task.phase === 'index') return t('agentTasks.progress.indexing')
  if (task.phase === 'finishing') return t('agentTasks.progress.finishing')
  const tools = task.perTool ?? []
  if (tools.length === 0) return t('agentTasks.progress.looking')
  const sum = (field: keyof Omit<ToolProgress, 'tool'>) =>
    String(tools.reduce((total, tool) => total + wireNumber(tool[field]), 0))
  return toolProgressText(t, bytes, {
    tool: tools[0].tool,
    filesFound: sum('filesFound'),
    filesCommitted: sum('filesCommitted'),
    bytesCommitted: sum('bytesCommitted'),
    newRoots: sum('newRoots'),
    updatedRoots: sum('updatedRoots'),
    newChildren: sum('newChildren'),
  })
}

export function taskName(t: Translator, task: Pick<KindTask, 'trigger'>) {
  return t(
    task.trigger === 'enable'
      ? 'agentTasks.names.firstSave'
      : 'agentTasks.names.backup',
  )
}

const availabilityKeys: Record<string, MessageKey> = {
  available: 'agentTasks.availability.available',
  disabled: 'agentTasks.availability.disabled',
  stale: 'agentTasks.availability.stale',
  unobserved: 'agentTasks.availability.unobserved',
  partial: 'agentTasks.availability.partial',
  'root-missing': 'agentTasks.availability.rootMissing',
  'root-unreadable': 'agentTasks.availability.rootUnreadable',
  'root-changed': 'agentTasks.availability.rootChanged',
  'unknown-format': 'agentTasks.availability.unknownFormat',
  changing: 'agentTasks.availability.changing',
  unreadable: 'agentTasks.availability.unreadable',
  'destination-unavailable': 'agentTasks.availability.destination',
}

/** How a folder or a tool fared, as a sentence. */
export function availabilityText(
  t: Translator,
  availability: SourceAvailability,
) {
  const key = availabilityKeys[availability]
  return key
    ? t(key)
    : t('agentTasks.availability.other', { code: availability })
}

/** Outcomes of files inside a folder that was read, worst first. */
const FILE_OUTCOMES: SourceAvailability[] = [
  'unreadable',
  'unknown-format',
  'changing',
]

/**
 * How a tool fared in one run, as sentences. When its folders ended
 * differently, it says how many folders weren't read (the folder list says
 * why) and what happened to files in the ones that were, instead of only
 * that some were read and some weren't.
 */
export function toolOutcomeLines(
  t: Translator,
  tool: Pick<RunTool, 'availability' | 'rootOutcomes'>,
) {
  const outcomes = Object.entries(tool.rootOutcomes ?? {})
    .map(([state, n]) => [state, wireNumber(n)] as const)
    .filter(([, n]) => n > 0)
  if (tool.availability !== 'partial' || outcomes.length < 2)
    return [availabilityText(t, tool.availability)]
  const total = outcomes.reduce((sum, [, n]) => sum + n, 0)
  const missed = outcomes
    .filter(
      ([state]) => state !== 'available' && !FILE_OUTCOMES.includes(state),
    )
    .reduce((sum, [, n]) => sum + n, 0)
  const lines = FILE_OUTCOMES.filter((state) =>
    outcomes.some(([s]) => s === state),
  ).map((state) => availabilityText(t, state))
  if (missed > 0)
    lines.unshift(t('agentBackup.run.foldersMissed', { count: missed, total }))
  return lines
}

/**
 * Outcomes that are a problem to look at: something chosen was not saved.
 * Files kept as they are because their format is not read yet, and files
 * read again next time because they were being written, are not: what was
 * there is saved, and the run left notes about it.
 */
export function isProblem(availability: SourceAvailability) {
  return ![
    'available',
    'disabled',
    'stale',
    'unknown-format',
    'changing',
    'unobserved',
  ].includes(availability)
}

/**
 * Something a run could not save, as a sentence. Since notes are counted
 * apart (`counted`), every warning is data that was not saved, so a code
 * this build has no words for says just that. Runs recorded before then
 * listed reading conditions of saved files here too; those keep the words
 * they had, and an unknown code there is only "a note".
 */
export function warningKey(code: string, counted = true): MessageKey {
  if (code === 'root-missing') return 'agentTasks.warnings.missing'
  // Devin keeps every conversation in one database: a database PathKeep
  // can't read yet adds nothing new (unlike a file kept as it is), and
  // conversations kept as folders aren't read. Before the generic
  // `unsupported`, which says the file is saved as it is.
  if (code === 'devin-unsupported-folder-store')
    return 'agentTasks.warnings.devinFolders'
  if (code.startsWith('devin-unsupported-'))
    return 'agentTasks.warnings.devinDatabase'
  if (code === 'invalid_session_id') return 'agentTasks.warnings.sessionSkipped'
  if (code === 'claude-unknown-store')
    return 'agentTasks.warnings.claudeUnknownStore'
  if (code === 'root-changed' || code === 'root_changed')
    return 'agentTasks.warnings.changed'
  if (code === 'destination-unavailable')
    return 'agentTasks.warnings.destination'
  if (code === 'archive-publication-failed')
    return 'agentTasks.warnings.writeFailed'
  if (code === 'pi-local-output-limit') return 'agentTasks.warnings.outputLimit'
  if (code === 'authority_unavailable')
    return 'agentTasks.warnings.attachmentUnreadable'
  if (/layout-unrecognized|layout_unrecognized/.test(code))
    return 'agentTasks.warnings.layout'
  if (/depth/.test(code)) return 'agentTasks.warnings.tooDeep'
  if (/non_utf8_path|non-utf8-path|unrepresentable/.test(code))
    return 'agentTasks.warnings.badName'
  if (/^git_/.test(code)) return 'agentTasks.warnings.git'
  if (code === 'attachment_not_retained')
    return 'agentTasks.warnings.attachment'
  if (code === 'source-path-outside-root') return 'agentTasks.warnings.skipped'
  if (counted)
    return /unreadable|unavailable|io_error|not_directory|not-directory|not-regular|enumeration-failed|discovery_failed|root-invalid/.test(
      code,
    )
      ? 'agentTasks.warnings.unreadable'
      : 'agentTasks.warnings.unsaved'
  if (
    /unsupported|unrecognized|format-limited|unknown-required|session_metadata_unavailable/.test(
      code,
    )
  )
    return 'agentTasks.warnings.format'
  if (
    /source_changed_during_capture|first_record_in_progress|generation-changed|unterminated-tail/.test(
      code,
    )
  )
    return 'agentTasks.warnings.writing'
  if (/unreadable|io_error|unavailable/.test(code))
    return 'agentTasks.warnings.unreadable'
  if (/malformed|invalid/.test(code)) return 'agentTasks.warnings.damaged'
  if (/symlink|special-file/.test(code)) return 'agentTasks.warnings.skipped'
  return 'agentTasks.warnings.other'
}

/**
 * Something a run could not save, as a sentence: an attachment it points
 * to that is gone reads differently from one it could not read.
 */
export function warningText(
  t: Translator,
  warning: { code: string; detail?: string | null },
  counted: boolean,
) {
  if (warning.code === 'attachment_not_retained') {
    if (warning.detail === 'missing')
      return t('agentTasks.warnings.attachmentMissing')
    if (warning.detail === 'authority_unavailable')
      return t('agentTasks.warnings.attachmentUnreadable')
    if (warning.detail === 'damaged')
      return t('agentTasks.warnings.attachmentDamaged')
  }
  return t(warningKey(warning.code, counted))
}

const deferredSubjects: Record<DeferredCapture['subject'], MessageKey> = {
  file: 'agentTasks.deferred.file',
  attachment: 'agentTasks.deferred.attachment',
  lineage: 'agentTasks.deferred.lineage',
}

/**
 * Something left for the next backup because it kept changing: what it was
 * (the file itself, an attachment, or the conversation it continues) and
 * whether the archive still has an earlier copy of it.
 */
export function deferredText(
  t: Translator,
  item: Pick<DeferredCapture, 'subject' | 'earlierCopyKept'>,
) {
  return [
    t(deferredSubjects[item.subject] ?? 'agentTasks.deferred.file'),
    t(
      item.earlierCopyKept
        ? 'agentTasks.deferred.kept'
        : 'agentTasks.deferred.notSaved',
    ),
  ].join(t('agentTasks.finished.sentenceJoin'))
}

/** Note codes a person reads the same way, from every code the capture emits. */
const NOTE_GROUPS: [RegExp, MessageKey][] = [
  [/^empty_transcript$/, 'agentTasks.notes.empty'],
  // A project's repository facts, which a backup reads on the side: the
  // conversation is saved without them. Before `symlink`, which a git
  // symlink also matches but reads the same as any skipped link.
  [/^git_not_permitted$/, 'agentTasks.notes.gitNotPermitted'],
  [/^git_(unreadable|file_too_large)$/, 'agentTasks.notes.git'],
  // A file's own details from the file system, not a session's.
  [/^source_metadata_unavailable$/, 'agentTasks.notes.other'],
  [
    /^(source_changed_during_capture|first_record_in_progress|incomplete_tail|source_changed)$|generation-changed|unterminated-tail/,
    'agentTasks.notes.writing',
  ],
  [/^source_decompression_failed$/, 'agentTasks.notes.compressed'],
  // Saved as it is; no update of PathKeep would make it readable.
  [/^tool_encrypted_body$/, 'agentTasks.notes.encrypted'],
  [
    /unsupported|format-limited|^session_metadata_unavailable$/,
    'agentTasks.notes.format',
  ],
  [/unrecognized|unknown-required-event/, 'agentTasks.notes.unknownRecords'],
  [
    /metadata|missing_native|missing_history_array|header|entry-identity|^invalid_workspace_dirs$/,
    'agentTasks.notes.details',
  ],
  [
    /malformed|non_object_record|invalid_utf8|record_too_large|byte_limit|incomplete_document|unexpected_json_shape|record-invalid|sequence-invalid|source_interpretation_failed/,
    'agentTasks.notes.damaged',
  ],
  [
    /symlink|special-file|non_regular_file|not_regular_file/,
    'agentTasks.notes.skipped',
  ],
  [
    /attachment|reference-budget|reference-limit|spill-coverage/,
    'agentTasks.notes.attachment',
  ],
  [
    /lineage|mixed-origins|multiple-session-ids|legacy-derived-identity|ambiguous-generation/,
    'agentTasks.notes.lineage',
  ],
]

/** What a note's code means, without its file's particulars. */
export function noteKey(code: string): MessageKey {
  return (
    NOTE_GROUPS.find(([pattern]) => pattern.test(code))?.[1] ??
    'agentTasks.notes.other'
  )
}

/** One note as a sentence; a format version the parser recognised is named. */
export function noteText(
  t: Translator,
  note: { code: string; detail?: string | null },
) {
  const key = noteKey(note.code)
  if (note.code === 'attachment_not_retained') {
    if (note.detail === 'missing')
      return t('agentTasks.notes.attachmentMissing')
    if (note.detail === 'outside_roots')
      return t('agentTasks.notes.attachmentOutside')
  }
  if (
    key === 'agentTasks.notes.format' &&
    note.detail &&
    /^\d+$/.test(note.detail)
  )
    return t('agentTasks.notes.formatVersion', { version: note.detail })
  return t(key)
}

/** A format version of a tool, or files of it, this PathKeep cannot read yet. */
export function formatNoticeText(t: Translator, notice: FormatNotice) {
  if (notice.version === null)
    return t('agentTasks.formatNoticeUnversioned', {
      tool: t(toolName(notice.tool)),
    })
  return t('agentTasks.formatNotice', {
    tool: t(toolName(notice.tool)),
    version: notice.version,
  })
}

/** What a conversation run did: new, updated, subagents; or nothing new. */
export function runSummaryText(
  t: Translator,
  summary: AgentRunSummary,
  separator: string,
) {
  const parts: string[] = []
  const added = wireNumber(summary.newRoots)
  const updated = wireNumber(summary.updatedRoots)
  const children = wireNumber(summary.newChildren)
  if (added > 0)
    parts.push(t('agentTasks.finished.newConversations', { count: added }))
  if (updated > 0)
    parts.push(t('agentTasks.finished.updated', { count: updated }))
  if (children > 0)
    parts.push(t('agentTasks.finished.newSubagents', { count: children }))
  return parts.length === 0
    ? t('agentTasks.finished.nothingNew')
    : t('agentTasks.finished.list', { items: parts.join(separator) })
}

/** Why a task ended the way it did, when the backend says. */
export function taskReasonText(t: Translator, reason: string | undefined) {
  if (!reason) return null
  if (reason === 'cancelled') return t('agentTasks.reasons.cancelled')
  if (reason === 'owner-restarted')
    return t('agentTasks.reasons.ownerRestarted')
  if (reason === 'terminal-publication-failed')
    return t('agentTasks.reasons.terminalPublication')
  // The source files are saved before any reader work, so only lists lag.
  if (reason === 'reader_rebuild_required')
    return t('agentTasks.reasons.readerRebuild')
  return t('agentTasks.reasons.other', { code: reason })
}

/** How long a run took, as the browsing page says it. */
export function runTook(t: Translator, durationMs: number | undefined) {
  if (durationMs === undefined) return null
  const seconds = durationMs / 1000
  if (seconds < 60)
    return t('backup.runs.seconds', { value: seconds.toFixed(1) })
  return t('backup.runs.minutes', {
    minutes: Math.floor(seconds / 60),
    seconds: Math.round(seconds % 60),
  })
}

const archiveWork: Record<string, MessageKey> = {
  doctor: 'agentBackup.runs.archive.doctor',
  retention_prune: 'agentBackup.runs.archive.retention_prune',
  rekey: 'agentBackup.runs.archive.rekey',
  archive_restore: 'agentBackup.runs.archive.archive_restore',
}

/** What a run did, in this space's terms: the run list and ⌘K. */
export function runLine(t: Translator, run: ArchiveRun) {
  if (run.scope !== 'agent-history')
    return t(archiveWork[run.operation] ?? 'agentBackup.runs.archive.other')
  if (run.result === 'running') return t('agentBackup.runs.result.running')
  if (run.result === 'failed') return t('agentBackup.runs.result.failed')
  const did =
    'newRoots' in run.summary
      ? runSummaryText(t, run.summary, t('dataKinds.listSeparator'))
      : ''
  return run.result === 'interrupted'
    ? `${t('agentBackup.runs.result.interrupted')} · ${did}`
    : did
}
