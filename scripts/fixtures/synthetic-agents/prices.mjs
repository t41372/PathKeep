/**
 * Responsibilities: the list prices the scenes work their expected cost
 * out from, and the rules the providers publish for applying them to one
 * response: what each kind of token costs, and what fast mode, US-only
 * inference, 1-hour cache writes, the priority tier and long context
 * change.
 * Not responsible for: which models a scene uses, or reading any file.
 *
 * The prices are those of PathKeep's price table `standard-2026-11-26`,
 * written out again here for the models the scenes use only. When the
 * app's table changes, a scene's expected cost changes only by an edit
 * here.
 */

export const PRICE_TABLE = 'standard-2026-11-26'

/**
 * Claude models, USD per million tokens: `input`; a cache read costs
 * `read` × input; output is 5 × input; a cache write 1.25 × input for
 * 5 minutes and 2 × input for 1 hour. `fast` is fast mode's input price,
 * where Anthropic publishes one. `regional`: US-only inference costs
 * 1.1 × on this model.
 */
const CLAUDE = {
  'claude-opus-5-5': { input: 4, read: 0.05, fast: 8, regional: true },
  'claude-fable-5-2': { input: 8, read: 0.025, fast: 16, regional: true },
  'claude-sonnet-5': { input: 2, read: 0.1, regional: true },
}

/**
 * OpenAI models, USD per million tokens: `input`, `read` (cached input),
 * `output`. `priority` multiplies the whole response on the priority
 * tier. Above 272,000 prompt tokens, input and cached input cost 2 × and
 * output 1.5 ×. A cache write costs 1.25 × input.
 */
const OPENAI = {
  'gpt-6.2-astra': { input: 8, read: 0.4, output: 40, priority: 2 },
  'gpt-6.2-sol': { input: 2, read: 0.1, output: 10, priority: 2 },
}

/** OpenAI's long-context rates apply above this many prompt tokens. */
export const LONG_CONTEXT = 272_000

/**
 * What one Claude response costs: `tokens` in the four kinds, `hourWrite`
 * of its cache writes kept for an hour, and whether it ran in fast mode or
 * on US-only inference.
 */
export function claudeUsd(
  model,
  { input, cacheRead, cacheWrite, output },
  { hourWrite = 0, fast = false, us = false } = {},
) {
  const price = CLAUDE[model]
  if (!price) throw new Error(`no list price for ${model}`)
  const base = fast ? price.fast : price.input
  if (base === undefined) throw new Error(`${model} has no fast-mode price`)
  const regional = us && price.regional ? 1.1 : 1
  return (
    (base *
      regional *
      (input +
        cacheRead * price.read +
        (cacheWrite - hourWrite) * 1.25 +
        hourWrite * 2 +
        output * 5)) /
    1e6
  )
}

/** What one Codex response costs, from the four kinds of tokens it used. */
export function openaiUsd(
  model,
  { input, cacheRead, cacheWrite, output },
  { priority = false } = {},
) {
  const price = OPENAI[model]
  if (!price) throw new Error(`no list price for ${model}`)
  const prompt =
    input * price.input +
    cacheRead * price.read +
    cacheWrite * price.input * 1.25
  const long = input + cacheRead > LONG_CONTEXT
  const amount = long
    ? prompt * 2 + output * price.output * 1.5
    : prompt + output * price.output
  return ((priority ? price.priority : 1) * amount) / 1e6
}

/** The four kinds of tokens, all zero. */
export const noTokens = () => ({
  input: 0,
  cacheWrite: 0,
  cacheRead: 0,
  output: 0,
})

/** Adds `more` to `sum` (both in the four kinds) and returns `sum`. */
export function addTokens(sum, more) {
  for (const kind of Object.keys(sum)) sum[kind] += more[kind]
  return sum
}

/**
 * One Claude response's tokens in the four kinds and its cost. With
 * `iterations` (an advisor or a fallback answering inside the response),
 * each iteration counts on its own and is priced with its own model, a
 * missing model being the response's; fast mode and US-only inference are
 * the response's.
 */
export function claudeResponse(model, usage) {
  const parts = usage.iterations ?? [usage]
  const flags = {
    fast: usage.speed === 'fast',
    us: usage.inference_geo === 'us',
  }
  const tokens = noTokens()
  let usd = 0
  for (const part of parts) {
    const own = {
      input: part.input_tokens ?? 0,
      cacheWrite: part.cache_creation_input_tokens ?? 0,
      cacheRead: part.cache_read_input_tokens ?? 0,
      output: part.output_tokens ?? 0,
    }
    addTokens(tokens, own)
    usd += claudeUsd(part.model ?? model, own, {
      ...flags,
      hourWrite: part.cache_creation?.ephemeral_1h_input_tokens ?? 0,
    })
  }
  return { tokens, usd }
}

/**
 * One Codex response's tokens in the four kinds and its cost, from the
 * `last_token_usage` Codex wrote: its `input_tokens` include the cached
 * ones, which are cache reads.
 */
export function codexResponse(model, last, { priority = false } = {}) {
  const tokens = {
    input: last.input_tokens - last.cached_input_tokens,
    cacheWrite: last.cache_write_input_tokens,
    cacheRead: last.cached_input_tokens,
    output: last.output_tokens,
  }
  return { tokens, usd: openaiUsd(model, tokens, { priority }) }
}

/** One pi reply's tokens in the four kinds and the cost pi recorded. */
export function piReply(usage) {
  return {
    tokens: {
      input: usage.input,
      cacheWrite: usage.cacheWrite,
      cacheRead: usage.cacheRead,
      output: usage.output,
    },
    usd: usage.cost.total,
  }
}
