/**
 * A small PNG for scenes where a person pastes a screenshot. Each tool
 * stores it its own way; the bytes are the same.
 */
import { crc32, deflateSync } from 'node:zlib'

/** The PNG's size in pixels, for checks that it was drawn whole. */
export const SCREENSHOT = { width: 96, height: 64 }

/** A PNG of a page whose fixed header covers the first line of a post. */
export function screenshot() {
  const { width, height } = SCREENSHOT
  const row = width * 3 + 1
  const raw = Buffer.alloc(row * height)
  for (let y = 0; y < height; y += 1)
    for (let x = 0; x < width; x += 1) {
      const header = y < 14
      const text = !header && y % 8 < 3 && x > 8 && x < 80 - (y % 24)
      const color = header
        ? [32, 45, 78]
        : text
          ? [60, 60, 60]
          : [250, 250, 247]
      raw.set(color, y * row + 1 + x * 3)
    }
  const chunk = (type, data) => {
    const length = Buffer.alloc(4)
    length.writeUInt32BE(data.length)
    const body = Buffer.concat([Buffer.from(type), data])
    const sum = Buffer.alloc(4)
    sum.writeUInt32BE(crc32(body))
    return Buffer.concat([length, body, sum])
  }
  const header = Buffer.alloc(13)
  header.writeUInt32BE(width, 0)
  header.writeUInt32BE(height, 4)
  header.set([8, 2, 0, 0, 0], 8)
  return Buffer.concat([
    Buffer.from([137, 80, 78, 71, 13, 10, 26, 10]),
    chunk('IHDR', header),
    chunk('IDAT', deflateSync(raw)),
    chunk('IEND', Buffer.alloc(0)),
  ])
}
