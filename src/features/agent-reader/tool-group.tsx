/**
 * Tool calls and subagents in the reader (`agent-history.md` §4.5). A
 * step's calls fold into one line, "Used 3 tools · changed +12 −3 lines",
 * with a dot when some did not succeed; open, it lists each call, and a
 * call opens its diff or its output. A failed or denied edit changed
 * nothing: it counts no lines and opens to why, then the change it asked
 * for. A command Codex ran is a step of its
 * own, listed with the calls but counted apart ("ran 2 commands"). A
 * subagent is a card that opens its own transcript; several sent off
 * together fold into one line. A subagent kept inside the conversation
 * (Devin) is a card too.
 */
import {
  Bot,
  ChevronDown,
  ChevronRight,
  FilePen,
  FileSearch,
  SquareTerminal,
  Wrench,
} from 'lucide-react'
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from '@/components/ui/collapsible'
import {
  Tooltip,
  TooltipContent,
  TooltipTrigger,
} from '@/components/ui/tooltip'
import type { ChatChildCard } from '@/lib/backend-client/agent-chats'
import { cn } from '@/lib/cn'
import { useI18n, type Translator } from '@/lib/i18n'
import type { InSessionSubagent } from '@/lib/queries/agent-chats'
import { useReveal } from './find-target'
import { durationText } from './reader-words'
import { callArgument, type ToolCall } from './row-model'
import { ReadingFromBackup } from './omitted'
import { useEvidenceRow } from './use-evidence-row'

function CallIcon({ call }: { call: ToolCall }) {
  const name = (call.name ?? '').toLowerCase()
  const className = 'size-3.5 shrink-0 text-muted-foreground'
  if (call.edit) return <FilePen className={className} aria-hidden />
  if (call.command || /bash|shell|exec|command|terminal/.test(name))
    return <SquareTerminal className={className} aria-hidden />
  if (/read|grep|glob|search|find|ls|list/.test(name))
    return <FileSearch className={className} aria-hidden />
  return <Wrench className={className} aria-hidden />
}

/**
 * The tool's own name, or the word for a command Codex ran. An output kept
 * without its call names no tool, so it is called what it is.
 */
function shownName(t: Translator, call: ToolCall) {
  if (call.command) return t('agentReader.rows.ranCommand')
  return call.name || t('agentReader.rows.toolOutput')
}

function failed(call: ToolCall) {
  return call.status === 'error' || call.status === 'denied'
}

/**
 * The files an edit changed, for a row whose argument is not there: a very
 * large conversation's pages keep no patch.
 */
function editedFiles(t: Translator, call: ToolCall) {
  const [first, ...rest] = call.edit?.files ?? []
  if (first === undefined) return ''
  return rest.length === 0
    ? first
    : t('agentReader.rows.moreFiles', { file: first, count: rest.length })
}

function Diff({ text }: { text: string }) {
  return (
    <pre className="max-h-[320px] overflow-auto rounded-md bg-muted p-2.5 font-mono text-[11.5px] leading-[1.55]">
      {text.split('\n').map((line, index) => (
        <div
          key={index}
          className={cn(
            line.startsWith('+') && 'bg-green/12 text-green',
            line.startsWith('-') && 'bg-red/10 text-red',
          )}
        >
          {line || ' '}
        </div>
      ))}
    </pre>
  )
}

/**
 * An output a very large conversation's pages left out: read from the
 * backed-up records when the call opens.
 */
function OmittedOutput({
  call,
  at,
}: {
  call: ToolCall
  at: NonNullable<ToolCall['outputAt']>
}) {
  const evidence = useEvidenceRow(at.row, true)
  if (evidence.reading || evidence.failed)
    return <ReadingFromBackup failed={evidence.failed} retry={evidence.retry} />
  const part = evidence.row.parts[at.index]
  return (
    <Output
      call={{
        ...call,
        output: part?.text ?? null,
        truncated: evidence.row.truncated,
        outputOmitted: false,
      }}
    />
  )
}

