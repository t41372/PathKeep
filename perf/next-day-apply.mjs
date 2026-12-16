/**
 * Puts one day of use (`perf/next-day.mjs`) into the everyday sources, and
 * takes it out again.
 *
 *   node perf/next-day-apply.mjs apply <sources> <day> <journal> [hours]
 *   node perf/next-day-apply.mjs hour <journal> <k>
 *   node perf/next-day-apply.mjs revert <journal>
 *
 * With `hours`, the day arrives the way an hourly backup sees it: `apply`
 * puts in the new, replaced and removed files and the first hour of what the
 * grown ones gained, and `hour <journal> <k>` (k = 2 … hours) adds the next
 * hour. A grown file's new bytes are cut into that many parts of about the
 * same size, each ending at a line break, as a tool appends whole records.
 *
 * The day cannot be a copy of the sources. PathKeep knows an Agent source
 * folder by its device, inode and creation time (`capture/grant.rs`), so a
 * copied `.claude` is another folder and the backup refuses it
 * (`root-changed`). The day goes into the folders the archive was made from:
 * a file that grew gets the new bytes appended in place, as the tools write
 * them; a new file is copied in; a replaced one and the folders the day
 * names as deleted (`removed` in its `next-day.json`) are moved aside. Files
 * the day does not hold are not touched, so their ctimes stay as the archive
 * saw them.
 *
 * The journal is written before anything changes, and each revert step can
 * run again, so a run that stopped halfway is undone by the next one
 * (`perf/run.sh` reverts any journal it finds). A file that grew is cut back
 * to its old length and gets its old times back; its ctime stays new, which
 * PathKeep reads as changed, as it is on every run.
 */
import assert from 'node:assert/strict'
import {
  closeSync,
  copyFileSync,
  cpSync,
  existsSync,
  fsyncSync,
  lstatSync,
  mkdirSync,
  openSync,
  readSync,
  readdirSync,
  readFileSync,
  renameSync,
  rmSync,
  truncateSync,
  utimesSync,
  writeSync,
} from 'node:fs'
import { dirname, join, relative } from 'node:path'

const [command, ...args] = process.argv.slice(2)
if (command === 'apply') apply(...args)
else if (command === 'hour') hour(args[0], Number(args[1]))
else if (command === 'revert') revert(args[0])
else {
  console.error(
    'usage: next-day-apply.mjs apply <sources> <day> <journal> [hours] | hour <journal> <k> | revert <journal>',
  )
  process.exit(2)
}

function apply(sources, day, journal, hours = '1') {
  const parts = Number(hours)
  assert.ok(Number.isInteger(parts) && parts >= 1, 'hours is a whole number')
  assert.ok(!existsSync(journal), journal + ' exists: revert it first')
  const held = journal + '.held'
  assert.ok(!existsSync(held), held + ' exists without its journal')
  const ops = []
  diff(sources, day, ops)
  for (const removed of JSON.parse(readFileSync(join(day, 'next-day.json')))
    .removed)
    ops.push({ op: 'remove', path: join(sources, removed) })
  assert.ok(
    ops.every((op) => !relative(sources, op.path).startsWith('..')),
    'every change stays inside the sources',
  )
  ops.forEach((op, i) => {
    if (op.op === 'replace' || op.op === 'remove')
      op.held = join(held, String(i))
  })
  // Folders that gain or lose an entry get their times back too, so the
  // sources end each run as they began.
  const folders = [
    ...new Set(
      ops.filter((op) => op.op !== 'append').map((op) => dirname(op.path)),
    ),
  ].map((path) => {
    const { atimeMs, mtimeMs } = lstatSync(path)
    return { path, atimeMs, mtimeMs }
  })
  for (const op of ops)
    if (op.op === 'append') op.cuts = cuts(op.from, op.size, parts)
  const text = JSON.stringify(
    { sources, day, held, ops, folders, hours: parts },
    null,
    1,
  )
  const fd = openSync(journal, 'wx')
  writeSync(fd, text)
  fsyncSync(fd)
  closeSync(fd)
  mkdirSync(held)
  for (const op of ops) {
    if (op.op === 'append') appendRange(op.from, op.path, op.size, op.cuts[0])
    else if (op.op === 'create')
      cpSync(op.from, op.path, { recursive: true, preserveTimestamps: true })
    else if (op.op === 'replace') {
      renameSync(op.path, op.held)
      copyFileSync(op.from, op.path)
    } else renameSync(op.path, op.held)
  }
  const count = (name) => ops.filter((op) => op.op === name).length
  console.error(
    `next day applied: ${count('append')} grown, ${count('create')} new, ` +
      `${count('replace')} replaced, ${count('remove')} removed`,
  )
}

