/**
 * Import: bring in a Google Takeout export. Says how to make one (which
 * product to tick), then follows preview → confirm → import, so nothing is
 * written until the user has seen what was found and what will be left out
 * (records with no time or no address, files it cannot read, history Google
 * withheld), and says when the export holds the wrong product. The result
 * says again what was left out.
 * Earlier imports (of any kind) are in the Recent imports card. The state
 * and the window-wide drop live in the page, which routes each drop to this
 * card or the browser-file card.
 */
import { ChevronRight, FileArchive, Loader2 } from 'lucide-react'
import { useState } from 'react'
import { toast } from 'sonner'
import { useBackupRunner } from '@/app/backup-runner'
import { SectionCard } from '@/components/app/section-card'
import { Button } from '@/components/ui/button'
import {
  Collapsible,
  CollapsibleContent,
  CollapsibleTrigger,
} from '@/components/ui/collapsible'
import { Input } from '@/components/ui/input'
import { cn } from '@/lib/cn'
import { describeError } from '@/lib/errors'
import { useFormat, useI18n } from '@/lib/i18n'
import type { TakeoutInspection } from '@/lib/types'
import { canUseNativeFiles, pickTakeoutFile } from './file-drop'
import { ImportEntries } from './run-warnings'
import type { ImportState, useTakeoutImportRun } from './use-takeout-import'

const baseName = (path: string) =>
  path.split(/[\\/]/).filter(Boolean).pop() ?? path

function DropZone({
  hovering,
  disabled,
  onPath,
}: {
  hovering: boolean
  disabled: boolean
  onPath: (path: string) => void
}) {
  const { t } = useI18n()
  const [typed, setTyped] = useState('')
  const native = canUseNativeFiles()

  async function choose() {
    try {
      const path = await pickTakeoutFile(t('backup.import.pickerTitle'))
      if (path) onPath(path)
    } catch (error) {
      toast.error(t('backup.import.pickFailed'), {
        description: describeError(error, 'dialog_open'),
      })
    }
  }

  return (
    <div
      className={cn(
        'flex flex-col items-center gap-3 rounded-lg border border-dashed px-4 py-5 text-center transition-colors',
        hovering && 'border-brand bg-brand-soft',
      )}
    >
      <FileArchive className="size-5 text-muted-foreground" />
      <p className="text-[13px]">
        {hovering ? t('backup.import.dropActive') : t('backup.import.drop')}
      </p>
      {native ? (
        <Button
          size="sm"
          variant="outline"
          disabled={disabled}
          onClick={() => void choose()}
        >
          {t('backup.import.choose')}
        </Button>
      ) : (
        <form
          className="flex w-full gap-2"
          onSubmit={(event) => {
            event.preventDefault()
            onPath(typed)
          }}
        >
          <Input
            value={typed}
            onChange={(event) => setTyped(event.target.value)}
            placeholder={t('backup.import.pathPlaceholder')}
            aria-label={t('backup.import.pathLabel')}
            className="h-8 font-mono text-xs"
          />
          <Button
            size="sm"
            variant="outline"
            type="submit"
            disabled={disabled || !typed.trim()}
          >
            {t('backup.import.inspect')}
          </Button>
        </form>
      )}
    </div>
  )
}

/** How to make a Takeout export PathKeep reads: Chrome, as a .zip. */
function TakeoutSteps() {
  const { t } = useI18n()
  const steps = [
    t('backup.import.steps.open'),
    t('backup.import.steps.chrome'),
    t('backup.import.steps.zip'),
    t('backup.import.steps.drop'),
  ]
  return (
    <Collapsible className="group/steps flex flex-col gap-2">
      <CollapsibleTrigger className="flex items-center gap-1.5 self-start text-[13px] text-muted-foreground hover:text-foreground">
        <ChevronRight
          className="size-3.5 transition-transform group-data-[state=open]/steps:rotate-90"
          aria-hidden
        />
        {t('backup.import.steps.title')}
      </CollapsibleTrigger>
      <CollapsibleContent className="overflow-hidden data-[state=closed]:animate-collapsible-up data-[state=open]:animate-collapsible-down">
        <div className="flex flex-col gap-2 rounded-lg bg-muted px-3.5 py-3 text-[13px]">
          <ol className="flex list-decimal flex-col gap-1 pl-4">
            {steps.map((step) => (
              <li key={step}>{step}</li>
            ))}
          </ol>
          <p className="text-muted-foreground">
            {t('backup.import.steps.note')}
          </p>
        </div>
      </CollapsibleContent>
    </Collapsible>
  )
}

