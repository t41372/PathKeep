/**
 * The backend's events on one channel, read from the bridge's `/events` the
 * way a window gets them, for specs that check what the app reported while
 * work ran (a download, an update as the archive opens).
 *
 * Not responsible for: what the screen showed; read the page for that.
 */
import { resolveDesktopBridgeEnv } from '../../../scripts/pathkeep-dev-desktop-bridge.mjs'

export interface BridgeEvents<T> {
  /** Every event so far, in arrival order; it keeps growing. */
  all: T[]
  /** When each of `all` arrived (`Date.now()`). */
  at: number[]
  close(): void
}

/**
 * Listens to `channel` from now on. The bridge replays nothing, so listen
 * before starting the work; a restarted app is a new stream.
 */
export async function recordBridgeEvents<T>(
  channel: string,
): Promise<BridgeEvents<T>> {
  const { devIpcUrl } = resolveDesktopBridgeEnv(process.env)
  const stop = new AbortController()
  const response = await fetch(`${devIpcUrl}/events`, {
    headers: { accept: 'text/event-stream' },
    signal: stop.signal,
  })
  if (!response.ok || !response.body)
    throw new Error(`The bridge's event stream answered ${response.status}.`)
  const all: T[] = []
  const at: number[] = []
  const reader = response.body.pipeThrough(new TextDecoderStream()).getReader()
  void (async () => {
    let buffer = ''
    try {
      for (;;) {
        const { value, done } = await reader.read()
        if (done) return
        buffer += value
        let end = buffer.indexOf('\n\n')
        while (end >= 0) {
          const block = buffer.slice(0, end)
          buffer = buffer.slice(end + 2)
          end = buffer.indexOf('\n\n')
          let name = ''
          let data = ''
          for (const line of block.split('\n')) {
            if (line.startsWith('event:')) name = line.slice(6).trim()
            else if (line.startsWith('data:')) data += line.slice(5).trim()
          }
          if (name === channel && data) {
            all.push(JSON.parse(data) as T)
            at.push(Date.now())
          }
        }
      }
    } catch {
      // Closed, or the app went away.
    }
  })()
  return { all, at, close: () => stop.abort() }
}
