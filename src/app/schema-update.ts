/**
 * Follows a schema update that runs while the archive opens; the session gate
 * shows it (`SchemaUpdateScreen`).
 */
import { useEffect, useState } from 'react'
import { subscribeToArchiveUpgradeProgress } from '@/lib/ipc/archive-upgrade-progress'
import type { ArchiveUpgradePhase, ArchiveUpgradeProgress } from '@/lib/types'

/**
 * For an archive a development build wrote: its conversations rebuilt from
 * the evidence, then put into the search index. The backend says `done`
 * once both are over; between them, and at a full count, it is still
 * working.
 */
const CONVERSATION_PHASES = new Set<ArchiveUpgradePhase>([
  'conversationRebuild',
  'conversationSearch',
])

/** The step to show for `event`, or `null` when there is none. */
function openStep(event: ArchiveUpgradeProgress) {
  if (event.done) return null
  if (CONVERSATION_PHASES.has(event.phase)) return event
  // A newer database version: over at its last row. A new or already
  // updated archive reports nothing to copy (0 of 0).
  if (event.phase === 'schemaMigration')
    return event.total > 0 && event.processed < event.total ? event : null
  return null
}

/**
 * The latest step of a schema update that runs while the archive opens (a
 * newer version adding a database version, `vault/upgrade.rs`), whatever
 * opened it: launch, the keychain or an unlock. `null` once it is done, or
 * while none is running.
 */
export function useSchemaUpdate() {
  const [progress, setProgress] = useState<ArchiveUpgradeProgress | null>(null)
  useEffect(() => {
    const subscription = subscribeToArchiveUpgradeProgress((event) =>
      setProgress(openStep(event)),
    )
    return () => void subscription.then((stop) => stop?.())
  }, [])
  return progress
}
