/**
 * This module defines typed front-end contracts for archive status, recall surfaces, and backup execution.
 *
 * Why this file exists:
 * - The UI reads these shapes as its desktop and preview contract, so unclear names here ripple through every consumer.
 * - If you need to know what a route or helper expects from the backend, this is often the fastest file to open first.
 *
 * Main declarations:
 * - `ArchiveMode`
 * - `ArchiveStatus`
 * - `BrowserProfile`
 * - `BrowserRetentionBoundary`
 * - `BackupRunOverview`
 * - `BackupProfileSummary`
 * - `BackupReport`
 * - `BackupProgressEvent`
 * - `StorageSummary`
 * - `DashboardSnapshot`
 *
 * Source-of-truth notes:
 * - Data shapes should stay aligned with the accepted architecture and feature docs rather than ad-hoc page assumptions.
 * - Prefer additive, explicit fields over ambiguous catch-all objects so the trust surface stays auditable.
 */

import type { SearchCoverage } from '../backend-client/search'
import type { ProgressLogEvent } from './import'

/**
 * Enumerates the supported archive modes.
 *
 * These type contracts are read directly by routes, helper modules, and preview fixtures, so a reader should be able to understand the shape without hunting through call sites.
 */
export type ArchiveMode = 'Plaintext' | 'Encrypted'

export interface FinishedBrowsingBackup {
  outcome: 'success' | 'partial' | 'failed' | 'interrupted'
  finishedAt: string
}

/**
 * Represents a read model or status snapshot for archive.
 *
 * These type contracts are read directly by routes, helper modules, and preview fixtures, so a reader should be able to understand the shape without hunting through call sites.
 */
export interface ArchiveStatus {
  initialized: boolean
  encrypted: boolean
  unlocked: boolean
  databasePath: string
  lastSuccessfulBackupAt?: string | null
  lastFinishedBackup?: FinishedBrowsingBackup | null
  warning?: string | null
}
/**
 * Defines the typed shape for browser profile.
 *
 * These type contracts are read directly by routes, helper modules, and preview fixtures, so a reader should be able to understand the shape without hunting through call sites.
 */
export interface BrowserProfile {
  profileId: string
  profileName: string
  browserFamily: string
  browserName: string
  userName?: string | null
  profilePath: string
  historyPath?: string | null
  faviconsPath?: string | null
  historyExists: boolean
  historyReadable?: boolean
  accessIssue?: string | null
  browserVersion?: string | null
  historyFileName: string
  historyBytes: number
  faviconsBytes: number
  supportingBytes: number
  retentionBoundary: BrowserRetentionBoundary
}

/**
 * Defines the typed shape for browser retention boundary.
 *
 * These type contracts are read directly by routes, helper modules, and preview fixtures, so a reader should be able to understand the shape without hunting through call sites.
 */
export interface BrowserRetentionBoundary {
  kind: 'browser-managed' | 'macos-safari'
  localDays?: number | null
}

/**
 * Defines the typed shape for backup run overview.
 *
 * These type contracts are read directly by routes, helper modules, and preview fixtures, so a reader should be able to understand the shape without hunting through call sites.
 */
export interface BackupRunOverview {
  id: number
  startedAt: string
  finishedAt?: string | null
  status: string
  runType?: string
  trigger?: string
  profileScope?: string[]
  manifestHash?: string | null
  profilesProcessed: number
  newVisits: number
  newUrls: number
  newDownloads: number
  /**
   * Present on `failed` runs — the backend-reported reason the run did not
   * complete. Null on successful or skipped runs.
   */
  errorMessage?: string | null
}

/**
 * Represents a condensed summary for backup profile.
 *
 * These type contracts are read directly by routes, helper modules, and preview fixtures, so a reader should be able to understand the shape without hunting through call sites.
 */
/**
 * How one selected profile ended (`ProfileOutcome`). Anything but `complete`
 * makes the run `partial`; the code says why, and is translated as a warning.
 */
export type ProfileOutcome =
  | { status: 'complete' }
  | { status: 'unavailable'; code: string }
  | { status: 'failed'; code: string }

