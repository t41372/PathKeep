/**
 * Every semantic search index on this computer, under the semantic search
 * switch in Settings › AI, with search on or off: each model's pages index,
 * one PathKeep 0.5 left, files an older PathKeep left, and Agent
 * conversations'. The line says what they
 * take; See… lists each with its model, size and whether anything uses it,
 * and deletes the ones ticked (`review_semantic_indexes`,
 * `delete_semantic_indexes`). Before deleting, it says what changes: a build
 * that stops, search left with no index, a build that can no longer copy
 * from PathKeep 0.5's. (User 2026-12-19: after switching models there was
 * no way to see whether the old model's index was deleted, or to delete it.)
 *
 * Responsibilities: the line, the list, what deleting the ticked ones does,
 * and what is read again after. Not responsible for: building an index
 * (`semantic-index-state.tsx`), switching models (`model-switch.tsx`), or
 * Free up space's row, which frees every browsing index at once while
 * semantic search is off (`semantic-index-free.ts`).
 */
import { useMutation, useQuery } from '@tanstack/react-query'
import { AnimatePresence, motion, useReducedMotion } from 'motion/react'
import { useState } from 'react'
import { toast } from 'sonner'
import { Button } from '@/components/ui/button'
import { Checkbox } from '@/components/ui/checkbox'
import {
  Dialog,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { Label } from '@/components/ui/label'
import { Skeleton } from '@/components/ui/skeleton'
import { Spinner } from '@/components/ui/spinner'
import { shortModel } from '@/features/ai-setup/providers'
import {
  intelligenceClient,
  type SemanticIndexEntry,
} from '@/lib/backend-client/intelligence'
import { describeError } from '@/lib/errors'
import { useFormat, useI18n, type MessageKey } from '@/lib/i18n'
import { commandErrorCode } from '@/lib/ipc/command-error'
import { queryClient } from '@/lib/query'
import { useSnapshot } from '@/lib/queries/app'
import { refetchSemanticIndex } from '@/lib/queries/agent-semantic'
import { BUILT_IN_STATIC_EMBEDDING_PROVIDER_ID } from '@/lib/types'
import { refreshAfterIndexFreed } from './semantic-index-free'

const reviewKey = ['archive', 'semantic-indexes', 'review'] as const

/** Why an index can't be deleted now, or why a delete was refused. */
const REFUSED: Record<string, MessageKey> = {
  // Agent conversations' index is in use: its switch is on.
  'task-action-unavailable': 'settingsAi.semantic.indexes.agentOn',
  // A backup, another archive task, or Agent's own build that is stopping.
  'archive-busy': 'settingsAi.semantic.indexes.busy',
}

/**
 * The line under the semantic search switch, sliding in and out with the
 * space the indexes take (`semanticSidecarBytes`); nothing at 0.
 */
export function SemanticIndexes({ bytes }: { bytes: number }) {
  const { t } = useI18n()
  const format = useFormat()
  const still = !!useReducedMotion()
  const [open, setOpen] = useState(false)
  return (
    <>
      <AnimatePresence initial={false}>
        {bytes > 0 && (
          <motion.div
            key="indexes"
            initial={still ? { opacity: 0 } : { height: 0, opacity: 0 }}
            animate={{ height: 'auto', opacity: 1 }}
            exit={still ? { opacity: 0 } : { height: 0, opacity: 0 }}
            transition={{ duration: 0.18, ease: 'easeOut' }}
            className="overflow-hidden"
          >
            <div className="flex items-center justify-between gap-3 text-[13px] text-muted-foreground">
              <span className="tabular" data-semantic-indexes-bytes={bytes}>
                {t('settingsAi.semantic.indexes.line', {
                  size: format.bytes(bytes),
                })}
              </span>
              <Button
                size="xs"
                variant="outline"
                aria-label={t('settingsAi.semantic.indexes.viewLabel')}
                onClick={() => setOpen(true)}
              >
                {t('settingsAi.semantic.indexes.view')}
              </Button>
            </div>
          </motion.div>
        )}
      </AnimatePresence>
      <Dialog open={open} onOpenChange={setOpen}>
        {open && <IndexList onClose={() => setOpen(false)} />}
      </Dialog>
    </>
  )
}

function IndexList({ onClose }: { onClose: () => void }) {
  const { t } = useI18n()
  const format = useFormat()
  const review = useQuery({
    queryKey: reviewKey,
    queryFn: intelligenceClient.reviewSemanticIndexes,
    staleTime: 0,
    gcTime: 0,
    retry: false,
  })
  const [picked, setPicked] = useState<ReadonlySet<string>>(new Set())
  const [changed, setChanged] = useState(false)
  const entries = listed(review.data?.entries ?? [])
  // Only what the list shows now and can go: a read again drops the rest.
  const chosen = entries.filter(
    (entry) => picked.has(entry.id) && entry.deleteBlockedBy === null,
  )
  const bytes = chosen.reduce((sum, entry) => sum + Number(entry.bytes), 0)
  const remove = useMutation({
    onMutate: () => setChanged(false),
    mutationFn: () =>
      intelligenceClient.deleteSemanticIndexes(
        review.data!.previewId,
        chosen.map((entry) => entry.id),
      ),
    onSuccess: (result) => {
      toast.success(
        t('settingsAi.semantic.indexes.done', {
          count: chosen.length,
          size: format.bytes(Number(result.freedBytes)),
        }),
      )
      void refreshAfterIndexFreed().catch(() => undefined)
      if (chosen.some((entry) => entry.kind === 'agent')) refetchSemanticIndex()
      onClose()
    },
    onError: (error) => {
      // Something on the list changed since it was read: show it as it is
      // now and let the person choose again, rather than delete on a guess.
      // A refusal can come after part of a mixed selection went, so the
      // sizes and the list are read again whatever the reason.
      if (commandErrorCode(error) === 'preview-expired') setChanged(true)
      setPicked(new Set())
      void refreshAfterIndexFreed().catch(() => undefined)
      void queryClient.refetchQueries({ queryKey: reviewKey })
    },
  })
  const failure = review.error ?? remove.error
  const code = commandErrorCode(failure)
  const refusal =
    failure && code !== 'preview-expired'
      ? code && REFUSED[code]
        ? t(REFUSED[code])
        : t(
            review.error
              ? 'settingsAi.semantic.indexes.readFailed'
              : 'settingsAi.semantic.indexes.failed',
            { message: describeError(failure) },
          )
      : null
  const after = consequences(chosen, entries)

  return (
    <DialogContent className="sm:max-w-lg">
      <DialogHeader>
        <DialogTitle>{t('settingsAi.semantic.indexes.title')}</DialogTitle>
        <DialogDescription>
          {t('settingsAi.semantic.indexes.intro')}
        </DialogDescription>
      </DialogHeader>
      {review.isFetching ? (
        <div className="flex flex-col gap-2" role="status">
          <span className="sr-only">
            {t('settingsAi.semantic.indexes.reading')}
          </span>
          <Skeleton aria-hidden className="h-10 w-full" />
          <Skeleton aria-hidden className="h-10 w-full" />
        </div>
      ) : (
        <div className="flex flex-col gap-3 text-[13px]">
          {changed && review.data && (
            <p className="font-medium">
              {t('settingsAi.semantic.indexes.changed')}
            </p>
          )}
          {review.data && entries.length === 0 && (
            <p className="text-muted-foreground">
              {t('settingsAi.semantic.indexes.none')}
            </p>
          )}
          {entries.length > 0 && (
            <ul className="-mx-1 flex max-h-[360px] flex-col overflow-y-auto">
              {entries.map((entry) => (
                <IndexRow
                  key={entry.id}
                  entry={entry}
                  checked={picked.has(entry.id)}
                  disabled={remove.isPending}
                  onChange={(on) =>
                    setPicked((now) => {
                      const next = new Set(now)
                      if (on) next.add(entry.id)
                      else next.delete(entry.id)
                      return next
                    })
                  }
                />
              ))}
            </ul>
          )}
          {after.length > 0 && (
            <div className="flex flex-col gap-1">
              <p className="font-medium">
                {t('settingsAi.semantic.indexes.after')}
              </p>
              <ul className="flex list-disc flex-col gap-1 pl-5">
                {after.map(([key, values]) => (
                  <li key={`${key}:${values.model}`}>{t(key, values)}</li>
                ))}
              </ul>
            </div>
          )}
          {refusal && (
            <p role="alert" className="text-destructive">
              {refusal}
            </p>
          )}
        </div>
      )}
      <DialogFooter>
        <Button variant="outline" disabled={remove.isPending} onClick={onClose}>
          {t('common.cancel')}
        </Button>
        <Button
          variant="destructive"
          aria-busy={remove.isPending || undefined}
          disabled={
            chosen.length === 0 || review.isFetching || remove.isPending
          }
          onClick={() => remove.mutate()}
        >
          {remove.isPending && <Spinner />}
          {remove.isPending
            ? t('settingsAi.semantic.indexes.deleting')
            : t('settingsAi.semantic.indexes.delete', {
                size: format.bytes(bytes),
              })}
        </Button>
      </DialogFooter>
    </DialogContent>
  )
}

function IndexRow({
  entry,
  checked,
  disabled,
  onChange,
}: {
  entry: SemanticIndexEntry
  checked: boolean
  disabled: boolean
  onChange: (on: boolean) => void
}) {
  const { t } = useI18n()
  const format = useFormat()
  const service = useServiceName(entry)
  const id = `semantic-index-${entry.id}`
  const blocked = entry.deleteBlockedBy
  const count =
    entry.kind === 'agent'
      ? entry.passages !== null &&
        t('settingsAi.semantic.indexes.passages', { count: entry.passages })
      : entry.pages !== null &&
        t('settingsAi.semantic.indexes.pages', { count: entry.pages })
  const role = t(roleWords(entry, useSearchOn(entry)))
  const kind = KIND[entry.kind]
  const description = [service, kind && t(kind), count, role]
    .filter(Boolean)
    .join(' · ')
  return (
    <li className="flex items-start gap-3 rounded-lg px-1 py-2">
      <Checkbox
        id={id}
        className="mt-0.5"
        checked={checked && blocked === null}
        disabled={disabled || blocked !== null}
        onCheckedChange={(value) => onChange(value === true)}
      />
      <Label
        htmlFor={id}
        className="flex min-w-0 flex-1 flex-col items-start gap-0.5 font-normal"
      >
        <span className="flex w-full justify-between gap-3 font-medium">
          <span className="[overflow-wrap:anywhere]">
            {entry.kind === 'legacy'
              ? t('settingsAi.semantic.indexes.legacy')
              : entry.model
                ? shortModel(entry.model)
                : t('settingsAi.semantic.indexes.unknownModel')}
          </span>
          <span className="shrink-0 font-mono text-[13px] font-normal">
            {format.bytes(Number(entry.bytes))}
          </span>
        </span>
        <span className="text-[13px] text-muted-foreground">{description}</span>
        {blocked !== null && (
          <span className="text-[13px] text-muted-foreground">
            {t(REFUSED[blocked] ?? 'settingsAi.semantic.indexes.busy')}
          </span>
        )}
      </Label>
    </li>
  )
}

/** The older PathKeep's files say what they are in their title instead. */
const KIND: Record<SemanticIndexEntry['kind'], MessageKey | null> = {
  pages: 'settingsAi.semantic.indexes.kind.pages',
  visits: 'settingsAi.semantic.indexes.kind.visits',
  legacy: null,
  agent: 'settingsAi.semantic.indexes.kind.agent',
}

/**
 * Whether the search the index is for is on: browsing history's semantic
 * search for pages and visits. Agent conversations' index has its own
 * switch, and the backend refuses to delete it while that is on.
 */
function useSearchOn(entry: SemanticIndexEntry) {
  const { ai } = useSnapshot().config
  return entry.kind === 'agent'
    ? entry.deleteBlockedBy === 'task-action-unavailable'
    : ai.enabled && ai.semanticIndexEnabled
}

function roleWords(entry: SemanticIndexEntry, searchOn: boolean): MessageKey {
  switch (entry.role) {
    case 'serving':
      return searchOn
        ? 'settingsAi.semantic.indexes.role.serving'
        : 'settingsAi.semantic.indexes.role.servingOff'
    case 'building':
      return entry.buildState === 'running'
        ? 'settingsAi.semantic.indexes.role.running'
        : entry.buildState === 'paused'
          ? 'settingsAi.semantic.indexes.role.paused'
          : entry.buildState === 'queued'
            ? 'settingsAi.semantic.indexes.role.queued'
            : 'settingsAi.semantic.indexes.role.partway'
    case 'older-to-move':
      return 'settingsAi.semantic.indexes.role.olderToMove'
    case 'unused':
      return 'settingsAi.semantic.indexes.role.unused'
  }
}

/** Which service made the index: its name in Settings, or that it was removed. */
function useServiceName(entry: SemanticIndexEntry) {
  const { t } = useI18n()
  const snapshot = useSnapshot()
  if (entry.providerId === null) return null
  if (entry.providerId === BUILT_IN_STATIC_EMBEDDING_PROVIDER_ID)
    return t('settingsAi.semantic.model.inApp')
  const service = snapshot.config.ai.embeddingProviders.find(
    (item) => item.id === entry.providerId,
  )
  if (service) return service.name
  return entry.configured === false
    ? t('settingsAi.semantic.indexes.serviceRemoved')
    : null
}

/**
 * What deleting the ticked indexes changes, one line each: a build or a move
 * that stops, what semantic search reads afterwards, a build that has to read
 * every page again instead of copying PathKeep 0.5's vectors.
 */
function consequences(
  ticked: readonly SemanticIndexEntry[],
  all: readonly SemanticIndexEntry[],
): [MessageKey, { model: string }][] {
  const name = (entry: SemanticIndexEntry) =>
    entry.model ? shortModel(entry.model) : ''
  const lines: [MessageKey, { model: string }][] = []
  // The chosen model's index built partway that stays: searches read it
  // once no complete index is left.
  const partial = all.find(
    (entry) =>
      entry.kind === 'pages' &&
      entry.chosen &&
      Number(entry.bytes) > 0 &&
      !ticked.includes(entry),
  )
  let searchSaid = false
  for (const entry of ticked) {
    const model = { model: name(entry) }
    if (entry.kind === 'agent') {
      lines.push(['settingsAi.semantic.indexes.afterAgent', model])
      continue
    }
    if (entry.buildState) {
      lines.push([
        entry.kind === 'visits'
          ? 'settingsAi.semantic.indexes.afterMoveStops'
          : 'settingsAi.semantic.indexes.afterStops',
        model,
      ])
    } else if (entry.role === 'older-to-move') {
      lines.push(['settingsAi.semantic.indexes.afterNoMove', model])
    }
    if (entry.kind === 'pages' && entry.serving && !searchSaid) {
      searchSaid = true
      lines.push(
        partial
          ? [
              'settingsAi.semantic.indexes.afterFallsBack',
              { model: name(partial) },
            ]
          : entry.chosen
            ? ['settingsAi.semantic.indexes.afterRebuild', model]
            : ['settingsAi.semantic.indexes.afterNoSearch', model],
      )
    }
  }
  return lines
}

const KIND_ORDER: Record<SemanticIndexEntry['kind'], number> = {
  pages: 0,
  visits: 1,
  legacy: 2,
  agent: 3,
}
const ROLE_ORDER: Record<SemanticIndexEntry['role'], number> = {
  serving: 0,
  building: 1,
  'older-to-move': 2,
  unused: 3,
}

/**
 * The entries worth a row, in reading order: what searches use first, then
 * what is being built, then what nothing uses, the biggest first. A folder
 * with nothing in it and no build is left out: there is nothing to free or
 * stop, and the next build fills it.
 */
function listed(entries: readonly SemanticIndexEntry[]) {
  return entries
    .filter((entry) => Number(entry.bytes) > 0 || entry.buildState !== null)
    .sort(
      (a, b) =>
        KIND_ORDER[a.kind] - KIND_ORDER[b.kind] ||
        ROLE_ORDER[a.role] - ROLE_ORDER[b.role] ||
        Number(b.bytes) - Number(a.bytes),
    )
}
