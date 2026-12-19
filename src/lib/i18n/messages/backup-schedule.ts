import { defineMessages } from '../define'

/**
 * Backup → Automatic backup: the custom interval, the install / change /
 * turn-off previews, and the details sheet (Verify).
 *
 * `backend` holds the copy for the keys the scheduler sends
 * (`schedule.verifyMacosLoaded` → `backend.verifyMacosLoaded`), so checks,
 * problems and manual steps read in the user's language instead of the
 * backend's English.
 */
export const backupSchedule = defineMessages({
  en: {
    interval: {
      minutes_one: '{count} minute',
      minutes_other: '{count} minutes',
      hours_one: '{count} hour',
      hours_other: '{count} hours',
      days_one: '{count} day',
      days_other: '{count} days',
    },
    custom: 'Custom',
    customActive: 'Backs up every {interval}.',
    changeCustom: 'Change',
    lastRun: 'Last automatic backup',
    lastRunNever: 'None yet',
    // With more than one kind of data on: each kind's own.
    lastRunKind: {
      browsing: 'Last automatic backup of browsing history',
      agent: 'Last automatic backup of Agent conversations',
    },
    /** How the last automatic backup ended, after its time, when not well. */
    lastRunOutcome: {
      partial: 'didn’t finish everything',
      failed: 'failed',
      interrupted: 'stopped partway',
    },
    /** Opens the run the row names. */
    seeRun: 'See it',
    /** Shown while the last automatic backup didn't finish: the last one that did. */
    lastComplete: 'Last complete automatic backup',
    lastCompleteKind: {
      browsing: 'Last complete automatic backup of browsing history',
      agent: 'Last complete automatic backup of Agent conversations',
    },
    details: 'Details',
    // A problem with the last automatic backup that belongs to one kind.
    kindIssue: {
      browsing: {
        incomplete:
          'The last automatic backup of browsing history was incomplete',
        failed: 'The last automatic backup of browsing history failed',
        interrupted:
          'The last automatic backup of browsing history stopped early',
      },
      agent: {
        incomplete:
          'The last automatic backup of Agent conversations was incomplete',
        failed: 'The last automatic backup of Agent conversations failed',
        interrupted:
          'The last automatic backup of Agent conversations stopped early',
        incompleteDetail:
          'Some Agent conversations weren’t saved. What was already saved is kept.',
        failedConsequence:
          'New conversations aren’t saved until this is fixed. The log says why.',
      },
    },
    change: {
      installTitle: 'Turn on automatic backup',
      updateTitle: 'Change automatic backup',
      reinstallTitle: 'Reinstall automatic backup',
      intro:
        'This is what PathKeep gives the system scheduler. Nothing changes until you confirm.',
      every: 'Back up every',
      amount: 'How many',
      unit: 'Unit',
      units: { minutes: 'minutes', hours: 'hours', days: 'days' },
      invalid: 'Choose a whole number between 1 minute and 30 days.',
      when: 'PathKeep backs up about every {interval}, at the check closest to that interval. The system checks every {check} and when you log in, so a backup missed while the computer was off runs soon after.',
      scheduler: 'Scheduler',
      file: 'File',
      contents: 'File contents',
      copyFile: 'Copy file',
      copyPath: 'Copy path',
      copied: 'Copied',
      copyFailed: 'Could not copy',
      loading: 'Preparing the file…',
      previewFailed: 'PathKeep could not prepare the file.',
      install: 'Install',
      update: 'Update',
      reinstall: 'Reinstall',
      working: 'Working…',
      failed: 'The scheduler did not accept it.',
      installed: 'Automatic backup is on: every {interval}',
      manualIntro:
        'PathKeep cannot install a scheduler on this system. Save the interval here, then add the files below yourself.',
      save: 'Save interval',
      saved: 'Interval saved. Update the files you installed.',
    },
    off: {
      title: 'Turn off automatic backup?',
      body: 'PathKeep removes its job from the system scheduler. Your archive and the interval you chose stay, so you can turn it back on later.',
      removes: 'PathKeep removes:',
      noFiles:
        'No job file was found. PathKeep still asks the scheduler to forget the job.',
      confirm: 'Turn off',
    },
    legacy: {
      title: 'Remove the old automatic backup?',
      body: 'An earlier version of PathKeep left a job under its old name. PathKeep removes it. Your current automatic backup is not touched.',
      confirm: 'Remove old job',
      attention:
        'An earlier version of PathKeep left an old automatic backup job behind.',
    },
    verify: {
      title: 'Automatic backup details',
      description:
        'What PathKeep found when it last checked the system scheduler.',
      checkedAt: 'Checked {time}',
      checkAgain: 'Check again',
      checking: 'Checking…',
      checks: 'Checks',
      noChecks: 'Nothing to check: automatic backup is not installed.',
      problems: 'Problems',
      files: 'Files found',
      noFiles: 'No PathKeep scheduler files on this computer.',
      lastChange: 'Last change',
      noLastChange: 'PathKeep has not installed or removed a job yet.',
      action: { apply: 'Installed', remove: 'Removed', repair: 'Repaired' },
      outcome: { ok: 'Done', failed: 'Failed', unknown: 'Result not recorded' },
      record: 'Record',
      attempts: 'Recent automatic runs',
      noAttempts: 'The scheduler has not started PathKeep yet.',
      attempt: {
        partial: 'Backup incomplete',
        running: 'Running',
        success: 'Backed up',
        skipped: 'Not due yet',
        deferred: 'Waited for another backup',
        failed: 'Failed',
        interrupted: 'Stopped early',
      },
      // One kind's part of an automatic run, under the run.
      kindLine: '{kind}: {result}',
      kindLabel: 'Each kind of data in this run',
      kindResult: {
        alreadyRunning: 'Another backup of it was already running',
        off: 'Off',
        paused: 'Paused',
        skipped: 'Skipped',
      },
      status: {
        ok: 'OK',
        warning: 'Check',
        error: 'Problem',
        pending: 'Not yet',
      },
      manual: 'Set it up yourself',
      manualBody:
        'Prefer to do it by hand? These steps set up the same job PathKeep would.',
      command: 'Command',
      copyCommand: 'Copy command',
      reveal: 'Show in folder',
      revealFailed: 'Could not open the folder',
      repair: 'Fix',
    },
    backend: {
      issueInspectionFailedTitle: 'PathKeep could not read the scheduler',
      issueInspectionFailedConsequence:
        'PathKeep cannot tell whether automatic backups will run.',
      issueMacosInspectionFailedDetail:
        'The job file exists, but PathKeep could not open it.',
      issueWindowsAccessDeniedDetail:
        'Windows did not let PathKeep read the task.',
      issueWindowsInspectionFailedDetail:
        'PathKeep could not ask Task Scheduler about the task.',
      issueLaunchAgentNotLoadedTitle: 'The job is installed but not loaded',
      issueLaunchAgentNotLoadedDetail:
        'The job file is in place, but macOS has not loaded it.',
      issueLaunchAgentNotLoadedConsequence:
        'Automatic backups do not run until it is loaded. Reinstalling usually fixes this.',
      issueLegacyAgentTitle: 'An old automatic backup job is still installed',
      issueLegacyAgentDetail:
        'An earlier version of PathKeep installed a job under its old name.',
      issueLegacyAgentConsequence:
        'It may run next to the current one, or fail. Remove it from here.',
      issuePlistMismatchTitle: 'The installed job does not match your settings',
      issuePlistMismatchDetail:
        'The job file on disk differs from the one PathKeep would install now.',
      issuePlistMismatchConsequence:
        'Backups may run at the wrong time or not at all. Reinstall to fix it.',
      issuePlistMissingLoadedTitle: 'The job is loaded without its file',
      issuePlistMissingLoadedDetail:
        'macOS still has the job loaded, but its file was deleted.',
      issuePlistMissingLoadedConsequence:
        'PathKeep cannot change a job without its file. Reinstall it or turn it off.',
      issueScheduleAttemptIncompleteTitle:
        'The last automatic backup was incomplete',
      issueScheduleAttemptIncompleteDetail:
        'Some selected browsers weren’t fully backed up. History already saved is kept.',
      issueScheduleAttemptIncompleteConsequence:
        'Open the latest run for details, then try backing up again.',
      issueScheduleAttemptFailedTitle: 'The last automatic backup failed',
      issueScheduleAttemptFailedDetail:
        'The scheduler started PathKeep, but the backup did not finish.',
      issueScheduleAttemptFailedConsequence:
        'New history is not saved until this is fixed. The log says why.',
      issueScheduleAttemptInterruptedTitle:
        'The last automatic backup stopped early',
      issueScheduleAttemptInterruptedDetail:
        'PathKeep was stopped before the backup finished, for example by a shutdown.',
      issueScheduleAttemptInterruptedConsequence: 'The next run tries again.',
      issueScheduleOverdueTitle: 'Automatic backups have stopped running',
      issueScheduleOverdueDetail:
        'The system has not started PathKeep for longer than this schedule allows, not even to check whether a backup is due.',
      issueScheduleOverdueConsequence:
        'New history is not saved, and the browsers may delete it first. Reinstall the automatic backup, or back up now.',
      issueScheduleAttemptLedgerUnreadableTitle:
        'PathKeep could not read its list of automatic runs',
      issueScheduleAttemptLedgerUnreadableDetail:
        'The file that lists recent automatic backups is damaged or unreadable.',
      issueScheduleAttemptLedgerUnreadableConsequence:
        'Recent runs may be missing here. Backups themselves are not affected.',
      issueStatusDetectionUnavailableTitle:
        'PathKeep cannot check the scheduler here',
      issueStatusDetectionUnavailableDetail:
        'On this system PathKeep cannot see whether the job is installed.',
      issueStatusDetectionUnavailableConsequence:
        'Follow the steps below, then check the job yourself.',
      issueTaskMismatchTitle: 'The installed task does not match your settings',
      issueTaskMismatchDetail:
        'The Task Scheduler task differs from the one PathKeep would install now.',
      issueTaskMismatchConsequence:
        'Backups may run at the wrong time or not at all. Reinstall to fix it.',
      manualLinuxCopyServiceTitle: 'Save the service file',
      manualLinuxCopyServiceSummary: 'Save this as a systemd user service.',
      manualLinuxCopyServiceWhy:
        'It tells systemd how to start a PathKeep backup.',
      manualLinuxCopyTimerTitle: 'Save the timer file',
      manualLinuxCopyTimerSummary: 'Save this next to the service file.',
      manualLinuxCopyTimerWhy:
        'It tells systemd when to start the backup, including runs missed while the computer was off.',
      manualLinuxEnableTitle: 'Turn the timer on',
      manualLinuxEnableSummary: 'Run this command.',
      manualLinuxEnableWhy: 'systemd only uses the timer once it is enabled.',
      manualMacosSavePlistTitle: 'Save the job file',
      manualMacosSavePlistSummary: 'Save this file in ~/Library/LaunchAgents.',
      manualMacosSavePlistWhy: 'macOS starts the jobs it finds there.',
      manualMacosLoadTitle: 'Load the job',
      manualMacosLoadSummary: 'Run this command in Terminal.',
      manualMacosLoadWhy:
        'macOS loads new jobs at the next login. This loads it now.',
      manualWindowsSaveXmlTitle: 'Save the task file',
      manualWindowsSaveXmlSummary: 'Save this XML file.',
      manualWindowsSaveXmlWhy: 'Task Scheduler creates the task from it.',
      manualWindowsRegisterTitle: 'Create the task',
      manualWindowsRegisterSummary: 'Run this command.',
      manualWindowsRegisterWhy:
        'It creates the task from the file, for your user only.',
      verifyMacosBootstrap: 'Load the job',
      verifyMacosBootstrapOk: 'macOS loaded the job.',
      verifyMacosBootstrapFailed: 'macOS did not load the job.',
      verifyMacosLegacy: 'Old jobs',
      verifyMacosLegacyFound:
        'A job from an earlier version of PathKeep is still installed.',
      verifyMacosLoaded: 'Job loaded',
      verifyMacosLoadedOk: 'macOS has the job loaded.',
      verifyMacosLoadedFailed: 'macOS has not loaded the job.',
      verifyMacosLoadedWithoutPlist:
        'macOS has the job loaded, but its file is gone.',
      verifyMacosPlist: 'Job file',
      verifyMacosPlistMismatch: 'The file differs from your current settings.',
      verifyMacosPlistMissing: 'No job file is installed.',
      verifyMacosPlistMissingLoaded:
        'The file is missing while the job is still loaded.',
      verifyMacosRemove: 'Remove the job',
      verifyMacosRemoveOk: 'The job file was removed.',
      verifyMacosRemoveNoop: 'There was nothing to remove.',
      verifyMacosRepairLegacy: 'Remove old jobs',
      verifyMacosRepairLegacyOk: 'Old jobs were removed.',
      verifyMacosRepairLegacyNoop: 'No old jobs were found.',
      verifyWindowsRegister: 'Create the task',
      verifyWindowsRegisterOk: 'The task was created.',
      verifyWindowsRegisterFailed: 'Task Scheduler did not create the task.',
      verifyWindowsRegisterAccessDenied:
        'Windows did not let PathKeep create the task.',
      verifyWindowsRemove: 'Remove the task',
      verifyWindowsRemoveOk: 'The task was removed.',
      verifyWindowsRemoveFailed: 'Task Scheduler did not remove the task.',
      verifyWindowsTask: 'Task registered',
      verifyWindowsTaskFailed: 'PathKeep could not read the task.',
      verifyWindowsTaskMissing: 'No task is registered.',
      verifyWindowsTaskXml: 'Task settings',
      verifyWindowsTaskXmlOk: 'The task matches your settings.',
      verifyWindowsTaskXmlMismatch:
        'The task differs from your current settings.',
      windowsAccessDeniedInstallMessage:
        'Windows did not let PathKeep create the task. Check that your account may create scheduled tasks, then try again.',
    },
  },
  'zh-CN': {
    interval: {
      minutes_one: '{count} 分钟',
      minutes_other: '{count} 分钟',
      hours_one: '{count} 小时',
      hours_other: '{count} 小时',
      days_one: '{count} 天',
      days_other: '{count} 天',
    },
    custom: '自定义',
    customActive: '每 {interval} 备份一次。',
    changeCustom: '更改',
    lastRun: '上次自动备份',
    lastRunNever: '还没有',
    lastRunKind: {
      browsing: '浏览记录上次自动备份',
      agent: 'Agent 对话上次自动备份',
    },
    lastRunOutcome: {
      partial: '没有全部做完',
      failed: '失败',
      interrupted: '中途停止',
    },
    seeRun: '查看',
    lastComplete: '上次完整的自动备份',
    lastCompleteKind: {
      browsing: '浏览记录上次完整的自动备份',
      agent: 'Agent 对话上次完整的自动备份',
    },
    details: '详情',
    kindIssue: {
      browsing: {
        incomplete: '浏览记录上次的自动备份未完成',
        failed: '浏览记录上次的自动备份失败',
        interrupted: '浏览记录上次的自动备份中途停止',
      },
      agent: {
        incomplete: 'Agent 对话上次的自动备份未完成',
        failed: 'Agent 对话上次的自动备份失败',
        interrupted: 'Agent 对话上次的自动备份中途停止',
        incompleteDetail: '有些 Agent 对话没有存下来。已经存下的都还在。',
        failedConsequence: '修好之前，新的对话不会被保存。日志里有原因。',
      },
    },
    change: {
      installTitle: '开启自动备份',
      updateTitle: '更改自动备份',
      reinstallTitle: '重新安装自动备份',
      intro: '这是 PathKeep 要交给系统调度器的内容。确认之前不会改动任何东西。',
      every: '每隔',
      amount: '数值',
      unit: '单位',
      units: { minutes: '分钟', hours: '小时', days: '天' },
      invalid: '请选一个 1 分钟到 30 天之间的整数。',
      when: 'PathKeep 大约每 {interval} 备份一次，在最接近这个间隔的检查时执行。系统每 {check} 检查一次，登录时也会检查，所以关机时错过的备份会在登录后尽快补上。',
      scheduler: '调度器',
      file: '文件',
      contents: '文件内容',
      copyFile: '复制文件',
      copyPath: '复制路径',
      copied: '已复制',
      copyFailed: '无法复制',
      loading: '正在准备文件…',
      previewFailed: 'PathKeep 没能准备这个文件。',
      install: '安装',
      update: '更新',
      reinstall: '重新安装',
      working: '正在处理…',
      failed: '调度器没有接受。',
      installed: '自动备份已开启：每 {interval}',
      manualIntro:
        'PathKeep 无法在这个系统上安装调度器。请先在这里保存间隔，再自己添加下面的文件。',
      save: '保存间隔',
      saved: '间隔已保存。请同步更新你安装的文件。',
    },
    off: {
      title: '关闭自动备份？',
      body: 'PathKeep 会从系统调度器移除它的任务。存档和你选的间隔都会保留，之后可以再开启。',
      removes: 'PathKeep 会移除：',
      noFiles: '没有找到任务文件。PathKeep 仍会请调度器忘掉这个任务。',
      confirm: '关闭',
    },
    legacy: {
      title: '移除旧的自动备份？',
      body: '旧版 PathKeep 以旧名称留下了一个任务。PathKeep 会移除它，不会动到现在的自动备份。',
      confirm: '移除旧任务',
      attention: '旧版 PathKeep 留下了一个旧的自动备份任务。',
    },
    verify: {
      title: '自动备份详情',
      description: 'PathKeep 上次检查系统调度器时看到的情况。',
      checkedAt: '检查于 {time}',
      checkAgain: '再检查一次',
      checking: '正在检查…',
      checks: '检查项',
      noChecks: '没有可检查的：自动备份还没有安装。',
      problems: '问题',
      files: '找到的文件',
      noFiles: '这台电脑上没有 PathKeep 的调度文件。',
      lastChange: '最近一次变更',
      noLastChange: 'PathKeep 还没有安装或移除过任务。',
      action: { apply: '已安装', remove: '已移除', repair: '已修复' },
      outcome: { ok: '完成', failed: '失败', unknown: '没有记录结果' },
      record: '记录',
      attempts: '最近的自动运行',
      noAttempts: '调度器还没有启动过 PathKeep。',
      attempt: {
        partial: '备份未完成',
        running: '运行中',
        success: '已备份',
        skipped: '还没到时间',
        deferred: '等待另一个备份',
        failed: '失败',
        interrupted: '中途停止',
      },
      kindLine: '{kind}：{result}',
      kindLabel: '这次运行中每种数据的结果',
      kindResult: {
        alreadyRunning: '另一个备份已经在备份它',
        off: '关着',
        paused: '暂停中',
        skipped: '略过了',
      },
      status: { ok: '正常', warning: '注意', error: '有问题', pending: '尚未' },
      manual: '自己设置',
      manualBody: '想手动设置？按这些步骤可以装上和 PathKeep 一样的任务。',
      command: '命令',
      copyCommand: '复制命令',
      reveal: '在文件夹中显示',
      revealFailed: '无法打开文件夹',
      repair: '修复',
    },
    backend: {
      issueInspectionFailedTitle: 'PathKeep 无法读取调度器',
      issueInspectionFailedConsequence: 'PathKeep 无法判断自动备份会不会运行。',
      issueMacosInspectionFailedDetail: '任务文件存在，但 PathKeep 打不开它。',
      issueWindowsAccessDeniedDetail: 'Windows 不允许 PathKeep 读取这个任务。',
      issueWindowsInspectionFailedDetail:
        'PathKeep 无法向任务计划程序查询这个任务。',
      issueLaunchAgentNotLoadedTitle: '任务已安装但没有载入',
      issueLaunchAgentNotLoadedDetail: '任务文件在，但 macOS 还没有载入它。',
      issueLaunchAgentNotLoadedConsequence:
        '载入之前自动备份不会运行。通常重新安装就能解决。',
      issueLegacyAgentTitle: '还装着旧的自动备份任务',
      issueLegacyAgentDetail: '旧版 PathKeep 以旧名称安装过一个任务。',
      issueLegacyAgentConsequence:
        '它可能和现在的任务一起运行，或者失败。可以在这里移除。',
      issuePlistMismatchTitle: '已安装的任务和你的设置不一致',
      issuePlistMismatchDetail:
        '磁盘上的任务文件和 PathKeep 现在会安装的不同。',
      issuePlistMismatchConsequence:
        '备份可能不在对的时间运行，甚至不运行。重新安装即可修好。',
      issuePlistMissingLoadedTitle: '任务已载入，但文件不见了',
      issuePlistMissingLoadedDetail:
        'macOS 仍载入着这个任务，但它的文件被删了。',
      issuePlistMissingLoadedConsequence:
        '没有文件，PathKeep 无法更改这个任务。请重新安装或关闭。',
      issueScheduleAttemptIncompleteTitle: '上次自动备份未完成',
      issueScheduleAttemptIncompleteDetail:
        '部分所选浏览器未能完整备份，已保存的历史仍会保留。',
      issueScheduleAttemptIncompleteConsequence:
        '打开最近的运行记录了解原因，然后重试备份。',
      issueScheduleAttemptFailedTitle: '上次自动备份失败',
      issueScheduleAttemptFailedDetail:
        '调度器启动了 PathKeep，但备份没有完成。',
      issueScheduleAttemptFailedConsequence:
        '修好之前新的历史不会被保存。日志里有原因。',
      issueScheduleAttemptInterruptedTitle: '上次自动备份中途停止',
      issueScheduleAttemptInterruptedDetail:
        '备份完成前 PathKeep 被停止了，比如关机。',
      issueScheduleAttemptInterruptedConsequence: '下次运行会再试一次。',
      issueScheduleOverdueTitle: '自动备份已经停了',
      issueScheduleOverdueDetail:
        '系统超过这个排程该有的时间都没有启动 PathKeep，连检查要不要备份都没有。',
      issueScheduleOverdueConsequence:
        '新的历史不会被保存，浏览器还可能先把它删掉。请重新安装自动备份，或现在就备份。',
      issueScheduleAttemptLedgerUnreadableTitle:
        'PathKeep 无法读取自动运行的记录',
      issueScheduleAttemptLedgerUnreadableDetail:
        '记录最近自动备份的文件损坏或无法读取。',
      issueScheduleAttemptLedgerUnreadableConsequence:
        '这里可能缺少最近的运行记录，备份本身不受影响。',
      issueStatusDetectionUnavailableTitle: 'PathKeep 在这里无法检查调度器',
      issueStatusDetectionUnavailableDetail:
        '在这个系统上，PathKeep 看不到任务有没有安装。',
      issueStatusDetectionUnavailableConsequence:
        '请按下面的步骤操作，再自己检查任务。',
      issueTaskMismatchTitle: '已安装的任务和你的设置不一致',
      issueTaskMismatchDetail:
        '任务计划程序里的任务和 PathKeep 现在会安装的不同。',
      issueTaskMismatchConsequence:
        '备份可能不在对的时间运行，甚至不运行。重新安装即可修好。',
      manualLinuxCopyServiceTitle: '保存 service 文件',
      manualLinuxCopyServiceSummary: '把它保存为 systemd 用户服务。',
      manualLinuxCopyServiceWhy: '它告诉 systemd 怎样启动一次 PathKeep 备份。',
      manualLinuxCopyTimerTitle: '保存 timer 文件',
      manualLinuxCopyTimerSummary: '把它保存在 service 文件旁边。',
      manualLinuxCopyTimerWhy:
        '它告诉 systemd 什么时候启动备份，包括关机时错过的那几次。',
      manualLinuxEnableTitle: '启用 timer',
      manualLinuxEnableSummary: '运行这条命令。',
      manualLinuxEnableWhy: '启用之后 systemd 才会使用这个 timer。',
      manualMacosSavePlistTitle: '保存任务文件',
      manualMacosSavePlistSummary: '把这个文件保存到 ~/Library/LaunchAgents。',
      manualMacosSavePlistWhy: 'macOS 会启动在那里找到的任务。',
      manualMacosLoadTitle: '载入任务',
      manualMacosLoadSummary: '在终端里运行这条命令。',
      manualMacosLoadWhy:
        'macOS 会在下次登录时载入新任务，这条命令让它马上载入。',
      manualWindowsSaveXmlTitle: '保存任务文件',
      manualWindowsSaveXmlSummary: '保存这个 XML 文件。',
      manualWindowsSaveXmlWhy: '任务计划程序会用它创建任务。',
      manualWindowsRegisterTitle: '创建任务',
      manualWindowsRegisterSummary: '运行这条命令。',
      manualWindowsRegisterWhy: '它用这个文件创建任务，只对你的账户生效。',
      verifyMacosBootstrap: '载入任务',
      verifyMacosBootstrapOk: 'macOS 已载入任务。',
      verifyMacosBootstrapFailed: 'macOS 没有载入任务。',
      verifyMacosLegacy: '旧任务',
      verifyMacosLegacyFound: '旧版 PathKeep 的任务还在。',
      verifyMacosLoaded: '任务已载入',
      verifyMacosLoadedOk: 'macOS 已载入这个任务。',
      verifyMacosLoadedFailed: 'macOS 没有载入这个任务。',
      verifyMacosLoadedWithoutPlist: 'macOS 载入着这个任务，但它的文件不见了。',
      verifyMacosPlist: '任务文件',
      verifyMacosPlistMismatch: '文件和你现在的设置不一致。',
      verifyMacosPlistMissing: '没有安装任务文件。',
      verifyMacosPlistMissingLoaded: '任务仍在载入，但文件不见了。',
      verifyMacosRemove: '移除任务',
      verifyMacosRemoveOk: '任务文件已移除。',
      verifyMacosRemoveNoop: '没有需要移除的东西。',
      verifyMacosRepairLegacy: '移除旧任务',
      verifyMacosRepairLegacyOk: '旧任务已移除。',
      verifyMacosRepairLegacyNoop: '没有找到旧任务。',
      verifyWindowsRegister: '创建任务',
      verifyWindowsRegisterOk: '任务已创建。',
      verifyWindowsRegisterFailed: '任务计划程序没有创建任务。',
      verifyWindowsRegisterAccessDenied: 'Windows 不允许 PathKeep 创建任务。',
      verifyWindowsRemove: '移除任务',
      verifyWindowsRemoveOk: '任务已移除。',
      verifyWindowsRemoveFailed: '任务计划程序没有移除任务。',
      verifyWindowsTask: '任务已注册',
      verifyWindowsTaskFailed: 'PathKeep 无法读取这个任务。',
      verifyWindowsTaskMissing: '没有注册任务。',
      verifyWindowsTaskXml: '任务设置',
      verifyWindowsTaskXmlOk: '任务和你的设置一致。',
      verifyWindowsTaskXmlMismatch: '任务和你现在的设置不一致。',
      windowsAccessDeniedInstallMessage:
        'Windows 不允许 PathKeep 创建任务。请确认你的账户可以创建计划任务，然后再试一次。',
    },
  },
  'zh-TW': {
    interval: {
      minutes_one: '{count} 分鐘',
      minutes_other: '{count} 分鐘',
      hours_one: '{count} 小時',
      hours_other: '{count} 小時',
      days_one: '{count} 天',
      days_other: '{count} 天',
    },
    custom: '自訂',
    customActive: '每 {interval} 備份一次。',
    changeCustom: '變更',
    lastRun: '上次自動備份',
    lastRunNever: '還沒有',
    lastRunKind: {
      browsing: '瀏覽紀錄上次自動備份',
      agent: 'Agent 對話上次自動備份',
    },
    lastRunOutcome: {
      partial: '沒有全部做完',
      failed: '失敗',
      interrupted: '中途停止',
    },
    seeRun: '查看',
    lastComplete: '上次完整的自動備份',
    lastCompleteKind: {
      browsing: '瀏覽紀錄上次完整的自動備份',
      agent: 'Agent 對話上次完整的自動備份',
    },
    details: '詳情',
    kindIssue: {
      browsing: {
        incomplete: '瀏覽紀錄上次的自動備份未完成',
        failed: '瀏覽紀錄上次的自動備份失敗',
        interrupted: '瀏覽紀錄上次的自動備份中途停止',
      },
      agent: {
        incomplete: 'Agent 對話上次的自動備份未完成',
        failed: 'Agent 對話上次的自動備份失敗',
        interrupted: 'Agent 對話上次的自動備份中途停止',
        incompleteDetail: '有些 Agent 對話沒有存下來。已經存下的都還在。',
        failedConsequence: '修好之前，新的對話不會被儲存。記錄檔裡有原因。',
      },
    },
    change: {
      installTitle: '開啟自動備份',
      updateTitle: '變更自動備份',
      reinstallTitle: '重新安裝自動備份',
      intro: '這是 PathKeep 要交給系統排程器的內容。確認之前不會改動任何東西。',
      every: '每隔',
      amount: '數值',
      unit: '單位',
      units: { minutes: '分鐘', hours: '小時', days: '天' },
      invalid: '請選一個 1 分鐘到 30 天之間的整數。',
      when: 'PathKeep 大約每 {interval} 備份一次，在最接近這個間隔的檢查時執行。系統每 {check} 檢查一次，登入時也會檢查，所以關機時錯過的備份會在登入後盡快補上。',
      scheduler: '排程器',
      file: '檔案',
      contents: '檔案內容',
      copyFile: '複製檔案',
      copyPath: '複製路徑',
      copied: '已複製',
      copyFailed: '無法複製',
      loading: '正在準備檔案…',
      previewFailed: 'PathKeep 沒能準備這個檔案。',
      install: '安裝',
      update: '更新',
      reinstall: '重新安裝',
      working: '正在處理…',
      failed: '排程器沒有接受。',
      installed: '自動備份已開啟：每 {interval}',
      manualIntro:
        'PathKeep 無法在這個系統上安裝排程器。請先在這裡儲存間隔，再自己加入下面的檔案。',
      save: '儲存間隔',
      saved: '間隔已儲存。請同步更新你安裝的檔案。',
    },
    off: {
      title: '關閉自動備份？',
      body: 'PathKeep 會從系統排程器移除它的工作。存檔和你選的間隔都會保留，之後可以再開啟。',
      removes: 'PathKeep 會移除：',
      noFiles: '沒有找到工作檔案。PathKeep 仍會請排程器忘掉這個工作。',
      confirm: '關閉',
    },
    legacy: {
      title: '移除舊的自動備份？',
      body: '舊版 PathKeep 以舊名稱留下了一個工作。PathKeep 會移除它，不會動到現在的自動備份。',
      confirm: '移除舊工作',
      attention: '舊版 PathKeep 留下了一個舊的自動備份工作。',
    },
    verify: {
      title: '自動備份詳情',
      description: 'PathKeep 上次檢查系統排程器時看到的情況。',
      checkedAt: '檢查於 {time}',
      checkAgain: '再檢查一次',
      checking: '正在檢查…',
      checks: '檢查項目',
      noChecks: '沒有可檢查的：自動備份還沒有安裝。',
      problems: '問題',
      files: '找到的檔案',
      noFiles: '這台電腦上沒有 PathKeep 的排程檔案。',
      lastChange: '最近一次變更',
      noLastChange: 'PathKeep 還沒有安裝或移除過工作。',
      action: { apply: '已安裝', remove: '已移除', repair: '已修復' },
      outcome: { ok: '完成', failed: '失敗', unknown: '沒有記錄結果' },
      record: '記錄',
      attempts: '最近的自動執行',
      noAttempts: '排程器還沒有啟動過 PathKeep。',
      attempt: {
        partial: '備份未完成',
        running: '執行中',
        success: '已備份',
        skipped: '還沒到時間',
        deferred: '等待另一個備份',
        failed: '失敗',
        interrupted: '中途停止',
      },
      kindLine: '{kind}：{result}',
      kindLabel: '這次執行中每種資料的結果',
      kindResult: {
        alreadyRunning: '另一個備份已經在備份它',
        off: '關著',
        paused: '暫停中',
        skipped: '略過了',
      },
      status: { ok: '正常', warning: '注意', error: '有問題', pending: '尚未' },
      manual: '自己設定',
      manualBody: '想手動設定？依這些步驟可以裝上和 PathKeep 一樣的工作。',
      command: '指令',
      copyCommand: '複製指令',
      reveal: '在資料夾中顯示',
      revealFailed: '無法開啟資料夾',
      repair: '修復',
    },
    backend: {
      issueInspectionFailedTitle: 'PathKeep 無法讀取排程器',
      issueInspectionFailedConsequence: 'PathKeep 無法判斷自動備份會不會執行。',
      issueMacosInspectionFailedDetail: '工作檔案存在，但 PathKeep 打不開它。',
      issueWindowsAccessDeniedDetail: 'Windows 不允許 PathKeep 讀取這個工作。',
      issueWindowsInspectionFailedDetail:
        'PathKeep 無法向工作排程器查詢這個工作。',
      issueLaunchAgentNotLoadedTitle: '工作已安裝但沒有載入',
      issueLaunchAgentNotLoadedDetail: '工作檔案在，但 macOS 還沒有載入它。',
      issueLaunchAgentNotLoadedConsequence:
        '載入之前自動備份不會執行。通常重新安裝就能解決。',
      issueLegacyAgentTitle: '還裝著舊的自動備份工作',
      issueLegacyAgentDetail: '舊版 PathKeep 以舊名稱安裝過一個工作。',
      issueLegacyAgentConsequence:
        '它可能和現在的工作一起執行，或者失敗。可以在這裡移除。',
      issuePlistMismatchTitle: '已安裝的工作和你的設定不一致',
      issuePlistMismatchDetail:
        '磁碟上的工作檔案和 PathKeep 現在會安裝的不同。',
      issuePlistMismatchConsequence:
        '備份可能不在對的時間執行，甚至不執行。重新安裝即可修好。',
      issuePlistMissingLoadedTitle: '工作已載入，但檔案不見了',
      issuePlistMissingLoadedDetail:
        'macOS 仍載入著這個工作，但它的檔案被刪了。',
      issuePlistMissingLoadedConsequence:
        '沒有檔案，PathKeep 無法變更這個工作。請重新安裝或關閉。',
      issueScheduleAttemptIncompleteTitle: '上次自動備份未完成',
      issueScheduleAttemptIncompleteDetail:
        '部分所選瀏覽器未能完整備份，已儲存的歷史仍會保留。',
      issueScheduleAttemptIncompleteConsequence:
        '開啟最近的執行記錄了解原因，然後重試備份。',
      issueScheduleAttemptFailedTitle: '上次自動備份失敗',
      issueScheduleAttemptFailedDetail:
        '排程器啟動了 PathKeep，但備份沒有完成。',
      issueScheduleAttemptFailedConsequence:
        '修好之前新的歷史不會被儲存。記錄檔裡有原因。',
      issueScheduleAttemptInterruptedTitle: '上次自動備份中途停止',
      issueScheduleAttemptInterruptedDetail:
        '備份完成前 PathKeep 被停止了，例如關機。',
      issueScheduleAttemptInterruptedConsequence: '下次執行會再試一次。',
      issueScheduleOverdueTitle: '自動備份已經停了',
      issueScheduleOverdueDetail:
        '系統超過這個排程該有的時間都沒有啟動 PathKeep，連檢查要不要備份都沒有。',
      issueScheduleOverdueConsequence:
        '新的歷史不會被儲存，瀏覽器還可能先把它刪掉。請重新安裝自動備份，或現在就備份。',
      issueScheduleAttemptLedgerUnreadableTitle:
        'PathKeep 無法讀取自動執行的記錄',
      issueScheduleAttemptLedgerUnreadableDetail:
        '記錄最近自動備份的檔案損壞或無法讀取。',
      issueScheduleAttemptLedgerUnreadableConsequence:
        '這裡可能缺少最近的執行記錄，備份本身不受影響。',
      issueStatusDetectionUnavailableTitle: 'PathKeep 在這裡無法檢查排程器',
      issueStatusDetectionUnavailableDetail:
        '在這個系統上，PathKeep 看不到工作有沒有安裝。',
      issueStatusDetectionUnavailableConsequence:
        '請依下面的步驟操作，再自己檢查工作。',
      issueTaskMismatchTitle: '已安裝的工作和你的設定不一致',
      issueTaskMismatchDetail:
        '工作排程器裡的工作和 PathKeep 現在會安裝的不同。',
      issueTaskMismatchConsequence:
        '備份可能不在對的時間執行，甚至不執行。重新安裝即可修好。',
      manualLinuxCopyServiceTitle: '儲存 service 檔案',
      manualLinuxCopyServiceSummary: '把它儲存為 systemd 使用者服務。',
      manualLinuxCopyServiceWhy: '它告訴 systemd 怎樣啟動一次 PathKeep 備份。',
      manualLinuxCopyTimerTitle: '儲存 timer 檔案',
      manualLinuxCopyTimerSummary: '把它儲存在 service 檔案旁邊。',
      manualLinuxCopyTimerWhy:
        '它告訴 systemd 什麼時候啟動備份，包括關機時錯過的那幾次。',
      manualLinuxEnableTitle: '啟用 timer',
      manualLinuxEnableSummary: '執行這條指令。',
      manualLinuxEnableWhy: '啟用之後 systemd 才會使用這個 timer。',
      manualMacosSavePlistTitle: '儲存工作檔案',
      manualMacosSavePlistSummary: '把這個檔案儲存到 ~/Library/LaunchAgents。',
      manualMacosSavePlistWhy: 'macOS 會啟動在那裡找到的工作。',
      manualMacosLoadTitle: '載入工作',
      manualMacosLoadSummary: '在終端機裡執行這條指令。',
      manualMacosLoadWhy:
        'macOS 會在下次登入時載入新工作，這條指令讓它馬上載入。',
      manualWindowsSaveXmlTitle: '儲存工作檔案',
      manualWindowsSaveXmlSummary: '儲存這個 XML 檔案。',
      manualWindowsSaveXmlWhy: '工作排程器會用它建立工作。',
      manualWindowsRegisterTitle: '建立工作',
      manualWindowsRegisterSummary: '執行這條指令。',
      manualWindowsRegisterWhy: '它用這個檔案建立工作，只對你的帳號生效。',
      verifyMacosBootstrap: '載入工作',
      verifyMacosBootstrapOk: 'macOS 已載入工作。',
      verifyMacosBootstrapFailed: 'macOS 沒有載入工作。',
      verifyMacosLegacy: '舊工作',
      verifyMacosLegacyFound: '舊版 PathKeep 的工作還在。',
      verifyMacosLoaded: '工作已載入',
      verifyMacosLoadedOk: 'macOS 已載入這個工作。',
      verifyMacosLoadedFailed: 'macOS 沒有載入這個工作。',
      verifyMacosLoadedWithoutPlist: 'macOS 載入著這個工作，但它的檔案不見了。',
      verifyMacosPlist: '工作檔案',
      verifyMacosPlistMismatch: '檔案和你現在的設定不一致。',
      verifyMacosPlistMissing: '沒有安裝工作檔案。',
      verifyMacosPlistMissingLoaded: '工作仍在載入，但檔案不見了。',
      verifyMacosRemove: '移除工作',
      verifyMacosRemoveOk: '工作檔案已移除。',
      verifyMacosRemoveNoop: '沒有需要移除的東西。',
      verifyMacosRepairLegacy: '移除舊工作',
      verifyMacosRepairLegacyOk: '舊工作已移除。',
      verifyMacosRepairLegacyNoop: '沒有找到舊工作。',
      verifyWindowsRegister: '建立工作',
      verifyWindowsRegisterOk: '工作已建立。',
      verifyWindowsRegisterFailed: '工作排程器沒有建立工作。',
      verifyWindowsRegisterAccessDenied: 'Windows 不允許 PathKeep 建立工作。',
      verifyWindowsRemove: '移除工作',
      verifyWindowsRemoveOk: '工作已移除。',
      verifyWindowsRemoveFailed: '工作排程器沒有移除工作。',
      verifyWindowsTask: '工作已註冊',
      verifyWindowsTaskFailed: 'PathKeep 無法讀取這個工作。',
      verifyWindowsTaskMissing: '沒有註冊工作。',
      verifyWindowsTaskXml: '工作設定',
      verifyWindowsTaskXmlOk: '工作和你的設定一致。',
      verifyWindowsTaskXmlMismatch: '工作和你現在的設定不一致。',
      windowsAccessDeniedInstallMessage:
        'Windows 不允許 PathKeep 建立工作。請確認你的帳號可以建立排程工作，然後再試一次。',
    },
  },
})
