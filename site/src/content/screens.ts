/**
 * The app's pictures on the page. Each is the app's whole window, never a
 * part of it, so it looks the way the app does; one set per language, each
 * in the language of its page (`hero-lab/capture-screens.ts` takes them).
 */

import { local } from './address'
import { langs, type Feature, type Lang, type Space } from './copy'

export interface Screen {
  /** The picture's name inside each language's folder under `/screens/`. */
  file: string
  alt: Record<Lang, string>
}

/** Every picture's size in pixels: the window at 1360×860, twice over. */
export const screenSize = { width: 2720, height: 1720 }

/** Where a screen's picture for a language lives. */
export const screenSrc = (screen: Screen, lang: Lang) =>
  local(`/screens/${langs.find((l) => l.lang === lang)!.slug}/${screen.file}`)

/**
 * What the floating windows show of each space: the app's home page, where
 * it opens, and a conversation beside the list (the Agent space has no home
 * page).
 */
export const screens: Record<Space['id'], Screen> = {
  browsing: {
    file: 'browsing-home.webp',
    alt: {
      en: 'PathKeep’s home page: what is saved, the last 30 days, this day in earlier years',
      'zh-TW': 'PathKeep 的首頁：存了多少、近 30 天的瀏覽、往年今日',
      'zh-CN': 'PathKeep 的首页：存了多少、近 30 天的浏览、往年今日',
    },
  },
  agent: {
    file: 'agent-chats.webp',
    alt: {
      en: 'An Agent conversation, open beside the list of them',
      'zh-TW': '一段 Agent 對話，旁邊是所有對話的清單',
      'zh-CN': '一段 Agent 对话，旁边是所有对话的列表',
    },
  },
}

/** The screens of the features that have one, for the wall (`Features.astro`). */
export const featureScreens: Partial<Record<Feature['id'], Screen>> = {
  search: {
    file: 'browsing-search.webp',
    alt: {
      en: 'Searching the history with the pattern /tokio|smol/',
      'zh-TW': '用正規表示式 /tokio|smol/ 搜尋紀錄',
      'zh-CN': '用正则表达式 /tokio|smol/ 搜索记录',
    },
  },
  history: {
    file: 'browsing-history.webp',
    alt: {
      en: 'Visits by day, grouped by each stretch of browsing',
      'zh-TW': '造訪依日期、依同一段瀏覽排好',
      'zh-CN': '访问按日期、按同一段浏览排好',
    },
  },
  insights: {
    file: 'browsing-insights.webp',
    alt: {
      en: 'Insights: visits, searches and active time, month by month, and the most visited sites',
      'zh-TW': '洞察：瀏覽、搜尋與活躍時間，每個月的走勢，最常去的網站',
      'zh-CN': '洞察：浏览、搜索与活跃时间，每个月的走势，最常去的网站',
    },
  },
  agent: {
    file: 'agent-insights.webp',
    alt: {
      en: 'Agent insights: hours worked, tokens, cost and every day of the year',
      'zh-TW': 'Agent 洞察：工作時間、token、費用，和一年裡的每一天',
      'zh-CN': 'Agent 洞察：工作时间、token、费用，和一年里的每一天',
    },
  },
}
