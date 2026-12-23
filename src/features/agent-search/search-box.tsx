/**
 * The Records search box (`agent-history.md` §3.2): it searches on Enter or
 * its search button, never while typing, and an input method's Enter picks
 * a candidate; Esc or the clear button returns to the list at once. `/`
 * anywhere outside a text field comes here, and so does ⌘F / Ctrl+F while
 * no conversation is open (with one open, ⌘F finds in it). A "?" lists what
 * the words can say; in semantic mode there is none, and the placeholder
 * asks for a description instead of words.
 *
 * Not responsible for: what the box holds or what a search does with the
 * URL (the workbench owns `use-search-draft.ts`).
 */
import { Search, X } from 'lucide-react'
import { useEffect, useRef } from 'react'
import { SearchSubmitButton } from '@/components/app/search-submit'
import { SearchTips } from '@/components/app/search-tips'
import { Input } from '@/components/ui/input'
import { localDateKey } from '@/lib/backend-client/insights'
import type { SearchDraft } from '@/lib/hooks/use-search-draft'
import { useI18n, type MessageKey } from '@/lib/i18n'

function isTyping(target: EventTarget | null) {
  return (
    target instanceof HTMLElement &&
    (target.isContentEditable ||
      ['INPUT', 'TEXTAREA', 'SELECT'].includes(target.tagName))
  )
}

/** Last month's first and last day, so the example always finds something recent. */
function lastMonth(now = new Date()) {
  const first = new Date(now.getFullYear(), now.getMonth() - 1, 1)
  const last = new Date(now.getFullYear(), now.getMonth(), 0)
  return `backup after:${localDateKey(first)} before:${localDateKey(last)}`
}

/** What the backend's query reads (`agent-history/src/search/`), nothing more. */
const tips: { query: string | (() => string); help: MessageKey }[] = [
  { query: 'backup restore', help: 'agentSearch.tips.words' },
  { query: '"backup plan"', help: 'agentSearch.tips.phrase' },
  { query: 'backup OR restore', help: 'agentSearch.tips.or' },
  { query: 'backup -test', help: 'agentSearch.tips.exclude' },
  { query: 'intitle:backup', help: 'agentSearch.tips.title' },
  { query: lastMonth, help: 'agentSearch.tips.dates' },
  { query: '/v\\d+\\.\\d+/', help: 'agentSearch.tips.regex' },
]

export function SearchBox({
  box,
  scoped,
  semantic,
  readerOpen,
  onSearch,
}: {
  box: SearchDraft
  /** On a project's page: "search this project". */
  scoped: boolean
  /** Searches by meaning (`mode=semantic`). */
  semantic: boolean
  readerOpen: boolean
  /** Searches these words at once (a tip was picked). */
  onSearch: (query: string) => void
}) {
  const { t } = useI18n()
  const input = useRef<HTMLInputElement>(null)

  useEffect(() => {
    const onKey = (event: KeyboardEvent) => {
      if (event.defaultPrevented) return
      const find =
        (event.metaKey || event.ctrlKey) &&
        !event.altKey &&
        event.key.toLowerCase() === 'f'
      if (find && !readerOpen) {
        event.preventDefault()
        input.current?.focus()
        input.current?.select()
        return
      }
      if (
        event.key === '/' &&
        !event.metaKey &&
        !event.ctrlKey &&
        !event.altKey &&
        !isTyping(event.target)
      ) {
        event.preventDefault()
        input.current?.focus()
        input.current?.select()
      }
    }
    window.addEventListener('keydown', onKey)
    return () => window.removeEventListener('keydown', onKey)
  }, [readerOpen])

  return (
    <div className="relative flex min-w-0 flex-1 items-center">
      <Search
        className="pointer-events-none absolute left-2.5 size-4 text-muted-foreground"
        aria-hidden
      />
      <Input
        ref={input}
        type="search"
        value={box.draft}
        aria-label={t('agentSearch.box.label')}
        placeholder={t(
          semantic
            ? scoped
              ? 'agentSearch.box.placeholderSemanticProject'
              : 'agentSearch.box.placeholderSemantic'
            : scoped
              ? 'agentSearch.box.placeholderProject'
              : 'agentSearch.box.placeholder',
        )}
        onChange={(event) => box.type(event.target.value)}
        onKeyDown={box.onKeyDown}
        className="h-9 rounded-lg bg-card pr-[84px] pl-8 text-[13px] [&::-webkit-search-cancel-button]:hidden"
      />
      <span className="absolute right-1.5 flex items-center gap-1">
        {box.draft ? (
          <button
            type="button"
            aria-label={t('agentSearch.box.clear')}
            onClick={() => {
              box.clear()
              input.current?.focus()
            }}
            className="flex size-5 items-center justify-center rounded-full bg-muted text-muted-foreground hover:text-foreground"
          >
            <X className="size-3" aria-hidden />
          </button>
        ) : (
          <kbd
            aria-hidden
            className="pointer-events-none rounded-[5px] border px-1.5 font-mono text-[11px] text-muted-foreground"
          >
            /
          </kbd>
        )}
        {!semantic && (
          <SearchTips
            label={t('historySearch.help.button')}
            title={t('historySearch.help.title')}
            intro={t('agentSearch.tips.intro')}
            footer={t('agentSearch.tips.footer')}
            tips={tips.map(({ query, help }) => ({ query, help: t(help) }))}
            // Over the empty reader: the other way it covers the nav rail.
            align="start"
            onPick={onSearch}
          />
        )}
        <SearchSubmitButton
          pending={box.pending}
          disabled={box.draft.trim() === ''}
          onClick={box.send}
        />
      </span>
    </div>
  )
}
