/**
 * Text the tool added to the conversation (`agent-history.md` §4.5), such
 * as instructions or context it gave the model, or a notification: it is
 * not the person's, so it folds to one line with its size. A very large
 * conversation's pages leave that text to the backed-up records, so there
 * it is read when opened; reading shows at once, and a failed read can be
 * retried. Tool outputs read the same way inside their call
 * (`tool-group.tsx`).
 */
import { ChevronDown, Loader2 } from 'lucide-react'
import { useMemo, type ReactNode } from 'react'
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from '@/components/ui/collapsible'
import type { ChatRow } from '@/lib/backend-client/agent-chats'
import { useFormat, useI18n } from '@/lib/i18n'
import { useReveal } from './find-target'
import { omittedTextIndexes, partIndexes } from './row-model'
import { useEvidenceRow } from './use-evidence-row'

const BODY =
  'mt-1.5 rounded-md bg-muted/60 p-2.5 text-[12.5px] leading-relaxed whitespace-pre-wrap text-muted-foreground [overflow-wrap:anywhere]'

function Fold({
  label,
  open,
  setOpen,
  children,
}: {
  label: string
  open: boolean
  setOpen: (open: boolean) => void
  children: ReactNode
}) {
  return (
    <Collapsible open={open} onOpenChange={setOpen}>
      <CollapsibleTrigger className="group flex items-center gap-1.5 text-[12px] text-muted-foreground transition-colors duration-150 hover:text-foreground">
        {label}
        <ChevronDown
          className="size-3 transition-transform duration-200 group-data-[state=open]:rotate-180"
          aria-hidden
        />
      </CollapsibleTrigger>
      <CollapsibleContent>{open && children}</CollapsibleContent>
    </Collapsible>
  )
}

export function ReadingFromBackup({
  failed,
  retry,
}: {
  failed: boolean
  retry: () => void
}) {
  const { t } = useI18n()
  if (failed)
    return (
      <p role="alert" className="text-[12px] text-muted-foreground">
        {t('agentReader.rows.readFailed')}{' '}
        <button
          type="button"
          onClick={retry}
          className="text-foreground underline underline-offset-2"
        >
          {t('agentReader.rows.retry')}
        </button>
      </p>
    )
  return (
    <p
      role="status"
      className="flex items-center gap-1.5 text-[12px] text-muted-foreground"
    >
      <Loader2
        className="size-3.5 animate-spin motion-reduce:animate-none"
        aria-hidden
      />
      {t('agentReader.rows.reading')}
    </p>
  )
}

function OmittedBody({ row, indexes }: { row: ChatRow; indexes: number[] }) {
  const evidence = useEvidenceRow(row, true)
  if (evidence.reading || evidence.failed)
    return <ReadingFromBackup failed={evidence.failed} retry={evidence.retry} />
  return (
    <>
      {indexes.map((index) => (
        <p
          key={index}
          data-part={`${row.sourceId}:${row.ordinal}:${index}`}
          className={BODY}
        >
          {evidence.row.parts[index]?.text}
        </p>
      ))}
    </>
  )
}

/** The row's left-out text, folded to one line until opened. */
export function OmittedText({ row }: { row: ChatRow }) {
  const { t } = useI18n()
  const f = useFormat()
  const indexes = omittedTextIndexes(row)
  const [open, setOpen] = useReveal(
    indexes.map((index) => `${row.sourceId}:${row.ordinal}:${index}`),
  )
  if (indexes.length === 0) return null
  const bytes = indexes.reduce(
    (sum, index) => sum + (row.parts[index].omitted?.bytes ?? 0),
    0,
  )
  return (
    <Fold
      label={t('agentReader.rows.added', { size: f.bytes(bytes) })}
      open={open}
      setOpen={setOpen}
    >
      <OmittedBody row={row} indexes={indexes} />
    </Fold>
  )
}

/** Text the tool added that the row holds itself, folded until opened. */
export function ToolText({ row }: { row: ChatRow }) {
  const { t } = useI18n()
  const f = useFormat()
  const indexes = partIndexes(row, 'text').filter(
    (index) => !row.parts[index].omitted && row.parts[index].text.trim(),
  )
  const [open, setOpen] = useReveal(
    indexes.map((index) => `${row.sourceId}:${row.ordinal}:${index}`),
  )
  const bytes = useMemo(() => {
    const encoder = new TextEncoder()
    return row.parts.reduce(
      (sum, part) =>
        part.kind === 'text' && !part.omitted
          ? sum + encoder.encode(part.text).length
          : sum,
      0,
    )
  }, [row.parts])
  return (
    <Fold
      label={t('agentReader.rows.added', { size: f.bytes(bytes) })}
      open={open}
      setOpen={setOpen}
    >
      {indexes.map((index) => (
        <p
          key={index}
          data-part={`${row.sourceId}:${row.ordinal}:${index}`}
          className={BODY}
        >
          {row.parts[index].text}
        </p>
      ))}
    </Fold>
  )
}