/** The export holds My Activity's Chrome entries as HTML, which PathKeep cannot read (JSON it imports). */
const isMyActivity = (inspection: TakeoutInspection) =>
  inspection.quarantinedFiles.some((file) =>
    file.reasonCode?.startsWith('chrome-my-activity'),
  )

/** When nothing was found, the headline and its hint already say this. */
const SAID_WHEN_EMPTY = ['no-importable-files'] as const

/**
 * Google put a "data is encrypted" marker in place of the history (Chrome
 * sync with a passphrase). Its own sentence says so, so the hint to tick
 * Chrome would be wrong.
 */
const isWithheld = (inspection: TakeoutInspection) =>
  inspection.recognizedFiles.some(
    (file) => file.reasonCode === 'takeout-data-withheld',
  )

function Found({
  inspection,
  path,
}: {
  inspection: TakeoutInspection
  path: string
}) {
  const { t } = useI18n()
  const format = useFormat()
  const empty = inspection.candidateItems === 0
  const myActivity = isMyActivity(inspection)
  return (
    <div className="flex flex-col gap-1 rounded-lg bg-muted p-3 text-[13px]">
      <span
        className="truncate font-mono text-xs text-muted-foreground"
        title={path}
      >
        {baseName(path)}
      </span>
      <span className="text-base font-semibold tabular">
        {empty
          ? t('backup.import.nothing')
          : t('backup.import.found', { count: inspection.candidateItems })}
      </span>
      {!empty && inspection.previewRangeStart && inspection.previewRangeEnd && (
        <span className="text-muted-foreground">
          {t('backup.import.range', {
            start: format.date(inspection.previewRangeStart),
            end: format.date(inspection.previewRangeEnd),
          })}
        </span>
      )}
      {inspection.quarantinedFiles.length > 0 && (
        <span className="text-muted-foreground">
          {t('backup.import.setAside', {
            count: inspection.quarantinedFiles.length,
          })}
        </span>
      )}
      {myActivity && <span>{t('backup.import.myActivity')}</span>}
      {empty && !myActivity && !isWithheld(inspection) && (
        <span>{t('backup.import.nothingHint')}</span>
      )}
      {!empty && (
        <span className="text-muted-foreground">
          {t('backup.import.dedupe')}
        </span>
      )}
    </div>
  )
}

function Importing({
  progress,
}: {
  progress: Extract<ImportState, { step: 'importing' }>['progress']
}) {
  const { t } = useI18n()
  const format = useFormat()
  const percent = progress?.progressPercent
  return (
    <div className="flex flex-col gap-2.5 rounded-lg bg-muted p-3 text-[13px]">
      <div className="flex items-baseline justify-between gap-3">
        <span className="flex items-center gap-2">
          <Loader2 className="size-3.5 animate-spin" aria-hidden />
          {t('backup.import.running')}
        </span>
        {progress?.processedRecords != null && progress.totalRecords ? (
          <span className="font-mono text-xs text-muted-foreground tabular">
            {format.number(progress.processedRecords)} /{' '}
            {format.number(progress.totalRecords)}
          </span>
        ) : null}
      </div>
      <div
        role="progressbar"
        aria-label={t('backup.import.running')}
        aria-valuenow={percent == null ? undefined : Math.round(percent)}
        className="h-1 overflow-hidden rounded-full bg-background/60"
      >
        <div
          className={cn(
            'h-full rounded-full bg-brand',
            percent == null
              ? 'w-1/3 animate-indeterminate'
              : 'transition-[width]',
          )}
          style={
            percent == null
              ? undefined
              : { width: `${Math.min(100, Math.max(2, percent))}%` }
          }
        />
      </div>
    </div>
  )
}