export interface BackupProfileSummary {
  outcome: ProfileOutcome
  profileId: string
  newVisits: number
  newUrls: number
  newDownloads: number
  checkpointCreated: boolean
  notes: string[]
}

/**
 * Names one non-fatal backup warning with a stable code and typed params.
 *
 * Why this exists: backup warnings land in the run ledger and are rendered on
 * the Audit run-detail surface, so English-only prose meant a `zh` user read
 * English. The code drives catalog lookup; `message` is the fallback and
 * `diagnostic` is verbatim evidence. An empty `code` marks a deliberate
 * diagnostic pass-through (staging fallback, git error) with no coded meaning.
 */
export interface BackupWarning {
  code: string
  message: string
  /** Primary count: URLs due, URLs enqueued, cache rows removed, … */
  count?: number | null
  /** How many of `count` succeeded, for warnings reporting an attempt. */
  succeeded?: number | null
  /** Orphan blobs removed by a cache-hygiene pass. */
  blobs?: number | null
  /** Bytes reclaimed by a cache-hygiene pass. */
  bytes?: number | null
  jobId?: number | null
  profileId?: string | null
  diagnostic?: string | null
}

/**
 * Represents a completed report that the UI can review after a run finishes.
 *
 * These type contracts are read directly by routes, helper modules, and preview fixtures, so a reader should be able to understand the shape without hunting through call sites.
 */
export interface BackupReport {
  dueSkipped: boolean
  /** Stable machine-readable skip reason ('not-due' | 'write-lock' | 'kind-paused' | 'kind-off'); UI copy keys on this. */
  reasonCode?: string | null
  /** Backend English narration for the skip; diagnostic fallback only. */
  reason?: string | null
  run?: BackupRunOverview | null
  profiles: BackupProfileSummary[]
  manifestPath?: string | null
  gitCommit?: string | null
  /**
   * Diagnostic English prose. `isFullDiskAccessIssueMessage` matches its Safari
   * marker text, so this channel stays byte-stable.
   */
  warnings: string[]
  /** Coded mirror of `warnings`, index-aligned; absent on older payloads. */
  warningDetails?: BackupWarning[]
}

/**
 * Defines the typed shape for backup progress event.
 *
 * These type contracts are read directly by routes, helper modules, and preview fixtures, so a reader should be able to understand the shape without hunting through call sites.
 */
export interface BackupProgressEvent {
  phase: string
  label: string
  detail: string
  step: number
  totalSteps: number
  completedProfiles: number
  totalProfiles: number
  profileId?: string | null
  progressCurrent?: number | null
  progressTotal?: number | null
  progressPercent?: number | null
  logLines?: string[]
  logEvents?: ProgressLogEvent[]
  sourceLabel?: string | null
  processedRecords?: number | null
  totalRecords?: number | null
  importedRecords?: number | null
  duplicateRecords?: number | null
  skippedRecords?: number | null
}

/**
 * Represents a condensed summary for storage.
 *
 * These type contracts are read directly by routes, helper modules, and preview fixtures, so a reader should be able to understand the shape without hunting through call sites.
 */
export interface StorageSummary {
  /** Downloaded AI models. */
  modelBytes: number
  /** Audit files outside the run manifests. */
  otherAuditBytes: number
  /** The automatic backup's own files. */
  scheduleBytes: number
  /** Files of the AI tool integrations (MCP). */
  integrationBytes: number
  /** Folders kept aside: what an undone "Delete all data" left, earlier archives. */
  retainedCopyBytes: number
  archiveDatabaseBytes: number
  sourceEvidenceDatabaseBytes: number
  searchDatabaseBytes: number
  intelligenceDatabaseBytes: number
  manifestBytes: number
  snapshotBytes: number
  exportBytes: number
  stagingBytes: number
  quarantineBytes: number
  /** The semantic index's vectors and visit maps. */
  semanticSidecarBytes: number
  intelligenceBlobBytes: number
  /** Ask's conversations. */
  agentDatabaseBytes: number
  /** Agent conversations: what was captured and the conversations as they were read. */
  agentHistoryBytes: number
  /** The Agent conversations' search index. */
  agentHistorySearchBytes: number
}

