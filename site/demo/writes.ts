/**
 * The changes a visitor makes in the demo. Each is answered the way the
 * backend answers a change that went through, built from the request over
 * what the recording says now, and kept nowhere: when the app reads the
 * same thing again it gets the recording, and a reload starts over. So a
 * change takes on screen without an error, and nothing is saved. That
 * holds for Agent conversations too: a star, putting one away, the trash,
 * a new title, a project's name or place, the AI access switches. Also the
 * update check, which this build cannot do.
 *
 * Responsible for: those answers, each typed with the reply the app's own
 * client declares, so a version that changes one fails `tsc -p demo` before
 * it is recorded again. Not responsible for: reads (`backend.ts`). A
 * command not listed here gets the demo's refusal (`backend.ts`): the
 * demo does not answer what it cannot build from the recording.
 */
import type {
  agentBackupClient,
  KindTask,
} from '@/lib/backend-client/agent-backup'
import type {
  agentChatsClient,
  ChatEditRequest,
  ChatHeader,
} from '@/lib/backend-client/agent-chats'
import type {
  agentInsightsClient,
  InsightsPreferencePatch,
} from '@/lib/backend-client/agent-insights'
import type {
  agentProjectsClient,
  ProjectAction,
} from '@/lib/backend-client/agent-projects'
import type {
  AgentViewerPatch,
  agentViewerClient,
} from '@/lib/backend-client/agent-viewer'
import type {
  annotationsClient,
  UrlAnnotation,
} from '@/lib/backend-client/annotations'
import type { appClient } from '@/lib/backend-client/app'
import type { archiveClient } from '@/lib/backend-client/archive'
import type { backgroundTasksClient } from '@/lib/backend-client/background-tasks'
import type {
  AgentHint,
  AgentSourcesPatch,
  AgentToolId,
  DataKindId,
  dataKindsClient,
  KindState,
} from '@/lib/backend-client/data-kinds'
import type { desktopClient } from '@/lib/backend-client/desktop'
import type { explorerClient } from '@/lib/backend-client/explorer'
import type { insightsClient } from '@/lib/backend-client/insights'
import type { intelligenceClient } from '@/lib/backend-client/intelligence'
import type { scheduleClient } from '@/lib/backend-client/schedule'
import type { starsClient } from '@/lib/backend-client/stars'
import type { supportClient } from '@/lib/backend-client/support'
import type { updateClient } from '@/lib/backend-client/update'
import type { AppConfig } from '@/lib/types'
import { RELEASES_PAGE_URL } from '@/lib/update'
import { toast } from 'sonner'

/** What a client call resolves to: the answer the app expects back. */
type Reply<F> = F extends (...args: never[]) => Promise<infer R> ? R : never

/** What the recording says now, as the backend would answer it. */
export interface Recorded {
  /** The latest recorded answer to a read; the demo's refusal if it has none. */
  latest<T>(command: string): T
  /** The recorded answer to exactly this read, if there is one. */
  exactly<T>(command: string, args: unknown): T | undefined
  /** Every recorded answer to a read, oldest first. */
  every<T>(command: string): T[]
  /** The demo's refusal: a change it cannot build from the recording. */
  refuse(command: string): never
}

type Write = (args: never, recorded: Recorded) => unknown

/** A refusal whose screen would not draw it: said in a notice as well. */
function refuseAloud(recorded: Recorded, command: string): never {
  try {
    recorded.refuse(command)
  } catch (reason) {
    toast.error((reason as Error).message)
    throw reason
  }
}

/** A note or tags saved for a page, over what the page had. */
function annotation(
  recorded: Recorded,
  url: string,
  change: Partial<UrlAnnotation>,
): UrlAnnotation {
  const before = recorded.exactly<UrlAnnotation | null>('get_url_annotation', {
    url,
  })
  const at = new Date().toISOString()
  return {
    url,
    notes: '',
    tags: [],
    createdAt: at,
    ...before,
    ...change,
    updatedAt: at,
  }
}

/** The installed backup schedule, as the backend reports a change to it. */
const scheduleApplied = (
  recorded: Recorded,
): Reply<typeof scheduleClient.applyInstall> => {
  const status =
    recorded.latest<Reply<typeof scheduleClient.getStatus>>('schedule_status')
  return {
    applied: true,
    platform: status.platform,
    files: status.detectedFiles,
    message: '',
    stepResults: [],
  }
}

