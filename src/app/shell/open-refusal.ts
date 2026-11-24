/**
 * Says in a sentence why an archive open was refused, where the backend's
 * message would only name a code. Used by the boot error screen and the
 * archive lock screen, the two places an open can fail.
 */
import { rebuildSpaceShortfall } from '@/lib/ipc/command-error'
import { useFormat, useI18n } from '@/lib/i18n'

/**
 * Words for a refusal an archive open can end with, where a sentence says
 * more than the backend's message: too little free space to rebuild the
 * Agent conversations as the archive opens. `null` for any other error.
 */
export function useOpenRefusal() {
  const { t } = useI18n()
  const format = useFormat()
  return (error: unknown) => {
    const shortfall = rebuildSpaceShortfall(error)
    return shortfall
      ? t('shell.boot.space.body', {
          needed: format.bytes(shortfall.needed),
          free: format.bytes(shortfall.free),
        })
      : null
  }
}