/**
 * Defines the typed shape for dashboard snapshot.
 *
 * These type contracts are read directly by routes, helper modules, and preview fixtures, so a reader should be able to understand the shape without hunting through call sites.
 */
export interface DashboardSnapshot {
  generatedAt: string
  totalProfiles: number
  totalUrls: number
  totalVisits: number
  totalDownloads: number
  lastSuccessfulBackupAt?: string | null
  /**
   * Earliest visible visit_time across the archive. Populated together with
   * `latestVisitAt`; both `null` when the archive has zero rows. The dashboard
   * "Span" stat uses these to label archive coverage rather than the time
   * since last backup.
   */
  earliestVisitAt?: string | null
  latestVisitAt?: string | null
  recentRuns: BackupRunOverview[]
  storage: StorageSummary
  nextAction?: string | null
}

/**
 * Describes a request payload in this front-end contract.
 *
 * These type contracts are read directly by routes, helper modules, and preview fixtures, so a reader should be able to understand the shape without hunting through call sites.
 */
export interface SnapshotRestoreRequest {
  snapshotPath: string
}

/**
 * Represents the preview payload shown before a write or high-risk action happens.
 *
 * These type contracts are read directly by routes, helper modules, and preview fixtures, so a reader should be able to understand the shape without hunting through call sites.
 */
export interface SnapshotRestorePreview {
  snapshotPath: string
  snapshotKind: string
  sourceRunId?: number | null
  sourceProfileId?: string | null
  sourceBrowserName?: string | null
  createdAt?: string | null
  reason?: string | null
  executeSupported: boolean
  estimatedVisits: number
  estimatedUrls: number
  estimatedDownloads: number
  warnings: string[]
}

/**
 * Defines the typed shape for retention bucket.
 *
 * These type contracts are read directly by routes, helper modules, and preview fixtures, so a reader should be able to understand the shape without hunting through call sites.
 */
export interface RetentionBucket {
  id: string
  bytes: number
  itemCount: number
  paths: string[]
}

/**
 * Represents the preview payload shown before a write or high-risk action happens.
 *
 * These type contracts are read directly by routes, helper modules, and preview fixtures, so a reader should be able to understand the shape without hunting through call sites.
 */
export interface RetentionPreview {
  /** `snapshots` is what the snapshots folder holds besides `copies`. */
  buckets: RetentionBucket[]
  /** Each safety copy the restore list offers, newest first. */
  copies: RetentionCopy[]
  /** Diagnostic English prose; only rendered when a code has no catalog entry. */
  warnings: string[]
  /** Stable warning codes aligned index-for-index with `warnings`. */
  warningCodes?: string[]
}

/**
 * Describes a request payload in this front-end contract.
 *
 * These type contracts are read directly by routes, helper modules, and preview fixtures, so a reader should be able to understand the shape without hunting through call sites.
 */
export interface RetentionPruneRequest {
  bucketIds: string[]
  /** Safety copies to delete, by `RetentionCopy.path`. */
  copies: string[]
}

/**
 * One safety copy Free up space lists on its own, so the user picks which
 * copies go: the newest too, which right after a restore or an import is the
 * replaced archive, as big as the archive.
 */
export interface RetentionCopy {
  path: string
  /**
   * The operation it was made before, as in `RecoverySnapshot.sourceOp`, or
   * a folder kept aside that nothing restores from: `wipeTrash` (left by a
   * "Delete all data" that was undone) or `previousArchive` (an archive an
   * earlier version set aside).
   */
  sourceOp: string
  createdAt?: string | null
  /** Every file of the copy. */
  bytes: number
  /** Whether the restore list offers it. */
  restorable: boolean
  /** Nothing has checked it yet, as in `RecoverySnapshot.unchecked`. */
  unchecked: boolean
  /** Saved Agent conversations could not be read when it was made, as in `RecoverySnapshot.conversationsUnreadable`. */
  conversationsUnreadable: boolean
}

