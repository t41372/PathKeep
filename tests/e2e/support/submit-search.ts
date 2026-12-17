import type { Locator } from '@playwright/test'

/** Submit the archive search once. A timed scenario types each character and
 * checks the transport before Enter. Ordinary E2E callers can fill at once. */
export async function searchFor(
  box: Locator,
  text: string,
  typing?: { delay: number; beforeEnter: () => Promise<void> },
) {
  if (typing) {
    await box.fill('')
    await box.pressSequentially(text, { delay: typing.delay })
    await typing.beforeEnter()
  } else {
    await box.fill(text)
  }
  await box.press('Enter')
}
