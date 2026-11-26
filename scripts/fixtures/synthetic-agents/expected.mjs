/**
 * Responsibilities: the arithmetic scenes use to state what PathKeep
 * should count for them, from the times and usage they wrote: stretches of
 * work, a tool's clock clipped to them, time joined or added up, and a
 * conversation's or a project's totals.
 * Not responsible for: the rule that says where a stretch starts and ends
 * (each scene states that next to what it writes), prices (prices.mjs).
 */

import { addTokens, noTokens } from './prices.mjs'

/** The stretch from one written time to another, in milliseconds. */
export const span = (start, end) => {
  if (end < start) throw new Error('a stretch ends before it starts')
  return { start, end }
}

/**
 * A tool's own clock for a stretch made of `pieces` (the time between
 * them is a wait for the person): it is laid over the pieces from their
 * start and never runs past them.
 */
export function clipped(pieces, ms) {
  const out = []
  let left = ms
  for (const piece of pieces) {
    if (left === 0) break
    const length = Math.min(piece.end - piece.start, left)
    out.push(span(piece.start, piece.start + length))
    left -= length
  }
  return out
}

export const lengthMs = (pieces) =>
  pieces.reduce((sum, piece) => sum + piece.end - piece.start, 0)

/** Clock time the pieces cover, where they overlap counted once. */
export function joinedMs(pieces) {
  let total = 0
  let reach = -Infinity
  for (const { start, end } of [...pieces].sort((a, b) => a.start - b.start))
    if (end > reach) {
      total += end - Math.max(start, reach)
      reach = end
    }
  return total
}

/**
 * What one conversation should count: its own `pieces` of work, whether
 * the tool recorded every turn's time (`recorded`) or none (`derived`),
 * and its own responses (`{ tokens, usd }`, from prices.mjs), the cost
 * either worked out from list prices or, for pi, what the tool recorded.
 */
export function conversationTotals(
  key,
  { turns, calls = null, pieces, source, responses, recordedCost = false },
) {
  const tokens = noTokens()
  let usd = 0
  for (const response of responses) {
    addTokens(tokens, response.tokens)
    usd += response.usd
  }
  return {
    conversation: key,
    turns,
    calls,
    pieces,
    agentMs: lengthMs(pieces),
    source,
    tokens,
    estimatedUsd: recordedCost ? 0 : usd,
    recordedUsd: recordedCost ? usd : 0,
  }
}

/**
 * What Insights filtered to a project should count: the conversations'
 * own work (time joined, and added up per conversation), and the tokens
 * and cost of the conversations and their `subagents` together.
 */
export function projectTotals(project, conversations, subagents = []) {
  const tokens = noTokens()
  let estimatedUsd = 0
  let recordedUsd = 0
  for (const part of [...conversations, ...subagents]) {
    addTokens(tokens, part.tokens)
    estimatedUsd += part.estimatedUsd
    recordedUsd += part.recordedUsd
  }
  return {
    project,
    conversations: conversations.length,
    subagents: subagents.length,
    agentWorkMs: joinedMs(conversations.flatMap((c) => c.pieces)),
    summedMs: conversations.reduce((sum, c) => sum + c.agentMs, 0),
    recordedConversations: conversations.filter((c) => c.source === 'recorded')
      .length,
    tokens,
    estimatedUsd,
    recordedUsd,
  }
}