/**
 * Defines the typed shape for retention prune result.
 *
 * These type contracts are read directly by routes, helper modules, and preview fixtures, so a reader should be able to understand the shape without hunting through call sites.
 */
export interface RetentionPruneResult {
  runId?: number | null
  deletedBytes: number
  deletedFiles: number
  buckets: RetentionBucket[]
  warnings: string[]
}

/**
 * Defines the typed shape for history query.
 *
 * These type contracts are read directly by routes, helper modules, and preview fixtures, so a reader should be able to understand the shape without hunting through call sites.
 */
export interface HistoryQuery {
  q?: string | null
  profileId?: string | null
  browserKind?: string | null
  domain?: string | null
  startTimeMs?: number | null
  endTimeMs?: number | null
  sort?: 'relevance' | 'newest' | 'oldest' | null
  limit?: number | null
  page?: number | null
  cursor?: string | null
  regexMode?: boolean
  /** Skip the exact total count. Set it for paged lists; counting 14M rows on every page is slow. */
  includeTotal?: boolean
  /**
   * One row per page (URL) instead of one per visit: the page's newest
   * matching visit, with `visitCount`. Applies only when `q` is set; read
   * further pages with `nextCursor` (see `continuation`).
   */
  groupByUrl?: boolean
  /**
   * With `q` only: keep the search open so `nextCursor` reads the next page.
   * Without it the search ends with this page and `nextCursor` is null
   * (`hasNext` still says whether more match), so a caller that reads one
   * page never leaves a backend session behind.
   */
  continuation?: boolean
}

/**
 * Defines the typed shape for history entry.
 *
 * These type contracts are read directly by routes, helper modules, and preview fixtures, so a reader should be able to understand the shape without hunting through call sites.
 */
export interface HistoryEntry {
  id: number
  profileId: string
  url: string
  title?: string | null
  domain: string
  favicon?: {
    dataUrl: string
  } | null
  /**
   * Page-level og:image preview hydrated by the card-mode lookup hook.
   * Distinct from {@link favicon}; either may be present independently.
   */
  ogImage?: {
    dataUrl: string
  } | null
  visitedAt: string
  visitTime: number
  durationMs?: number | null
  transition?: number | null
  sourceVisitId: number
  appId?: string | null
  /**
   * Capped excerpt of the matched URL's enrichment text (W-ENRICH-1, 06 §6).
   * Present only on lexical-search results whose `search_documents` row carries
   * enrichment (a content-fetch summary + GitHub topics/desc); absent on plain
   * browse, regex, fuzzy, and preview-fixture rows. The Search result row
   * highlights query terms inside it and suppresses the affordance when empty.
   */
  enrichmentExcerpt?: string | null
  /** On `groupByUrl` rows only: how many visits to this page matched. */
  visitCount?: number
}

/**
 * Defines one batch favicon lookup entry for Explorer rows that have already
 * rendered without blocking on image payloads.
 *
 * The lookup stays URL/profile-scoped so the UI can hydrate icons after first
 * paint without re-encoding favicon bytes inside the main history query.
 */
export interface HistoryFaviconLookupEntry {
  profileId: string
  url: string
  visitTime: number
}

/**
 * Defines one resolved favicon payload returned by the lazy Explorer icon path.
 *
 * Returning the requested URL/profile pair keeps the response deterministic and
 * lets the client cache icon lookups without inventing a second identity model.
 */
export interface HistoryFaviconLookupResult {
  profileId: string
  url: string
  visitTime: number
  favicon?: {
    dataUrl: string
  } | null
}

/** A site's own icon, for screens that list sites rather than visits. */
export interface SiteFaviconResult {
  domain: string
  favicon?: {
    dataUrl: string
  } | null
}

/**
 * Defines one batch og:image lookup entry. Card-mode hydration keys by page
 * URL only — og:image describes the page itself, not the visit, and the
 * cache is shared across browser profiles.
 */
export interface HistoryOgImageLookupEntry {
  url: string
}

