/** A streaming command answers with an ID before the search or Insights work completes.
 * Chromium timestamps each SSE delivery. Keep frame times and discard the message contents.
 */

export async function watchStreams(page, signal) {
  const session = await page.context().newCDPSession(page)
  const starts = new Map()
  const sources = new Map()
  const reads = []
  const onResponse = (response) => {
    const command = new URL(response.url()).pathname.split('/').at(-1)
    if (
      ![
        'start_search',
        'search_agent_conversations',
        'get_agent_insights',
      ].includes(command) ||
      response.request().method() !== 'POST' ||
      !response.ok()
    )
      return
    reads.push(
      response.json().then((body) => {
        starts.set(body.sessionId ?? body.streamId, {
          command,
          started: response.request().timing().startTime,
        })
      }),
    )
  }
  page.on('response', onResponse)
  signal.addEventListener('abort', () => page.off('response', onResponse), {
    once: true,
  })
  session.on('Network.requestWillBeSent', (event) => {
    const match = new URL(event.request.url).pathname.match(
      /^\/(?:previews|searches)\/([^/]+)\/events$/,
    )
    if (match)
      sources.set(event.requestId, {
        id: match[1],
        offset: (event.wallTime - event.timestamp) * 1000,
        frames: 0,
      })
  })
  session.on('Network.eventSourceMessageReceived', (event) => {
    const stream = sources.get(event.requestId)
    if (!stream) return
    const at = stream.offset + 1000 * event.timestamp
    stream.firstAt ??= at
    stream.lastAt = at
    stream.frames++
  })
  await session.send('Network.enable')
  return async () => {
    await Promise.all(reads)
    await session.detach()
    return [...sources.values()]
      .filter((stream) => starts.has(stream.id))
      .map((stream) => {
        const { command, started } = starts.get(stream.id)
        return {
          command,
          started,
          frames: stream.frames,
          firstFrameMs: stream.frames ? stream.firstAt - started : null,
          lastFrameMs: stream.frames ? stream.lastAt - started : null,
        }
      })
  }
}
