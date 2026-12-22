/**
 * The panel under a chosen AI service, for the assistant's or semantic
 * search's: where its requests go, what saving it found (its model list), its
 * connection test, and edit and remove. Removing semantic search's service
 * switches it to the in-app model, so its confirmation says what happens to
 * the index, and how much stays on disk while semantic search is off. The
 * actions come from `useAiProviders` for that purpose.
 */
import { useState } from 'react'
import { toast } from 'sonner'
import {
  AlertDialog,
  AlertDialogAction,
  AlertDialogCancel,
  AlertDialogContent,
  AlertDialogDescription,
  AlertDialogFooter,
  AlertDialogHeader,
  AlertDialogTitle,
} from '@/components/ui/alert-dialog'
import { Button } from '@/components/ui/button'
import { ProviderDialog } from '@/features/ai-setup/provider-dialog'
import { isLocalProvider } from '@/features/ai-setup/providers'
import type {
  ProviderCheck,
  useAiProviders,
} from '@/features/ai-setup/use-ai-providers'
import { describeError } from '@/lib/errors'
import { useFormat, useI18n } from '@/lib/i18n'
import { useSnapshot } from '@/lib/queries/app'
import type {
  AiProviderConfig,
  AiProviderConnectionTestReport,
  EmbeddingModelError,
} from '@/lib/types'

/** The reasons `classify_provider_error` gives, each said in the user's language. */
const TEST_ERRORS = [
  'secret-missing',
  'network-error',
  'rate-limited',
  'bad-model',
  'not-embedding-model',
  'bad-endpoint',
  'unsupported-capability',
  'provider-disabled',
] as const

/**
 * Why a connection test failed, from the reason the backend classified (its
 * own message is English and technical); the message itself only when the
 * reason is unknown, which is then the service's own words. Each reason says
 * what happened by itself, so none of them starts with "Could not connect":
 * that is `network-error`'s to say, when nothing answered.
 */
function testFailure(
  t: ReturnType<typeof useI18n>['t'],
  report: AiProviderConnectionTestReport,
  provider: AiProviderConfig,
) {
  const code = TEST_ERRORS.find((known) => known === report.errorCode)
  if (!code)
    return t('settingsAi.provider.testErrors.other', {
      message: report.message,
    })
  return t(`settingsAi.provider.testErrors.${code}`, {
    address: provider.baseUrl ?? '',
    model: report.model || provider.defaultModel,
    name: provider.name,
  })
}

/** What reading the saved service's model list found, in a sentence. */
function checkText(
  t: ReturnType<typeof useI18n>['t'],
  checked: ProviderCheck,
  provider: AiProviderConfig,
) {
  const said = { name: provider.name, model: provider.defaultModel }
  switch (checked.kind) {
    case 'checking':
      return t('settingsAi.provider.checking', said)
    case 'found':
      return t('settingsAi.provider.checkOk', said)
    case 'missing':
      return t('settingsAi.provider.checkNoModel', said)
    // The same sentence as the connection test's, which comes to it.
    case 'not-embedding':
      return t('settingsAi.provider.testErrors.not-embedding-model', said)
    case 'unreachable':
      return t('settingsAi.provider.checkFailed', {
        name: provider.name,
        message: checked.message,
      })
  }
}

