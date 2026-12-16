/** Pin the shipped Best match order outside every timed sample. The native sources
 * independently supply eligibility and exact counts; the UI must also preserve order. */
import assert from 'node:assert/strict'
import { isNativeMatch } from '../scripts/fixtures/everyday-search-facts.mjs'
import { invoke, sourcesDir } from './runtime.mjs'

export async function historyExpectations(queries) {
  const expected = {}
  for (const { name, query: q, count, visits } of queries) {
    const query = {
      q,
      limit: 100,
      groupByUrl: true,
      sort: 'relevance',
      includeTotal: true,
    }
    const first = await invoke('query_history', {
      query: { ...query, continuation: count > 100 },
    })
    assert.equal(first.totalExact, true, q)
    assert.equal(first.total, count, q)
    assert.equal(first.totalVisits, visits, q)
    assert.equal(first.items.length, Math.min(100, count), q)
    const top = first.items[0]
    if (top) assert.ok(isNativeMatch(sourcesDir, name, top), q)
    let next
    if (count > 100) {
      assert.ok(first.nextCursor, q)
      const second = await invoke('query_history', {
        query: { ...query, cursor: first.nextCursor },
      })
      next = second.items[0]
      assert.ok(next && isNativeMatch(sourcesDir, name, next), q)
      assert.ok(
        first.items.every((row) => row.url !== next.url),
        q,
      )
    }
    expected[name] = { first: top?.title ?? null, second: next?.title ?? null }
  }
  return expected
}
