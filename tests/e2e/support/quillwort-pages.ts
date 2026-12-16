/**
 * Browsing `search-on-enter.spec` adds these two pages to Chrome's history
 * while a search is on screen, one backup each; `wipe.spec` counts the visits.
 */
export const PART_ONE = {
  url: 'https://e2e.example/quillwort/1',
  title: 'Quillwort walk, part one',
  visits: 2,
}
export const PART_TWO = {
  url: 'https://e2e.example/quillwort/2',
  title: 'Quillwort walk, part two',
  visits: 3,
}

export function quillwortVisitCount() {
  return PART_ONE.visits + PART_TWO.visits
}
