/**
 * Which recorded codes are warnings (something was skipped or failed) and
 * which are notes (side work that went fine, or what an undo or restore of an
 * import did), and the fix each one points to. Runs and imports record the
 * same kind of entries. Kept apart from the sentences so the shell's backup
 * toast can count warnings without loading the Backup screen's code.
 */
import type { BackupReport, BackupWarning } from '@/lib/types'

export type RunAction =
  'full-disk-access' | 'ai-settings' | 'background-settings'

export interface Rule {
  action?: RunAction
  /**
   * A chosen browser the backup didn't save, or not all of: what makes a
   * backup incomplete. The other warnings are about work that followed it
   * (link previews, the semantic index) or about single rows.
   */
  missed?: true
  /** Raw text shown under the sentence, for codes whose detail is evidence. */
  evidence?: 'diagnostic' | 'message'
}

export const WARNINGS = {
  'safari-full-disk-access-skip': { action: 'full-disk-access', missed: true },
  'profile-history-unreadable-skip': { evidence: 'diagnostic', missed: true },
  'profile-not-detected-skip': { missed: true },
  // A backup's per-profile outcome codes (`ProfileOutcome`); the older codes
  // above stay for runs recorded before them.
  'source-profile-not-discovered': { missed: true },
  'source-unreadable': { evidence: 'diagnostic', missed: true },
  'source-permission-denied': {
    action: 'full-disk-access',
    evidence: 'diagnostic',
    missed: true,
  },
  'source-read-failed': { evidence: 'diagnostic', missed: true },
  'source-stream-failed': { evidence: 'diagnostic', missed: true },
  'source-favicons-unavailable': { evidence: 'diagnostic' },
  'staging-fallback-recovered-copy': { evidence: 'diagnostic' },
  'staging-fallback-repaired-copy': { evidence: 'diagnostic' },
  'git-history-skipped': { evidence: 'diagnostic' },
  'intelligence-refresh-failed': { evidence: 'diagnostic' },
  'ai-autoindex-enqueue-failed': { evidence: 'diagnostic' },
  'ai-autoindex-provider-not-ready': {
    action: 'ai-settings',
    evidence: 'diagnostic',
  },
  'enrichment-reoffer-failed': { evidence: 'message' },
  'og-refetch-failed': { evidence: 'diagnostic' },
  'og-prefetch-failed': { evidence: 'diagnostic' },
  'og-cleanup-failed': { evidence: 'diagnostic' },
  // The work is saved; the diagnostic says which record could not be written.
  'review-record-failed': { evidence: 'diagnostic' },
  'skipped-missing-timestamp': {},
  'skipped-missing-url': {},
  // Google left the history out of the export: no count, said once.
  'takeout-data-withheld': {},
  // A file not listed newest first: same-instant visits may have merged. Said per file.
  'takeout-out-of-order': {},
  'browser-skipped-missing-url-row': {},
  // The message names the file; the diagnostic only has the parser's error.
  'parse-failed': { evidence: 'message' },
  'no-importable-files': {},
} as const satisfies Record<string, Rule>

export const NOTES = {
  'source-ids-reset': {},
  // Rows the browser cannot show either: their page row is gone.
  'source-visits-without-page': {},
  'profile-search-terms-captured': {},
  'og-prefetch-summary': {},
  'og-refetch-summary': {},
  'og-cleanup-summary': {},
  'ai-autoindex-queued-while-paused': { action: 'background-settings' },
  // Written to an import's record by each undo and restore of it.
  'batch-reverted': {},
  'batch-restored': {},
} as const satisfies Record<string, Rule>

type WarningCode = keyof typeof WARNINGS
type NoteCode = keyof typeof NOTES

/** Codes the Takeout parser crate reports, prefixed by the import flow. */
export const PARSER_PREFIX = 'parser-'

export function isWarning(code: string): code is WarningCode {
  return Object.hasOwn(WARNINGS, code)
}

export function isNote(code: string): code is NoteCode {
  return Object.hasOwn(NOTES, code)
}

/** What a run, a backup report or an import recorded, coded or not. */
export interface Recorded {
  warnings: string[]
  warningDetails?: BackupWarning[]
  /**
   * A Takeout import's records left out, per reason, for the whole import.
   * Imports recorded before these totals have only the entries per file.
   */
  skippedByReason?: Partial<Record<string, number>>
}

/** Said once for an import, however many of its files recorded it. */
const ONCE_PER_IMPORT = new Set(['takeout-data-withheld'])

/**
 * The recorded entries, coded or not. Every entry is written as a sentence
 * and, since codes exist, as a coded entry with the same sentence. Entries
 * from before then only have the sentence, and an import from then that was
 * undone or restored later has both kinds, so each sentence without a coded
 * twin is shown as it is, before the coded ones (it is older).
 *
 * An import with totals per reason says each reason once, with its total, in
 * place of the entry each file recorded for it.
 */
export function entriesOf(recorded: Recorded): BackupWarning[] {
  const coded = recorded.warningDetails ?? []
  const said = new Set(coded.map((entry) => entry.message))
  // A reason this version has no sentence for keeps its entries per file.
  const totals = Object.entries(recorded.skippedByReason ?? {}).flatMap(
    ([code, count]) =>
      count && isWarning(code) ? [{ code, message: '', count }] : [],
  )
  const counted = new Set<string>(totals.map((entry) => entry.code))
  const once = new Set<string>()
  return [
    ...recorded.warnings
      .filter((message) => !said.has(message))
      .map((message) => ({ code: '', message })),
    ...totals,
    ...coded.filter((entry) => {
      if (counted.has(entry.code)) return false
      if (!ONCE_PER_IMPORT.has(entry.code)) return true
      if (once.has(entry.code)) return false
      once.add(entry.code)
      return true
    }),
  ]
}

/**
 * Whether the backup skipped Safari because PathKeep may not read its history
 * (macOS Full Disk Access). Read from the profile's outcome, never from text.
 */
export function skippedSafariForFullDiskAccess(report: BackupReport) {
  return report.profiles.some(
    (profile) =>
      profile.profileId.startsWith('safari:') &&
      profile.outcome.status === 'unavailable' &&
      profile.outcome.code === 'source-permission-denied',
  )
}

/** A profile the backup could not read, other than Safari waiting for Full Disk Access. */
export function leftOutOtherThanSafari(report: BackupReport) {
  return report.profiles.some(
    (profile) =>
      profile.outcome.status !== 'complete' &&
      !(
        profile.profileId.startsWith('safari:') &&
        profile.outcome.code === 'source-permission-denied'
      ),
  )
}

/** How many entries are warnings, for the toast when a backup finishes. */
export function countRunWarnings(recorded: Recorded) {
  return entriesOf(recorded).filter((warning) => !isNote(warning.code)).length
}