/** A conversation's header after a mark or a new title, over the recorded one. */
function marked(
  recorded: Recorded,
  change: ChatEditRequest,
): Reply<typeof agentChatsClient.edit> {
  const header = recorded.exactly<ChatHeader>('get_agent_conversation', {
    request: { id: change.id },
  })
  // Never another conversation's header.
  if (!header) recorded.refuse('edit_agent_conversation')
  const summary = { ...header.summary }
  if (change.action === 'star') summary.starred = change.on
  if (change.action === 'archive') summary.archived = change.on
  if (change.action === 'trash') summary.trashed = true
  if (change.action === 'restore') summary.trashed = false
  if (change.action === 'rename') {
    summary.title = change.title
    summary.titleSource = 'user'
  }
  return { ...header, summary }
}

/** A background task after an action on it, as the recording last listed it. */
function taskAfter(
  recorded: Recorded,
  taskId: string,
  action: string,
): KindTask {
  let found: KindTask | undefined
  const look = (value: unknown) => {
    if (found || !value || typeof value !== 'object') return
    const task = value as KindTask
    if (task.taskId === taskId && typeof task.kind === 'string') found = task
    else Object.values(value).forEach(look)
  }
  for (const command of ['get_task_summary', 'list_background_tasks'])
    recorded.every(command).reverse().forEach(look)
  if (!found) recorded.refuse('control_background_task')
  if (action !== 'dismiss' && action !== 'dismiss-notice') return found
  return { ...found, attention: false, formatNotices: [] }
}

/** The recorded data kinds, with one kind in a new state. */
function kindsWith(
  recorded: Recorded,
  kind: DataKindId,
  state: KindState,
): Reply<typeof dataKindsClient.setState> {
  const list =
    recorded.latest<Reply<typeof dataKindsClient.list>>('list_data_kinds')
  return {
    ...list,
    kinds: list.kinds.map((row) =>
      row.kind === kind ? { ...row, state } : row,
    ),
    affectedTasks: [],
  }
}

