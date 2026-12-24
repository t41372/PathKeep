/**
 * What the words of a search ask for, and where a text has it: the app's
 * own rules (`src-tauri/crates/agent-history/src/search/`: `tokenizer.rs`,
 * `plan.rs`, `evaluator.rs`), for the page's search of the recorded
 * conversations (`words.ts`).
 *
 * Responsible for: reading a query, the places in one message that satisfy
 * it, and which words are spelled almost like one of it. Not responsible for: which messages are searched, cards,
 * counts and order (`words.ts`).
 */

import type { SpellingChange } from '@/lib/backend-client/agent-search'

/** The app's OpenCC tables, as their files are. */
export interface Dictionaries {
  /** `TSCharacters.txt`: traditional characters and their simplified form. */
  characters: string
  /** `TWPhrasesRev.txt`: words Taiwan and the mainland write differently. */
  phrases: string
}

/** A query the app refuses before it searches, with its code. */
export class BadQuery extends Error {
  code: string

  constructor(code: string, message: string) {
    super(message)
    this.code = code
  }
}

/** One match: which of the texts, its string indexes, and whether it is the words as typed. */
export interface Place {
  part: number
  from: number
  to: number
  exact: boolean
}

interface Word {
  from: number
  to: number
  whole: string
  /** An identifier from each of its inner words on: `userdata`, `data`. */
  endings: readonly string[]
}

interface Term {
  word: string
  /** Only the beginning is asked for, also of an inner word. */
  open: boolean
}

interface Path {
  terms: Term[]
  /** `git hub` for `github`, or the other way round: never exact. */
  joined?: boolean
  /** A similar spelling, and the word as typed it stands for. */
  instead?: Instead
}

/** The word as typed, and the one of the archive that was taken for it. */
export type Instead = readonly [from: string, to: string]

/** What one message, or one title, has of what a query asks. */
export interface Found {
  /** In the order of the texts; none unless everything asked is there. */
  places: Place[]
  /** Each thing asked is there as typed. */
  exact: boolean
  instead: Instead[]
}

export const nothing: Found = { places: [], exact: false, instead: [] }

/** What stands together: each step takes one of its paths, right after the last. */
interface Unit {
  steps: Path[][]
  /** The unit is this one Latin word, unquoted. */
  latin: string | null
}

export interface Query {
  /** What the texts of one message have. */
  find: (parts: string[]) => Found
  /** What a title has of what `intitle:` asks; null when nothing asks. */
  title: ((title: string) => Found) | null
  /** Something is asked of the messages, not only of the title. */
  body: boolean
  regex: boolean
  /** The words a similar spelling can stand in for: as typed, and as compared. */
  correctable: Instead[]
  understood: {
    excluded: string[]
    title: string[]
    after: string | null
    before: string | null
  }
}

const cjk =
  '\\u2e80-\\u2fff\\u3005\\u3040-\\u30ff\\u31f0-\\u31ff\\u3400-\\u4dbf\\u4e00-\\u9fff\\uac00-\\ud7af\\uf900-\\ufaff\\uff66-\\uff9d\\u{20000}-\\u{323af}'
const marks =
  '[\\u0300-\\u036f\\u3099\\u309a\\uff9e\\uff9f\\u1ab0-\\u1aff\\u1dc0-\\u1dff]'
const letter = '[\\p{Alphabetic}\\p{N}_]'
/** A Chinese, Japanese or Korean character alone, or a run of anything else. */
const wordPattern = new RegExp(
  `(?=[${cjk}])${letter}${marks}*|(?:(?![${cjk}])${letter}${marks}*)+`,
  'gu',
)
const oneCjk = new RegExp(`^[${cjk}]$`, 'u')
/** An accent on a Latin letter; the marks of other scripts mean something. */
const accents = /([a-z\u00c0-\u024f\u1e00-\u1eff])\p{M}+/giu
/** Words longer than this many bytes are kept by their beginning. */
const LONGEST = 128

const letters = (text: string) => [...text].length
const none: readonly string[] = []
const lower = (text: string) => text.toLowerCase()

/** From every inner word on, split before the case is lost: `HTTPResponse` at `R`. */
function endingsOf(word: string): readonly string[] {
  const snake = word.includes('_')
  if (word.length > LONGEST || (!snake && !/\p{Lu}/u.test(word))) return none
  const characters = [...word]
  const starts: number[] = []
  let compact = ''
  characters.forEach((one, i) => {
    if (one === '_') return
    const [before, after] = [characters[i - 1] ?? '_', characters[i + 1] ?? '']
    const hump =
      /\p{Lu}/u.test(one) &&
      (/\p{Ll}/u.test(before) ||
        (/\p{Lu}/u.test(before) && /\p{Ll}/u.test(after)))
    if ((before === '_' && snake) || hump) starts.push(compact.length)
    compact += lower(one)
  })
  return starts
    .map((start) => compact.slice(start))
    .filter((ending) => letters(ending) >= 3)
}

