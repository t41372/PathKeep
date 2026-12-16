/**
 * A command the person ran themselves, outside the agent's tools
 * (`agent-history.md` §4.5): pi's `!` commands. It is the person's, so it
 * stands on their side like a prompt: the command, and its output folded
 * under it. A very large conversation's pages may leave the output (or the
 * command) out; it is read from the backup when needed.
 *
 * Responsible for: drawing that record. Not responsible for: telling which
 * records are such commands (`row-model.ts`).
 */
import { ChevronDown } from 'lucide-react'
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from '@/components/ui/collapsible'
import type { ChatRow } from '@/lib/backend-client/agent-chats'
import { useI18n, type Formatters } from '@/lib/i18n'
import { partTokens, useReveal } from './find-target'
import { ReadingFromBackup } from './omitted'
import { partIndexes } from './row-model'
import { useEvidenceRow } from './use-evidence-row'

export function PersonCommand({ row, f }: { row: ChatRow; f: Formatters }) {
  const { t } = useI18n()
  const [command] = partIndexes(row, 'callInput')
  const [output] = partIndexes(row, 'callResult')
  // Tokens whether or not the pages left the part out: find reads the backup.
  const [commandToken] = partTokens(row, command === undefined ? [] : [command])
  const outputTokens = partTokens(row, output === undefined ? [] : [output])
  const [open, setOpen] = useReveal(outputTokens)
  const commandLeftOut = command !== undefined && !!row.parts[command].omitted
  const outputLeftOut = output !== undefined && !!row.parts[output].omitted
  const evidence = useEvidenceRow(
    row,
    commandLeftOut || (open && outputLeftOut),
  )
  const text = (index: number | undefined) =>
    index === undefined ? '' : (evidence.row.parts[index]?.text ?? '')
  const hasOutput =
    output !== undefined && (outputLeftOut || text(output).trim() !== '')
  return (
    <div className="flex flex-col items-end gap-1.5">
      <span className="text-[11.5px] text-muted-foreground">
        {row.at === null
          ? t('agentReader.rows.commandUndated')
          : t('agentReader.rows.command', { time: f.time(row.at) })}
      </span>
      {commandLeftOut && (evidence.reading || evidence.failed) ? (
        <ReadingFromBackup failed={evidence.failed} retry={evidence.retry} />
      ) : (
        <pre
          data-part={commandToken}
          className="max-w-[85%] rounded-[14px] bg-user-bubble px-3.5 py-2 font-mono text-[12.5px] leading-[1.55] whitespace-pre-wrap text-user-bubble-foreground [overflow-wrap:anywhere]"
        >
          {text(command)}
        </pre>
      )}
      {hasOutput && (
        <Collapsible
          open={open}
          onOpenChange={setOpen}
          className="flex w-[85%] flex-col items-end"
        >
          <CollapsibleTrigger className="group flex items-center gap-1 text-[11.5px] text-muted-foreground hover:text-foreground">
            {t('agentReader.rows.commandOutput')}
            <ChevronDown
              className="size-3 transition-transform duration-200 group-data-[state=open]:rotate-180"
              aria-hidden
            />
          </CollapsibleTrigger>
          <CollapsibleContent className="w-full">
            {outputLeftOut && (evidence.reading || evidence.failed) ? (
              <ReadingFromBackup
                failed={evidence.failed}
                retry={evidence.retry}
              />
            ) : (
              <pre
                data-part={outputTokens[0]}
                className="animate-rise mt-1 max-h-[260px] overflow-auto rounded-md bg-muted p-2.5 font-mono text-[11.5px] leading-[1.55] whitespace-pre-wrap [overflow-wrap:anywhere]"
              >
                {text(output)}
              </pre>
            )}
          </CollapsibleContent>
        </Collapsible>
      )}
    </div>
  )
}