export const writes: Record<string, Write> = {
  // Settings: the snapshot the backend sends back after saving, with the
  // visitor's settings in it. Refused: semantic search, which starts by
  // downloading a model (the app takes a refusal of that download for the
  // visitor's own change of mind), and the MCP server, which no other tool
  // could start from here.
  save_config: (
    args: { config: AppConfig },
    recorded,
  ): Reply<typeof appClient.saveConfig> => {
    const now =
      recorded.latest<Reply<typeof appClient.getSnapshot>>('app_snapshot')
    const [was, wanted] = [now.config.ai, args.config.ai]
    if (wanted.semanticIndexEnabled && !was.semanticIndexEnabled)
      refuseAloud(recorded, 'save_config')
    if (wanted.mcpEnabled && !was.mcpEnabled) recorded.refuse('save_config')
    return { ...now, config: args.config }
  },
  // These change what another read says (the stored key), so the snapshot
  // stays as recorded and the app's next read shows the same.
  store_ai_provider_api_key: (
    _: unknown,
    recorded,
  ): Reply<typeof intelligenceClient.storeProviderApiKey> =>
    recorded.latest<Reply<typeof appClient.getSnapshot>>('app_snapshot'),
  clear_ai_provider_api_key: (
    _: unknown,
    recorded,
  ): Reply<typeof intelligenceClient.clearProviderApiKey> =>
    recorded.latest<Reply<typeof appClient.getSnapshot>>('app_snapshot'),

  // Opening at login and the menu bar icon: the new state, as the OS would
  // report it.
  set_launch_at_login: (
    args: { enabled: boolean },
    recorded,
  ): Reply<typeof desktopClient.setLaunchAtLogin> => ({
    ...recorded.latest<Reply<typeof desktopClient.get>>(
      'get_desktop_integration',
    ),
    launchAtLogin: args.enabled,
  }),
  set_menu_bar_icon: (
    args: { enabled: boolean },
    recorded,
  ): Reply<typeof desktopClient.setMenuBarIcon> => ({
    ...recorded.latest<Reply<typeof desktopClient.get>>(
      'get_desktop_integration',
    ),
    menuBarIcon: args.enabled,
  }),

  // The lock as it stands. Without a passcode the backend leaves the
  // session unlocked when asked to lock (`app_lock.rs`), and the app says a
  // passcode comes first; a passcode set here is not kept.
  lock_app_session: (
    _: unknown,
    recorded,
  ): Reply<typeof appClient.lockAppSession> =>
    recorded.latest<Reply<typeof appClient.getLockStatus>>('app_lock_status'),
  set_app_lock_passcode: (
    _: unknown,
    recorded,
  ): Reply<typeof appClient.setAppLockPasscode> =>
    recorded.latest<Reply<typeof appClient.getLockStatus>>('app_lock_status'),
  clear_app_lock_passcode: (
    _: unknown,
    recorded,
  ): Reply<typeof appClient.clearAppLockPasscode> =>
    recorded.latest<Reply<typeof appClient.getLockStatus>>('app_lock_status'),

  // A page's note and tags, saved over what it had.
  set_url_notes: (
    args: {
      request: { url: string; notes: string; sourceProfile?: string | null }
    },
    recorded,
  ): Reply<typeof annotationsClient.setUrlNotes> =>
    annotation(recorded, args.request.url, {
      notes: args.request.notes,
      sourceProfile: args.request.sourceProfile ?? null,
    }),
  replace_url_tags: (
    args: {
      request: { url: string; tags: string[]; sourceProfile?: string | null }
    },
    recorded,
  ): Reply<typeof annotationsClient.replaceUrlTags> =>
    annotation(recorded, args.request.url, {
      tags: args.request.tags,
      sourceProfile: args.request.sourceProfile ?? null,
    }),

  // The backend answers these with nothing.
  set_star: (): Reply<typeof starsClient.setStar> => undefined,
  unset_star: (): Reply<typeof starsClient.unsetStar> => undefined,
  mark_og_images_shown: (): Reply<typeof explorerClient.markOgImagesShown> =>
    undefined,
  set_site_category: (): Reply<typeof insightsClient.setSiteCategory> =>
    undefined,
  // The app's own error log; the demo keeps none.
  record_frontend_error: () => undefined,

  // Back up now, a moment after the last backup (the demo's clock stands
  // there): a run that found nothing new. The app reads only the run and
  // its warnings (`backup-runner.tsx`).
  run_backup_now: (
    _: unknown,
    recorded,
  ): Reply<typeof archiveClient.runBackupNow> => {
    const last =
      recorded.latest<Reply<typeof appClient.getSnapshot>>('app_snapshot')
        .recentRuns[0]
    const at = new Date().toISOString()
    return {
      dueSkipped: false,
      run: last && {
        ...last,
        id: last.id + 1,
        startedAt: at,
        finishedAt: at,
        trigger: 'manual',
        newVisits: 0,
        newUrls: 0,
        newDownloads: 0,
      },
      profiles: [],
      warnings: [],
    }
  },

  // The backup schedule: set, removed or repaired as asked.
  apply_schedule: (
    _: unknown,
    recorded,
  ): Reply<typeof scheduleClient.applyInstall> => scheduleApplied(recorded),
  remove_schedule: (
    _: unknown,
    recorded,
  ): Reply<typeof scheduleClient.removeInstall> => scheduleApplied(recorded),
  repair_schedule: (
    _: unknown,
    recorded,
  ): Reply<typeof scheduleClient.repairInstall> => scheduleApplied(recorded),

  // Background jobs: as they stand.
  run_ai_queue_jobs: (
    _: unknown,
    recorded,
  ): Reply<typeof intelligenceClient.runQueueJobs> =>
    recorded.latest<Reply<typeof intelligenceClient.getQueueStatus>>(
      'load_ai_queue_status',
    ),
  retry_intelligence_job: (
    _: unknown,
    recorded,
  ): Reply<typeof intelligenceClient.retryRuntimeJob> =>
    recorded.latest<Reply<typeof intelligenceClient.getRuntime>>(
      'load_intelligence_runtime',
    ),
  cancel_intelligence_job: (
    _: unknown,
    recorded,
  ): Reply<typeof intelligenceClient.cancelRuntimeJob> =>
    recorded.latest<Reply<typeof intelligenceClient.getRuntime>>(
      'load_intelligence_runtime',
    ),

  // Checking for an update: the demo cannot update itself, and says so the
  // way the app does for any build that cannot, with the releases page.
  check_for_app_update: (
    _: unknown,
    recorded,
  ): Reply<typeof updateClient.checkForAppUpdate> => ({
    availability: {
      supported: false,
      checkedAt: new Date().toISOString(),
      available: false,
      currentVersion:
        recorded.latest<Reply<typeof appClient.getBuildInfo>>('app_build_info')
          .version,
      version: null,
      notes: null,
      publishedAt: null,
      error: null,
      downloadUrl: RELEASES_PAGE_URL,
    },
    pendingUpdate: null,
  }),

  // Agent conversations: a star, putting one away, the trash and back, a
  // new title; the header after it, over the recorded one.
  edit_agent_conversation: (
    args: { request: ChatEditRequest },
    recorded,
  ): Reply<typeof agentChatsClient.edit> => marked(recorded, args.request),
  // A project's name, its place among the pinned, a section: the next
  // version of the arrangement, as the backend numbers it.
  edit_agent_project: (
    args: { request: { version: number; action: ProjectAction } },
    recorded,
  ): Reply<typeof agentProjectsClient.edit> => ({
    version: args.request.version + 1,
    createdId:
      args.request.action.kind === 'createSection'
        ? `demo-section-${crypto.randomUUID()}`
        : null,
    viewToken: recorded.latest<Reply<typeof agentProjectsClient.list>>(
      'list_agent_projects',
    ).viewToken,
  }),
  // The reader's switches, the AI access switches, the scratch folders,
  // the Insights range and cost switches: the whole set after the change.
  set_agent_viewer_preferences: (
    args: { request: AgentViewerPatch },
    recorded,
  ): Reply<typeof agentViewerClient.setPreferences> => ({
    ...recorded.latest<Reply<typeof agentViewerClient.preferences>>(
      'get_agent_viewer_preferences',
    ),
    ...args.request,
  }),
  set_agent_insights_preferences: (
    args: { request: InsightsPreferencePatch },
    recorded,
  ): Reply<typeof agentInsightsClient.setPreferences> => ({
    ...recorded.latest<Reply<typeof agentInsightsClient.preferences>>(
      'get_agent_insights_preferences',
    ),
    ...args.request,
  }),
  dismiss_agent_hint: (args: {
    request: { hint: AgentHint }
  }): Reply<typeof dataKindsClient.dismissAgentHint> => ({
    hint: args.request.hint,
    dismissed: true,
  }),
  // Which tools are backed up, and whether a backup reads .git.
  update_agent_sources: (
    args: { request: AgentSourcesPatch },
    recorded,
  ): Reply<typeof dataKindsClient.updateAgentSources> => {
    const settings =
      recorded.latest<Reply<typeof dataKindsClient.agentSettings>>(
        'get_agent_settings',
      )
    const changes = args.request.toolChanges ?? {}
    const tools = Object.keys(changes) as AgentToolId[]
    const enabledTools = [
      ...settings.policy.enabledTools.filter((tool) => changes[tool] !== false),
      ...tools.filter(
        (tool) =>
          changes[tool] === true &&
          !settings.policy.enabledTools.includes(tool),
      ),
    ]
    return {
      ...settings,
      policy: {
        ...settings.policy,
        enabledTools,
        readGit: args.request.readGit ?? settings.policy.readGit,
      },
    }
  },
  // A kind turned on, paused or off.
  set_data_kind_state: (
    args: { request: { kind: DataKindId; state: KindState } },
    recorded,
  ): Reply<typeof dataKindsClient.setState> =>
    kindsWith(recorded, args.request.kind, args.request.state),
  // Back up now (one kind, or every kind from the rail): started. The
  // recorded task list shows no backup running, so it ends at once.
  start_backup: (args: {
    request: { scope: { kind: DataKindId } }
  }): Reply<typeof agentBackupClient.start> => ({
    batchId: `demo-${crypto.randomUUID()}`,
    kinds: [
      {
        kind: args.request.scope.kind,
        decision: 'started',
        taskId: `demo-${crypto.randomUUID()}`,
      },
    ],
  }),
  // Dismissing a task that needs a look, or a format notice. A browsing
  // row is dismissed by id alone; a conversation backup's task comes back
  // as it stands after the action.
  control_background_task: (
    args: {
      request: { taskId: string; action: string; expectedToken?: string }
    },
    recorded,
  ):
    | Reply<typeof agentBackupClient.control>
    | Reply<typeof backgroundTasksClient.dismiss> =>
    args.request.expectedToken === undefined
      ? { taskId: args.request.taskId, dismissed: true }
      : {
          task: taskAfter(recorded, args.request.taskId, args.request.action),
        },
  // A read the app stops: it has already ended here.
  cancel_agent_read: (): Reply<typeof dataKindsClient.cancelAgentRead> => ({
    state: 'cancelled',
  }),

  // Exporting: as when the save dialog is closed, nothing written and
  // nothing to say (`export-row.tsx`).
  export_history: (): Reply<typeof archiveClient.exportHistory> => null,
  export_agent_conversation: (): Reply<
    typeof agentChatsClient.exportConversation
  > => null,
  cancel_agent_export: (args: {
    request: { exportId: string }
  }): Reply<typeof agentChatsClient.cancelExport> => ({
    exportId: args.request.exportId,
    cancelled: false,
  }),
  // Showing a file in Finder: a browser has none to show it in.
  open_path_in_file_manager: (): Reply<
    typeof supportClient.openPathInFileManager
  > => '',
  reveal_logs: (): Reply<typeof supportClient.revealLogs> => '',
}