export function ProviderDetails({
  provider,
  providers,
  onModelChanged,
  hasIndex = false,
  pausedFor = null,
}: {
  provider: AiProviderConfig
  providers: ReturnType<typeof useAiProviders>
  /** After the model was changed and saved: semantic search reads its index state again. */
  onModelChanged?: () => void
  /** Semantic search has an index made with this service, which removing it gives up. */
  hasIndex?: boolean
  /**
   * Why semantic search's index build is paused, when the service's model
   * list said: the build's own line says it, and it stays after a restart.
   */
  pausedFor?: EmbeddingModelError | null
}) {
  const { t } = useI18n()
  const format = useFormat()
  const snapshot = useSnapshot()
  const [confirmRemove, setConfirmRemove] = useState(false)
  const [editing, setEditing] = useState(false)
  const local = isLocalProvider(provider)
  const embedding = providers.purpose === 'embedding'
  // Removing the chosen embeddings service switches semantic search to the
  // in-app model. While semantic search is off no index work starts, so no
  // index is deleted: what is on disk stays until it is freed.
  const ai = snapshot.config.ai
  const searchOn = ai.enabled && ai.semanticIndexEnabled
  const kept = embedding ? snapshot.aiStatus.semanticSidecarBytes : 0
  const keptWhileOff = !searchOn && kept > 0
  const report = providers.reports[provider.id]
  const testing = providers.testing === provider.id

  const result =
    report instanceof Error
      ? {
          ok: false,
          // The test itself could not run; nothing was asked of the service.
          text: t('settingsAi.provider.testFailed', {
            message: describeError(report),
          }),
        }
      : report
        ? report.ok
          ? {
              ok: true,
              text: t('settingsAi.provider.testOk', {
                model: report.model ?? provider.defaultModel,
                ms: report.latencyMs ?? 0,
              }),
            }
          : { ok: false, text: testFailure(t, report, provider) }
        : null
  const checked = result ? null : providers.checks[provider.id]
  // What saving found, unless the paused build below already says the same:
  // the same sentence twice is noise. A test's answer always shows.
  const saidBelow =
    pausedFor?.model === provider.defaultModel &&
    ((checked?.kind === 'not-embedding' &&
      pausedFor.errorCode === 'not-embedding-model') ||
      (checked?.kind === 'missing' && pausedFor.errorCode === 'bad-model'))
  const checkLine = checked &&
    !saidBelow && {
      ok: checked.kind === 'found',
      busy: checked.kind === 'checking',
      text: checkText(t, checked, provider),
    }

  return (
    <div className="flex flex-col gap-2 border-t pt-3 text-[13px]">
      <p className="text-muted-foreground">
        {embedding
          ? t(
              local
                ? 'settingsAi.semantic.serviceLocalNote'
                : 'settingsAi.semantic.serviceRemoteNote',
            )
          : t(
              local
                ? 'settingsAi.provider.localNote'
                : 'settingsAi.provider.remoteNote',
            )}
      </p>
      {!local && !provider.apiKeySaved && (
        <p className="text-destructive">
          {t('settingsAi.provider.keyMissing')}
        </p>
      )}
      {result && (
        <p
          role="status"
          className={result.ok ? 'text-green' : 'text-destructive'}
        >
          {result.text}
        </p>
      )}
      {checkLine && (
        <p
          role="status"
          className={
            checkLine.busy
              ? 'text-muted-foreground'
              : checkLine.ok
                ? 'text-green'
                : 'text-destructive'
          }
        >
          {checkLine.text}
        </p>
      )}
      <div className="flex justify-end gap-2">
        <Button
          size="sm"
          variant="ghost"
          onClick={() => setConfirmRemove(true)}
        >
          {t('settingsAi.provider.remove')}
        </Button>
        <Button size="sm" variant="outline" onClick={() => setEditing(true)}>
          {t('settingsAi.provider.edit')}
        </Button>
        <Button
          size="sm"
          variant="outline"
          disabled={testing}
          onClick={() => void providers.test(provider.id)}
        >
          {testing
            ? t('settingsAi.provider.testing')
            : t('settingsAi.provider.test')}
        </Button>
      </div>
      <AlertDialog open={confirmRemove} onOpenChange={setConfirmRemove}>
        <AlertDialogContent>
          <AlertDialogHeader>
            <AlertDialogTitle>
              {t('settingsAi.provider.removeTitle', { name: provider.name })}
            </AlertDialogTitle>
            <AlertDialogDescription asChild>
              <div className="flex flex-col gap-2">
                <p>
                  {t(
                    embedding
                      ? hasIndex && !keptWhileOff
                        ? 'settingsAi.semantic.serviceRemoveBodyIndexed'
                        : 'settingsAi.semantic.serviceRemoveBody'
                      : 'settingsAi.provider.removeBody',
                  )}
                </p>
                {kept > 0 && (
                  <p data-index-bytes={kept}>
                    {t(
                      searchOn
                        ? 'settingsAi.semantic.switch.diskNow'
                        : 'settingsAi.semantic.switch.diskWhileOff',
                      { size: format.bytes(kept) },
                    )}
                  </p>
                )}
              </div>
            </AlertDialogDescription>
          </AlertDialogHeader>
          <AlertDialogFooter>
            <AlertDialogCancel>{t('common.cancel')}</AlertDialogCancel>
            <AlertDialogAction
              onClick={() =>
                void providers
                  .remove(provider.id)
                  .catch(() =>
                    toast.error(t('settingsAi.provider.removeFailed')),
                  )
              }
            >
              {t('settingsAi.provider.remove')}
            </AlertDialogAction>
          </AlertDialogFooter>
        </AlertDialogContent>
      </AlertDialog>
      <ProviderDialog
        open={editing}
        onOpenChange={setEditing}
        purpose={providers.purpose}
        editing={provider}
        onSave={async (draft) => {
          const updated = await providers.update(provider.id, draft)
          toast.success(
            t('settingsAi.provider.updated', { name: updated.name }),
          )
          if (updated.defaultModel !== provider.defaultModel) onModelChanged?.()
        }}
      />
    </div>
  )
}
