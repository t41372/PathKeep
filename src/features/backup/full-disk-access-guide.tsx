/**
 * The steps that give PathKeep Full Disk Access, with the button that opens
 * System Settings. macOS 27.3 removed the link that opened the permission's
 * own page and added a warning whose suggested answer (choosing folders)
 * isn't enough, so the user needs the steps while System Settings is open:
 * a click back on PathKeep doesn't close them.
 *
 * In Chinese each name to look for is followed by the English one, because
 * macOS may be in another language than PathKeep.
 *
 * Mounted once for the whole app. Not responsible for knowing whether the
 * permission is missing (each screen decides) or checking it afterwards.
 */
import { ExternalLink } from 'lucide-react'
import { toast } from 'sonner'
import { Button } from '@/components/ui/button'
import {
  Dialog,
  DialogClose,
  DialogContent,
  DialogDescription,
  DialogFooter,
  DialogHeader,
  DialogTitle,
} from '@/components/ui/dialog'
import { supportClient } from '@/lib/backend-client/support'
import { describeError } from '@/lib/errors'
import { useI18n } from '@/lib/i18n'
import { macosFullDiskAccessSettingsUrl } from '@/lib/platform-guidance'
import {
  setFullDiskAccessGuide,
  useFullDiskAccessGuide,
} from './full-disk-access'

const STEPS = ['open', 'remove', 'add', 'confirm', 'reopen'] as const

export function FullDiskAccessGuide() {
  const { t } = useI18n()
  const open = useFullDiskAccessGuide()

  function openSettings() {
    supportClient
      .openExternalUrl(macosFullDiskAccessSettingsUrl)
      .catch((error) => {
        toast.error(t('backup.fullDiskAccess.openFailed'), {
          description: describeError(error, 'open_external_url'),
        })
      })
  }

  return (
    <Dialog open={open} onOpenChange={setFullDiskAccessGuide}>
      <DialogContent onInteractOutside={(event) => event.preventDefault()}>
        <DialogHeader>
          <DialogTitle>{t('backup.fullDiskAccess.title')}</DialogTitle>
          <DialogDescription>
            {t('backup.fullDiskAccess.intro')}
          </DialogDescription>
        </DialogHeader>
        <ol className="flex flex-col gap-3 text-sm">
          {STEPS.map((step, index) => (
            <li key={step} className="flex gap-3">
              <span
                aria-hidden
                className="flex size-5 shrink-0 items-center justify-center rounded-full bg-muted text-xs font-medium tabular-nums"
              >
                {index + 1}
              </span>
              <span className="min-w-0 leading-normal">
                {t(`backup.fullDiskAccess.steps.${step}`)}
              </span>
            </li>
          ))}
        </ol>
        <p className="text-[13px] leading-normal text-muted-foreground">
          {t('backup.fullDiskAccess.why')}
        </p>
        <DialogFooter>
          <DialogClose asChild>
            <Button variant="outline">{t('common.close')}</Button>
          </DialogClose>
          <Button onClick={openSettings}>
            <ExternalLink />
            {t('backup.fullDiskAccess.open')}
          </Button>
        </DialogFooter>
      </DialogContent>
    </Dialog>
  )
}