/**
 * Defines one resolved og:image payload returned by the lazy card-mode lookup.
 *
 * `fetchStatus` is one of `ok | missing | http_error | parse_error |
 * too_large | unsupported_mime | blocked | pending`. The frontend renders
 * the og:image bytes only when status is `ok`; other statuses tell the UI
 * whether to fall back to the favicon, the domain swatch, or a "block
 * lifted" hint.
 */
export interface HistoryOgImageLookupResult {
  url: string
  ogImage?: {
    dataUrl: string
  } | null
  fetchStatus: string
}

/** Cache footprint reported by `get_og_image_storage_stats`. */
export interface OgImageStorageStats {
  rowCount: number
  blobCount: number
  totalBytes: number
  oldestFetchedAt?: string | null
}

/**
 * Coverage reported by `get_og_image_coverage_stats`: how many web pages carry a
 * preview image. Raw counts — the UI derives the percentages so it can show both
 * coverage (of all eligible pages) and the success rate (of pages checked).
 */
export interface OgImageCoverageStats {
  /** Distinct https pages in the archive (the eligible denominator; http is never fetched). */
  eligiblePages: number
  /** Pages an og:image fetch has been attempted for. */
  attemptedPages: number
  /** Pages with a successfully fetched og:image. */
  pagesWithImage: number
}

/** Outcome of one cleanup pass. */
export interface OgImageCleanupReport {
  deletedRows: number
  deletedBlobs: number
  reclaimedBytes: number
}

/**
 * User-pickable eviction mode for the og:image cache. Default is Off. As
 * persisted (config revision 1): the mode is camelCase, its fields
 * snake_case, since the backend renames only the variant.
 */
export type OgImageCleanupMode =
  | { mode: 'off' }
  | { mode: 'timeTtl'; max_age_days: number }
  | { mode: 'sizeCap'; max_bytes: number }
  | { mode: 'lru'; max_bytes: number }

/**
 * How aggressively the og:image worker fetches link-preview bytes.
 * Mirrors `vault_core::OgImageFetchMode`.
 *
 * - `off`        — no fetching anywhere.
 * - `on_demand`  — fetch only when a card-mode row scrolls into view.
 * - `background` — `on_demand` + per-backup new-visit prefetch + the
 *                  daily negative-cache retry. (Default.)
 */
export type OgImageFetchMode = 'off' | 'on_demand' | 'background'

/** Persisted Settings → Storage → Link previews block. */
export interface OgImageSettings {
  fetchEnabled: boolean
  fetchMode: OgImageFetchMode
  /** Per-day cap on negative-cache retry sweeps. Default 50. */
  dailyRefetchBudget: number
  /** Per-backup cap on the new-visit prefetch sweep. Default 100; 0 disables. */
  newVisitPrefetchBudget: number
  blockedHosts: string[]
  cleanup: OgImageCleanupMode
}

/**
 * Describes a response payload in this front-end contract.
 *
 * These type contracts are read directly by routes, helper modules, and preview fixtures, so a reader should be able to understand the shape without hunting through call sites.
 */
export interface HistoryQueryResponse {
  /** Whether the search index covered the whole archive for this answer; null for the timeline. */
  searchState?: SearchCoverage | null
  /** Matching rows (pages when grouped), or only this page's size when the count was skipped. */
  total: number
  /** False when the query was sent with `includeTotal: false`. */
  totalExact: boolean
  /** Grouped queries with a total: matching visits across all pages. */
  totalVisits?: number | null
  items: HistoryEntry[]
  page: number
  pageSize: number
  pageCount: number
  hasPrevious: boolean
  hasNext: boolean
  nextCursor?: string | null
  /** No page has the exact words: these are pages spelled close to them. */
  similarSpellings?: boolean
}

/**
 * Defines the type-level contract for export format.
 *
 * These type contracts are read directly by routes, helper modules, and preview fixtures, so a reader should be able to understand the shape without hunting through call sites.
 */
export type ExportFormat = 'html' | 'markdown' | 'text' | 'jsonl'

/**
 * Describes a request payload in this front-end contract.
 *
 * These type contracts are read directly by routes, helper modules, and preview fixtures, so a reader should be able to understand the shape without hunting through call sites.
 */
