/**
 * What a recording run collects in the page: every command the app sent
 * through the real bridge with its answer, every search with the events
 * it streamed, and every Agent read (Insights, Records search, find, a
 * look at the tools' folders) with its frames. `record.ts` reads it out at
 * the end of the walk.
 */
import type {
  SearchEvent,
  SearchRequest,
  SearchStarted,
} from '@/lib/backend-client/search'
import type { RecordedCall, RecordedRead, RecordedSearch } from '../backend'

export interface RecordLog {
  calls: RecordedCall[]
  searches: RecordedSearch[]
  reads: RecordedRead[]
}

declare global {
  var pathkeepDemoLog: RecordLog | undefined
}

export const log: RecordLog = (globalThis.pathkeepDemoLog ??= {
  calls: [],
  searches: [],
  reads: [],
})

export function logSearch(
  request: SearchRequest,
  started: SearchStarted,
): SearchEvent[] {
  const events: SearchEvent[] = []
  log.searches.push({ request, started, events })
  return events
}

export function logRead(
  command: string,
  request: unknown,
  started: RecordedRead['started'],
): unknown[] {
  const frames: unknown[] = []
  log.reads.push({ command, request, started, frames })
  return frames
}
