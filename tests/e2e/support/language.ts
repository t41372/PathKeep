/**
 * The app in another language, for the specs that read a screen in each one.
 */
import type { Page } from '@playwright/test'
import type { AppSnapshot } from '../../../src/lib/types'
import { backend } from './fixture'

export type Language = 'en' | 'zh-TW' | 'zh-CN'

/**
 * Runs `look` with the app in `language`, then puts back the language before:
 * every other spec reads the English interface. Open the page inside `look`.
 */
export async function inLanguage(
  page: Page,
  language: Language,
  look: () => Promise<void>,
) {
  const choose = async (preferredLanguage: string) => {
    const { config } = await backend<AppSnapshot>('app_snapshot')
    await backend('save_config', { config: { ...config, preferredLanguage } })
    return config.preferredLanguage
  }
  await page.addInitScript((value) => {
    localStorage.setItem('pathkeep-language-preference', value)
  }, language)
  const before = await choose(language)
  try {
    await look()
  } finally {
    await choose(before)
  }
}
