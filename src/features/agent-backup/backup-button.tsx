/**
 * "Back up now" for Agent conversations, in the header of the backup page
 * and of Insights. Where the backend would refuse it, the way out stands in
 * its place: "Set up" while this computer isn't backing up yet, "Choose
 * folders" while no approved folder is here, "Continue backup" while one is
 * paused, nothing while every tool is switched off (the backup page says so).
 *
 * Not responsible for: what a header shows while a backup runs. The backup
 * page has a line of progress; Insights keeps the button, turned off.
 */
import { Play, RefreshCw } from 'lucide-react'
import { Button } from '@/components/ui/button'
import { useI18n } from '@/lib/i18n'
import { useOpenEnableAgent } from '@/features/enable-agent/links'
import type { AgentBackupState } from './use-backup-state'
import { useStartAgentBackup } from './use-start-backup'
import { useTaskControl } from './use-task-control'

export function AgentBackupButton({
  viewOnly,
  needsReview,
  review,
  running,
}: Pick<AgentBackupState, 'viewOnly' | 'needsReview' | 'review' | 'running'>) {
  const { t } = useI18n()
  const backup = useStartAgentBackup()
  const control = useTaskControl()
  const openEnable = useOpenEnableAgent()

  if (running?.state === 'paused')
    return (
      <Button
        className="h-9"
        disabled={control.busy !== null}
        onClick={() => void control.send(running, 'resume')}
      >
        <Play />
        {t('agentBackup.continue')}
      </Button>
    )
  if (running)
    return (
      <Button className="h-9" disabled>
        <RefreshCw className="animate-spin" />
        {t('shell.backup.running')}
      </Button>
    )
  if (viewOnly)
    return (
      <Button className="h-9" onClick={openEnable}>
        {t('agentBackup.viewOnly.setUp')}
      </Button>
    )
  if (review === 'choose-folders')
    return (
      <Button className="h-9" onClick={openEnable}>
        {t('agentBackup.review.choose')}
      </Button>
    )
  if (needsReview) return null
  return (
    <Button
      className="h-9"
      disabled={backup.starting}
      onClick={() => void backup.start()}
    >
      <RefreshCw />
      {t('agentBackup.now')}
    </Button>
  )
}
