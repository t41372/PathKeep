/**
 * The backend's "archive open:" log line, which splits an open into its steps
 * (`vault-worker` session/laps.rs). Each open writes one line to rust.log.
 */
import { readFile, readdir } from 'node:fs/promises'
import { join } from 'node:path'

const marker = 'archive open: '

/** The newest open line under an XDG data folder, or null before the first open. */
export async function lastOpen(dataHome) {
  let last = null
  for (const entry of await readdir(dataHome, { withFileTypes: true })) {
    if (!entry.isDirectory()) continue
    const log = join(dataHome, entry.name, 'logs', 'rust.log')
    const text = await readFile(log, 'utf8').catch((error) => {
      if (error.code === 'ENOENT') return ''
      throw error
    })
    for (const line of text.split('\n')) if (line.includes(marker)) last = line
  }
  return last
}

/** "archive open: 812 ms, recovery 1 ms, archive 700 ms" → { total: 812, recovery: 1, archive: 700 } */
export function openSteps(line) {
  const [total, ...steps] = line
    .slice(line.indexOf(marker) + marker.length)
    .split(', ')
  const result = { total: Number.parseInt(total, 10) }
  for (const step of steps) {
    const match = step.match(/^(.+) (\d+) ms$/)
    if (!match) throw new Error('Unreadable open step: ' + step)
    result[match[1]] = Number(match[2])
  }
  return result
}
