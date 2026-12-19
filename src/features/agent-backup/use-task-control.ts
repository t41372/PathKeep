/**
 * Cancel, try again or dismiss a conversation backup, or put away one of
 * its format notices, from wherever it is shown (the rail's task list,
 * the background tasks page, the save step, a run's details).
 *
 * Responsibilities: one action at a time (the others wait, as the spec
 * asks); sending the task's newest `snapshotToken`, which changes with every
 * phase and every action, and sending once more with a fresh one when the
 * backend says it changed meanwhile; keeping the task the backend answered
 * with in every cached copy, so the next action has its token; saying what
 * happened when an action could not be done; and when a retry needs the
 * folders looked at again, opening that review (`use-open-review.ts`).
 * Putting a task away from the background tasks page's "Needs a look"
 * (`putAwayTask`) waits for nothing else: the page hides the row at once.
 * Not responsible for: which actions a task offers (the backend's `actions`).
 */
import { useState } from 'react'
import { toast } from 'sonner'
import {
  agentBackupClient,
  type ControlResult,
  type FormatNotice,
  type KindTask,
  type TaskAction,
} from '@/lib/backend-client/agent-backup'
import { dataKindsErrorCode } from '@/lib/backend-client/data-kinds'
import { describeError } from '@/lib/errors'
import { useI18n, type Translator } from '@/lib/i18n'
import { queryClient, queryKeys } from '@/lib/query'
import {
  cachedTask,
  refetchAfterBackup,
  rememberTask,
} from '@/lib/queries/agent-backup'
import { useOpenReview } from './use-open-review'

/** The task as the backend sees it now: the cached copy after the lists are read again. */
async function freshTask(task: KindTask) {
  await Promise.all([
    queryClient.refetchQueries({ queryKey: queryKeys.kindTasks }),
    queryClient.refetchQueries({
      queryKey: queryKeys.archiveRun(task.runRef),
    }),
  ])
  return cachedTask(task.taskId)
}

/**
 * Sends an action with the task's newest token, and once more with a fresh
 * one when the backend says the task changed meanwhile; `null` when the
 * fresh task no longer offers the action.
 */
async function sendFresh(
  task: KindTask,
  action: TaskAction,
  notice?: FormatNotice,
): Promise<ControlResult | null> {
  const latest = cachedTask(task.taskId) ?? task
  const control = (token: string) =>
    agentBackupClient.control(
      task.taskId,
      action,
      token,
      crypto.randomUUID(),
      notice,
    )
  try {
    return await control(latest.snapshotToken)
  } catch (error) {
    if (dataKindsErrorCode(error) !== 'policy-changed') throw error
    // It moved to another phase between the read and the press.
    const fresh = await freshTask(task)
    if (!fresh?.actions.includes(action)) return null
    return control(fresh.snapshotToken)
  }
}

/** Says why an action could not be done. */
export function toastControlError(t: Translator, error: unknown) {
  switch (dataKindsErrorCode(error)) {
    case 'operation-finishing':
      toast(t('agentTasks.control.finishing'))
      break
    case 'archive-busy':
      toast(t('agentTasks.control.busy'))
      break
    case 'task-action-unavailable':
    case 'policy-changed':
      toast(t('agentTasks.control.changed'))
      break
    case 'lock-required':
      // The lock screen is already on its way.
      break
    default:
      toast.error(t('agentTasks.control.failed'), {
        description: describeError(error, 'control_background_task'),
      })
  }
}

/**
 * Takes a task out of "Needs a look": dismisses it when it offers that, and
 * puts away each of its format notices. Throws what the backend refused.
 */
export async function putAwayTask(task: KindTask) {
  // A step the task no longer offers is skipped; the ones after still go.
  const step = async (
    current: KindTask,
    action: TaskAction,
    notice?: FormatNotice,
  ) => {
    const reply = await sendFresh(current, action, notice)
    if (reply) rememberTask(reply.task)
    return reply?.task ?? cachedTask(task.taskId)
  }
  let current: KindTask | undefined = task
  if (task.actions.includes('dismiss')) current = await step(task, 'dismiss')
  for (const notice of task.formatNotices ?? []) {
    if (!current) break
    current = await step(current, 'dismiss-notice', notice)
  }
  refetchAfterBackup(task.runRef)
}

/** What `busy` holds while an action is on its way. */
export function actionKey(
  task: Pick<KindTask, 'taskId'>,
  action: TaskAction,
  notice?: FormatNotice,
) {
  return [task.taskId, action, notice?.tool, notice?.version]
    .filter(Boolean)
    .join(':')
}

export function useTaskControl() {
  const { t } = useI18n()
  const openReview = useOpenReview()
  const [busy, setBusy] = useState<string | null>(null)

  const send = async (
    task: KindTask,
    action: TaskAction,
    notice?: FormatNotice,
  ): Promise<ControlResult | null> => {
    if (busy !== null) return null
    setBusy(actionKey(task, action, notice))
    try {
      const result = await sendFresh(task, action, notice)
      if (!result) {
        toast(t('agentTasks.control.changed'))
        return null
      }
      // The original task answers with its new token; a retry's new task
      // arrives with the lists.
      if (!result.replacementTaskId) rememberTask(result.task)
      if (result.previewRequired) await openReview()
      refetchAfterBackup(task.runRef)
      return result
    } catch (error) {
      toastControlError(t, error)
      refetchAfterBackup(task.runRef)
      return null
    } finally {
      setBusy(null)
    }
  }

  return {
    /** `actionKey(…)` of the action on its way. */
    busy,
    send,
  }
}
