/**
 * Stands in for `src/lib/ipc/agent-read-stream.ts` in the demo build: an
 * Agent read (Records search, find in a conversation, Insights) plays back
 * the frames the real backend streamed for it, one per frame, as the
 * backend streams them. Other words are looked up in the page; a read the
 * demo has no answer for is refused when it starts, in the visitor's
 * language (`backend.ts`).
 */
import type * as Original from '@/lib/ipc/agent-read-stream'
import { readFor } from '../backend'
import { play } from './play'

export const STREAM_CONNECTION_LOST: typeof Original.STREAM_CONNECTION_LOST =
  'stream-connection-lost'

export type AgentReadStream = Original.AgentReadStream

export const openConversationSearch: typeof Original.openConversationSearch =
  async (request, onFrame) =>
    play(await readFor('search_agent_conversations', request), onFrame)

export const openSemanticSearch: typeof Original.openSemanticSearch = async (
  request,
  onFrame,
) => play(await readFor('search_agent_conversations', request), onFrame)

export const openConversationFind: typeof Original.openConversationFind =
  async (request, onFrame) =>
    play(await readFor('find_in_agent_conversation', request), onFrame)

export const openAgentInsights: typeof Original.openAgentInsights = async (
  request,
  onFrame,
) => play(await readFor('get_agent_insights', request), onFrame)
