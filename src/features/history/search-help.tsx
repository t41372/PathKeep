/**
 * What the History search box understands: the operators the backend
 * parses, each with an example to pick.
 *
 * Responsible for: the examples and their wording.
 * Not responsible for: the sheet they are in (`search-tips.tsx`) or parsing;
 * `vault-core/src/archive/search_query.rs` is the source of truth, and
 * every operator listed here is one it handles.
 */
import { SearchTips } from '@/components/app/search-tips'
import { localDateKey } from '@/lib/backend-client/insights'
import { useI18n, type MessageKey } from '@/lib/i18n'

/** Last month's first and last day, so the date example always finds something recent. */
function lastMonth(now = new Date()) {
  const first = new Date(now.getFullYear(), now.getMonth() - 1, 1)
  const last = new Date(now.getFullYear(), now.getMonth(), 0)
  return `after:${localDateKey(first)} before:${localDateKey(last)}`
}

const examples: { query: string | (() => string); help: MessageKey }[] = [
  { query: 'site:docs.rs tokio', help: 'historySearch.help.site' },
  { query: 'tokio -smol', help: 'historySearch.help.exclude' },
  { query: '"half marathon"', help: 'historySearch.help.phrase' },
  { query: 'tokio OR tauri', help: 'historySearch.help.or' },
  { query: 'intitle:runtime', help: 'historySearch.help.intitle' },
  { query: 'inurl:issues', help: 'historySearch.help.inurl' },
  { query: 'filetype:html', help: 'historySearch.help.filetype' },
  { query: lastMonth, help: 'historySearch.help.dates' },
  { query: 'tag:reading', help: 'historySearch.help.tag' },
  { query: 'note:rewrite', help: 'historySearch.help.note' },
  { query: '/item\\?id=\\d+/', help: 'historySearch.help.regex' },
]

export function SearchHelp({ onPick }: { onPick: (query: string) => void }) {
  const { t } = useI18n()
  return (
    <SearchTips
      label={t('historySearch.help.button')}
      title={t('historySearch.help.title')}
      intro={t('historySearch.help.intro')}
      footer={t('historySearch.help.footer')}
      tips={examples.map(({ query, help }) => ({ query, help: t(help) }))}
      onPick={onPick}
    />
  )
}
