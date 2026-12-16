/** Submit the fixture's queries, verify the page count and ranked first row, then scroll forward and back. */
import assert from 'node:assert/strict'
import { check, go } from '../screens.mjs'
import { nextPage } from '../next-page.mjs'
import { submit } from '../search.mjs'
export default async function run(ctx) {
  const { page, clock, facts, observations, wrongCount } = ctx
  const list = page.getByRole('listbox', { name: 'History results' })
  const rows = list.getByRole('option')
  for (const q of facts.browsing.queries) {
    await go(page, 'browsing/history')
    const box = page.getByRole('searchbox', { name: 'Search history' })
    await box.press('Escape')
    await check(
      page.getByRole('listbox', { name: 'History timeline' }),
    ).toBeVisible()
    const first = {
      hash: '#/browsing/history',
      selector: '[aria-label="History results"] [role=option]',
    }
    const count = await submit(
      ctx,
      'start_search',
      box,
      q.query,
      q.count ? first : null,
    )
    const rendered = await clock.finish(
      q.name + ' settled',
      async () => {
        if (!q.count) {
          await check(
            page.getByText('Nothing found', { exact: true }),
          ).toBeVisible()
          await check(rows).toHaveCount(0)
        } else {
          const summary = page.getByText(
            /^[\d,]+ pages? · [\d,]+ visits? · Full text$/,
          )
          await check(summary).toBeVisible()
          assert.equal(
            Number(
              (await summary.innerText()).split(' ')[0].replaceAll(',', ''),
            ),
            q.count + (wrongCount ? 1 : 0),
            q.query,
          )
          const visitCount = (await summary.innerText()).match(
            /· ([\d,]+) visits? ·/,
          )
          assert.equal(
            Number(visitCount[1].replaceAll(',', '')),
            q.visits,
            q.query,
          )
          await check(rows.first()).toContainText(
            ctx.prepared.history[q.name].first,
          )
        }
      },
      q.count ? q.name + ' first row' : null,
    )
    if (q.count) {
      const token =
        {
          typo: 'raresentinel',
          phrase: 'field journal',
          fragment: 'archive guide',
        }[q.name] ?? q.query
      assert.ok(
        q.name === 'domain'
          ? /site42\d*\.example/.test(rendered.value)
          : rendered.value.includes(token),
        'First visible result for ' + q.query + ': ' + rendered.value,
      )
      if (q.name === 'fragment')
        assert.equal(Number(rendered.value.match(/· (\d+)/)?.[1]) % 107, 0)
    }
    observations[q.name] = count()
    if (q.count <= 100) continue
    observations[q.name].retainedFirstPage = await nextPage(
      list,
      clock,
      q.name,
      q.count,
      ctx.prepared.history[q.name].second,
    )
    count()
  }
}
