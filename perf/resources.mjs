/**
 * Sample the desktop and its descendants through procfs, including worker children.
 * Written bytes are what the tree sent to storage (`write_bytes` less
 * `cancelled_write_bytes` in /proc/<pid>/io), counted when pages are dirtied, so a
 * file written and deleted before writeback counts nothing. A process's io file
 * also holds the children it has reaped, so the sum over the processes alive at a
 * tick counts every write of the tree once, the exited ones included. A process
 * whose parent exits first leaves the tree, and its writes with it.
 */
import { readFileSync, readdirSync } from 'node:fs'
import { execFileSync } from 'node:child_process'
const hz = Number(execFileSync('getconf', ['CLK_TCK']))
const pageSize = Number(execFileSync('getconf', ['PAGESIZE']))
export function sampleTree(pid, includeStartup = false) {
  let peak = 0
  const cpu = new Map()
  let firstWritten = 0
  let written = 0
  let firstTick = true
  const tick = () => {
    let rss = 0
    let sum = 0
    for (const [id, fields] of tree(pid)) {
      const key = id + '-' + fields[19]
      const ticks = Number(fields[11]) + Number(fields[12])
      const state = cpu.get(key) ?? {
        start: firstTick && !includeStartup ? ticks : 0,
      }
      cpu.set(key, { ...state, last: ticks })
      rss += Number(fields[21]) * pageSize
      sum += writtenBytes(id) ?? 0
    }
    peak = Math.max(peak, rss)
    if (firstTick && !includeStartup) firstWritten = sum
    written = sum
    firstTick = false
  }
  tick()
  const timer = setInterval(tick, 100)
  let result
  return () => {
    if (result) return result
    clearInterval(timer)
    tick()
    return (result = {
      peakRssBytes: peak,
      cpuSeconds:
        [...cpu.values()].reduce((n, c) => n + c.last - c.start, 0) / hz,
      writtenBytes: written - firstWritten,
    })
  }
}

/** What the tree under `pid` has sent to storage so far; two readings bracket one step. */
export function treeWritten(pid) {
  return tree(pid).reduce((n, [id]) => n + (writtenBytes(id) ?? 0), 0)
}

/** The processes under `pid`, itself included, with their stat fields after the name. */
function tree(pid) {
  const tasks = new Map()
  for (const name of readdirSync('/proc').filter((n) => /^\d+$/.test(n))) {
    try {
      const row = readFileSync('/proc/' + name + '/stat', 'utf8')
      tasks.set(+name, row.slice(row.lastIndexOf(')') + 2).split(' '))
    } catch (error) {
      if (error.code !== 'ENOENT' && error.code !== 'ESRCH') throw error
    }
  }
  const members = []
  for (const [id, fields] of tasks) {
    let parent = id
    while (parent && parent !== pid) parent = Number(tasks.get(parent)?.[1])
    if (parent) members.push([id, fields])
  }
  return members
}

function writtenBytes(id) {
  let text
  try {
    text = readFileSync('/proc/' + id + '/io', 'utf8')
  } catch (error) {
    if (error.code === 'ENOENT' || error.code === 'ESRCH') return null
    throw error
  }
  const field = (name) =>
    Number(text.match(new RegExp('^' + name + ': (\\d+)$', 'm'))[1])
  return field('write_bytes') - field('cancelled_write_bytes')
}
