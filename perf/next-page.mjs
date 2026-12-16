/** Keep the scrollbar at page two's start as virtual rows arrive. Recycling offscreen
 * nodes is expected. A painted empty list or shrinking below page one's extent is visible loss. */
import { check } from './screens.mjs'

export async function nextPage(list, clock, name, total, secondTitle) {
  const rows = list.getByRole('option')
  const first = await rows.first().textContent()
  const height = await rows
    .first()
    .locator('..')
    .evaluate((el) => el.getBoundingClientRect().height)
  await clock.arm(null)
  const retained = await list.evaluate(
    (element, { height, total }) =>
      new Promise((resolve, reject) => {
        const scroller = element.parentElement
        const wanted = Math.min(total, 200) * height
        const firstPage = element.getBoundingClientRect().height
        const deadline = performance.now() + 180_000
        let intact = true
        function draw() {
          if (performance.now() > deadline) {
            reject(new Error('Page two never appeared'))
            return
          }
          const extent = element.getBoundingClientRect().height
          if (
            !element.isConnected ||
            !element.querySelector('[role=option]') ||
            extent < firstPage
          )
            intact = false
          if (extent >= wanted) {
            scroller.scrollTop = 100 * height
            requestAnimationFrame(() =>
              requestAnimationFrame(() => resolve(intact)),
            )
          } else requestAnimationFrame(draw)
        }
        window.perfClock.start = window.perfClock.last = performance.now()
        scroller.scrollTop = scroller.scrollHeight
        requestAnimationFrame(draw)
      }),
    { height, total },
  )
  await clock.finish(name + ' second page', () =>
    check(list.getByText(secondTitle, { exact: true })).toBeVisible(),
  )
  await list.locator('..').evaluate((el) => el.scrollTo({ top: 0 }))
  await check(rows.first()).toHaveText(first)
  return retained
}
