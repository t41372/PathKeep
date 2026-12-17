/**
 * A subagent opened from its card (`agent-history.md` §4.5): a side sheet
 * with its title, what it was (type, model, time, tokens), a line on how
 * PathKeep keeps it, and its own transcript drawn like the conversation's.
 * A subagent it sent is a card too; opening one replaces the sheet's
 * content, with a way back to the one before.
 *
 * A subagent the tool keeps inside the conversation (Devin) has no
 * conversation of its own: the sheet shows the conversation's line that
 * ends at it, read with the publication of the answer that listed it. The
 * tool records only its name.
 */
import { ChevronLeft } from 'lucide-react'
import { useCallback, useRef, type ReactNode } from 'react'
import {
  Sheet,
  SheetContent,
  SheetDescription,
  SheetHeader,
  SheetTitle,
} from '@/components/ui/sheet'
import { Skeleton } from '@/components/ui/skeleton'
import type { ChatChildCard } from '@/lib/backend-client/agent-chats'
import { useI18n, type Formatters, type Translator } from '@/lib/i18n'
import { queryClient, queryKeys } from '@/lib/query'
import {
  useChatHeader,
  useChatSubagents,
  type InSessionSubagent,
} from '@/lib/queries/agent-chats'
import { durationText, tokensText } from './reader-words'
import { inSessionSheetId } from './use-reader-find'
import {
  Transcript,
  type ScrollRequest,
  type TranscriptControl,
} from './transcript'

/** What the sheet shows: a subagent's own conversation, or a line of this one. */
export type SheetEntry =
  | { kind: 'child'; child: ChatChildCard }
  | { kind: 'inSession'; subagent: InSessionSubagent }

const NO_CARDS: ChatChildCard[] = []

function entryTitle(t: Translator, entry: SheetEntry) {
  return entry.kind === 'child'
    ? entry.child.title?.trim() || t('agentReader.untitled')
    : entry.subagent.agentId
}

function ChildTranscript({
  child,
  f,
  scrollRequest,
  onOpen,
}: {
  child: ChatChildCard
  f: Formatters
  scrollRequest: ScrollRequest | null
  onOpen: (entry: SheetEntry) => void
}) {
  const header = useChatHeader(child.id)
  const subagents = useChatSubagents(child.id, header.data?.publication)
  const control = useRef<TranscriptControl | null>(null)
  const refresh = useCallback(
    () =>
      void queryClient.invalidateQueries({
        queryKey: queryKeys.agentChat(child.id),
        exact: true,
      }),
    [child.id],
  )
  if (!header.data)
    return (
      <div className="flex flex-col gap-2 px-6 py-4">
        <Skeleton className="h-3.5 w-4/5" />
        <Skeleton className="h-3.5 w-3/5" />
      </div>
    )
  return (
    <Transcript
      id={child.id}
      publication={header.data.publication}
      leaf={null}
      knownTotal={header.data.visibleRecords}
      subagents={subagents.data?.children ?? NO_CARDS}
      inSession={subagents.data?.inSession}
      f={f}
      control={control}
      switchedPrompt={null}
      onPickVersion={() => {}}
      onOpenChild={(next) => onOpen({ kind: 'child', child: next })}
      onOpenInSession={(next) => onOpen({ kind: 'inSession', subagent: next })}
      onStale={refresh}
      scrollRequest={scrollRequest}
    />
  )
}

/**
 * The conversation's line that ends at an in-session subagent: its own
 * records, from the task it was given. The tool lists every subagent it
 * keeps inside the conversation with the conversation, so none are listed
 * here.
 */
