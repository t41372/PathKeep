/**
 * Actions on the user's AI services, for the assistant (`llm`) or for
 * semantic search's embeddings (`embedding`): add, edit, select, remove,
 * check, test. Each one saves through `useSaveConfig` so the snapshot stays
 * the single source of truth.
 *
 * Saving a service only checks it: it reads the service's model list, which
 * never makes LM Studio or Ollama load a model. Running the model is the
 * connection test, and only the Test connection button does that.
 *
 * Not responsible for any rendering, or for building the search index
 * (`use-semantic-index`).
 */
import { useQueryClient } from '@tanstack/react-query'
import { useCallback, useState } from 'react'
import { intelligenceClient } from '@/lib/backend-client/intelligence'
import { describeError } from '@/lib/errors'
import { useI18n } from '@/lib/i18n'
import { queryKeys } from '@/lib/query'
import { useSaveConfig } from '@/lib/queries/app'
import {
  BUILT_IN_STATIC_EMBEDDING_PROVIDER_ID,
  type AiProviderConfig,
  type AiProviderConnectionTestReport,
  type AiProviderPurpose,
  type AiSettings,
  type AppSnapshot,
} from '@/lib/types'
import {
  draftToProvider,
  newProviderId,
  presetFor,
  savedKeyApplies,
  type ProviderDraft,
} from './providers'

/**
 * What reading a saved service's model list found. `not-embedding`: semantic
 * search's service lists the model, but as a chat model (LM Studio runs some
 * embedding models' MLX builds that way), so it won't make embeddings with it.
 */
export type ProviderCheck =
  | { kind: 'checking' }
  | { kind: 'found' }
  | { kind: 'missing' }
  | { kind: 'not-embedding' }
  | { kind: 'unreachable'; message: string }

function masterStaysOn(ai: AiSettings) {
  return ai.semanticIndexEnabled || ai.mcpEnabled || ai.skillEnabled
}

/** The list of services for `purpose` in the config. */
function servicesOf(ai: AiSettings, purpose: AiProviderPurpose) {
  return purpose === 'embedding' ? ai.embeddingProviders : ai.llmProviders
}

function setServices(
  ai: AiSettings,
  purpose: AiProviderPurpose,
  services: AiProviderConfig[],
) {
  if (purpose === 'embedding') ai.embeddingProviders = services
  else ai.llmProviders = services
}