/**
 * An edit whose diff a very large conversation's pages left out: its
 * record is read from the backup when the call opens. The output, if also
 * left out, is read after it.
 */
function OmittedDiff({
  call,
  at,
}: {
  call: ToolCall
  at: NonNullable<ToolCall['diffAt']>
}) {
  const evidence = useEvidenceRow(at.row, true)
  if (evidence.reading || evidence.failed)
    return <ReadingFromBackup failed={evidence.failed} retry={evidence.retry} />
  const op = evidence.row.operations.filter((o) => o.kind === 'call')[at.call]
  return (
    <CallDetail call={{ ...call, edit: op?.edit ?? call.edit, diffAt: null }} />
  )
}

/**
 * An open call: its diff, else its output. A failed or denied edit changed
 * nothing, so it shows why first, then the change it asked for.
 */
function CallDetail({ call }: { call: ToolCall }) {
  const { t } = useI18n()
  if (call.diffAt) return <OmittedDiff call={call} at={call.diffAt} />
  if (!call.edit?.diff) return <Output call={call} />
  const diff = (
    <>
      <Diff text={call.edit.diff} />
      {call.edit.truncated && (
        <p className="mt-1 text-[12px] text-muted-foreground">
          {t('agentReader.rows.shortened')}
        </p>
      )}
    </>
  )
  if (!failed(call)) return diff
  return (
    <>
      <Output call={call} />
      <p className="mt-2 mb-1 text-[12px] text-muted-foreground">
        {t('agentReader.rows.notMade')}
      </p>
      {diff}
    </>
  )
}

/** What the call printed, read from the backup if the pages left it out. */
function Output({ call }: { call: ToolCall }) {
  const { t } = useI18n()
  if (call.outputOmitted && call.outputAt)
    return <OmittedOutput call={call} at={call.outputAt} />
  if (call.output?.trim())
    return (
      <>
        <pre
          data-part={call.outputToken ?? undefined}
          className="max-h-[260px] overflow-auto rounded-md bg-muted p-2.5 font-mono text-[11.5px] leading-[1.55] whitespace-pre-wrap [overflow-wrap:anywhere]"
        >
          {call.output}
        </pre>
        {call.truncated && (
          <p className="mt-1 text-[12px] text-muted-foreground">
            {t('agentReader.rows.shortened')}
          </p>
        )}
      </>
    )
  return (
    <p className="text-[12px] text-muted-foreground">
      {t('agentReader.rows.noOutput')}
    </p>
  )
}

function CallRow({ call }: { call: ToolCall }) {
  const { t } = useI18n()
  const [open, setOpen] = useReveal(callTokens([call]))
  // A failed or denied edit changed no lines.
  const added = failed(call) ? null : call.edit?.addedLines
  const removed = failed(call) ? null : call.edit?.removedLines
  return (
    <li>
      <button
        type="button"
        aria-expanded={open}
        onClick={() => setOpen((value) => !value)}
        className="flex w-full min-w-0 items-center gap-2 rounded-md px-2 py-1 text-left text-[12.5px] transition-colors duration-150 hover:bg-muted"
      >
        <CallIcon call={call} />
        <span className="shrink-0 font-mono text-[11.5px] font-medium">
          {shownName(t, call)}
        </span>
        <span
          data-part={call.inputToken ?? undefined}
          className="truncate font-mono text-[11.5px] text-muted-foreground"
        >
          {call.label ?? (callArgument(call.input) || editedFiles(t, call))}
        </span>
        <span className="ml-auto flex shrink-0 items-center gap-2 text-[11.5px] text-muted-foreground tabular">
          {added != null && removed != null && (
            <span>
              <span className="text-green">+{added}</span>{' '}
              <span className="text-red">−{removed}</span>
            </span>
          )}
          {call.status === 'error' && (
            <span className="text-destructive">
              {t('agentReader.rows.failed')}
            </span>
          )}
          {call.status === 'denied' && (
            <span className="text-foreground">
              {t('agentReader.rows.denied')}
            </span>
          )}
          {call.durationMs !== null && durationText(t, call.durationMs)}
        </span>
      </button>
      {open && (
        <div className="animate-rise mt-1 mb-2 ml-7">
          <CallDetail call={call} />
        </div>
      )}
    </li>
  )
}