export interface ExportRequest {
  exportId?: string
  query: HistoryQuery
  format: ExportFormat
}

/** Pollable in-memory export state, retained briefly after completion. */
export interface ExportProgress {
  exportId: string
  state: 'running' | 'finishing' | 'done' | 'cancelled' | 'failed'
  rowsWritten: number
  /** Cached archive-wide estimate, including when the export has filters. */
  totalRows: number | null
  bytesWritten: number
  startedAt: string
  error: string | null
}

/**
 * Defines the typed shape for export result.
 *
 * These type contracts are read directly by routes, helper modules, and preview fixtures, so a reader should be able to understand the shape without hunting through call sites.
 */
export interface ExportResult {
  format: ExportFormat
  path: string
  count: number
}

/**
 * Enumerates the known reasons an archive may need launch-time recovery.
 *
 * These type contracts are read directly by routes, helper modules, and preview fixtures, so a reader should be able to understand the shape without hunting through call sites.
 */
export type ArchiveRecoveryKind =
  | 'interruptedImportModeDrift'
  | 'interruptedRekeyUnresolved'
  | 'interruptedRestoreUnresolved'
  | 'atRestDriftUnresolved'

/** `RecoverySnapshot.conversationRepairSource`; a later backend may add or drop reasons. */
export type ConversationRepairSource =
  | 'checkRequired'
  | 'missingEvidence'
  | 'missingReadModel'
  | 'unsealed'
  | (string & {})

/**
 * Describes one verified full-archive safety snapshot available for restore.
 *
 * These type contracts are read directly by routes, helper modules, and preview fixtures, so a reader should be able to understand the shape without hunting through call sites.
 */
export interface RecoverySnapshot {
  /** What it holds: `browsing`, `agent-history`, or both. */
  dataKinds: string[]
  id: string
  path: string
  createdAt?: string | null
  sizeBytes: number
  verifiedOpenable: boolean
  /**
   * An archive a restore or an import replaced, kept without its seal (an error while
   * sealing it): nothing has checked it yet. A restore from it checks it first.
   */
  unchecked: boolean
  /**
   * At-rest signal (keyless): the snapshot is SQLCipher-encrypted on disk. When true the recovery UI
   * must collect the archive key before it can verify/restore — `verifiedOpenable` is size-only here.
   */
  encrypted: boolean
  /**
   * Saved Agent conversations could not be read when the copy was made: it holds
   * their files byte for byte and restores browsing like any copy. It can still
   * be the source of a conversation repair when the saved conversations it holds
   * verify; the repair's check says so (`conversation-copy-no-verified-evidence`).
   */
  conversationsUnreadable: boolean
  /**
   * Whether the copy can be the source of a conversation repair, judged from
   * the files it holds (no database is opened). `checkRequired`: it can be
   * chosen; the repair's check still verifies it. Otherwise why not: it holds
   * no saved conversations (`missingEvidence`), lacks the other conversation
   * file a check needs (`missingReadModel`), or has no seal (`unsealed`).
   * `verifiedOpenable` is about restoring browsing and says nothing here.
   */
  conversationRepairSource: ConversationRepairSource
  /**
   * What the copy was made before (`rekey`, `restore`, `manual`, …).
   * `heldGeneration`: kept on its own when a conversation file disappeared while
   * PathKeep still had it open. It holds saved conversations only, no browsing
   * history, so it is never `verifiedOpenable` and only a repair can use it.
   * `importUndo`: the conversations an undone import added, kept as a
   * conversation archive of their own; never restored from, only shown and
   * freed.
   */
  sourceOp: string
  label: string
}

/**
 * Represents the outcome of a one-click full-archive restore from a safety snapshot.
 *
 * These type contracts are read directly by routes, helper modules, and preview fixtures, so a reader should be able to understand the shape without hunting through call sites.
 */
export interface FullArchiveRestoreReport {
  runId?: number | null
  restoredSnapshotPath: string
  restoredMode: ArchiveMode
  quarantineDir: string
  sourceEvidenceRebuilt: boolean
  warnings: string[]
  /**
   * Why the archive this restore replaced, kept as a safety copy, could not be
   * checked, when it could not. It is listed as not checked yet.
   */
  previousCopyUnchecked: string | null
}

