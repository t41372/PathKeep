/**
 * Plays a recorded read back: its frames one per animation frame, the way
 * the backend streams them, until the last or until the app closes it.
 */
import type { RecordedRead } from '../backend'

export function play<Frame, Started extends object>(
  read: RecordedRead,
  onFrame: (frame: Frame) => void,
): Started & { close: () => void } {
  let open = true
  const frames = structuredClone(read.frames) as Frame[]
  const next = () => {
    const frame = frames.shift()
    if (!open || !frame) return
    onFrame(frame)
    requestAnimationFrame(next)
  }
  requestAnimationFrame(next)
  return {
    ...(read.started as Started),
    close: () => {
      open = false
    },
  }
}