function callTokens(calls: ToolCall[]) {
  return calls.flatMap((call) =>
    [call.inputToken, call.outputToken].filter((token) => token !== null),
  )
}

export function ToolGroup({
  calls,
  unfolded = false,
}: {
  calls: ToolCall[]
  /** Starts open (Settings › Agent conversations: tool calls not folded). */
  unfolded?: boolean
}) {
  const { t } = useI18n()
  const [open, setOpen] = useReveal(callTokens(calls), unfolded)
  if (calls.length === 0) return null
  const counts = new Map<string, number>()
  for (const call of calls) {
    const name = shownName(t, call)
    counts.set(name, (counts.get(name) ?? 0) + 1)
  }
  // Commands Codex ran aren't calls the agent made: counted on their own.
  const commands = calls.filter((call) => call.command).length
  const used = calls.length - commands
  const summary = [...counts]
    .map(([name, count]) => (count > 1 ? `${name} ×${count}` : name))
    .join(' · ')
  let added = 0
  let removed = 0
  for (const call of calls.filter((call) => !failed(call))) {
    added += call.edit?.addedLines ?? 0
    removed += call.edit?.removedLines ?? 0
  }
  const notOk = calls.filter(failed).length
  return (
    <Collapsible
      open={open}
      onOpenChange={setOpen}
      className="rounded-lg border bg-card/50"
    >
      <CollapsibleTrigger className="group flex w-full min-w-0 items-center gap-2 px-3 py-2 text-left text-[12.5px]">
        <Wrench
          className="size-3.5 shrink-0 text-muted-foreground"
          aria-hidden
        />
        <span className="shrink-0 text-muted-foreground">
          {used > 0
            ? t('agentReader.rows.tools', { count: used })
            : t('agentReader.rows.onlyCommands', { count: commands })}
          {used > 0 &&
            commands > 0 &&
            ` · ${t('agentReader.rows.commands', { count: commands })}`}
          {added + removed > 0 &&
            ` · ${t('agentReader.rows.changed', { added, removed })}`}
        </span>
        <span className="ml-auto flex shrink-0 items-center gap-2.5 text-[11.5px] text-muted-foreground">
          {notOk > 0 && (
            <Tooltip>
              <TooltipTrigger asChild>
                <span
                  role="img"
                  aria-label={t('agentReader.rows.notSucceeded', {
                    count: notOk,
                  })}
                  className="size-1.5 rounded-full bg-destructive"
                />
              </TooltipTrigger>
              <TooltipContent>
                {t('agentReader.rows.notSucceeded', { count: notOk })}
              </TooltipContent>
            </Tooltip>
          )}
          <ChevronDown
            className="size-3.5 transition-transform duration-200 group-data-[state=open]:rotate-180"
            aria-hidden
          />
        </span>
      </CollapsibleTrigger>
      <CollapsibleContent>
        <p className="border-t px-3 pt-2 font-mono text-[11.5px] text-muted-foreground">
          {summary}
          {notOk > 0 && (
            <span className="ml-2 font-sans text-destructive">
              {t('agentReader.rows.notSucceeded', { count: notOk })}
            </span>
          )}
        </p>
        <ul className="px-1.5 py-1.5">
          {calls.map((call) => (
            <CallRow key={call.key} call={call} />
          ))}
        </ul>
      </CollapsibleContent>
    </Collapsible>
  )
}

