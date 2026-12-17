/** Fixed work per calibration, using the same disk and cgroup as the scenarios. */
import { createHash, randomFillSync } from 'node:crypto'
import { open, rm, mkdtemp } from 'node:fs/promises'
/**
 * `probe` is a file written just before the cache was dropped, as a cold sample's archive
 * copy is, so its reads show how fast the disk answers the reads a cold start makes.
 */
export async function calibrate(probe) {
  const block = randomFillSync(Buffer.alloc(128 * 1024 * 1024))
  const dest = Buffer.alloc(block.length)
  const elapsed = async (fn) => {
    const start = performance.now()
    await fn()
    return (performance.now() - start) / 1000
  }
  const cpuSeconds = await elapsed(() => {
    const hash = createHash('sha256')
    for (let i = 0; i < 8; i++) hash.update(block)
    hash.digest()
  })
  const memorySeconds = await elapsed(() => {
    for (let i = 0; i < 32; i++) block.copy(dest)
  })
  const randomRead = await randomReads(probe.file)
  const dir = await mkdtemp('/work/calibration-')
  const file = await open(dir + '/disk', 'wx')
  try {
    const sequentialSeconds = await elapsed(async () => {
      for (let i = 0; i < 2; i++) await file.writeFile(block)
      await file.sync()
    })
    const fsyncSeconds = await elapsed(async () => {
      for (let i = 0; i < 64; i++) {
        await file.write(block, 0, 4096, 0)
        await file.sync()
      }
    })
    return {
      sha256MiBPerSecond: 1024 / cpuSeconds,
      memoryCopyMiBPerSecond: 4096 / memorySeconds,
      sequentialWriteMiBPerSecond: 256 / sequentialSeconds,
      fsyncMs: (1000 * fsyncSeconds) / 64,
      // Kept apart from a warm read: without the drop it measures the cache, not the disk.
      [probe.cacheDropped ? 'coldRandomReadMs' : 'cachedRandomReadMs']:
        randomRead,
    }
  } finally {
    await file.close()
    await rm(dir, { recursive: true })
  }
}

/** Mean time of 256 reads of 4 KiB at spread, aligned offsets, the same ones every run. */
async function randomReads(path) {
  const file = await open(path, 'r')
  try {
    const { size } = await file.stat()
    const blocks = Math.floor(size / 4096)
    const buffer = Buffer.alloc(4096)
    let state = 0x2545f491
    const start = performance.now()
    for (let i = 0; i < 256; i++) {
      state = (Math.imul(state, 1103515245) + 12345) >>> 0
      // The high bits: an LCG's low bits repeat with a short period.
      const block = Math.floor((state / 2 ** 32) * blocks)
      await file.read(buffer, 0, 4096, block * 4096)
    }
    return (performance.now() - start) / 256
  } finally {
    await file.close()
  }
}
