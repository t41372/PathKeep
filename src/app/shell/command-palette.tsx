/**
 * ⌘K palette ("Search and commands"): jump to a page, a conversation or a
 * project, run an action, switch spaces, or find a record. Groups, in
 * order (`data-spaces.md` §6):
 * - Go to: every page of every space that is on, written
 *   `{space} · {page}`, then Ask, Background tasks and Settings;
 * - Actions: "Back up now" backs up every kind that is on (as "Back up
 *   everything now" does); with two or more spaces on, each also has its
 *   own, which backs up only that kind, also while it is paused, like its
 *   backup page's button;
 * - Switch to: the other spaces, when two or more are on;
 * - each space's own results (registry `palette`): once the archive is
 *   searched, or from the start for a space that lists recent records
 *   (Agent conversations and their projects); ending, once searched, in a
 *   row that searches its list page for the same words.
 *
 * Typing filters Go to, Actions and Switch to as it goes: they are on
 * screen already, and Enter runs the first one the words match. Searching
 * the archive waits for Enter on 「Search “…”」, the first row when no
 * command matches (`data-spaces.md` §6): every search reads the whole
 * archive. Words changed after a search leave its results on screen,
 * dimmed, until the next Enter.
 *
 * Not responsible for: what a space's results are or how they are found;
 * each space brings its own.
 */
import {
  ListChecks,
  Lock,
  MessageCircle,
  MessageCirclePlus,
  Moon,
  RefreshCw,
  Search,
  Settings,
  Sun,
  type LucideIcon,
} from 'lucide-react'
import { Suspense, useMemo, useState } from 'react'
import { useNavigate } from 'react-router-dom'
import { PendingSearchNote } from '@/components/app/search-submit'
import {
  CommandDialog,
  CommandEmpty,
  CommandGroup,
  CommandInput,
  CommandItem,
  CommandList,
  CommandShortcut,
} from '@/components/ui/command'
import { useI18n } from '@/lib/i18n'
import {
  spaceKeyLabel,
  spacePagePath,
  spaceSearchPath,
  useSpacesOn,
  type Space,
} from '@/lib/spaces'
import { useTheme } from '@/lib/theme'
import { useBackUpEverything } from '@/features/agent-backup/use-back-up-everything'
import { useStartAgentBackup } from '@/features/agent-backup/use-start-backup'
import { useBackupRunner } from '../backup-runner'
import { useCurrentSpace, useSwitchSpace } from './current-space'
import { SpaceTile } from './space-switcher'
import { shortcutLabel } from '@/lib/runtime'

interface PaletteItem {
  id: string
  icon: LucideIcon
  label: string
  hint?: string
  run: () => void
}

/** The archive search the data groups show: its words, and which Enter it was. */
interface Searched {
  term: string
  id: number
}

/** Every Enter is its own search, also for the same words in a later opening. */
let searches = 0