/** A subagent's card: its name, its time when recorded, and a way in. */
function CardButton({
  title,
  titlePart,
  agentMs,
  onClick,
}: {
  title: string
  /** Find's token for the title, when find looks in it. */
  titlePart?: string
  agentMs: number | null
  onClick: () => void
}) {
  const { t } = useI18n()
  return (
    <button
      type="button"
      onClick={onClick}
      className="flex w-full min-w-0 items-center gap-2.5 rounded-lg border bg-card/60 px-3 py-2 text-left transition-colors duration-150 hover:bg-card"
    >
      <Bot className="size-4 shrink-0 text-muted-foreground" aria-hidden />
      <span className="shrink-0 text-[12px] text-muted-foreground">
        {t('agentReader.rows.subagent')}
      </span>
      <span data-part={titlePart} className="truncate text-[13px] font-medium">
        {title}
      </span>
      {agentMs !== null && (
        <span className="ml-auto shrink-0 text-[12px] text-muted-foreground tabular">
          {durationText(t, agentMs)}
        </span>
      )}
      <ChevronRight
        className={cn(
          'size-4 shrink-0 text-muted-foreground',
          agentMs === null && 'ml-auto',
        )}
        aria-hidden
      />
    </button>
  )
}

function SubagentCard({
  child,
  onOpen,
}: {
  child: ChatChildCard
  onOpen: (child: ChatChildCard) => void
}) {
  const { t } = useI18n()
  return (
    <CardButton
      title={child.title?.trim() || t('agentReader.untitled')}
      titlePart={`title:${child.id}`}
      agentMs={child.agentMs}
      onClick={() => onOpen(child)}
    />
  )
}

/**
 * Subagents the tool keeps inside this conversation (Devin). The tool
 * records only their name, not a title, a time or the step that sent them,
 * so a card shows the name alone.
 */
export function InSessionCards({
  subagents,
  onOpen,
}: {
  subagents: InSessionSubagent[]
  onOpen: (subagent: InSessionSubagent) => void
}) {
  return (
    <div className="flex flex-col gap-1.5">
      {subagents.map((subagent) => (
        <CardButton
          key={subagent.agentId}
          title={subagent.agentId}
          agentMs={null}
          onClick={() => onOpen(subagent)}
        />
      ))}
    </div>
  )
}

/** One card, or several sent off together folded into one line. */
export function SubagentCards({
  cards,
  onOpen,
}: {
  cards: ChatChildCard[]
  onOpen: (child: ChatChildCard) => void
}) {
  const { t } = useI18n()
  const [open, setOpen] = useReveal(cards.map((card) => `title:${card.id}`))
  if (cards.length === 0) return null
  if (cards.length === 1)
    return <SubagentCard child={cards[0]} onOpen={onOpen} />
  const types = [
    ...new Set(cards.map((card) => card.agentType).filter(Boolean)),
  ]
  const total = cards.reduce((sum, card) => sum + (card.agentMs ?? 0), 0)
  return (
    <Collapsible
      open={open}
      onOpenChange={setOpen}
      className="rounded-lg border bg-card/60"
    >
      <CollapsibleTrigger className="group flex w-full min-w-0 items-center gap-2.5 px-3 py-2 text-left text-[13px]">
        <Bot className="size-4 shrink-0 text-muted-foreground" aria-hidden />
        <span className="shrink-0 font-medium">
          {t('agentReader.rows.subagents', { count: cards.length })}
        </span>
        {types.length > 0 && (
          <span className="truncate text-[12px] text-muted-foreground">
            · {types.join(t('agentReader.rows.listSeparator'))}
          </span>
        )}
        <span className="ml-auto shrink-0 text-[12px] text-muted-foreground tabular">
          {t('agentReader.rows.subagentsTotal', {
            duration: durationText(t, total),
          })}
        </span>
        <ChevronDown
          className="size-3.5 shrink-0 text-muted-foreground transition-transform duration-200 group-data-[state=open]:rotate-180"
          aria-hidden
        />
      </CollapsibleTrigger>
      <CollapsibleContent className="flex flex-col gap-1.5 border-t p-1.5">
        {cards.map((card) => (
          <SubagentCard key={card.id} child={card} onOpen={onOpen} />
        ))}
      </CollapsibleContent>
    </Collapsible>
  )
}
