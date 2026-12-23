import { defineMessages } from '../define'

/**
 * A backup of Agent conversations as it runs and once it ended, wherever it
 * shows: the enable dialog's save step, the backup page's header, the
 * rail's task list and the background tasks page. Its progress in the
 * units it has at each moment, how each tool's folder fared, what was not
 * saved (`warnings`) and what a saved file's notes mean (`notes`), a
 * format notice, the task's name, states and buttons, and the notice when
 * it ends.
 */
export const agentTasks = defineMessages({
  en: {
    names: {
      backup: 'Back up Agent conversations',
      firstSave: 'Save Agent conversations for the first time',
      semanticIndex: 'Index Agent conversations for semantic search',
    },
    progress: {
      waiting: 'Waiting to start',
      looking: 'Looking for files',
      found_one: '{count} file found so far',
      found_other: '{count} files found so far',
      files_one: '{count} file',
      files_other: '{count} files',
      saved: '{files} saved, {size}',
      conversations_one: '{count} conversation',
      conversations_other: '{count} conversations',
      subagents_one: '{count} subagent',
      subagents_other: '{count} subagents',
      indexing: 'Making what was saved searchable',
      finishing: 'Finishing up',
      stopping: 'Stopping',
      passages_one: '{count} passage read so far',
      passages_other: '{count} passages read so far',
      join: ' · ',
    },
    availability: {
      available: 'Read in full.',
      disabled: 'Switched off: not backed up.',
      stale: 'Not read yet.',
      unobserved: 'Not read in this backup.',
      partial: 'Some of its folders were read, some weren’t.',
      rootMissing: 'Its folder wasn’t there.',
      rootUnreadable:
        'PathKeep couldn’t read its folder: no permission, or the disk isn’t connected. That doesn’t mean its files are gone.',
      rootChanged:
        'PathKeep can’t confirm that this is still the folder you approved, so it didn’t read it. On the Backup page, open the tool under Sources and choose “Look at it again…”.',
      unknownFormat:
        'Some files are in a form PathKeep doesn’t read yet. They were saved as they are and will be sorted into conversations once it does.',
      changing:
        'Some files were being written while it ran. They’ll be read next time.',
      unreadable: 'Some files couldn’t be read. What could be read is saved.',
      destination: 'The disk the archive is on wasn’t available.',
      other: 'It ended with “{code}”.',
    },
    warnings: {
      missing: 'The folder wasn’t there.',
      unreadable:
        'A folder or file couldn’t be read: no permission, or the disk isn’t connected.',
      changed:
        'PathKeep can’t confirm that this is still the folder you approved, so it wasn’t read.',
      devinDatabase:
        'Devin keeps its history here in a form PathKeep can’t read yet, so nothing new from it was saved. What was saved before stays.',
      claudeUnknownStore:
        'The Claude app keeps some conversations in a folder PathKeep doesn’t read yet, so they weren’t saved.',
      devinFolders:
        'Devin conversations kept as folders aren’t backed up yet; the ones in its database are.',
      sessionSkipped:
        'A Devin conversation’s ID couldn’t be read, so that conversation wasn’t saved.',
      format:
        'In a form PathKeep doesn’t read yet; saved as it is, to be read once it does.',
      writing: 'Being written while the backup ran; read next time.',
      damaged:
        'Part of it is damaged or cut off; saved as it is, and the rest was read.',
      skipped:
        'Skipped: a link, or something that isn’t an ordinary file inside the folder.',
      destination: 'The disk the archive is on wasn’t available.',
      omitted_one: '{count} more note like these isn’t listed.',
      omitted_other: '{count} more notes like these aren’t listed.',
      other: 'A note from the backup.',
      tool: '{tool}: {text}',
      writeFailed:
        'Writing to the archive failed. What was saved before it stays.',
      layout:
        'Its folder is laid out in a way PathKeep doesn’t recognise, so it wasn’t read.',
      tooDeep: 'Folders nested too deep weren’t read.',
      badName: 'A file name PathKeep can’t handle; that file wasn’t read.',
      git: 'The project’s .git couldn’t be read.',
      attachment: 'An attachment it points to couldn’t be read.',
      unsaved: 'Something PathKeep was asked to save wasn’t saved.',
      outputLimit:
        'Some tool outputs it points to were past the size PathKeep keeps, so they weren’t saved.',
      attachmentMissing:
        'A file it points to was gone by the time of the backup, so it wasn’t saved.',
      attachmentUnreadable:
        'A file it points to couldn’t be read (no permission, or a read error), so it wasn’t saved.',
      attachmentDamaged:
        'A file it points to doesn’t match what the tool recorded for it, so it wasn’t saved.',
    },
    // After the tool's name; a file has its path under it, the other two
    // come without one.
    deferred: {
      file: 'This file kept changing.',
      attachment: 'An attachment in one of its conversations kept changing.',
      lineage: 'A conversation that another one continues kept changing.',
      kept: 'The earlier copy is kept.',
      notSaved: 'Not saved yet.',
    },
    notes: {
      empty: 'An empty file: it holds no conversation yet.',
      git: 'Its project’s .git couldn’t be read, so the repository it belongs to wasn’t recorded this time. The conversation is saved.',
      gitNotPermitted:
        'The system didn’t let PathKeep read its project’s .git, so the repository it belongs to wasn’t recorded. The conversation is saved. On a Mac, folders in iCloud Drive or Documents need Full Disk Access for PathKeep; if you don’t need this, turn off “Also read each project folder’s .git when backing up”.',
      damaged:
        'Part of it couldn’t be read, such as a damaged or cut-off line; the rest was read.',
      details:
        'Its session details are missing or damaged; what could be read was read.',
      format:
        'In a form PathKeep can’t read yet; it will be readable after an update.',
      formatVersion:
        'In format version {version}, which PathKeep can’t read yet; it will be readable after an update.',
      unknownRecords:
        'Some of its records are of a kind PathKeep doesn’t know yet.',
      compressed: 'A compressed file PathKeep couldn’t unpack.',
      encrypted:
        'The tool saved it encrypted. It is backed up as it is; PathKeep can’t show its messages.',
      writing:
        'It was being written while the backup read it; the rest is read next time.',
      skipped:
        'A link or a special file. PathKeep doesn’t follow links or copy special files, so anything behind it isn’t saved.',
      attachment:
        'An attachment it points to wasn’t copied (outside the folder, on the network, or past the size limit).',
      attachmentMissing:
        'An attachment it points to was already gone when PathKeep read it, so there was nothing to copy.',
      attachmentOutside:
        'An attachment it points to is outside the folders PathKeep reads, so it wasn’t copied.',
      lineage:
        'Which conversation it continues isn’t clear yet; it will be put in place once it is.',
      other: 'Saved with a note from the backup.',
      isNew: 'New',
    },
    formatNotice:
      'PathKeep can’t read {tool} format {version} yet. Its files are saved as they are and will be readable after an update.',
    formatNoticeUnversioned:
      'PathKeep can’t read some {tool} files yet. They are saved as they are and will be readable after an update.',
    states: {
      queued: 'Starting',
      running: 'Running',
      cancelling: 'Stopping',
      paused: 'Paused',
      succeeded: 'Done',
      partial: 'Didn’t save everything',
      interrupted: 'Stopped before the end',
      failed: 'Failed',
    },
    reasons: {
      cancelled: 'You cancelled it.',
      ownerRestarted: 'PathKeep closed while it ran.',
      readerRebuild:
        'The conversations’ files were saved, but the lists of some of them couldn’t be updated. Repair conversations rebuilds them.',
      terminalPublication:
        'The disk wasn’t available when it came to record the end, so it was recorded later. What it saved is kept.',
      other: 'It ended with “{code}”.',
    },
    actions: {
      cancel: 'Cancel',
      cancelLabel: 'Cancel “{name}”',
      retry: 'Try again',
      retryLabel: 'Try “{name}” again',
      dismiss: 'Dismiss',
      dismissLabel: 'Dismiss “{name}” from Needs a look',
      dismissNoticeLabel: 'Dismiss the notice about {tool} format {version}',
      dismissUnversionedNoticeLabel:
        'Dismiss the notice about {tool} files PathKeep can’t read',
    },
    control: {
      failed: 'Couldn’t do that',
      changed:
        'It changed meanwhile; what you see now is how it is. Try again if it still applies.',
      finishing: 'It’s finishing up and can’t be stopped now.',
      busy: 'Another backup is running. Try again when it has finished.',
      previewRequired:
        'This backup can’t run again as it was: its folders or choices changed since. Back up now reads what is chosen today.',
      openBackupPage: 'Open the backup page',
    },
    finished: {
      done: 'Agent conversations backed up',
      partial: 'Agent conversations backed up, but not everything was saved',
      failed: 'Backing up Agent conversations failed',
      interrupted: 'Backing up Agent conversations stopped before the end',
      interruptedBody: 'What it saved stays. Back up again to save the rest.',
      notes_one:
        'Everything was saved, with {count} new note about reading it.',
      notes_other:
        'Everything was saved, with {count} new notes about reading it.',
      // Said instead of `notes` when files were left for the next backup.
      savedNotes_one: '{count} new note about reading the saved files.',
      savedNotes_other: '{count} new notes about reading the saved files.',
      deferred_one:
        '{count} file kept changing while it was read, so it’s left for the next backup.',
      deferred_other:
        '{count} files kept changing while they were read, so they’re left for the next backup.',
      nothingNew: 'Nothing new.',
      newConversations_one: '{count} new conversation',
      newConversations_other: '{count} new conversations',
      updated_one: '{count} with new content',
      updated_other: '{count} with new content',
      newSubagents_one: '{count} new subagent',
      newSubagents_other: '{count} new subagents',
      list: '{items}.',
      // Between two sentences of one notice.
      sentenceJoin: ' ',
      details: 'Details',
    },
  },
  'zh-CN': {
    names: {
      backup: '备份 Agent 对话',
      firstSave: '第一次保存 Agent 对话',
      semanticIndex: '为 Agent 对话建立语义搜索索引',
    },
    progress: {
      waiting: '等着开始',
      looking: '正在找文件',
      found_one: '已经找到 {count} 个文件',
      found_other: '已经找到 {count} 个文件',
      files_one: '{count} 个文件',
      files_other: '{count} 个文件',
      saved: '已保存 {files}，{size}',
      conversations_one: '{count} 段对话',
      conversations_other: '{count} 段对话',
      subagents_one: '{count} 个子代理',
      subagents_other: '{count} 个子代理',
      indexing: '正在让存下的内容可以搜索',
      finishing: '正在收尾',
      stopping: '正在停下',
      passages_one: '已读 {count} 个段落',
      passages_other: '已读 {count} 个段落',
      join: ' · ',
    },
    availability: {
      available: '全部读到了。',
      disabled: '关着：不备份。',
      stale: '还没读。',
      unobserved: '这次备份没有读它。',
      partial: '它的文件夹有的读到了，有的没有。',
      rootMissing: '它的文件夹不在。',
      rootUnreadable:
        'PathKeep 读不到它的文件夹：没有权限，或者磁盘没有接上。读不到不代表文件不见了。',
      rootChanged:
        'PathKeep 没办法确认这还是你核准的那个文件夹，所以没有读。到「备份」页的「来源」点开这个工具，按「再看一次…」。',
      unknownFormat:
        '有些文件的格式 PathKeep 还读不懂。它们照原样存下了，等读得懂之后再整理进对话。',
      changing: '有些文件在备份时正在写入，下次再读。',
      unreadable: '有些文件读不了，读得到的都存下了。',
      destination: '存档所在的磁盘当时用不了。',
      other: '结束时是「{code}」。',
    },
    warnings: {
      missing: '文件夹不在。',
      unreadable: '有个文件夹或文件读不到：没有权限，或者磁盘没有接上。',
      changed: 'PathKeep 没办法确认这还是你核准的那个文件夹，所以没有读。',
      devinDatabase:
        'Devin 在这里保存记录的格式 PathKeep 还读不了，所以这次没有存下新内容。之前存下的都还在。',
      claudeUnknownStore:
        'Claude 桌面版把一些对话存在 PathKeep 还不会读的文件夹里，所以没有存下。',
      devinFolders:
        '以文件夹保存的 Devin 对话还不会备份；数据库里的对话会备份。',
      sessionSkipped: '有一段 Devin 对话的 ID 读不出来，所以那一段没有存下。',
      format: '格式 PathKeep 还读不懂；照原样存下了，等读得懂再读。',
      writing: '备份时正在写入；下次再读。',
      damaged: '有一部分坏了或者被截断；照原样存下了，其余的都读了。',
      skipped: '跳过了：文件夹里的链接，或者不是一般文件的东西。',
      destination: '存档所在的磁盘当时用不了。',
      omitted_one: '还有 {count} 条类似的说明没有列出来。',
      omitted_other: '还有 {count} 条类似的说明没有列出来。',
      other: '备份留下的说明。',
      tool: '{tool}：{text}',
      writeFailed: '写入存档失败。之前存好的都还在。',
      layout: '它的文件夹结构 PathKeep 认不出来，所以没有读。',
      tooDeep: '嵌套太深的文件夹没有读。',
      badName: '有个文件名 PathKeep 处理不了，那个文件没有读。',
      git: '项目的 .git 读不到。',
      attachment: '它指向的附件读不到。',
      unsaved: '有要保存的东西没存下来。',
      outputLimit:
        '它指向的一些工具输出超过 PathKeep 保留的大小，所以没有存下来。',
      attachmentMissing: '它指向的文件在备份时已经不在了，所以没有存下来。',
      attachmentUnreadable:
        '它指向的文件读不了（没有权限或读取出错），所以没有存下来。',
      attachmentDamaged: '它指向的文件跟工具记下的不符，所以没有存下来。',
    },
    deferred: {
      file: '这个文件一直在变。',
      attachment: '其中一段对话的附件一直在变。',
      lineage: '另一段对话接续的那段对话一直在变。',
      kept: '之前存下的版本还在。',
      notSaved: '还没存下。',
    },
    notes: {
      empty: '空文件：里面还没有对话。',
      git: '读不到项目的 .git，这次没记下它属于哪个 repo。对话已经存下了。',
      gitNotPermitted:
        '系统不让 PathKeep 读项目的 .git，所以没记下它属于哪个 repo。对话已经存下了。在 Mac 上，iCloud 云盘和「文稿」里的文件夹要先给 PathKeep 完全磁盘访问权限；不需要这些信息的话，关掉「备份时也读项目文件夹的 .git」。',
      damaged: '有一部分读不了，例如坏掉或被截断的一行；其余的都读了。',
      details: '会话信息缺了或坏了；读得到的都读了。',
      format: '格式 PathKeep 还读不懂；更新之后就能读。',
      formatVersion:
        '用的是格式版本 {version}，PathKeep 还读不懂；更新之后就能读。',
      unknownRecords: '有些记录的类型 PathKeep 还不认识。',
      compressed: '压缩文件，PathKeep 解不开。',
      encrypted:
        '工具把它加密保存了。已原样备份，PathKeep 没法显示其中的消息。',
      writing: '备份读它的时候它正在写入；剩下的下次再读。',
      skipped:
        '链接或特殊文件。PathKeep 不跟随链接，也不复制特殊文件，所以它后面的东西没有存下。',
      attachment:
        '它指向的附件没有复制（在文件夹外面、在网络上，或者超过大小上限）。',
      attachmentMissing:
        '它指向的附件在 PathKeep 读到时已经不在了，没有东西可以复制。',
      attachmentOutside:
        '它指向的附件在 PathKeep 读取的文件夹外面，所以没有复制。',
      lineage: '还不清楚它接着哪一段对话；弄清楚后会放到对的位置。',
      other: '存下了，备份留下一条备注。',
      isNew: '新',
    },
    formatNotice:
      'PathKeep 还读不懂 {tool} 的格式 {version}。它的文件照原样存下了，更新 PathKeep 之后就能读。',
    formatNoticeUnversioned:
      'PathKeep 还读不懂一些 {tool} 文件的格式。它们照原样存下了，更新 PathKeep 之后就能读。',
    states: {
      queued: '正在开始',
      running: '正在跑',
      cancelling: '正在停下',
      paused: '已暂停',
      succeeded: '完成',
      partial: '没有全部存下',
      interrupted: '中途停下了',
      failed: '失败',
    },
    reasons: {
      cancelled: '你取消了它。',
      ownerRestarted: '它跑的时候 PathKeep 关掉了。',
      readerRebuild:
        '对话的文件都存下了，但其中一些对话的列表没能更新。「修复对话」会重建它们。',
      terminalPublication:
        '记录结束时磁盘用不了，所以晚一点才记下。它存下的都还在。',
      other: '结束时是「{code}」。',
    },
    actions: {
      cancel: '取消',
      cancelLabel: '取消「{name}」',
      retry: '再试一次',
      retryLabel: '再试一次「{name}」',
      dismiss: '收起',
      dismissLabel: '从「需要你看一下」收起「{name}」',
      dismissNoticeLabel: '收起 {tool} 格式 {version} 的提醒',
      dismissUnversionedNoticeLabel: '收起 {tool} 读不懂的文件的提醒',
    },
    control: {
      failed: '没能做到',
      changed: '它刚刚变了；现在看到的就是它的状态。如果还需要，再试一次。',
      finishing: '它正在收尾，现在不能停。',
      busy: '另一个备份正在跑。等它做完再试一次。',
      previewRequired:
        '这次备份没办法照原样再跑：它的文件夹或选择后来变了。「立即备份」会照现在的选择读。',
      openBackupPage: '打开备份页',
    },
    finished: {
      done: 'Agent 对话备份好了',
      partial: 'Agent 对话备份好了，但没有全部存下',
      failed: 'Agent 对话备份失败',
      interrupted: 'Agent 对话的备份中途停下了',
      interruptedBody: '已经存下的留着。再备份一次就会存完剩下的。',
      notes_one: '全部都存下了，读取时留下 {count} 条新备注。',
      notes_other: '全部都存下了，读取时留下 {count} 条新备注。',
      savedNotes_one: '读取存下的文件时留下 {count} 条新备注。',
      savedNotes_other: '读取存下的文件时留下 {count} 条新备注。',
      deferred_one: '有 {count} 个文件读取时一直在变，留到下次备份。',
      deferred_other: '有 {count} 个文件读取时一直在变，留到下次备份。',
      nothingNew: '没有新增。',
      newConversations_one: '新增 {count} 段对话',
      newConversations_other: '新增 {count} 段对话',
      updated_one: '{count} 段有新内容',
      updated_other: '{count} 段有新内容',
      newSubagents_one: '新增 {count} 个子代理',
      newSubagents_other: '新增 {count} 个子代理',
      list: '{items}。',
      sentenceJoin: '',
      details: '详情',
    },
  },
  'zh-TW': {
    names: {
      backup: '備份 Agent 對話',
      firstSave: '第一次保存 Agent 對話',
      semanticIndex: '為 Agent 對話建立語意搜尋索引',
    },
    progress: {
      waiting: '等著開始',
      looking: '正在找檔案',
      found_one: '已經找到 {count} 個檔案',
      found_other: '已經找到 {count} 個檔案',
      files_one: '{count} 個檔案',
      files_other: '{count} 個檔案',
      saved: '已保存 {files}，{size}',
      conversations_one: '{count} 段對話',
      conversations_other: '{count} 段對話',
      subagents_one: '{count} 個子代理',
      subagents_other: '{count} 個子代理',
      indexing: '正在讓存下的內容可以搜尋',
      finishing: '正在收尾',
      stopping: '正在停下',
      passages_one: '已讀 {count} 個段落',
      passages_other: '已讀 {count} 個段落',
      join: ' · ',
    },
    availability: {
      available: '全部讀到了。',
      disabled: '關著：不備份。',
      stale: '還沒讀。',
      unobserved: '這次備份沒有讀它。',
      partial: '它的資料夾有的讀到了，有的沒有。',
      rootMissing: '它的資料夾不在。',
      rootUnreadable:
        'PathKeep 讀不到它的資料夾：沒有權限，或者磁碟沒有接上。讀不到不代表檔案不見了。',
      rootChanged:
        'PathKeep 沒辦法確認這還是你核准的那個資料夾，所以沒有讀。到「備份」頁的「來源」點開這個工具，按「再看一次…」。',
      unknownFormat:
        '有些檔案的格式 PathKeep 還讀不懂。它們照原樣存下了，等讀得懂之後再整理進對話。',
      changing: '有些檔案在備份時正在寫入，下次再讀。',
      unreadable: '有些檔案讀不了，讀得到的都存下了。',
      destination: '存檔所在的磁碟當時用不了。',
      other: '結束時是「{code}」。',
    },
    warnings: {
      missing: '資料夾不在。',
      unreadable: '有個資料夾或檔案讀不到：沒有權限，或者磁碟沒有接上。',
      changed: 'PathKeep 沒辦法確認這還是你核准的那個資料夾，所以沒有讀。',
      devinDatabase:
        'Devin 在這裡保存紀錄的格式 PathKeep 還讀不了，所以這次沒有存下新內容。之前存下的都還在。',
      claudeUnknownStore:
        'Claude 桌面版把一些對話存在 PathKeep 還不會讀的資料夾裡，所以沒有存下。',
      devinFolders:
        '以資料夾保存的 Devin 對話還不會備份；資料庫裡的對話會備份。',
      sessionSkipped: '有一段 Devin 對話的 ID 讀不出來，所以那一段沒有存下。',
      format: '格式 PathKeep 還讀不懂；照原樣存下了，等讀得懂再讀。',
      writing: '備份時正在寫入；下次再讀。',
      damaged: '有一部分壞了或者被截斷；照原樣存下了，其餘的都讀了。',
      skipped: '跳過了：資料夾裡的連結，或者不是一般檔案的東西。',
      destination: '存檔所在的磁碟當時用不了。',
      omitted_one: '還有 {count} 則類似的說明沒有列出來。',
      omitted_other: '還有 {count} 則類似的說明沒有列出來。',
      other: '備份留下的說明。',
      tool: '{tool}：{text}',
      writeFailed: '寫入存檔失敗。之前存好的都還在。',
      layout: '它的資料夾結構 PathKeep 認不出來，所以沒有讀。',
      tooDeep: '巢狀太深的資料夾沒有讀。',
      badName: '有個檔名 PathKeep 處理不了，那個檔案沒有讀。',
      git: '專案的 .git 讀不到。',
      attachment: '它指向的附件讀不到。',
      unsaved: '有要保存的東西沒存下來。',
      outputLimit:
        '它指向的一些工具輸出超過 PathKeep 保留的大小，所以沒有存下來。',
      attachmentMissing: '它指向的檔案在備份時已經不在了，所以沒有存下來。',
      attachmentUnreadable:
        '它指向的檔案讀不了（沒有權限或讀取出錯），所以沒有存下來。',
      attachmentDamaged: '它指向的檔案跟工具記下的不符，所以沒有存下來。',
    },
    deferred: {
      file: '這個檔案一直在變。',
      attachment: '其中一段對話的附件一直在變。',
      lineage: '另一段對話接續的那段對話一直在變。',
      kept: '之前存下的版本還在。',
      notSaved: '還沒存下。',
    },
    notes: {
      empty: '空檔案：裡面還沒有對話。',
      git: '讀不到專案的 .git，這次沒記下它屬於哪個 repo。對話已經存下了。',
      gitNotPermitted:
        '系統不讓 PathKeep 讀專案的 .git，所以沒記下它屬於哪個 repo。對話已經存下了。在 Mac 上，iCloud 雲碟和「文件」裡的資料夾要先給 PathKeep「完全取用磁碟」權限；不需要這些資訊的話，關掉「備份時也讀專案資料夾的 .git」。',
      damaged: '有一部分讀不了，例如壞掉或被截斷的一行；其餘的都讀了。',
      details: '工作階段的資訊缺了或壞了；讀得到的都讀了。',
      format: '格式 PathKeep 還讀不懂；更新之後就能讀。',
      formatVersion:
        '用的是格式版本 {version}，PathKeep 還讀不懂；更新之後就能讀。',
      unknownRecords: '有些紀錄的類型 PathKeep 還不認識。',
      compressed: '壓縮檔，PathKeep 解不開。',
      encrypted:
        '工具把它加密存起來了。已原樣備份，PathKeep 沒辦法顯示裡面的訊息。',
      writing: '備份讀它的時候它正在寫入；剩下的下次再讀。',
      skipped:
        '連結或特殊檔案。PathKeep 不跟隨連結，也不複製特殊檔案，所以它後面的東西沒有存下。',
      attachment:
        '它指向的附件沒有複製（在資料夾外面、在網路上，或超過大小上限）。',
      attachmentMissing:
        '它指向的附件在 PathKeep 讀到時已經不在了，沒有東西可以複製。',
      attachmentOutside:
        '它指向的附件在 PathKeep 讀取的資料夾外面，所以沒有複製。',
      lineage: '還不清楚它接著哪一段對話；弄清楚後會放到對的位置。',
      other: '存下了，備份留下一則備註。',
      isNew: '新',
    },
    formatNotice:
      'PathKeep 還讀不懂 {tool} 的格式 {version}。它的檔案照原樣存下了，更新 PathKeep 之後就能讀。',
    formatNoticeUnversioned:
      'PathKeep 還讀不懂一些 {tool} 檔案的格式。它們照原樣存下了，更新 PathKeep 之後就能讀。',
    states: {
      queued: '正在開始',
      running: '正在跑',
      cancelling: '正在停下',
      paused: '已暫停',
      succeeded: '完成',
      partial: '沒有全部存下',
      interrupted: '中途停下了',
      failed: '失敗',
    },
    reasons: {
      cancelled: '你取消了它。',
      ownerRestarted: '它跑的時候 PathKeep 關掉了。',
      readerRebuild:
        '對話的檔案都存下了，但其中一些對話的清單沒能更新。「修復對話」會重建它們。',
      terminalPublication:
        '記錄結束時磁碟用不了，所以晚一點才記下。它存下的都還在。',
      other: '結束時是「{code}」。',
    },
    actions: {
      cancel: '取消',
      cancelLabel: '取消「{name}」',
      retry: '再試一次',
      retryLabel: '再試一次「{name}」',
      dismiss: '收起',
      dismissLabel: '從「需要你看一下」收起「{name}」',
      dismissNoticeLabel: '收起 {tool} 格式 {version} 的提醒',
      dismissUnversionedNoticeLabel: '收起 {tool} 讀不懂的檔案的提醒',
    },
    control: {
      failed: '沒能做到',
      changed: '它剛剛變了；現在看到的就是它的狀態。如果還需要，再試一次。',
      finishing: '它正在收尾，現在不能停。',
      busy: '另一個備份正在跑。等它做完再試一次。',
      previewRequired:
        '這次備份沒辦法照原樣再跑：它的資料夾或選擇後來變了。「立即備份」會照現在的選擇讀。',
      openBackupPage: '打開備份頁',
    },
    finished: {
      done: 'Agent 對話備份好了',
      partial: 'Agent 對話備份好了，但沒有全部存下',
      failed: 'Agent 對話備份失敗',
      interrupted: 'Agent 對話的備份中途停下了',
      interruptedBody: '已經存下的留著。再備份一次就會存完剩下的。',
      notes_one: '全部都存下了，讀取時留下 {count} 則新備註。',
      notes_other: '全部都存下了，讀取時留下 {count} 則新備註。',
      savedNotes_one: '讀取存下的檔案時留下 {count} 則新備註。',
      savedNotes_other: '讀取存下的檔案時留下 {count} 則新備註。',
      deferred_one: '有 {count} 個檔案讀取時一直在變，留到下次備份。',
      deferred_other: '有 {count} 個檔案讀取時一直在變，留到下次備份。',
      nothingNew: '沒有新增。',
      newConversations_one: '新增 {count} 段對話',
      newConversations_other: '新增 {count} 段對話',
      updated_one: '{count} 段有新內容',
      updated_other: '{count} 段有新內容',
      newSubagents_one: '新增 {count} 個子代理',
      newSubagents_other: '新增 {count} 個子代理',
      list: '{items}。',
      sentenceJoin: '',
      details: '詳情',
    },
  },
})