function InSessionTranscript({
  subagent,
  f,
  scrollRequest,
}: {
  subagent: InSessionSubagent
  f: Formatters
  scrollRequest: ScrollRequest | null
}) {
  const control = useRef<TranscriptControl | null>(null)
  const id = subagent.target.id
  // The conversation has a newer publication: its header again, and with
  // it the subagent's target in the new one (the reader looks it up).
  const refresh = useCallback(
    () =>
      void queryClient.invalidateQueries({
        queryKey: queryKeys.agentChat(id),
        exact: true,
      }),
    [id],
  )
  return (
    <Transcript
      id={subagent.target.id}
      publication={subagent.publication}
      branch={subagent.target.branch}
      leaf={subagent.target.leaf}
      // Its length is known once its first window is read; until then one
      // placeholder row shows it is being read.
      knownTotal={1}
      subagents={NO_CARDS}
      f={f}
      control={control}
      switchedPrompt={null}
      onPickVersion={() => {}}
      onOpenChild={() => {}}
      onStale={refresh}
      scrollRequest={scrollRequest}
    />
  )
}

export function SubagentSheet({
  stack,
  f,
  onStack,
  findBar = null,
  onEscape,
  scrollRequest = null,
}: {
  /** The subagents opened, outermost first; empty when closed. */
  stack: SheetEntry[]
  f: Formatters
  onStack: (stack: SheetEntry[]) => void
  /** The reader's find bar, while it is open: the sheet keeps the focus. */
  findBar?: ReactNode
  /** Esc in the sheet: the reader closes its find bar first. */
  onEscape?: (event: KeyboardEvent) => void
  /** Find moved to a record of a subagent: used when it is the one shown. */
  scrollRequest?: (ScrollRequest & { id: string }) | null
}) {
  const { t } = useI18n()
  const entry = stack.at(-1)
  const parent = stack.length > 1 ? stack.at(-2) : undefined
  const child = entry?.kind === 'child' ? entry.child : null
  const meta = child
    ? [
        child.agentType,
        child.model,
        child.agentMs === null ? null : durationText(t, child.agentMs),
        child.tokensTotal === null ? null : tokensText(t, f, child.tokensTotal),
      ]
        .filter(Boolean)
        .join(' · ')
    : ''
  const open = (next: SheetEntry) => onStack([...stack, next])
  return (
    <Sheet
      open={stack.length > 0}
      onOpenChange={(isOpen) => !isOpen && onStack([])}
    >
      <SheetContent
        className="w-[600px] gap-0 sm:max-w-[600px]"
        onEscapeKeyDown={onEscape}
      >
        {entry && (
          <>
            {findBar}
            <SheetHeader className="gap-1.5 border-b pr-12">
              {parent && (
                <button
                  type="button"
                  onClick={() => onStack(stack.slice(0, -1))}
                  className="flex items-center gap-1 self-start text-[12.5px] text-muted-foreground hover:text-foreground"
                >
                  <ChevronLeft className="size-3.5" aria-hidden />
                  {t('agentReader.sheet.back', {
                    title: entryTitle(t, parent),
                  })}
                </button>
              )}
              <SheetTitle
                data-part={child ? `title:${child.id}` : undefined}
                className="leading-snug"
              >
                {entryTitle(t, entry)}
              </SheetTitle>
              <SheetDescription>
                {meta
                  ? t('agentReader.sheet.meta', { parts: meta })
                  : t('agentReader.rows.subagent')}
              </SheetDescription>
              <p className="text-[12px] text-muted-foreground">
                {t(
                  child
                    ? 'agentReader.sheet.explain'
                    : 'agentReader.sheet.explainInSession',
                )}
              </p>
            </SheetHeader>
            <div className="flex min-h-0 flex-1 flex-col">
              {entry.kind === 'child' ? (
                <ChildTranscript
                  key={entry.child.id}
                  child={entry.child}
                  f={f}
                  scrollRequest={
                    scrollRequest?.id === entry.child.id ? scrollRequest : null
                  }
                  onOpen={open}
                />
              ) : (
                <InSessionTranscript
                  // A newer publication reads the line again from its start.
                  key={`${entry.subagent.agentId}:${entry.subagent.publication}`}
                  subagent={entry.subagent}
                  f={f}
                  scrollRequest={
                    scrollRequest?.id === inSessionSheetId(entry.subagent)
                      ? scrollRequest
                      : null
                  }
                />
              )}
            </div>
          </>
        )}
      </SheetContent>
    </Sheet>
  )
}
