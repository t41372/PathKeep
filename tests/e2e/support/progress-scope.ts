/**
 * Responsibilities: define the progress scenario's browser visits and how many it adds.
 * Not responsible for writing browser files, product state or calculating counts from the backend.
 */
import { fixture, type FixtureVisit } from './fixture'

/**
 * Pages the scenario backs up and then gives new titles: more than one
 * embedding batch (64 texts), so an update has one batch answered while the
 * service holds the next.
 */
export const PROGRESS_PAGES = 100

/** A page's title; numbers of one width, so no title is part of another. */
const titled = (kind: string, i: number) =>
  `${kind} progress page ${String(i).padStart(3, '0')}`

/** Shared by the progress scenario and the final wipe so every appended visit is accounted for. */
export function progressScopeVisits(): {
  original: FixtureVisit[]
  updated: FixtureVisit[]
  afterPause: FixtureVisit[]
} {
  const now = fixture().now
  const urls = Array.from(
    { length: PROGRESS_PAGES },
    (_, i) => `https://progress-scope.example/page/${i}`,
  )
  return {
    original: urls.flatMap((url, page) =>
      Array.from({ length: 2 }, (_, visit) => ({
        url,
        title: titled('Original', page),
        at: now - 2 * 86_400_000 + page * 60_000 + visit * 1_000,
        typed: true,
        duration: 1_000,
      })),
    ),
    updated: urls.map((url, page) => ({
      url,
      title: titled('Updated', page),
      at: now + 1_000 + page * 1_000,
      typed: true,
      duration: 1_000,
    })),
    afterPause: [
      {
        url: 'https://progress-scope.example/after-pause',
        title: 'Later unplanned progress document',
        at: now + (PROGRESS_PAGES + 10) * 1_000,
        typed: true,
        duration: 1_000,
      },
    ],
  }
}

/** The final deletion preview includes all three sets. */
export function progressScopeVisitCount() {
  const { original, updated, afterPause } = progressScopeVisits()
  return original.length + updated.length + afterPause.length
}
