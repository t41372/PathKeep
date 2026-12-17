/**
 * Recording build: the app's own look at the Agent tools' folders
 * (`preview_agent_sources`), with each look's request, its start and the
 * frames it streamed logged.
 */
import * as original from '@/lib/ipc/agent-preview-stream'
import { logRead } from './log'

export const PREVIEW_CONNECTION_LOST = original.PREVIEW_CONNECTION_LOST

export type AgentPreviewStream = original.AgentPreviewStream

export const openAgentPreview: typeof original.openAgentPreview = async (
  request,
  onFrame,
) => {
  const early: unknown[] = []
  let frames: unknown[] | null = null
  const stream = await original.openAgentPreview(request, (frame) => {
    ;(frames ?? early).push(frame)
    onFrame(frame)
  })
  const { close: _close, ...started } = stream
  frames = logRead('preview_agent_sources', request, started)
  frames.push(...early)
  return stream
}
