/**
 * What a run or an import recorded besides its counts, as sentences in the
 * user's language.
 *
 * Backups, imports and post-backup work record coded entries; this module
 * turns each into one sentence, sorted into warnings and notes by
 * `run-codes.ts`. A code it does
 * not know, or an entry from before codes existed, still shows: a translated
 * lead-in with the recorded English text under it, because that text is all
 * the evidence there is.
 *
 * Not responsible for loading the run or the import (`run-sheet.tsx`,
 * `imports-card.tsx`, `import-card.tsx`) or drawing the entries
 * (`run-warnings.tsx`).
 */
import { useMemo } from 'react'
import { useSourceStats } from '@/features/home/queries'
import { useFormat, useI18n, type Translator } from '@/lib/i18n'
import { useSnapshot } from '@/lib/queries/app'
import type { BackupWarning } from '@/lib/types'
import {
  entriesOf,
  isNote,
  isWarning,
  NOTES,
  PARSER_PREFIX,
  WARNINGS,
  type Recorded,
  type Rule,
  type RunAction,
} from './run-codes'

export interface RunEntry {
  text: string
  evidence?: string
  action?: RunAction
  /** The recorded code; empty for a sentence from before codes. */
  code: string
  /** The browser it is about, when it is about one. */
  profileId?: string | null
  /** A chosen browser the backup didn't save, or not all of (`Rule.missed`). */
  missed: boolean
}

export interface RunEntries {
  warnings: RunEntry[]
  notes: RunEntry[]
}

/** Of recorded text on one line: an error can be a long chain of causes. */
const LINE = 200

/** Recorded text short enough for one line of a row or an alert. */
export function clipRecorded(text: string) {
  return text.length > LINE ? `${text.slice(0, LINE)}…` : text
}

/**
 * An entry where there is one line for it (a task's row, a Home alert). A
 * code this module has no sentence for shows a lead-in, which alone says
 * nothing, so the recorded text follows it.
 */
export function entryLine(entry: RunEntry) {
  return isWarning(entry.code) || isNote(entry.code) || !entry.evidence
    ? entry.text
    : `${entry.text} ${clipRecorded(entry.evidence)}`
}

/**
 * What a run that didn't finish says for itself, most telling first: the
 * error it stopped on, then the browsers it didn't save. One that names
 * neither says what else it recorded.
 */
export function unfinishedReasons(
  warnings: RunEntry[],
  error: string | null | undefined,
) {
  const missed = warnings.filter((entry) => entry.missed)
  return [
    ...(error ? [clipRecorded(error)] : []),
    ...(missed.length > 0 || error ? missed : warnings).map(entryLine),
  ]
}

function evidenceOf(warning: BackupWarning, rule: Rule) {
  if (rule.evidence === 'message') return warning.message
  if (rule.evidence === 'diagnostic') return warning.diagnostic ?? undefined
  return undefined
}

/** Sorts a run's entries into warnings and notes, each as one sentence. */
function describeRunEntries(
  entries: BackupWarning[],
  t: Translator,
  values: (warning: BackupWarning) => Record<string, string | number>,
): RunEntries {
  const described: RunEntries = { warnings: [], notes: [] }
  for (const warning of entries) {
    const params = values(warning)
    const which = {
      code: warning.code,
      profileId: warning.profileId,
      missed: false,
    }
    if (isNote(warning.code)) {
      const rule: Rule = NOTES[warning.code]
      described.notes.push({
        ...which,
        text: t(`backupRuns.notes.${warning.code}`, params),
        evidence: evidenceOf(warning, rule),
        action: rule.action,
      })
    } else if (isWarning(warning.code)) {
      const rule: Rule = WARNINGS[warning.code]
      described.warnings.push({
        ...which,
        missed: rule.missed === true,
        text: t(`backupRuns.warnings.${warning.code}`, params),
        evidence: evidenceOf(warning, rule),
        action: rule.action,
      })
    } else if (warning.code.startsWith(PARSER_PREFIX)) {
      described.warnings.push({
        ...which,
        text: t('backupRuns.warnings.parser'),
        evidence: warning.diagnostic ?? warning.message,
      })
    } else {
      described.warnings.push({
        ...which,
        text: t('backupRuns.warnings.other'),
        evidence: warning.message,
      })
    }
  }
  return described
}

/** `{profile}` as the Sources card writes it, even for a profile now gone. */
function useProfileName() {
  const snapshot = useSnapshot()
  const stats = useSourceStats()
  return useMemo(() => {
    const names = new Map<string, string>()
    for (const stat of stats.data ?? [])
      names.set(stat.profileId, `${stat.browserName} ${stat.profileName}`)
    for (const profile of snapshot.browserProfiles)
      names.set(
        profile.profileId,
        `${profile.browserName} ${profile.profileName}`,
      )
    return (profileId: string | null | undefined) =>
      profileId ? (names.get(profileId) ?? profileId) : ''
  }, [stats.data, snapshot.browserProfiles])
}

const SKIP_NONE: readonly string[] = []

/**
 * The warnings and notes a run or an import recorded, ready to render.
 * `skip` leaves out codes whose meaning the surrounding screen already says.
 */
export function useRecordedEntries(
  { warnings, warningDetails, skippedByReason }: Recorded,
  skip: readonly string[] = SKIP_NONE,
): RunEntries {
  const { t } = useI18n()
  const format = useFormat()
  const profileName = useProfileName()
  return useMemo(
    () =>
      describeRunEntries(
        entriesOf({ warnings, warningDetails, skippedByReason }).filter(
          (warning) => !skip.includes(warning.code),
        ),
        t,
        (warning) => ({
          profile: profileName(warning.profileId),
          count: warning.count ?? 0,
          succeeded: warning.succeeded ?? 0,
          bytes: format.bytes(warning.bytes ?? 0),
        }),
      ),
    [warnings, warningDetails, skippedByReason, skip, t, format, profileName],
  )
}
