import assert from 'node:assert/strict'
/** Count native pages and merge their newest rows before PathKeep reads any of them.
 * The unquoted domain is two prefix tokens. The typo falls back to the planted rare word. */
import { browserFiles } from './everyday-browsers.mjs'
import { DatabaseSync } from 'node:sqlite'
import { join } from 'node:path'

const cases = [
  ['common', 'archive', "title LIKE 'archive %'"],
  ['rare', 'raresentinel', "title LIKE '% raresentinel %'"],
  ['cjk', '台北', "title LIKE '%台北%'"],
  ['domain', 'site42.example', "url GLOB 'https://site42*.example/*'"],
  ['fragment', 'trailmarker', "url LIKE '%/trailmarker/%'"],
  ['phrase', '"field journal"', "title LIKE '% field journal %'"],
  ['typo', 'raresentinl', "title LIKE '% raresentinel %'"],
  [
    'absent',
    'quartz lantern',
    "title LIKE '%quartz%' AND title LIKE '%lantern%'",
  ],
]

export function searchFacts(root) {
  const results = cases.map(([name, query]) => ({
    name,
    query,
    count: 0,
    visits: 0,
    rows: [],
  }))
  for (const file of browserFiles) {
    const db = new DatabaseSync(join(root, file), { readOnly: true })
    try {
      const firefox = file.endsWith('places.sqlite')
      const table = firefox ? 'moz_places' : 'urls'
      const stamp = firefox
        ? 'last_visit_date/1000'
        : 'last_visit_time/1000-11644473600000'
      for (const [index, [, , where]] of cases.entries()) {
        const match = ' FROM ' + table + ' WHERE ' + where
        const counts = db
          .prepare(
            'SELECT count(*) AS pages,coalesce(sum(visit_count),0) AS visits' +
              match,
          )
          .get()
        const result = results[index]
        result.count += counts.pages
        result.visits += counts.visits
        result.rows.push(
          ...db
            .prepare(
              'SELECT title,url,' +
                stamp +
                ' AS stamp' +
                match +
                ' ORDER BY stamp DESC LIMIT 101',
            )
            .all(),
        )
      }
    } finally {
      db.close()
    }
  }
  return results.map(({ rows, ...facts }) => {
    rows.sort((a, b) => b.stamp - a.stamp)
    return { ...facts, newest: rows[0] ?? null, secondPage: rows[100] ?? null }
  })
}

/** Daily counts from the native visit tables, independent of the archive's Insights build. */
export function browsingCalendar(root) {
  const days = {}
  for (const file of browserFiles) {
    const firefox = file.endsWith('places.sqlite')
    const table = firefox ? 'moz_historyvisits' : 'visits'
    const epoch = firefox
      ? 'visit_date/1000000'
      : 'visit_time/1000000-11644473600'
    const db = new DatabaseSync(join(root, file), { readOnly: true })
    try {
      for (const { day, visits } of db
        .prepare(
          'SELECT date(' +
            epoch +
            ",'unixepoch') AS day, count(*) AS visits FROM " +
            table +
            ' GROUP BY day',
        )
        .iterate()) {
        days[day] = (days[day] ?? 0) + visits
      }
    } finally {
      db.close()
    }
  }
  assert.equal(
    Object.values(days).reduce((sum, n) => sum + n, 0),
    1_000_000,
  )
  return days
}

/** Source-side verification for the site, search and page drill-ins. */
export function drillCounts(root, rareUrl) {
  const counts = { site: 0, search: 0, page: 0, siteDays: {} }
  for (const file of browserFiles) {
    const firefox = file.endsWith('places.sqlite')
    const db = new DatabaseSync(join(root, file), { readOnly: true })
    try {
      const query = db.prepare(
        'SELECT coalesce(sum(visit_count),0) AS n FROM ' +
          (firefox ? 'moz_places' : 'urls') +
          ' WHERE url GLOB ?',
      )
      const source = firefox
        ? 'moz_places p JOIN moz_historyvisits v ON v.place_id=p.id'
        : 'urls p JOIN visits v ON v.url=p.id'
      const stamp = firefox
        ? 'v.visit_date/1000000'
        : 'v.visit_time/1000000-11644473600'
      for (const { day, n } of db
        .prepare(
          'SELECT date(' +
            stamp +
            ",'unixepoch') AS day,count(*) AS n FROM " +
            source +
            " WHERE p.url GLOB 'https://site42.example/*' GROUP BY day",
        )
        .iterate())
        counts.siteDays[day] = (counts.siteDays[day] ?? 0) + n
      for (const [key, pattern] of Object.entries({
        site: 'https://site42.example/*',
        search: 'https://www.google.com/search?q=everyday+fixture&source=*',
        page: rareUrl,
      }))
        counts[key] += query.get(pattern).n
    } finally {
      db.close()
    }
  }
  return counts
}

/** Check a relevance-ranked witness against the matching native pages. This lets the
 * UI use Best match while exact counts stay independent of the archive search engine. */
export function isNativeMatch(root, name, row) {
  const clause = cases.find(([id]) => id === name)[2]
  for (const file of browserFiles) {
    const db = new DatabaseSync(join(root, file), { readOnly: true })
    try {
      const table = file.endsWith('places.sqlite') ? 'moz_places' : 'urls'
      if (
        db
          .prepare(
            'SELECT 1 FROM ' +
              table +
              ' WHERE url=? AND title=? AND (' +
              clause +
              ')',
          )
          .get(row.url, row.title)
      )
        return true
    } finally {
      db.close()
    }
  }
  return false
}
