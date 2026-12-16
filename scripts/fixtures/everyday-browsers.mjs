/** Writes the search benchmark's four/five-visit pages into native profiles.
 * The expected page counts come from planting the terms, before PathKeep runs.
 */
import { mkdirSync, writeFileSync } from 'node:fs'
import { dirname, join } from 'node:path'
import { DatabaseSync } from 'node:sqlite'
import {
  writeChromeHistory,
  writeFirefoxPlaces,
} from './synthetic-browsers.mjs'

const end = Date.UTC(2026, 11, 5, 12)
const start = Date.UTC(2021, 11, 5, 12)
const profiles = [
  'Default',
  'Profile 1',
  'Profile 2',
  'everyday.default-release',
]

/** The inventory reads the same four physical profiles the native writer creates. */
export const browserFiles = profiles.map((name, index) =>
  index === 3
    ? 'firefox/Profiles/' + name + '/places.sqlite'
    : 'chrome/' + name + '/History',
)

/** `visits` across the profiles: 1M at the everyday tier, 14.4M at the browsing scale tier. */
export function everydayBrowsers(root, visits = 1_000_000) {
  // Pages per visit as in the 14.4M target: 2.9M pages of four or five visits.
  const pages = Math.round(visits * (2_900_000 / 14_400_000))
  const fourVisits = pages * 5 - visits
  let ordinal = 0
  const databases = browserFiles.map((relative) => {
    const firefox = relative.endsWith('places.sqlite')
    const file = join(root, relative)
    mkdirSync(dirname(file), { recursive: true })
    if (firefox) writeFirefoxPlaces(file, [])
    else writeChromeHistory(file, [])
    const db = new DatabaseSync(file)
    db.exec('BEGIN')
    return {
      db,
      firefox,
      page: db.prepare(
        firefox
          ? 'INSERT INTO moz_places VALUES (?, ?, ?, ?, 0, ?)'
          : 'INSERT INTO urls VALUES (?, ?, ?, ?, 0, ?, 0)',
      ),
      visit: db.prepare(
        firefox
          ? 'INSERT INTO moz_historyvisits VALUES (?, ?, ?, ?, 1)'
          : 'INSERT INTO visits VALUES (?, ?, ?, ?, 805306368, 10000000, 0, 0, NULL, NULL)',
      ),
    }
  })
  for (let id = 1; id <= pages; id++) {
    const db = databases[(id - 1) % profiles.length]
    const repeat = id <= fourVisits ? 4 : 5
    const domain = 'site' + (id % 20_000) + '.example'
    const rare = id === 83_333
    const cjk = id % 23 === 0
    const fragment = id % 107 === 0
    const phrase = id % 317 === 0
    const search = id % 100 === 1 && !fragment && !db.firefox
    const topic = Math.floor(id / 100) % 16
    let term = 'archive guide topic ' + topic
    if (topic % 4 === 0) term = 'everyday fixture'
    if (cjk) term = '台北天氣'
    const url = search
      ? 'https://www.google.com/search?' +
        new URLSearchParams({ q: term, source: String(id) })
      : 'https://' +
        domain +
        '/articles/' +
        (fragment ? 'trailmarker/' : '') +
        (cjk ? encodeURIComponent('台北') + '/' : '') +
        (id % 7 === 0 ? 'reference/documentation/' : '') +
        (phrase ? 'examples/community/tutorials/' : '') +
        id
    const title = [
      'archive guide topic',
      id % 16,
      cjk && '台北',
      id % 7 === 0 && 'reference documentation examples community tutorials',
      rare && 'raresentinel',
      phrase && 'webassembly field journal',
      '·',
      id,
    ]
      .filter((x) => x !== false)
      .join(' ')
    const stamp = (n) =>
      (Math.round(start + ((end - start) * n) / (visits - 1)) +
        (db.firefox ? 0 : 11_644_473_600_000)) *
      1000
    db.page.run(id, url, title, repeat, BigInt(stamp(ordinal + repeat - 1)))
    if (search)
      db.db
        .prepare('INSERT INTO keyword_search_terms VALUES (2, ?, ?, ?)')
        .run(id, term, term)
    for (let j = 0; j < repeat; j++) {
      db.visit.run(ordinal + 1, id, BigInt(stamp(ordinal)), j ? ordinal : 0)
      ordinal++
    }
  }
  for (const { db } of databases) {
    db.exec('COMMIT')
    db.close()
  }
  writeFileSync(
    join(root, 'chrome', 'Local State'),
    JSON.stringify({
      profile: {
        info_cache: Object.fromEntries(
          profiles.slice(0, 3).map((name) => [name, { name }]),
        ),
      },
    }),
  )
  writeFileSync(
    join(root, 'firefox', 'profiles.ini'),
    '[Profile0]\nName=everyday\nIsRelative=1\nPath=Profiles/everyday.default-release\nDefault=1\n',
  )
  return { visits: ordinal, pages }
}