/** Adds hour `k` of what each grown file gained. */
function hour(journal, k) {
  const { ops, hours } = JSON.parse(readFileSync(journal, 'utf8'))
  assert.ok(Number.isInteger(k) && k >= 2 && k <= hours, 'k is 2 … ' + hours)
  for (const op of ops)
    if (op.op === 'append') {
      assert.equal(
        lstatSync(op.path).size,
        op.cuts[k - 2],
        op.path + ' is at hour ' + (k - 1),
      )
      appendRange(op.from, op.path, op.cuts[k - 2], op.cuts[k - 1])
    }
  console.error(`hour ${k} of ${hours} applied`)
}

function revert(journal) {
  const { held, ops, folders } = JSON.parse(readFileSync(journal, 'utf8'))
  for (const op of [...ops].reverse()) {
    if (op.op === 'create') rmSync(op.path, { recursive: true, force: true })
    else if (op.op === 'append') {
      if (!existsSync(op.path)) continue
      if (lstatSync(op.path).size > op.size) truncateSync(op.path, op.size)
      utimesSync(op.path, new Date(op.atimeMs), new Date(op.mtimeMs))
    } else if (existsSync(op.held)) {
      // A replaced file is put back over its stand-in; a removed one where it was.
      if (op.op === 'remove') rmSync(op.path, { recursive: true, force: true })
      renameSync(op.held, op.path)
    }
  }
  for (const f of folders)
    utimesSync(f.path, new Date(f.atimeMs), new Date(f.mtimeMs))
  rmSync(held, { recursive: true, force: true })
  rmSync(journal)
  console.error('next day reverted: ' + ops.length + ' changes')
}

/** Lists how each entry the day holds lands in `base`. A file whose bytes are already there is left alone. */
function diff(base, day, ops) {
  for (const name of readdirSync(day).sort()) {
    const b = join(base, name)
    const d = join(day, name)
    const bs = existsSync(b) ? lstatSync(b) : null
    const ds = lstatSync(d)
    if (!bs) ops.push({ op: 'create', path: b, from: d })
    else if (bs.isDirectory() && ds.isDirectory()) diff(b, d, ops)
    else if (bs.isDirectory() || ds.isDirectory()) {
      ops.push({ op: 'remove', path: b })
      ops.push({ op: 'create', path: b, from: d })
    } else if (bs.size === ds.size && startsWith(d, b, bs.size)) continue
    else if (bs.isFile() && ds.size >= bs.size && startsWith(d, b, bs.size))
      ops.push({
        op: 'append',
        path: b,
        from: d,
        size: bs.size,
        atimeMs: bs.atimeMs,
        mtimeMs: bs.mtimeMs,
      })
    else ops.push({ op: 'replace', path: b, from: d })
  }
}

/** Whether the first `length` bytes of `file` are those of `prefix`. */
function startsWith(file, prefix, length) {
  const a = openSync(file, 'r')
  const b = openSync(prefix, 'r')
  const left = Buffer.alloc(1 << 20)
  const right = Buffer.alloc(1 << 20)
  try {
    for (let at = 0; at < length;) {
      const want = Math.min(left.length, length - at)
      const x = readSync(a, left, 0, want, at)
      const y = readSync(b, right, 0, want, at)
      if (
        x !== want ||
        y !== want ||
        !left.subarray(0, x).equals(right.subarray(0, y))
      )
        return false
      at += want
    }
    return true
  } finally {
    closeSync(a)
    closeSync(b)
  }
}

/**
 * Where each of `parts` parts of the bytes `file` has past `size` ends: about
 * the same size each, and just after a line break (the last at the end).
 */
function cuts(file, size, parts) {
  const total = lstatSync(file).size
  const ends = []
  const fd = openSync(file, 'r')
  const buffer = Buffer.alloc(1 << 16)
  try {
    for (let k = 1; k < parts; k++) {
      let at = Math.max(
        size + Math.round(((total - size) * k) / parts),
        ends.at(-1) ?? size,
      )
      for (;;) {
        const n = readSync(fd, buffer, 0, buffer.length, at)
        if (n === 0) {
          at = total
          break
        }
        const newline = buffer.subarray(0, n).indexOf(10)
        if (newline >= 0) {
          at += newline + 1
          break
        }
        at += n
      }
      ends.push(at)
    }
  } finally {
    closeSync(fd)
  }
  ends.push(total)
  return ends
}

/** Appends the bytes `from` holds in [`start`, `end`) to `to`, in place. */
function appendRange(from, to, start, end) {
  const source = openSync(from, 'r')
  const target = openSync(to, 'a')
  const buffer = Buffer.alloc(1 << 20)
  try {
    for (let at = start; at < end;) {
      const n = readSync(
        source,
        buffer,
        0,
        Math.min(buffer.length, end - at),
        at,
      )
      assert.ok(n > 0, from + ' is shorter than the day says')
      writeSync(target, buffer, 0, n)
      at += n
    }
    fsyncSync(target)
  } finally {
    closeSync(source)
    closeSync(target)
  }
}