/**
 * Describes the structured diagnostic the backend surfaces when the archive cannot be opened on launch.
 *
 * These type contracts are read directly by routes, helper modules, and preview fixtures, so a reader should be able to understand the shape without hunting through call sites.
 */
export interface ArchiveRecoveryReport {
  kind: ArchiveRecoveryKind
  configMode: ArchiveMode
  historyVaultMode?: ArchiveMode | null
  sourceEvidenceMode?: ArchiveMode | null
  availableSnapshots: string[]
  recoverySnapshots: RecoverySnapshot[]
  detail: string
}

/**
 * Names the distinct heavy phases a first-run v0.2.0 → v0.3.0 archive upgrade
 * migration walks through inside `initialize_archive`.
 *
 * Mirrors `vault_core::ArchiveUpgradePhase` (serde camelCase). The shell maps
 * each value to a localized `archiveUpgrade.phase.{...}` label so the upgrade
 * screen can name its current phase honestly instead of showing an opaque
 * busy overlay. `intelligence` forward-applies lazily outside the upgrade path,
 * so it is surfaced as an informational line rather than a streamed bar.
 */
export type ArchiveUpgradePhase =
  | 'storageConversion'
  | 'contentVerification'
  | 'schemaMigration'
  | 'registrableDomainBackfill'
  | 'searchReprojection'
  | 'intelligence'
  | 'finalizing'

/**
 * One streamed progress tick emitted on `pathkeep://archive-upgrade` while the
 * one-time upgrade migration runs.
 *
 * `processed`/`total` are honest unit counts for phases with a countable unit;
 * opaque single-statement work (index builds / finalize) carries `0/0` as an
 * explicit indeterminate marker. `done` marks the single terminal event so the
 * shell can transition without inferring completion from the counters.
 */
export interface ArchiveUpgradeProgress {
  /** During conversion: the database and table being copied or checked. */
  database?: string
  table?: string
  phase: ArchiveUpgradePhase
  phaseLabel: string
  processed: number
  total: number
  done: boolean
}

/**
 * One phase entry in the cheap upgrade pre-check breakdown.
 *
 * `streamed` is `true` for phases that emit live ticks (schema/backfill/
 * reprojection) and `false` for `intelligence`, which the shell renders as an
 * informational line instead of a bar stuck at zero. `estimatedTotal` seeds the
 * progress UI before the first live tick arrives.
 */
export interface ArchiveUpgradePhaseAssessment {
  phase: ArchiveUpgradePhase
  phaseLabel: string
  pending: boolean
  streamed: boolean
  estimatedTotal: number
}

/**
 * What converting an archive from the old SQLCipher files to Turso involves.
 * Table counts are empty for an encrypted archive until its password is given.
 */
export interface ArchiveConversionAssessment {
  required: boolean
  sourceEncrypted: boolean
  sourceFormat: string
  targetFormat: string
  sourceBytes: number
  requiredFreeBytes: number
  filesTouched: string[]
  /** The old files; conversion never deletes them. */
  filesRetained: string[]
  /**
   * Old files the password doesn't open although it opens the archive (an install
   * that changed its password before v0.4). Conversion leaves them in place and
   * doesn't carry them over. Empty until a password is given.
   */
  filesLocked: {
    database: 'SourceEvidence' | 'Intelligence' | 'Agent'
    path: string
  }[]
  tables: { database: string; table: string; rows: number }[]
  /** An interrupted conversion continues where it stopped. */
  resumable: boolean
}

/**
 * Result of the cheap startup pre-check (`assess_archive_upgrade`). `pending`
 * means the archive is still in the old format and must be converted before
 * it can open; `conversion` says what that involves.
 */
export interface ArchiveUpgradeAssessment {
  conversion?: ArchiveConversionAssessment | null
  pending: boolean
  currentSchemaVersion: number
  targetSchemaVersion: number
  phases: ArchiveUpgradePhaseAssessment[]
}
