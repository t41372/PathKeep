/**
 * Stands in for `src/lib/ipc/agent-preview-stream.ts` in the demo build: a
 * look at the Agent tools' folders plays back what the real backend found
 * there while recording.
 */
import type * as Original from '@/lib/ipc/agent-preview-stream'
import { readFor } from '../backend'
import { play } from './play'

export const PREVIEW_CONNECTION_LOST: typeof Original.PREVIEW_CONNECTION_LOST =
  'preview-connection-lost'

export type AgentPreviewStream = Original.AgentPreviewStream

export const openAgentPreview: typeof Original.openAgentPreview = async (
  request,
  onFrame,
) => play(await readFor('preview_agent_sources', request), onFrame)
