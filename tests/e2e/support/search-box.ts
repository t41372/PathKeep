/**
 * Searching the archive the way a person does: type into the box, then
 * press Enter. Typing alone searches nothing (`ux-principles.md`
 * 「搜尋什麼時候開始」), so every spec that searches goes through here or
 * presses Enter itself.
 */
import { expect, type Locator } from '@playwright/test'
import { backend } from './fixture'

export { searchFor } from './submit-search'

interface IndexerState {
  phase: string
  appliedSeq: number
  targetSeq: number
}

/**
 * Waits until the search index holds every write the archive has: a backup,
 * an import, a note, a tag or a star. A search reads the index as it is when
 * it starts and never starts over by itself (the screen offers "Search
 * again" instead), so a spec that writes and then searches for what it
 * wrote waits here first.
 */
export async function searchIndexCaughtUp() {
  await expect
    .poll(
      async () => {
        const state = await backend<IndexerState>('search_indexer_state')
        return state.phase === 'ready' && state.appliedSeq >= state.targetSeq
      },
      { message: 'the search index caught up', timeout: 60_000 },
    )
    .toBe(true)
}

/**
 * A box whose words are looked up, not written: macOS must not correct or
 * capitalize them as they are typed (`cse355` would become `Cse355` and be
 * searched as that). WebKit reads these attributes; the E2E's Linux WebKit
 * has no autocorrection, so the attributes are what can be checked.
 */
export async function expectLookupText(box: Locator) {
  await expect(box).toHaveAttribute('autocorrect', 'off')
  await expect(box).toHaveAttribute('autocapitalize', 'off')
  await expect(box).toHaveAttribute('spellcheck', 'false')
  await expect(box).toHaveAttribute('autocomplete', 'off')
}