export function useAiProviders(purpose: AiProviderPurpose = 'llm') {
  const { t } = useI18n()
  const client = useQueryClient()
  const save = useSaveConfig()
  const [testing, setTesting] = useState<string | null>(null)
  const [reports, setReports] = useState<
    Record<string, AiProviderConnectionTestReport | Error>
  >({})
  const [checks, setChecks] = useState<Record<string, ProviderCheck>>({})

  /** Reads the service's models and looks for the chosen one; loads nothing. */
  const check = useCallback(async (provider: AiProviderConfig) => {
    const settle = (result: ProviderCheck) =>
      setChecks((current) => ({ ...current, [provider.id]: result }))
    // A test of the settings before the save no longer says anything.
    setReports((current) => {
      const next = { ...current }
      delete next[provider.id]
      return next
    })
    settle({ kind: 'checking' })
    try {
      const models = await intelligenceClient.listProviderModels({
        purpose: provider.purpose,
        requestFormat: provider.requestFormat,
        baseUrl: provider.baseUrl ?? null,
        providerId: provider.id,
        apiRootOnly: true,
      })
      const listed = models.find((model) => model.id === provider.defaultModel)
      settle({
        kind: !listed
          ? 'missing'
          : provider.purpose === 'embedding' && listed.kind === 'chat'
            ? 'not-embedding'
            : 'found',
      })
    } catch (reason) {
      settle({ kind: 'unreachable', message: describeError(reason) })
    }
  }, [])

  const test = useCallback(
    async (providerId: string) => {
      // The test's answer replaces what saving found.
      setChecks((current) => {
        const next = { ...current }
        delete next[providerId]
        return next
      })
      setTesting(providerId)
      try {
        const report = await intelligenceClient.testProviderConnection({
          providerId,
          purpose,
        })
        setReports((current) => ({ ...current, [providerId]: report }))
      } catch (reason) {
        const error =
          reason instanceof Error ? reason : new Error(String(reason))
        setReports((current) => ({ ...current, [providerId]: error }))
      } finally {
        setTesting(null)
      }
    },
    [purpose],
  )

  const storeKey = useCallback(
    async (providerId: string, apiKey: string) => {
      const key = apiKey.trim()
      if (!key) return
      const snapshot = await intelligenceClient.storeProviderApiKey({
        providerId,
        apiKey: key,
      })
      client.setQueryData(queryKeys.snapshot, snapshot)
    },
    [client],
  )

  /**
   * Saves the service and stores its key, then checks it (`check`). An
   * assistant service is also selected; an embeddings service is selected by
   * the caller.
   */
  const add = useCallback(
    async (draft: ProviderDraft) => {
      const id = newProviderId(draft.kind, purpose)
      const provider = draftToProvider(
        draft,
        id,
        t(`settingsAi.provider.defaultName.${draft.kind}`),
        purpose,
      )
      await save.mutateAsync((config) => {
        setServices(config.ai, purpose, [
          ...servicesOf(config.ai, purpose),
          provider,
        ])
        if (purpose === 'llm') {
          config.ai.llmProviderId = id
          config.ai.enabled = true
          config.ai.assistantEnabled = true
        }
        return config
      })
      await storeKey(id, draft.apiKey)
      void check(provider)
      return provider
    },
    [check, purpose, save, storeKey, t],
  )

  /**
   * Changes a saved service in place: what the form shows, and the key when a
   * new one was typed. Settings the form does not show are kept. A stored key
   * stays only while the service stays on its server (`savedKeyApplies`):
   * otherwise it is removed before the new address is saved, so no request
   * ever takes it there.
   */
  const update = useCallback(
    async (providerId: string, draft: ProviderDraft) => {
      const preset = presetFor(draft.kind, purpose)
      const model = draft.model.trim()
      const ai = client.getQueryData<AppSnapshot>(queryKeys.snapshot)?.config.ai
      const before = ai
        ? servicesOf(ai, purpose).find((provider) => provider.id === providerId)
        : undefined
      if (
        before?.apiKeySaved &&
        !draft.apiKey.trim() &&
        !savedKeyApplies(before, draft, purpose)
      ) {
        client.setQueryData(
          queryKeys.snapshot,
          await intelligenceClient.clearProviderApiKey(providerId),
        )
      }
      const snapshot = await save.mutateAsync((config) => {
        setServices(
          config.ai,
          purpose,
          servicesOf(config.ai, purpose).map((provider) =>
            provider.id === providerId
              ? {
                  ...provider,
                  name: draft.name.trim() || provider.name,
                  requestFormat: preset.requestFormat,
                  baseUrl: draft.baseUrl.trim() || null,
                  defaultModel: model,
                  modelCatalog: model ? [model] : [],
                }
              : provider,
          ),
        )
        return config
      })
      const updated = servicesOf(snapshot.config.ai, purpose).find(
        (provider) => provider.id === providerId,
      )
      if (!updated) throw new Error(`No service ${providerId} to change.`)
      await storeKey(providerId, draft.apiKey)
      void check(updated)
      return updated
    },
    [check, client, purpose, save, storeKey],
  )

  const select = useCallback(
    (providerId: string | null) =>
      save.mutateAsync((config) => {
        config.ai.llmProviderId = providerId
        config.ai.assistantEnabled = providerId !== null
        config.ai.enabled = providerId !== null || masterStaysOn(config.ai)
        return config
      }),
    [save],
  )

  const remove = useCallback(
    async (providerId: string) => {
      await intelligenceClient
        .clearProviderApiKey(providerId)
        .catch(() => undefined)
      await save.mutateAsync((config) => {
        setServices(
          config.ai,
          purpose,
          servicesOf(config.ai, purpose).filter(
            (item) => item.id !== providerId,
          ),
        )
        if (purpose === 'llm' && config.ai.llmProviderId === providerId) {
          config.ai.llmProviderId = null
          config.ai.assistantEnabled = false
          config.ai.enabled = masterStaysOn(config.ai)
        }
        // Semantic search goes back to the model that comes with the app.
        if (
          purpose === 'embedding' &&
          config.ai.embeddingProviderId === providerId
        ) {
          config.ai.embeddingProviderId = BUILT_IN_STATIC_EMBEDDING_PROVIDER_ID
        }
        return config
      })
      setReports((reports) => {
        const next = { ...reports }
        delete next[providerId]
        return next
      })
      setChecks((current) => {
        const next = { ...current }
        delete next[providerId]
        return next
      })
    },
    [purpose, save],
  )

  return {
    purpose,
    add,
    update,
    select,
    remove,
    test,
    testing,
    reports,
    checks,
    saving: save.isPending,
  }
}
