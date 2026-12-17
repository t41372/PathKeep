/**
 * The entries of one conversation backup's details: what it could not save
 * (warnings), what it left for the next backup because it kept changing
 * (deferred), and the notes it left on files it did save, with how often
 * each reason came up over the whole run. Each entry is in plain words,
 * with its tool, its file and its code for anyone who needs to look
 * further. Format notices are `format-notice-card.tsx`.
 *
 * Not responsible for: which entries a run has or paging them
 * (`agent-run-sheet.tsx`).
 */
import type {
  DeferredCapture,
  RunNote,
  RunReasonGroup,
  RunWarning,
} from '@/lib/backend-client/agent-backup'
import { useFormat, useI18n } from '@/lib/i18n'
import { wireNumber } from '@/lib/queries/agent-backup'
import { toolName } from '@/features/data-kinds/tools'
import { deferredText, noteText, warningText } from './words'

const OMITTED = new Set(['diagnostics_omitted', 'capture_warnings_omitted'])

function Entry({
  text,
  tool,
  path,
  code,
  isNew = false,
}: {
  text: string
  tool: RunWarning['tool']
  path: string | null
  code: string
  isNew?: boolean
}) {
  const { t } = useI18n()
  return (
    <li
      data-code={code}
      className="flex flex-col gap-0.5 rounded-lg bg-muted px-3 py-2 text-[13px]"
    >
      <span>
        {tool
          ? t('agentTasks.warnings.tool', { tool: t(toolName(tool)), text })
          : text}
        {isNew && (
          <span className="ml-1.5 rounded bg-background px-1 text-[10.5px] text-muted-foreground">
            {t('agentTasks.notes.isNew')}
          </span>
        )}
      </span>
      {path && (
        <span className="font-mono text-[11px] [overflow-wrap:anywhere] text-muted-foreground">
          {path}
        </span>
      )}
      <span className="font-mono text-[10.5px] text-muted-foreground/80">
        {code}
      </span>
    </li>
  )
}

/**
 * Something the run did not save. `counted`: the run is recent enough to
 * keep notes apart, so an unknown code here means data was not saved.
 */
export function WarningEntry({
  warning,
  counted,
}: {
  warning: RunWarning
  counted: boolean
}) {
  const { t } = useI18n()
  const text = OMITTED.has(warning.code)
    ? t('agentTasks.warnings.omitted', { count: Number(warning.detail) || 1 })
    : warningText(t, warning, counted)
  return (
    <Entry
      text={text}
      tool={warning.tool}
      path={warning.path}
      code={warning.code}
    />
  )
}

/**
 * Something that kept changing while the run read it, also on its one try
 * at the end of its folder: what it was, and whether an earlier copy of it
 * is in the archive. A file names its path; an attachment or the
 * conversation a file continues comes without one.
 */
export function DeferredEntry({ item }: { item: DeferredCapture }) {
  const { t } = useI18n()
  return (
    <Entry
      text={deferredText(t, item)}
      tool={item.tool}
      path={item.path}
      code={item.code}
    />
  )
}

/** A condition of a file the run saved. */
export function NoteEntry({ note }: { note: RunNote }) {
  const { t } = useI18n()
  return (
    <Entry
      text={noteText(t, note)}
      tool={note.tool}
      path={note.path}
      code={note.code}
      isNew={note.isNew}
    />
  )
}

/**
 * How often each reason came up for each tool over the whole run. The
 * entries under it are a sample, a page at a time, so only this says how
 * many there were.
 */
export function ReasonGroups({
  groups,
  kind,
}: {
  groups: RunReasonGroup[]
  kind: 'warning' | 'note'
}) {
  const { t } = useI18n()
  const format = useFormat()
  if (groups.length === 0) return null
  return (
    <ul
      aria-label={t('agentBackup.run.reasons')}
      className="flex flex-col divide-y rounded-lg border"
    >
      {groups.map((group) => {
        const text =
          kind === 'warning' ? warningText(t, group, true) : noteText(t, group)
        return (
          <li
            key={`${group.tool}-${group.code}-${group.detail}`}
            data-reason-tool={group.tool ?? undefined}
            data-reason-code={group.code}
            className="flex items-baseline justify-between gap-3 px-3 py-2 text-[13px]"
          >
            <span>
              {group.tool
                ? t('agentTasks.warnings.tool', {
                    tool: t(toolName(group.tool)),
                    text,
                  })
                : text}
            </span>
            <span className="shrink-0 text-muted-foreground tabular">
              {format.number(wireNumber(group.count))}
            </span>
          </li>
        )
      })}
    </ul>
  )
}
