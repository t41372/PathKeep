/**
 * Turns the scheduler's copy keys (`schedule.verifyMacosLoaded`) into text in
 * the user's language. Keys the catalog does not know yet return null, so
 * the caller can fall back to the raw evidence instead of showing a key.
 *
 * A scheduled wake backs up each kind of data on its own, so a problem with
 * the last automatic backup can belong to one kind (`ScheduleIssue.kind`):
 * then the problem names that kind, and the words that only fit browsing
 * history are said for Agent conversations in their own terms. What one
 * kind's part of a wake came to is `kindResultText`.
 */
import type { DataKindId } from '@/lib/backend-client/data-kinds'
import { messages, type MessageKey, type Translator } from '@/lib/i18n'
import type { ScheduleIssue, ScheduledKindResult } from '@/lib/types'

const known = messages.en.backupSchedule.backend
type BackendKey = keyof typeof known

export function scheduleCopy(
  t: Translator,
  key: string | null | undefined,
): string | null {
  if (!key?.startsWith('schedule.')) return null
  const suffix = key.slice('schedule.'.length)
  if (!(suffix in known)) return null
  return t(`backupSchedule.backend.${suffix as BackendKey}` as MessageKey)
}

/** A kind's name, as the space switcher says it. */
export function kindName(t: Translator, kind: DataKindId) {
  return t(kind === 'browsing' ? 'spaces.browsing.name' : 'spaces.agent.name')
}

/** The issues about the last automatic backup that a kind can have alone. */
const kindIssues: Record<string, 'incomplete' | 'failed' | 'interrupted'> = {
  'latest-attempt-incomplete': 'incomplete',
  'latest-attempt-failed': 'failed',
  'worker-interrupted': 'interrupted',
}

export interface ScheduleIssueText {
  title: string | null
  detail: string | null
  consequence: string | null
}

/**
 * A scheduler problem in the user's language. One that belongs to a kind
 * names it; one without a kind (an attempt recorded before kinds were, or
 * a problem of the scheduler itself) reads as the backend's keys say.
 */
export function scheduleIssueText(
  t: Translator,
  issue: ScheduleIssue,
): ScheduleIssueText {
  const text: ScheduleIssueText = {
    title: scheduleCopy(t, issue.titleKey),
    detail: scheduleCopy(t, issue.detailKey),
    consequence: scheduleCopy(t, issue.consequenceKey),
  }
  const which = kindIssues[issue.code]
  if (!issue.kind || !which) return text
  const kind = issue.kind === 'browsing' ? 'browsing' : 'agent'
  text.title = t(`backupSchedule.kindIssue.${kind}.${which}`)
  // The backend's words for these two speak of browsers and history.
  if (kind === 'agent' && which === 'incomplete')
    text.detail = t('backupSchedule.kindIssue.agent.incompleteDetail')
  if (kind === 'agent' && which === 'failed')
    text.consequence = t('backupSchedule.kindIssue.agent.failedConsequence')
  return text
}

/**
 * What one kind's part of a scheduled wake came to. Another request that
 * was already backing the kind up is not a failure, and a kind that is off
 * or paused was not due; each is said as such.
 */
export function kindResultText(t: Translator, result: ScheduledKindResult) {
  if (result.reasonCode === 'already-running')
    return t('backupSchedule.verify.kindResult.alreadyRunning')
  if (result.reasonCode === 'kind-off')
    return t('backupSchedule.verify.kindResult.off')
  if (result.reasonCode === 'kind-paused')
    return t('backupSchedule.verify.kindResult.paused')
  switch (result.outcome) {
    case 'skipped':
      return result.reasonCode === 'not-due'
        ? t('backupSchedule.verify.attempt.skipped')
        : t('backupSchedule.verify.kindResult.skipped')
    case 'running':
    case 'success':
    case 'partial':
    case 'deferred':
    case 'failed':
    case 'interrupted':
      return t(`backupSchedule.verify.attempt.${result.outcome}`)
    default:
      return String(result.outcome)
  }
}
