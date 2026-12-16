import type { Page, Request } from '@playwright/test'

/** Counts the requests the window sends to one bridge command. */
export function countRequests(
  page: Page,
  command: string,
  body?: string,
  signal?: AbortSignal,
) {
  const seen: string[] = []
  const onRequest = (request: Request) => {
    if (!request.url().endsWith(`/commands/${command}`)) return
    const data = request.postData() ?? ''
    if (body === undefined || data.includes(body)) seen.push(data)
  }
  page.on('request', onRequest)
  signal?.addEventListener(
    'abort',
    () => {
      page.off('request', onRequest)
    },
    { once: true },
  )
  return seen
}
