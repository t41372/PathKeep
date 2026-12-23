/**
 * This module turns raw platform facts into the warning grammar used by schedule, security, and settings surfaces.
 *
 * Why this file exists:
 * - Files in `src/lib/` are where UI policy becomes testable without inflating every route component.
 * - If you are trying to understand a front-end contract quickly, these helpers usually explain the reusable part of the story.
 *
 * Main declarations:
 * - `SupportedPlatform`
 * - `normalizePlatform`
 * - `macosFullDiskAccessSettingsUrl`
 * - `browserDiscoveryState`
 * - `needsSchedulerReview`
 *
 * Source-of-truth notes:
 * - Keep helper behavior aligned with the shipping design, feature, and architecture docs rather than local route assumptions.
 * - Avoid burying user-visible copy or route-only workflow rules here unless the helper truly owns that cross-cutting contract.
 */

import type { BrowserProfile, ScheduleStatus } from './types'

/**
 * Defines the type-level contract for supported platform.
 *
 * This helper should stay small, explicit, and easy to test because multiple routes rely on it as a shared contract.
 */
export type SupportedPlatform = 'macos' | 'windows' | 'linux'

/**
 * The one System Settings address PathKeep may open: Full Disk Access.
 *
 * Apple stopped supporting it in macOS 27.3 and named no other (release notes,
 * 194595765): from there it opens Privacy & Security, one level up, and
 * earlier versions still open the page itself. So it is only opened from
 * steps that say where to go from there (`full-disk-access-guide.tsx`).
 */
export const macosFullDiskAccessSettingsUrl =
  'x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles'

/**
 * Returns whether a discovered browser profile can be backed up without asking
 * the user for extra OS permissions first.
 */
export function isBrowserProfileReadable(profile: BrowserProfile) {
  return profile.historyExists && profile.historyReadable !== false
}

/**
 * Returns whether the profile exists but cannot be read because of host access policy.
 */
export function hasBrowserProfileAccessIssue(profile: BrowserProfile) {
  return profile.historyExists && profile.historyReadable === false
}

/**
 * Normalizes platform into the canonical UI shape.
 *
 * This helper should stay small, explicit, and easy to test because multiple routes rely on it as a shared contract.
 */
export function normalizePlatform(platform?: string | null): SupportedPlatform {
  if (platform === 'windows') return 'windows'
  if (platform === 'linux') return 'linux'
  return 'macos'
}

/**
 * The UI-facing discriminant for a browser-discovery outcome.
 *
 * This is the reusable policy that lets surfaces (onboarding today, Settings
 * later) render an honest empty/denied state without each re-deciding what a
 * missing marker plus a zero count means.
 */
export type BrowserDiscoveryState =
  'ok' | 'full-disk-access' | 'discovery-error' | 'empty'

/**
 * Collapses the backend's optional `browserDiscoveryIssue` marker plus the
 * discovered profile count into the single discriminant the UI renders.
 *
 * Why this exists (and owns no copy): the "is this a permission problem, a real
 * failure, or a genuinely empty machine?" decision must be identical everywhere
 * we surface it, so it lives here as one testable rule while each surface keeps
 * its own localized wording.
 *
 * - `"macos-full-disk-access"` ⇒ `'full-disk-access'` regardless of count (the
 *   headline UI case is still `profileCount === 0`).
 * - `"discovery-error"` ⇒ `'discovery-error'` — a real failure to surface, never
 *   disguised as "no browsers".
 * - ANY other non-null/non-empty marker ⇒ `'discovery-error'` too. An
 *   unrecognized (e.g. newer-backend) marker is still evidence something went
 *   wrong, so it must be surfaced — never silently painted as an empty machine.
 * - no marker (`null`/`undefined`) + `profileCount === 0` ⇒ `'empty'` — a calm,
 *   neutral no-browsers result with NO permission nag.
 * - otherwise ⇒ `'ok'`.
 */
export function browserDiscoveryState(
  issue: string | null | undefined,
  profileCount: number,
): BrowserDiscoveryState {
  if (issue === 'macos-full-disk-access') return 'full-disk-access'
  if (issue != null && issue !== '') return 'discovery-error'
  if (profileCount === 0) return 'empty'
  return 'ok'
}

/**
 * Explains how needs scheduler review works.
 *
 * This helper should stay small, explicit, and easy to test because multiple routes rely on it as a shared contract.
 */
export function needsSchedulerReview(status: ScheduleStatus | null) {
  if (!status) return false
  return (
    status.installState === 'mismatch' ||
    status.installState === 'permission-warning' ||
    status.installState === 'legacy-install-detected' ||
    status.installState === 'manual-review'
  )
}
