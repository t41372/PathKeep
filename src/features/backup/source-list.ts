/**
 * What the Sources card lists: every profile this scan found, and every
 * saved selection it did not find. A profile the computer no longer has, or
 * one PathKeep may not read, stays listed by its last known name for as long
 * as it is selected, so the user sees it and can switch it off.
 *
 * Responsibilities: each row's status from the snapshot (the backend's
 * availability for a selected profile, the profile's own access facts for
 * one that isn't), grouping by browser, and which scan problems at a
 * browser's folders no listed profile explains (those show as a quiet line
 * under that browser, never as an app-wide warning).
 * Not responsible for: drawing (`sources-card.tsx`) or changing the
 * selection. Nothing here adds or drops a saved selection.
 */
import type { SourceStats } from '@/lib/backend-client/sources'
import { browserNameForKey } from '@/lib/browser-icons'
import type {
  AppSnapshot,
  BrowserDiscoveryIssue,
  BrowserProfile,
  SelectedBrowserSource,
} from '@/lib/types'

/**
 * What a row's badge says. `notFound`: no history here (gone, or never
 * used); `needsPermission`: the system refuses PathKeep; `unchecked`: the
 * scan couldn't tell this time.
 */
export type SourceStatus =
  'ok' | 'paused' | 'needsPermission' | 'notFound' | 'unchecked'

export interface SourceItem {
  profileId: string
  browserName: string
  profileName: string
  /** Safari's refusal is lifted in Full Disk Access; other browsers name the folder. */
  safari: boolean
  selected: boolean
  status: SourceStatus
  /** The folder PathKeep may not read, when the scan says which (`needsPermission`). */
  folder: string | null
}

export interface BrowserSources {
  browserName: string
  items: SourceItem[]
  /** Folders of this browser the scan couldn't read that no listed row explains. */
  issues: BrowserDiscoveryIssue[]
}

export interface SourceList {
  browsers: BrowserSources[]
  /** Profiles found with no history file and not selected: closed, at the end. */
  withoutHistory: SourceItem[]
}

const byAvailability: Record<
  SelectedBrowserSource['availability'],
  SourceStatus
> = {
  readable: 'ok',
  missing: 'notFound',
  denied: 'needsPermission',
  unresolved: 'unchecked',
}

/** Access codes that mean the system refused PathKeep, as the backend's `profile_issue` reads them. */
const isRefusal = (code: string) =>
  code === 'source-permission-denied' || code === 'macos-full-disk-access'

/** `chrome:Profile 1` → `chrome`; ids are `<browser>:<profile>`. */
const browserKeyOf = (profileId: string) =>
  profileId.slice(0, Math.max(0, profileId.indexOf(':')))

/** A found profile by its own facts: unselected, or selected with no availability. */
function foundStatus(profile: BrowserProfile, selected: boolean): SourceStatus {
  // A refused metadata read leaves `historyExists` false; the refusal decides.
  if (profile.accessIssue)
    return isRefusal(profile.accessIssue) ? 'needsPermission' : 'unchecked'
  if (!profile.historyExists) return 'notFound'
  if (profile.historyReadable === false) return 'unchecked'
  return selected ? 'ok' : 'paused'
}

export function sourceList(
  snapshot: Pick<
    AppSnapshot,
    | 'config'
    | 'browserProfiles'
    | 'selectedBrowserSources'
    | 'browserDiscoveryIssues'
  >,
  stats: SourceStats[] | undefined,
): SourceList {
  const selected = new Set(snapshot.config.selectedProfileIds)
  const saved = new Map(
    (snapshot.selectedBrowserSources ?? []).map((source) => [
      source.profileId,
      source,
    ]),
  )
  const issues = snapshot.browserDiscoveryIssues ?? []
  const explained = new Set<BrowserDiscoveryIssue>()
  const archived = new Map((stats ?? []).map((stat) => [stat.profileId, stat]))

  const browsers = new Map<string, BrowserSources>()
  const browserFor = (browserName: string) => {
    let entry = browsers.get(browserName)
    if (!entry) {
      entry = { browserName, items: [], issues: [] }
      browsers.set(browserName, entry)
    }
    return entry
  }
  const withoutHistory: SourceItem[] = []
  const listed = new Set<string>()

  for (const profile of snapshot.browserProfiles) {
    const isSelected = selected.has(profile.profileId)
    const availability = isSelected
      ? saved.get(profile.profileId)?.availability
      : undefined
    const status = availability
      ? byAvailability[availability]
      : foundStatus(profile, isSelected)
    const item: SourceItem = {
      profileId: profile.profileId,
      browserName: profile.browserName,
      profileName: profile.profileName,
      safari: profile.browserFamily === 'safari',
      selected: isSelected,
      status,
      folder: profile.profilePath || null,
    }
    listed.add(profile.profileId)
    if (status === 'notFound' && !isSelected) withoutHistory.push(item)
    else browserFor(profile.browserName).items.push(item)
  }

  // Saved selections this scan didn't find, in the order they were chosen.
  for (const profileId of snapshot.config.selectedProfileIds) {
    if (listed.has(profileId)) continue
    listed.add(profileId)
    const key = browserKeyOf(profileId)
    const stat = archived.get(profileId)
    const status =
      byAvailability[saved.get(profileId)?.availability ?? 'unresolved']
    let folder: string | null = null
    if (status === 'needsPermission') {
      // Its own issue names the folder. Otherwise the browser's one unreadable
      // root does; with several, or when it couldn't be checked, the quiet
      // lines under the browser name them.
      const own = issues.find((issue) => issue.profileId === profileId)
      const roots = issues.filter(
        (issue) => issue.profileId == null && issue.browserKey === key,
      )
      const blocking = own ?? (roots.length === 1 ? roots[0] : undefined)
      if (blocking) {
        explained.add(blocking)
        folder = blocking.rootPath
      }
    }
    const browserName = browserNameForKey(key) ?? stat?.browserName ?? key
    browserFor(browserName).items.push({
      profileId,
      browserName,
      profileName:
        saved.get(profileId)?.lastKnownDisplayName ??
        stat?.profileName ??
        profileId.slice(profileId.indexOf(':') + 1),
      safari: key === 'safari',
      selected: true,
      status,
      folder,
    })
  }

  for (const issue of issues) {
    if (explained.has(issue)) continue
    if (issue.profileId != null && listed.has(issue.profileId)) continue
    browserFor(
      browserNameForKey(issue.browserKey) ?? issue.browserKey,
    ).issues.push(issue)
  }

  return { browsers: [...browsers.values()], withoutHistory }
}
