/**
 * Responsibilities: the arithmetic scenes use to state what PathKeep
 * should count for them, from the times and usage they wrote: stretches of
 * work, a tool's clock clipped to them, time joined or added up, the time
 * the person was there, and a conversation's, a conversation's with its
 * subagents, or a project's totals.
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

/** The pieces in time order, those that overlap or touch made one. */
export function joined(pieces) {
  const out = []
  for (const { start, end } of [...pieces].sort((a, b) => a.start - b.start)) {
    const last = out.at(-1)
    if (last && start <= last.end) last.end = Math.max(last.end, end)
    else out.push(span(start, end))
  }
  return out
}

/** Clock time the pieces cover, where they overlap counted once. */
export const joinedMs = (pieces) => lengthMs(joined(pieces))

/**
 * How far apart the person's messages can be and still be one stretch,
 * and how far past its last message a stretch or a reply's reading time
 * reaches (`agent-history.md` §1.6).
 */
export const PRESENCE_MS = 15 * 60_000

/**
 * The time the person was there (`agent-history.md` §1.6) over
 * `conversations`, each with the times of the person's `messages`, its
 * `pieces` of work, and the times the agent `settled` (a closing reply,
 * an end record, an interruption). The person's messages of all of them,
 * in time order, 15 minutes or less apart are one stretch. It runs from
 * its first message to the end of the piece of work its last message
 * falls in, at most 15 minutes after that message. A message the person
 * sent 15 minutes or less after the agent settled in the same conversation
 * adds the time between, spent reading. Returns those times joined.
 */
export function presenceMs(conversations) {
  const messages = conversations
    .flatMap((c) => c.messages.map((at) => ({ at, pieces: c.pieces })))
    .sort((a, b) => a.at - b.at)
  const covered = []
  let first = null
  messages.forEach((message, index) => {
    first ??= message.at
    const next = messages[index + 1]
    if (next && next.at - message.at <= PRESENCE_MS) return
    const piece = message.pieces.find(
      (p) => p.start <= message.at && message.at <= p.end,
    )
    const end = Math.min(
      piece ? piece.end : message.at,
      message.at + PRESENCE_MS,
    )
    covered.push(span(first, end))
    first = null
  })
  for (const c of conversations)
    for (const settled of c.settled) {
      const reply = Math.min(...c.messages.filter((at) => at >= settled))
      if (reply - settled <= PRESENCE_MS) covered.push(span(settled, reply))
    }
  return joinedMs(covered)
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
 * What a conversation with `subagents` should show for itself, its
 * subagents' work in it (each subagent's own `pieces`): by the clock, its
 * pieces and theirs joined (`pieces`, `agentMs`); each one's time added up
 * (`summedAgentMs`); and its own (`ownAgentMs`).
 */
export function familyTotals(root, subagents) {
  const agents = [root, ...subagents]
  const all = agents.flatMap((agent) => agent.pieces)
  return {
    pieces: joined(all),
    agentMs: joinedMs(all),
    summedAgentMs: agents.reduce((sum, a) => sum + lengthMs(a.pieces), 0),
    ownAgentMs: lengthMs(root.pieces),
  }
}

/**
 * What Insights filtered to a project should count: the work of the
 * conversations and of their `subagents` (each with its own `pieces`), by
 * the clock (where they overlap, once) and added up per agent, and the
 * tokens and cost of all of them.
 */
export function projectTotals(project, conversations, subagents = []) {
  const agents = [...conversations, ...subagents]
  const tokens = noTokens()
  let estimatedUsd = 0
  let recordedUsd = 0
  for (const part of agents) {
    addTokens(tokens, part.tokens)
    estimatedUsd += part.estimatedUsd
    recordedUsd += part.recordedUsd
  }
  return {
    project,
    conversations: conversations.length,
    subagents: subagents.length,
    agentWorkMs: joinedMs(agents.flatMap((a) => a.pieces)),
    summedMs: agents.reduce((sum, a) => sum + lengthMs(a.pieces), 0),
    recordedConversations: conversations.filter((c) => c.source === 'recorded')
      .length,
    tokens,
    estimatedUsd,
    recordedUsd,
  }
}
