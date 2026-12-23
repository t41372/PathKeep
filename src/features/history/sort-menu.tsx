/**
 * The order of History's search results: best match, newest or oldest
 * first, most visited; regex and semantic search can't give them all.
 *
 * Responsible for: the orders' names and why some can't be picked.
 * Not responsible for: the menu (`order-menu.tsx`), which orders a mode
 * offers (`sortsFor` in history-params.ts) or remembering the pick (the
 * URL's `sort`).
 */
import { OrderMenu } from '@/components/app/order-menu'
import { useI18n } from '@/lib/i18n'
import {
  searchSorts,
  sortsFor,
  type SearchMode,
  type SearchSort,
} from './history-params'

export function SortMenu({
  mode,
  sort,
  onSort,
}: {
  mode: SearchMode
  sort: SearchSort
  onSort: (sort: SearchSort) => void
}) {
  const { t } = useI18n()
  const offered = sortsFor(mode)
  return (
    <OrderMenu
      value={sort}
      choices={searchSorts.map((option) => ({
        value: option,
        name: t(`historySearch.sort.${option}`),
        about: t(`historySearch.sort.about.${option}`),
        disabled: !offered.includes(option),
      }))}
      label={(order) => t('historySearch.sort.label', { order })}
      note={
        mode === 'regex'
          ? t('historySearch.sort.regexNote')
          : mode === 'semantic'
            ? t('historySearch.sort.semanticNote')
            : null
      }
      onChange={onSort}
    />
  )
}
