import { defineMessages } from '../define'

/**
 * Starting a search of the archive, on every screen that has one
 * (`ux-principles.md`「搜尋什麼時候開始」): the box's search button, the
 * line that says which words the results on screen are for while the box
 * holds new ones, searching again when newer data exists or the rest of
 * a search couldn't load, and the line that says no page has the exact words
 * and the results are pages spelled close to them.
 */
export const search = defineMessages({
  en: {
    submit: 'Search',
    submitHint: 'Search (Enter)',
    pending: 'Results for “{query}” · press Enter to search the new text',
    again: 'Search again',
    newer: 'Newer changes aren’t in these results.',
    moreFailed: 'Couldn’t load more results.',
    similarLooking:
      'No exact match for “{query}”. Looking for pages with a similar spelling…',
    similarFound:
      'No exact match for “{query}”. These pages have a similar spelling.',
    similarWords:
      'No exact match for “{query}”, so the pages found by their words have a similar spelling.',
    similarStopped:
      'No exact match for “{query}”. Stopped looking for similar spellings.',
    stop: 'Stop',
    stopLabel: 'Stop looking for similar spellings',
  },
  'zh-CN': {
    submit: '搜索',
    submitHint: '搜索（Enter）',
    pending: '下面是“{query}”的结果 · 按 Enter 搜索新输入的文字',
    again: '重新搜索',
    newer: '最近的变更不在这些结果里。',
    moreFailed: '无法加载更多结果。',
    similarLooking: '没有完全符合“{query}”的结果，正在找拼写相近的页面…',
    similarFound: '没有完全符合“{query}”的结果，这些是拼写相近的页面。',
    similarWords:
      '没有完全符合“{query}”的结果，所以按字词找到的是拼写相近的页面。',
    similarStopped: '没有完全符合“{query}”的结果。已停止找拼写相近的页面。',
    stop: '停止',
    stopLabel: '停止找拼写相近的页面',
  },
  'zh-TW': {
    submit: '搜尋',
    submitHint: '搜尋（Enter）',
    pending: '下面是「{query}」的結果 · 按 Enter 搜尋新打的字',
    again: '重新搜尋',
    newer: '最近的變更不在這些結果裡。',
    moreFailed: '沒辦法載入更多結果。',
    similarLooking: '沒有完全符合「{query}」的結果，正在找拼法相近的頁面…',
    similarFound: '沒有完全符合「{query}」的結果，這些是拼法相近的頁面。',
    similarWords:
      '沒有完全符合「{query}」的結果，所以按字詞找到的是拼法相近的頁面。',
    similarStopped: '沒有完全符合「{query}」的結果。已停止找拼法相近的頁面。',
    stop: '停止',
    stopLabel: '停止找拼法相近的頁面',
  },
})