const rows = (file: string) =>
  file.split('\n').flatMap((line) => {
    const [key, values] = line.trim().split('\t')
    return !key || key.startsWith('#') || !values
      ? []
      : [[key, values.split(/\s+/)[0]] as const]
  })

/** Reads queries, given the tables that make 说话 and 說話 one word. */
export function queryReader({ characters, phrases }: Dictionaries) {
  const simplified = new Map(
    rows(characters).filter(([a, b]) => letters(a) === 1 && letters(b) === 1),
  )
  const fold = (text: string) =>
    [...text].map((one) => simplified.get(one) ?? one).join('')
  const regional = new Map<string, Set<string>>()
  for (const [left, right] of rows(phrases).map((row) => row.map(fold)))
    for (const [key, other] of [
      [left, right],
      [right, left],
    ]) {
      const others = regional.get(key) ?? new Set()
      if (other !== key) others.add(other)
      regional.set(key, others)
    }
  const longest = Math.max(0, ...[...regional.keys()].map(letters))

  function split(text: string): Word[] {
    return [...text.matchAll(wordPattern)].map((match) => {
      const [raw] = match
      const place = { from: match.index, to: match.index + raw.length }
      if (oneCjk.test(raw) && raw.normalize('NFKC') === raw)
        return { ...place, whole: fold(raw), endings: none }
      const clean = /^[\w]+$/.test(raw)
        ? raw
        : raw
            .normalize('NFKC')
            .normalize('NFD')
            .replace(accents, '$1')
            .normalize('NFC')
      return { ...place, whole: lower(clean), endings: endingsOf(clean) }
    })
  }
  // The same texts are read for every search.
  const known = new Map<string, Word[]>()
  const wordsOf = (text: string) => {
    let words = known.get(text)
    if (!words) known.set(text, (words = split(text)))
    return words
  }

  const path = (words: string[], open: boolean): Path => ({
    terms: words.map((word, i) => ({
      word,
      open: open && i === words.length - 1 && letters(word) >= 3,
    })),
  })

  /** `correct` is null where no similar spelling is taken. */
  function unitOf(
    text: string,
    quoted: boolean,
    correct: { changes: SpellingChange[]; seen: Instead[] } | null,
  ): Unit | null {
    const changed = new Map<number, SpellingChange>()
    const words = split(text).map(({ whole, from, to }, i) => {
      if (correct && !quoted && /^[a-z]{4,128}$/.test(whole)) {
        const typed = text.slice(from, to)
        correct.seen.push([typed, whole])
        const change = correct.changes.find((one) => one.from === typed)
        if (change) changed.set(i, change)
      }
      return whole
    })
    if (words.length === 0) return null
    const steps: Path[][] = []
    let [start, i] = [0, 0]
    while (i < words.length) {
      const change = changed.get(i)
      if (change) {
        const last = i + 1 === words.length
        if (start < i) steps.push([path(words.slice(start, i), false)])
        steps.push([
          path([words[i]], last),
          // The last word finds its longer forms without any correction.
          ...change.to
            .filter((to) => !(last && to.startsWith(words[i])))
            .map((to): Path => ({
              ...path([to], false),
              instead: [change.from, to],
            })),
        ])
        i += 1
        start = i
        continue
      }
      const run = words.slice(i, i + longest)
      const end = run.findIndex((word) => !oneCjk.test(word))
      const here = end < 0 ? run : run.slice(0, end)
      const size = here.findLastIndex((_, n) =>
        regional.has(here.slice(0, n + 1).join('')),
      )
      const others = regional.get(here.slice(0, size + 1).join(''))
      if (size >= 0 && others && others.size > 0) {
        if (start < i) steps.push([path(words.slice(start, i), false)])
        steps.push([
          path(here.slice(0, size + 1), false),
          ...[...others].map((other) => path([...other], false)),
        ])
        start = i + size + 1
      }
      i += Math.max(1, size + 1)
    }
    if (start < words.length) steps.push([path(words.slice(start), !quoted)])
    const latin =
      !quoted && words.length === 1 && /^[a-z]{2,}$/.test(words[0])
        ? words[0]
        : null
    if (latin && latin.length >= 5)
      for (let at = 2; at <= latin.length - 2; at += 1)
        steps[0].push({
          ...path([latin.slice(0, at), latin.slice(at)], false),
          joined: true,
        })
    return { steps, latin }
  }

  const PARTNERS: Record<string, string> = {
    '"': '"“”',
    '“': '"“”',
    '”': '"“”',
    '「': '」',
    '『': '』',
  }

  /** The pieces between spaces, a quoted run whole; `quote` is where it starts. */
  function pieces(query: string) {
    const out: { value: string; quote: number | null }[] = []
    let [value, quote, closes]: [string, number | null, string | null] = [
      '',
      null,
      null,
    ]
    const push = () => {
      if (value.trim()) out.push({ value: value.trim(), quote })
      ;[value, quote] = ['', null]
    }
    const all = [...query]
    for (let i = 0; i < all.length; i += 1) {
      const one = all[i]
      if (closes?.includes(one)) closes = null
      else if (closes && one === '\\') value += all[(i += 1)] ?? ''
      else if (
        !closes &&
        one in PARTNERS &&
        (value === '' || value === '-' || value.endsWith(':'))
      ) {
        quote ??= value.length
        closes = PARTNERS[one]
      } else if (!closes && /\s/.test(one)) push()
      else value += one
    }
    push()
    return out
  }

  /** How `word` has what `term` asks: as typed, only by a beginning, or not. */
  function has(term: Term, word: Word): 'exact' | 'more' | null {
    if (word.whole === term.word) return 'exact'
    if (!term.open) return null
    const compact = term.word.replaceAll('_', '')
    return word.whole.startsWith(term.word) ||
      (letters(compact) >= 3 &&
        [word.whole, ...word.endings].some((one) => one.startsWith(compact)))
      ? 'more'
      : null
  }

  type End = { last: number; exact: boolean; instead: Instead[] }

  /** The ends a unit can have when it starts at `at`. */
  function ends(unit: Unit, words: Word[], at: number): End[] {
    let open: End[] = [{ last: at - 1, exact: true, instead: [] }]
    for (const step of unit.steps) {
      const next = open.flatMap((before) =>
        step.flatMap(({ terms, joined, instead }): End[] => {
          const how = terms.map((term, i) => {
            const word = words[before.last + 1 + i]
            return word ? has(term, word) : null
          })
          return how.includes(null)
            ? []
            : [
                {
                  last: before.last + terms.length,
                  exact: before.exact && !joined && !how.includes('more'),
                  instead: instead
                    ? [...before.instead, instead]
                    : before.instead,
                },
              ]
        }),
      )
      // Of the ways to one end, the one closest to what was typed.
      next.sort(
        (a, b) =>
          a.last - b.last ||
          a.instead.length - b.instead.length ||
          Number(b.exact) - Number(a.exact),
      )
      open =
        unit.steps.length === 1
          ? next
          : next.filter((one, i) => one.last !== next[i - 1]?.last)
      if (open.length === 0) break
    }
    return open
  }

  /** Every place that has one of `units`: by where it starts, the best there. */
  function placesOf(units: Unit[], parts: string[]) {
    const found = new Map<string, Place>()
    const instead: Instead[] = []
    parts.forEach((text, part) => {
      const words = wordsOf(text)
      words.forEach(({ from }, at) => {
        const here = units.flatMap((unit) => ends(unit, words, at))
        if (here.length === 0) return
        instead.push(...here.flatMap((one) => one.instead))
        const [best] = here.sort(
          (a, b) => Number(b.exact) - Number(a.exact) || b.last - a.last,
        )
        found.set(`${part}:${at}`, {
          part,
          from,
          to: words[best.last].to,
          exact: best.exact,
        })
      })
    })
    return { found, instead }
  }

  /** Each of `required` has a unit in the texts, and none of `excluded` is. */
  function matcher(required: Unit[][], excluded: Unit[]) {
    return (parts: string[]): Found => {
      const all = new Map<string, Place>()
      const instead: Instead[] = []
      let exact = true
      for (const group of required) {
        const one = placesOf(group, parts)
        if (one.found.size === 0) return nothing
        exact &&= [...one.found.values()].some((place) => place.exact)
        instead.push(...one.instead)
        for (const [key, place] of one.found) {
          const other = all.get(key)
          if (
            !other ||
            (Number(place.exact) - Number(other.exact) || place.to - other.to) >
              0
          )
            all.set(key, place)
        }
      }
      if (excluded.length > 0 && placesOf(excluded, parts).found.size > 0)
        return nothing
      const places = [...all.values()].sort(
        (a, b) => a.part - b.part || a.from - b.from,
      )
      return { places, exact, instead }
    }
  }

  function read(query: string, changes: SpellingChange[] = []): Query {
    const understood: Query['understood'] = {
      excluded: [],
      title: [],
      after: null,
      before: null,
    }
    const pattern = /^\/(.*)\/$/s.exec(query.trim())?.[1]
    if (pattern !== undefined) {
      let compiled: RegExp
      try {
        compiled = new RegExp(pattern, 'giu')
      } catch {
        throw new BadQuery('invalid_regex', 'invalid search regular expression')
      }
      return {
        find: (parts) => {
          const places = parts.flatMap((text, part) =>
            [...text.matchAll(compiled)].map((match) => ({
              part,
              from: match.index,
              to: match.index + match[0].length,
              exact: true,
            })),
          )
          return { places, exact: places.length > 0, instead: [] }
        },
        title: null,
        body: true,
        regex: true,
        correctable: [],
        understood,
      }
    }
    const correct = { changes, seen: [] as Instead[] }
    const required: Unit[][] = []
    const excluded: Unit[] = []
    const titles: Unit[][] = []
    /** Whether the group before it stands right next to each group. */
    const beside: boolean[] = []
    let [previous, or] = [false, false]
    for (const { value, quote } of pieces(query)) {
      const quoted = quote !== null
      if (!quoted && lower(value) === 'or') {
        ;[or, previous] = [previous, false]
        continue
      }
      // `-m` and `--force` are options someone looks for.
      const minus =
        quote !== 0 &&
        (quoted ? /^-[^-]/su : /^-(?![-]|[a-z]$)./isu).test(value)
      const text = minus ? value.slice(1) : value
      const [, name, rest] =
        quote === 0 ? [] : (/^([a-z]+):(.*)$/is.exec(text) ?? [])
      const operator = minus ? null : lower(name ?? '')
      if (minus) {
        const unit = unitOf(text, quoted, null)
        if (unit) {
          excluded.push(unit)
          understood.excluded.push(text)
        }
      } else if (operator === 'title' || operator === 'intitle') {
        const unit = unitOf(rest!.trim(), quoted, correct)
        if (unit) {
          titles.push([unit])
          understood.title.push(rest!.trim())
        }
      } else if (operator === 'after' || operator === 'before') {
        const day = rest!.trim()
        if (!/^\d{4}([-/]\d\d[-/]\d\d)?$/.test(day))
          throw new BadQuery('invalid_input', 'invalid search date')
        understood[operator] = day
      } else {
        const unit = unitOf(text, quoted, correct)
        if (unit) {
          if (or) required.at(-1)!.push(unit)
          else {
            beside.push(previous)
            required.push([unit])
          }
          ;[previous, or] = [true, false]
          continue
        }
      }
      ;[previous, or] = [false, false]
    }
    // Two Latin words next to each other can also be written as one.
    required.forEach((group, i) => {
      const before = required[i - 1]
      if (!beside[i] || group.length !== 1 || before.length !== 1) return
      const [a, b] = [before[0].latin, group[0].latin]
      if (!a || !b) return
      for (const unit of [before[0], group[0]])
        unit.steps[0].push({ ...path([a + b], false), joined: true })
    })
    if (required.length === 0 && titles.length === 0)
      throw new BadQuery(
        'nothing_to_find',
        'enter a word, phrase, title or /regex/',
      )
    const title = matcher(titles, [])
    return {
      find: required.length > 0 ? matcher(required, excluded) : () => nothing,
      title: titles.length > 0 ? (text) => title([text]) : null,
      body: required.length > 0,
      regex: false,
      correctable: correct.seen,
      understood,
    }
  }

  return { read, wordsOf }
}

/** The changes, letter by letter, that make one word the other. */
function apart(a: string, b: string): number {
  let row = Array.from({ length: b.length + 1 }, (_, i) => i)
  for (let i = 1; i <= a.length; i += 1) {
    const next = [i]
    for (let j = 1; j <= b.length; j += 1)
      next.push(
        Math.min(
          next[j - 1] + 1,
          row[j] + 1,
          row[j - 1] + Number(a[i - 1] !== b[j - 1]),
        ),
      )
    row = next
  }
  return row[b.length]
}

/** The `known` words up to `distance` letters away; short words allow one. */
export function similarTo(
  correctable: Instead[],
  known: Iterable<string>,
  distance: number,
): SpellingChange[] {
  const words = [...known].filter((word) => /^[a-z]+$/.test(word))
  return correctable.flatMap(([from, word]) => {
    const most = word.length < 6 ? 1 : distance
    const to = words.filter(
      (one) =>
        one !== word &&
        Math.abs(one.length - word.length) <= most &&
        apart(word, one) <= most,
    )
    return to.length > 0 ? [{ from, to }] : []
  })
}
