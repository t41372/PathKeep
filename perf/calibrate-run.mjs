/** Record the kernel's effective limits alongside the calibration. */
import assert from 'node:assert/strict'
import { readFile, writeFile } from 'node:fs/promises'
import { calibrate } from './calibration.mjs'
const group = (await readFile('/proc/self/cgroup', 'utf8'))
  .trim()
  .split('::')[1]
const read = async (name) =>
  (await readFile('/sys/fs/cgroup' + group + '/' + name, 'utf8')).trim()
const limits = {
  cpus: await read('cpuset.cpus.effective'),
  memoryBytes: Number(await read('memory.max')),
  swapBytes: Number(await read('memory.swap.max')),
}
assert.deepEqual(limits, {
  cpus: '0-3',
  memoryBytes: 8 * 1024 ** 3,
  swapBytes: 0,
})
const folder = '/work/runs/' + process.argv[2]
await writeFile(folder + '/limits.json', JSON.stringify(limits))
// A file run.sh wrote under /work just before it dropped the cache (or could not).
const probe = {
  file: '/work/' + process.argv[3],
  cacheDropped: process.argv[4] === 'dropped',
}
await writeFile(
  folder + '/calibration.json',
  JSON.stringify(await calibrate(probe)),
)
