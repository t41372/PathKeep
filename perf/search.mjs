/** One human-paced submission. The same request counter guards both archive search surfaces. */
import assert from 'node:assert/strict'
import { setTimeout as delay } from 'node:timers/promises'
import { countRequests } from '../tests/e2e/support/count-requests.ts'
import { searchFor } from '../tests/e2e/support/submit-search.ts'
export async function submit(
  { page, clock, signal },
  command,
  box,
  query,
  first,
) {
  const sent = countRequests(page, command, undefined, signal)
  await searchFor(box, query, {
    delay: 65,
    async beforeEnter() {
      await delay(400)
      assert.equal(sent.length, 0, command + ' searched while typing ' + query)
      await clock.arm('keydown', first ? [first] : [])
    },
  })
  return () => {
    assert.equal(sent.length, 1, command + ' submissions for ' + query)
    return { whileTyping: 0, afterEnter: sent.length }
  }
}