export function CommandPalette({
  open,
  onOpenChange,
  onLock,
}: {
  open: boolean
  onOpenChange: (open: boolean) => void
  onLock: () => void
}) {
  const { t } = useI18n()
  const navigate = useNavigate()
  const { resolved, setPreference } = useTheme()
  const backup = useBackupRunner()
  const everything = useBackUpEverything()
  const agentBackup = useStartAgentBackup()
  const current = useCurrentSpace()
  const switchTo = useSwitchSpace()
  const [query, setQuery] = useState('')
  const [searched, setSearched] = useState<Searched | null>(null)
  const typed = query.trim()
  // Different words than the search on screen: its results wait, dimmed.
  const outdated = searched !== null && typed !== searched.term
  const on = useSpacesOn()

  const type = (value: string) => {
    setQuery(value)
    // An empty box is no search: back to what the palette lists unasked.
    if (value.trim() === '') setSearched(null)
  }
  const search = () => setSearched({ term: typed, id: ++searches })
  const close = () => {
    onOpenChange(false)
    setQuery('')
    setSearched(null)
  }
  const go = (to: string) => {
    close()
    void navigate(to)
  }

  const groups = useMemo(() => {
    const needle = query.trim().toLowerCase()
    const matches = (label: string) =>
      !needle || label.toLowerCase().includes(needle)
    const pageItems: PaletteItem[] = [
      ...on.flatMap((space) =>
        space.pages.map((page) => {
          const to = spacePagePath(space, page)
          return {
            id: `page:${to}`,
            icon: page.icon,
            label: t('spaces.palette.page', {
              // The short name: "Browsing · History" reads better than
              // repeating the page's word after the full name.
              space: t(space.shortName),
              page: t(page.label),
            }),
            run: () => go(to),
          }
        }),
      ),
      {
        id: 'page:/ask',
        icon: MessageCircle,
        label: t('shell.nav.ask'),
        run: () => go('/ask'),
      },
      {
        id: 'page:/tasks',
        icon: ListChecks,
        label: t('spaces.tasks.title'),
        run: () => go('/tasks'),
      },
      {
        id: 'page:/settings',
        icon: Settings,
        label: t('shell.nav.settings'),
        run: () => go('/settings'),
      },
    ]
    // One kind on its own, like its backup page's "Back up now".
    const spaceBackups: PaletteItem[] =
      on.length > 1
        ? on.map((space) => ({
            id: `backup:${space.id}`,
            icon: space.icon,
            label: t('shell.palette.backupSpace', { space: t(space.name) }),
            run: () => {
              close()
              if (space.kind === 'agent-history') void agentBackup.start()
              else void backup.run({ kindSpecific: true })
            },
          }))
        : []
    const actionItems: PaletteItem[] = [
      {
        id: 'backup',
        icon: RefreshCw,
        label: t('shell.palette.backupNow'),
        run: () => (close(), everything.run()),
      },
      ...spaceBackups,
      {
        id: 'theme',
        icon: resolved === 'dark' ? Sun : Moon,
        label: t('shell.palette.toggleTheme'),
        run: () => (
          close(),
          setPreference(resolved === 'dark' ? 'light' : 'dark')
        ),
      },
      {
        id: 'lock',
        icon: Lock,
        label: t('shell.palette.lock'),
        hint: shortcutLabel('L'),
        run: () => (close(), onLock()),
      },
      {
        id: 'chat',
        icon: MessageCirclePlus,
        label: t('shell.palette.newChat'),
        run: () => go('/ask?new=1'),
      },
    ]
    const others =
      on.length > 1
        ? on
            .map((space, index) => ({ space, index }))
            .filter(
              ({ space }) => space.id !== current.id && matches(t(space.name)),
            )
        : []
    return {
      pages: pageItems.filter((item) => matches(item.label)),
      actions: actionItems.filter((item) => matches(item.label)),
      others,
    }
    // `go` and `close` only close over stable setters.
    // eslint-disable-next-line react-hooks/exhaustive-deps
  }, [
    query,
    t,
    resolved,
    backup.run,
    everything.run,
    agentBackup.start,
    onLock,
    current.id,
    on,
  ])

  return (
    <CommandDialog
      open={open}
      onOpenChange={(next) => (next ? onOpenChange(true) : close())}
      title={t('shell.palette.title')}
      description={t('shell.palette.description')}
      shouldFilter={false}
      className="sm:max-w-xl"
    >
      <CommandInput
        value={query}
        onValueChange={type}
        placeholder={t('shell.palette.placeholder')}
      />
      <CommandList className="max-h-[420px]">
        <CommandEmpty>{t('shell.palette.empty')}</CommandEmpty>
        {groups.pages.length > 0 && (
          <CommandGroup heading={t('shell.palette.pages')}>
            {groups.pages.map((item) => (
              <PaletteRow key={item.id} item={item} />
            ))}
          </CommandGroup>
        )}
        {groups.actions.length > 0 && (
          <CommandGroup heading={t('shell.palette.actions')}>
            {groups.actions.map((item) => (
              <PaletteRow key={item.id} item={item} />
            ))}
          </CommandGroup>
        )}
        {groups.others.length > 0 && (
          <CommandGroup heading={t('spaces.palette.switchTo')}>
            {groups.others.map(({ space, index }) => (
              <CommandItem
                key={space.id}
                value={`space:${space.id}`}
                onSelect={() => (close(), switchTo(space))}
              >
                <SpaceTile space={space} size="sm" />
                <span>{t(space.name)}</span>
                {index < 9 && (
                  <CommandShortcut>{spaceKeyLabel(index + 1)}</CommandShortcut>
                )}
              </CommandItem>
            ))}
          </CommandGroup>
        )}
        {typed !== '' && (
          // After the commands the words match, so Enter runs the first of
          // them; with none, this row is first and Enter searches the archive.
          <CommandItem value="search-archive" onSelect={search}>
            <Search />
            <span className="truncate">
              {t('spaces.palette.searchArchive', { query: typed })}
            </span>
          </CommandItem>
        )}
        {open && searched && outdated && (
          <PendingSearchNote query={searched.term} className="px-3 py-1.5" />
        )}
        {/* Mounted while the palette is open, also before a search: the
            first Enter then starts a search in an update, not in a fresh
            mount (which development builds run twice). */}
        {open &&
          on.map(
            (space) =>
              space.palette && (
                <SpaceResults
                  key={space.id}
                  space={space}
                  palette={space.palette}
                  searched={searched}
                  outdated={outdated}
                  go={go}
                />
              ),
          )}
      </CommandList>
      <div className="flex gap-4 border-t px-3 py-2 text-[11px] text-muted-foreground">
        <span>↑↓ {t('shell.palette.hintNavigate')}</span>
        <span>↵ {t('shell.palette.hintOpen')}</span>
      </div>
    </CommandDialog>
  )
}

/** A space's own group: its results, then the row that searches its list page. */
function SpaceResults({
  space,
  palette,
  searched,
  outdated,
  go,
}: {
  space: Space
  palette: NonNullable<Space['palette']>
  searched: Searched | null
  outdated: boolean
  go: (to: string) => void
}) {
  const { t } = useI18n()
  const { Results } = palette
  const heading = t(palette.heading)
  const term = searched?.term ?? ''
  const searchRow =
    palette.searchRow === false || term === '' ? null : (
      <CommandItem
        value={`search:${space.id}`}
        onSelect={() => go(spaceSearchPath(space, term))}
      >
        <Search />
        <span className="truncate">
          {t('spaces.palette.search', { space: t(space.name), query: term })}
        </span>
      </CommandItem>
    )
  return (
    <Suspense
      fallback={
        searchRow && <CommandGroup heading={heading}>{searchRow}</CommandGroup>
      }
    >
      <Results
        term={term}
        searchId={searched?.id ?? 0}
        outdated={outdated}
        open={go}
        heading={heading}
        searchRow={searchRow}
      />
    </Suspense>
  )
}

function PaletteRow({ item }: { item: PaletteItem }) {
  const Icon = item.icon
  return (
    <CommandItem value={item.id} onSelect={item.run}>
      <Icon />
      <span>{item.label}</span>
      {item.hint && <CommandShortcut>{item.hint}</CommandShortcut>}
    </CommandItem>
  )
}
