/** Search the saved conversations and wait for the exact finished line on screen. */
import assert from 'node:assert/strict'
import { check, go } from '../screens.mjs'
import { submit } from '../search.mjs'
export default async function run(ctx) {
  const { page, clock, facts, observations } = ctx
  for (const q of facts.agentQueries) {
    await go(page, 'agent/chats')
    const box = page.getByRole('searchbox', { name: 'Search conversations' })
    await box.press('Escape')
    await check(page.locator('[data-result-id]')).toHaveCount(0)
    const input = q.name === 'phrase' ? '"' + q.query + '"' : q.query
    // Each Han character is a word in an unquoted Records search.
    const hits = q.name === 'cjk' ? [...q.query].length * q.count : q.count
    const count = await submit(
      ctx,
      'search_agent_conversations',
      box,
      input,
      q.count
        ? {
            hash: '#/agent/chats',
            selector: '[data-result-id] li mark',
          }
        : null,
    )
    const rendered = await clock.finish(
      q.name + ' settled',
      async () => {
        const conversations =
          q.count.toLocaleString('en-US') +
          ' ' +
          (q.count === 1 ? 'conversation' : 'conversations')
        const matches =
          hits.toLocaleString('en-US') +
          ' ' +
          (hits === 1 ? 'match' : 'matches')
        const status = page.locator('[data-search-status]')
        await check(status).toContainText('in all · searched')
        const line = await status.innerText()
        assert.ok(
          line.startsWith(
            conversations + ', ' + matches + ' in all · searched',
          ),
          q.query + ': ' + line,
        )
        if (q.count) {
          const firstId = await page
            .locator('[data-result-id]')
            .first()
            .getAttribute('data-result-id')
          assert.ok(
            ctx.prepared.agent.planted.slice(0, q.count).includes(firstId),
            q.query,
          )
          await check(
            page.locator('[data-result-id] li').first(),
          ).toContainText(q.query)
        } else await check(page.locator('[data-result-id]')).toHaveCount(0)
      },
      q.count ? q.name + ' first card' : null,
    )
    if (q.count)
      assert.ok(
        ctx.prepared.agent.planted.slice(0, q.count).includes(rendered.card),
      )
    observations[q.name] = count()
  }
}
