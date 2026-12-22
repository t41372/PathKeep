/**
 * What the background tasks page and the rail say about fetching page
 * summaries. The backend gives the whole queue as one task, whatever the
 * number of pages, and keeps it running while it waits before asking a site
 * again (user 2026-12-21: a thousand rows that all read the same, under a
 * page that said nothing was running).
 *
 * Not responsible for: the row itself (`task-row.tsx`), or the status row
 * under "Queues and data" (`settings/background/online-work-rows.tsx`).
 */
import type { PageSummaryTask } from '@/lib/backend-client/background-tasks'
import type { Formatters, Translator } from '@/lib/i18n'

/** What is left, what today brought, and when the next page can be asked for. */
export function pageSummaryDetail(
  t: Translator,
  format: Formatters,
  { pages, nextAttemptAt, waitingFor }: PageSummaryTask,
): (string | null)[] {
  return [
    pages.left > 0 ? t('tasks.summaries.left', { count: pages.left }) : null,
    t('tasks.summaries.summarized', { count: pages.summarized }),
    pages.unavailable > 0
      ? t('tasks.summaries.unavailable', { count: pages.unavailable })
      : null,
    nextAttemptAt === null
      ? null
      : t(
          waitingFor === 'connection'
            ? 'tasks.summaries.noConnection'
            : 'tasks.summaries.nextAttempt',
          { time: format.time(nextAttemptAt) },
        ),
  ]
}
