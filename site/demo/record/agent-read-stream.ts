/**
 * Recording build: the app's own Agent reads (Records search, find in a
 * conversation, Insights), with each read's request, its start and the
 * frames it streamed logged.
 */
import * as original from '@/lib/ipc/agent-read-stream'
import { logRead } from './log'

export const STREAM_CONNECTION_LOST = original.STREAM_CONNECTION_LOST

export type AgentReadStream = original.AgentReadStream

/** `open`, logging what it streams under `command`. */
function logged<Request, Frame>(
  command: string,
  open: (
    request: Request,
    onFrame: (frame: Frame) => void,
  ) => Promise<AgentReadStream>,
) {
  return async (request: Request, onFrame: (frame: Frame) => void) => {
    // Frames can arrive before the stream is returned; keep those for the log.
    const early: Frame[] = []
    let frames: unknown[] | null = null
    const stream = await open(request, (frame) => {
      ;(frames ?? early).push(frame)
      onFrame(frame)
    })
    const { close: _close, ...started } = stream
    frames = logRead(command, request, started)
    frames.push(...early)
    return stream
  }
}

export const openConversationSearch: typeof original.openConversationSearch =
  logged('search_agent_conversations', original.openConversationSearch)

export const openSemanticSearch: typeof original.openSemanticSearch = logged(
  'search_agent_conversations',
  original.openSemanticSearch,
)

export const openConversationFind: typeof original.openConversationFind =
  logged('find_in_agent_conversation', original.openConversationFind)

export const openAgentInsights: typeof original.openAgentInsights = logged(
  'get_agent_insights',
  original.openAgentInsights,
)
