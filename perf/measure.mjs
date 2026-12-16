/** Page clocks mark the interaction and rendered DOM. Playwright verifies each
 * outcome separately, so assertion polling and the settle window add no time.
 */
import assert from 'node:assert/strict'

export function installObserver(initialFrames = []) {
  const timing = (window.perfClock = {
    start: 0,
    last: 0,
    longTasks: [],
    frames: initialFrames,
  })
  new PerformanceObserver((list) => {
    for (const task of list.getEntries())
      timing.longTasks.push([task.startTime, task.duration])
  }).observe({ type: 'longtask', buffered: true })
  for (const type of ['click', 'keydown', 'wheel', 'hashchange']) {
    window.addEventListener(
      type,
      (event) => {
        if (
          type === timing.trigger &&
          (type !== 'keydown' || event.key === 'Enter')
        ) {
          timing.start = performance.now()
          timing.last = timing.start
          timing.trigger = null
        }
      },
      true,
    )
  }
  // Virtual rows and their accessible label can become visible on a different
  // frame from the response text. Observe until the first rendered witness exists.
  let looking = false
  timing.watchFirst = () => {
    if (looking || !timing.frames.some((probe) => probe.at == null)) return
    looking = true
    requestAnimationFrame(() => {
      looking = false
      for (const probe of timing.frames) {
        if (
          probe.at != null ||
          timing.trigger ||
          !location.hash.startsWith(probe.hash)
        )
          continue
        const hit = Array.from(document.querySelectorAll(probe.selector)).find(
          (el) => {
            const rect = el.getBoundingClientRect()
            return (
              rect.width > 0 &&
              rect.height > 0 &&
              rect.bottom > 0 &&
              rect.top < innerHeight &&
              el.checkVisibility({
                checkOpacity: true,
                checkVisibilityCSS: true,
              }) &&
              (!probe.text || el.textContent.includes(probe.text))
            )
          },
        )
        if (hit) {
          probe.at = performance.now()
          timing.last = Math.max(timing.last, probe.at)
          probe.value = hit.textContent.slice(0, 512)
          probe.card = hit
            .closest('[data-result-id]')
            ?.getAttribute('data-result-id')
        }
      }
      timing.watchFirst()
    })
  }
  timing.watchFirst()
  let pending = false
  function paint() {
    pending = false
    timing.last = performance.now()
  }
  new MutationObserver((records) => {
    if (pending) return
    const main = document.querySelector('main')
    if (
      main &&
      !records.some(
        (record) =>
          main.contains(record.target) ||
          Array.from(record.addedNodes).some((node) => node.contains(main)),
      )
    )
      return
    pending = true
    requestAnimationFrame(paint)
  }).observe(document, {
    subtree: true,
    childList: true,
    characterData: true,
    attributes: true,
    attributeFilter: [
      'aria-busy',
      'aria-label',
      'aria-hidden',
      'hidden',
      'role',
      'data-state',
      'aria-selected',
    ],
  })
}

export function clock(page, milestones, intervals) {
  return {
    async arm(trigger, frames = []) {
      await page.evaluate(
        ({ trigger, frames }) => {
          Object.assign(window.perfClock, {
            trigger,
            frames,
            start: performance.now(),
            last: performance.now(),
          })
          window.perfClock.watchFirst()
        },
        { trigger, frames },
      )
    },
    async finish(name, validate, firstName) {
      await validate()
      await page.waitForFunction(
        () =>
          !window.perfClock.trigger &&
          window.perfClock.frames.every(
            (probe) => probe.at >= window.perfClock.start,
          ) &&
          performance.now() - window.perfClock.last >= 250 &&
          !document.querySelector('main [data-slot="skeleton"]'),
        null,
        { timeout: 180_000 },
      )
      const { start, last, frames, origin } = await page.evaluate(() => ({
        start: window.perfClock.start,
        last: window.perfClock.last,
        frames: window.perfClock.frames,
        origin: performance.timeOrigin,
      }))
      assert.ok(last >= start, name)
      intervals[name] = [origin + start, origin + last]
      milestones[name] = last - start
      if (firstName) {
        assert.ok(
          frames[0]?.at >= start,
          'Missing first rendered content for ' + name,
        )
        intervals[firstName] = [origin + start, origin + frames[0].at]
        milestones[firstName] = frames[0].at - start
        return frames[0]
      }
    },
  }
}

export function watchBridge(page, signal) {
  function listen(event, callback) {
    page.on(event, callback)
    signal.addEventListener('abort', () => page.off(event, callback), {
      once: true,
    })
  }
  const commands = {}
  const requests = new Map()
  const timeline = []
  const httpErrors = []
  listen('request', (req) => {
    const command = new URL(req.url()).pathname.match(/^\/commands\/(.+)$/)?.[1]
    if (!command || req.method() !== 'POST') return
    const stats = (commands[command] ??= {
      count: 0,
      totalMs: 0,
      longestMs: 0,
      pending: 0,
      failed: 0,
    })
    stats.count++
    stats.pending++
    requests.set(req, command)
  })
  const finish = (req, failed) => {
    const command = requests.get(req)
    if (!command) return
    requests.delete(req)
    const stats = commands[command]
    stats.pending--
    if (failed) stats.failed++
    const { startTime, responseEnd } = req.timing()
    if (responseEnd < 0) return
    stats.totalMs += responseEnd
    stats.longestMs = Math.max(stats.longestMs, responseEnd)
    timeline.push({ command, startTime, durationMs: responseEnd })
  }
  listen('response', (response) => {
    const command = requests.get(response.request())
    if (command && !response.ok())
      httpErrors.push({ command, status: response.status() })
  })
  listen('requestfinished', (req) => finish(req, false))
  listen('requestfailed', (req) => finish(req, true))
  return { commands, timeline, httpErrors }
}
