/**
 * Whether words on screen can be read to the end. A box that clips what runs
 * past it cuts a chart's label at its side, or ends a number in "…".
 */
import { expect, type Locator } from '@playwright/test'

/** No text in `parts` is cut off, by a part itself or by a box inside it. */
export async function expectWholeText(parts: Locator) {
  const cut = await parts.evaluateAll((elements) =>
    elements.flatMap((element) => {
      const found: string[] = []
      const texts = document.createTreeWalker(element, NodeFilter.SHOW_TEXT)
      while (texts.nextNode()) {
        const range = document.createRange()
        range.selectNodeContents(texts.currentNode)
        const text = range.getBoundingClientRect()
        let box = texts.currentNode.parentElement
        while (box && element.contains(box)) {
          if (getComputedStyle(box).overflowX !== 'visible') {
            const edge = box.getBoundingClientRect()
            const past = Math.max(
              edge.left - text.left,
              text.right - edge.right,
            )
            if (past > 0.1)
              found.push(
                `${texts.currentNode.nodeValue}: ${past.toFixed(1)} px`,
              )
          }
          box = box.parentElement
        }
      }
      return found
    }),
  )
  expect(cut, 'text cut off').toEqual([])
}