/** Stops the running import after the batch it is writing; shared with the browser-file card. */
export function StopButton({
  stopping,
  onStop,
}: {
  stopping: boolean
  onStop: () => void
}) {
  const { t } = useI18n()
  return (
    <Button size="sm" variant="outline" disabled={stopping} onClick={onStop}>
      {stopping && <Loader2 className="size-3.5 animate-spin" aria-hidden />}
      {stopping ? t('backup.import.stopping') : t('backup.import.stop')}
    </Button>
  )
}

export function ImportCard({
  takeout,
  hovering,
}: {
  takeout: ReturnType<typeof useTakeoutImportRun>
  hovering: boolean
}) {
  const { t } = useI18n()
  const format = useFormat()
  const backup = useBackupRunner()
  const { state, inspect, confirm, reset } = takeout

  return (
    <SectionCard
      title={t('backup.import.title')}
      subtitle={t('backup.import.subtitle')}
    >
      {state.step === 'idle' && (
        <>
          <DropZone
            hovering={hovering}
            disabled={backup.running}
            onPath={(path) => void inspect(path)}
          />
          <TakeoutSteps />
          {state.error && (
            <p
              role="alert"
              className="text-[13px] break-words text-destructive"
            >
              <strong className="font-medium">
                {t('backup.import.inspectFailed')}
              </strong>{' '}
              {state.error}
            </p>
          )}
        </>
      )}
      {state.step === 'inspecting' && (
        <p className="flex items-center gap-2 text-[13px] text-muted-foreground">
          <Loader2 className="size-3.5 animate-spin" aria-hidden />
          {t('backup.import.inspecting', { name: baseName(state.path) })}
        </p>
      )}
      {state.step === 'preview' && (
        <>
          <Found inspection={state.inspection} path={state.path} />
          <ImportEntries
            recorded={state.inspection}
            skippedByReason={state.inspection.skippedByReason}
            skip={
              state.inspection.candidateItems === 0
                ? SAID_WHEN_EMPTY
                : undefined
            }
          />
          <div className="flex gap-2">
            {state.inspection.candidateItems > 0 && (
              <Button
                size="sm"
                disabled={backup.running}
                onClick={() => void confirm()}
              >
                {t('backup.import.confirm')}
              </Button>
            )}
            <Button size="sm" variant="ghost" onClick={reset}>
              {t('common.cancel')}
            </Button>
          </div>
        </>
      )}
      {state.step === 'importing' && (
        <>
          <Importing progress={state.progress} />
          <div>
            <StopButton
              stopping={state.stopping}
              onStop={() => void takeout.stop()}
            />
          </div>
        </>
      )}
      {state.step === 'done' && (
        <>
          <div className="flex flex-col gap-1 rounded-lg bg-muted p-3 text-[13px]">
            <span className="text-base font-semibold tabular">
              {state.result.stopped
                ? t('backup.import.stopped', {
                    count: state.result.importedItems,
                  })
                : t('backup.import.imported', {
                    count: state.result.importedItems,
                  })}
            </span>
            <span className="text-muted-foreground">
              {t('backup.import.duplicates', {
                count: state.result.duplicateItems,
              })}
            </span>
            {(state.result.sameVisitItems ?? 0) > 0 && (
              <span className="text-muted-foreground">
                {t('backup.import.sameVisits', {
                  count: state.result.sameVisitItems ?? 0,
                })}
              </span>
            )}
            {state.result.continuedFrom && !state.result.stopped && (
              <span className="text-muted-foreground">
                {t('backup.import.continued', {
                  date: format.date(state.result.continuedFrom),
                })}
              </span>
            )}
            {state.result.stopped && (
              <span>{t('backup.import.stoppedNext')}</span>
            )}
          </div>
          <ImportEntries
            recorded={state.result}
            skippedByReason={state.result.skippedByReason}
          />
          <div>
            <Button size="sm" variant="outline" onClick={reset}>
              {t('backup.import.another')}
            </Button>
          </div>
        </>
      )}
    </SectionCard>
  )
}
