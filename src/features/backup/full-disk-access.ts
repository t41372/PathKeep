/**
 * Asks for the steps that give PathKeep Full Disk Access, macOS's one switch
 * for every browser it guards. Home, Backup's sources, a run's warnings and
 * onboarding all call this, so each offers the same fix.
 *
 * Not responsible for the steps themselves (`full-disk-access-guide.tsx`).
 */
import { useSyncExternalStore } from 'react'

const listeners = new Set<() => void>()
let open = false

export function setFullDiskAccessGuide(next: boolean) {
  open = next
  for (const listener of listeners) listener()
}

export function openFullDiskAccessGuide() {
  setFullDiskAccessGuide(true)
}

function subscribe(listener: () => void) {
  listeners.add(listener)
  return () => {
    listeners.delete(listener)
  }
}

export function useFullDiskAccessGuide() {
  return useSyncExternalStore(subscribe, () => open)
}
