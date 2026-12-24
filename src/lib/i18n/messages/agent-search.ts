import { defineMessages } from '../define'

/**
 * Searching the Agent space's conversations (Records, `agent-history.md`
 * §3.4): the box and its tips, how it matches, which tools and what is
 * searched and in which order, the running and finished lines, what the
 * search left out or spelled another way, the result cards, and the
 * no-results, index and failure states; for a search by meaning, its lines, the end of its list
 * while pages load, and what the index's own state puts in its way (why
 * AI work is refused is in `ai-refusals.ts`).
 */
export const agentSearch = defineMessages({
  en: {
    box: {
      label: 'Search conversations',
      placeholder: 'Search all conversations…',
      placeholderProject: 'Search this project’s conversations…',
      placeholderSemantic: 'Describe what you’re looking for…',
      placeholderSemanticProject:
        'Describe what you’re looking for in this project…',
      clear: 'Clear search',
    },
    mode: {
      label: 'Search mode',
      text: 'Full text',
      semantic: 'Semantic',
    },
    tools: {
      label: 'Tools',
      all: 'All',
    },
    order: {
      label: 'Sort results: {order}',
      lastActivity: 'Last activity',
      relevance: 'Most relevant',
      about: {
        lastActivity: 'The conversation last worked in comes first',
        relevance: 'Exact words first, then those with them in the title',
      },
      regexNote:
        'A regular expression either matches or it doesn’t, so there’s no most relevant.',
    },
    tips: {
      intro:
        'Words with a space between them have to be in the same message. Words typed together have to stand together. Pick one to try it.',
      words: 'Both words in one message',
      phrase: 'These exact words, in this order',
      or: 'Either word',
      exclude: 'Leave out messages with a word',
      title: 'A word in the conversation’s title',
      dates: 'Last worked in between two dates (last month here)',
      regex: 'Slashes around it make it a regular expression',
      footer:
        'From three letters on, the start of a word is enough: “backup” also finds “backups”, and “user” finds “fetchUserData”. Quotes find only the whole word. Everything is searched on this computer.',
    },
    hint: {
      everything: 'search every conversation',
      project: 'search this project’s conversations',
    },
    results: 'Search results',
    roles: {
      label: 'What to search',
      user: 'Your words',
      agent: 'Agent’s words',
      thinking: 'Thinking',
      lastOne: 'Keep at least one on',
    },
    scope: {
      user: 'what you said',
      agent: 'what the agent said',
      thinking: 'thinking',
    },
    status: {
      starting: 'Searching…',
      found_one: '{shown} conversation',
      found_other: '{shown} conversations',
      conversations_one: '{shown} conversation',
      conversations_other: '{shown} conversations',
      matches_one: '{shown} match',
      matches_other: '{shown} matches',
      searching: 'Found {found}, {matches} · searching {progress}',
      stopped: 'Stopped: found {found}, {matches} · searched {progress}',
      done: '{conversations}, {matches} in all · searched {searched}',
      searchedAll_one: '{shown} conversation',
      searchedAll_other: '{shown} conversations',
      searchedFiltered_one: '{shown} filtered conversation',
      searchedFiltered_other: '{shown} filtered conversations',
    },
    stop: 'Stop',
    progress: 'Search progress',
    halted: {
      changed:
        'The conversations changed while this searched, so it stopped here.',
      failed: 'The search couldn’t go on from here.',
    },
    indexLag_one:
      '{count} conversation isn’t in the search index yet (a backup is saving it); this searched the last finished index.',
    indexLag_other:
      '{count} conversations aren’t in the search index yet (a backup is saving them); this searched the last finished index.',
    excluded: 'Messages with {words} are left out',
    excludedWord: '“{word}”',
    similar: {
      looking: 'Nothing has exactly this. Looking for similar spellings…',
      found:
        'Nothing has exactly this, so a similar spelling was searched: {changes}',
    },
    preparing: {
      status: 'Updating the search index. The search starts when it’s done.',
      progress: 'Search index update',
    },
    partlyRead: {
      some: 'Some conversations couldn’t be read in full; words in the parts that weren’t read aren’t found.',
      conversations_one:
        '{count} conversation couldn’t be read in full; words in the parts that weren’t read aren’t found.',
      conversations_other:
        '{count} conversations couldn’t be read in full; words in the parts that weren’t read aren’t found.',
      show_one: 'Show it',
      show_other: 'Show them',
      folders_one:
        'The last backup couldn’t read {count} folder or file in full; conversations in it may be missing from search.',
      folders_other:
        'The last backup couldn’t read {count} folders or files in full; conversations in them may be missing from search.',
      backup: 'See the backup',
    },
    card: {
      matches_one: '{shown} match',
      matches_other: '{shown} matches',
      more_one:
        '{shown} more in this conversation; open it and press Enter to step through',
      more_other:
        '{shown} more in this conversation; open it and press Enter to step through',
      titleOnly: 'The title matches',
      subagent: 'subagent',
    },
    role: {
      user: 'You',
      agent: 'Agent',
      tool: 'Tool',
      thinking: 'Thinking',
      title: 'Title',
    },
    empty: {
      literal: 'Search for “{text}” itself',
      title: 'No conversation mentions “{query}”.',
      titleBehind: 'No conversation in the search index mentions “{query}”.',
      all_one:
        'Searched what you said, what the agent said and thinking in {count} conversation.',
      all_other:
        'Searched what you said, what the agent said and thinking in all {count} conversations.',
      some_one:
        'Searched {kinds} in the {count} conversation that matches the filters.',
      some_other:
        'Searched {kinds} in the {count} conversations that match the filters.',
    },
    error: {
      nothing: 'Add a word to look for',
      nothingBody: 'This only says what to leave out, or which dates.',
      prepare: 'Couldn’t update the search index',
      regex: 'This regular expression is wrong',
      index: 'Couldn’t read the search index',
      failed: 'The search didn’t work',
    },
    semantic: {
      status: {
        starting: 'Searching by meaning…',
        more_one: '{shown} passage, closest first · more load as you scroll',
        more_other: '{shown} passages, closest first · more load as you scroll',
        stopped_one: 'Stopped: found {shown} passage',
        stopped_other: 'Stopped: found {shown} passages',
        done_one: '{shown} passage · that’s all',
        done_other: '{shown} passages, closest first · that’s all',
        halted_one: '{shown} passage · couldn’t load more',
        halted_other: '{shown} passages, closest first · couldn’t load more',
      },
      more: {
        loading: 'Loading more passages…',
        failed: 'Couldn’t load more passages',
        resume: 'Continue searching',
      },
      using: 'Semantic search with {model}, built {when}',
      stale:
        'Conversations changed after it was built, so the newest may be missing.',
      updating: 'Conversations changed after it was built; it’s being updated.',
      empty: {
        title: 'Nothing in the semantic index to compare with “{query}”.',
        body: 'It has none of the chosen kinds of text from the conversations searched. Try other kinds of text or filters, or search the full text.',
      },
      textInstead: 'Search the full text instead',
      settings: 'Settings › {section}',
      blocked: {
        buildingTitle: 'The semantic index is being built',
        building_one:
          '{shown} passage read so far. You can search by meaning once it’s done; full-text search works meanwhile.',
        building_other:
          '{shown} passages read so far. You can search by meaning once it’s done; full-text search works meanwhile.',
        pausedTitle: 'Building the semantic index is paused',
        paused_one:
          '{shown} passage read so far. Continue it in Settings › Agent conversations.',
        paused_other:
          '{shown} passages read so far. Continue it in Settings › Agent conversations.',
        failedTitle: 'The last build of the semantic index failed',
        failed: 'Try again in Settings › Agent conversations.',
        failedWhy: '{reason}. {fix}',
        notBuiltTitle: 'There’s no semantic index of your conversations yet',
        notBuilt: 'Build it in Settings › Agent conversations.',
        notReadyTitle: 'The semantic index isn’t ready',
        notReady:
          'It may have been built with another model, or it’s being made again. See Settings › Agent conversations.',
        unknownTitle: 'Couldn’t read the semantic index',
      },
    },
  },
  'zh-CN': {
    box: {
      label: '搜索对话',
      placeholder: '搜索全部对话…',
      placeholderProject: '搜索这个项目的对话…',
      placeholderSemantic: '描述你要找的内容…',
      placeholderSemanticProject: '描述你要在这个项目里找的内容…',
      clear: '清除搜索',
    },
    mode: {
      label: '搜索方式',
      text: '全文',
      semantic: '语义',
    },
    tools: {
      label: '工具',
      all: '全部',
    },
    order: {
      label: '结果排序：{order}',
      lastActivity: '最近活动',
      relevance: '最相关',
      about: {
        lastActivity: '最近用过的对话在前',
        relevance: '完全符合的在前，其次是标题里有的',
      },
      regexNote: '正则表达式只有符合或不符合，所以没有最相关。',
    },
    tips: {
      intro:
        '用空格分开的词要出现在同一条消息里；没有空格的，要连在一起出现。点一条试试。',
      words: '两个词都在同一条消息里',
      phrase: '完整的这几个词，按这个顺序',
      or: '任一个词',
      exclude: '排除有这个词的消息',
      title: '对话标题里有这个词',
      dates: '最后活动在两个日期之间（这里是上个月）',
      regex: '前后加斜线就是正则表达式',
      footer:
        '英文打三个字母以上，开头对上就找得到：backup 也会找到 backups，user 会找到 fetchUserData。加引号就只找完整的词。简体和繁体互通。所有搜索都在这台电脑上进行。',
    },
    hint: {
      everything: '搜索全部对话',
      project: '搜索这个项目的对话',
    },
    results: '搜索结果',
    roles: {
      label: '搜哪些内容',
      user: '你说的',
      agent: 'Agent 说的',
      thinking: '思考',
      lastOne: '至少留一项开着',
    },
    scope: {
      user: '你说的',
      agent: 'Agent 说的',
      thinking: '思考',
    },
    status: {
      starting: '正在搜索…',
      found_one: '{shown} 段',
      found_other: '{shown} 段',
      conversations_one: '{shown} 段对话',
      conversations_other: '{shown} 段对话',
      matches_one: '{shown} 处',
      matches_other: '{shown} 处',
      searching: '已找到 {found}、{matches} · 搜索中 {progress}',
      stopped: '已停止：找到 {found}、{matches} · 搜过 {progress}',
      done: '{conversations}、共 {matches}符合 · 搜完{searched}',
      searchedAll_one: ' {shown} 段',
      searchedAll_other: ' {shown} 段',
      searchedFiltered_one: '筛选后的 {shown} 段',
      searchedFiltered_other: '筛选后的 {shown} 段',
    },
    stop: '停止',
    progress: '搜索进度',
    halted: {
      changed: '搜索途中对话有了变动，所以停在这里。',
      failed: '搜索没法从这里继续。',
    },
    indexLag_one:
      '还有 {count} 段对话没进索引（备份正在保存）；这次搜的是上一次存好的索引。',
    indexLag_other:
      '还有 {count} 段对话没进索引（备份正在保存）；这次搜的是上一次存好的索引。',
    excluded: '已排除有{words}的消息',
    excludedWord: '「{word}」',
    similar: {
      looking: '没有完全符合的，正在找拼写相近的词…',
      found: '没有完全符合的，改搜拼写相近的词：{changes}',
    },
    preparing: {
      status: '正在更新搜索索引，更新好就会开始搜索。',
      progress: '搜索索引的更新进度',
    },
    partlyRead: {
      some: '有些对话没能完整读进来，没读进来的部分搜不到。',
      conversations_one: '{count} 段对话没能完整读进来，没读进来的部分搜不到。',
      conversations_other:
        '{count} 段对话没能完整读进来，没读进来的部分搜不到。',
      show_one: '列出这段对话',
      show_other: '列出这些对话',
      folders_one:
        '上次备份有 {count} 个文件夹或文件没能完整读完，里面的对话可能搜不到。',
      folders_other:
        '上次备份有 {count} 个文件夹或文件没能完整读完，里面的对话可能搜不到。',
      backup: '查看备份',
    },
    card: {
      matches_one: '{shown} 处',
      matches_other: '{shown} 处',
      more_one: '这段对话里还有 {shown} 处，打开后按 Enter 逐一看',
      more_other: '这段对话里还有 {shown} 处，打开后按 Enter 逐一看',
      titleOnly: '标题符合',
      subagent: '子代理',
    },
    role: {
      user: '你',
      agent: 'Agent',
      tool: '工具',
      thinking: '思考',
      title: '标题',
    },
    empty: {
      literal: '改搜「{text}」这几个字',
      title: '没有对话提到「{query}」。',
      titleBehind: '已进索引的对话都没有提到「{query}」。',
      all_one: '搜索涵盖全部 {count} 段对话里你说的、Agent 说的和思考。',
      all_other: '搜索涵盖全部 {count} 段对话里你说的、Agent 说的和思考。',
      some_one: '搜索涵盖符合筛选的 {count} 段对话里{kinds}。',
      some_other: '搜索涵盖符合筛选的 {count} 段对话里{kinds}。',
    },
    error: {
      nothing: '还缺一个要找的词',
      nothingBody: '这里只写了要排除什么，或是哪些日期。',
      prepare: '没能更新搜索索引',
      regex: '这个正则表达式写错了',
      index: '读不到搜索索引',
      failed: '搜索失败了',
    },
    semantic: {
      status: {
        starting: '正在按意思搜索…',
        more_one: '{shown} 个段落，最相近的在前 · 往下滚动会继续加载',
        more_other: '{shown} 个段落，最相近的在前 · 往下滚动会继续加载',
        stopped_one: '已停止：找到 {shown} 个段落',
        stopped_other: '已停止：找到 {shown} 个段落',
        done_one: '{shown} 个段落 · 已全部加载',
        done_other: '{shown} 个段落，最相近的在前 · 已全部加载',
        halted_one: '{shown} 个段落 · 没能加载更多',
        halted_other: '{shown} 个段落，最相近的在前 · 没能加载更多',
      },
      more: {
        loading: '正在加载更多段落…',
        failed: '没能加载更多段落',
        resume: '继续搜索',
      },
      using: '语义搜索用{model}，{when}建立',
      stale: '建立之后对话有变动，最新的内容可能还找不到。',
      updating: '建立之后对话有变动，正在更新。',
      empty: {
        title: '语义索引里没有可以和「{query}」比对的内容。',
        body: '搜索的对话里，你选的那几种内容都不在索引里。换别的内容种类或筛选试试，或者改搜全文。',
      },
      textInstead: '改搜全文',
      settings: '设置 › {section}',
      blocked: {
        buildingTitle: '语义索引正在建立',
        building_one:
          '已读了 {shown} 个段落。建好之后才能按意思搜索，这期间全文搜索照常可用。',
        building_other:
          '已读了 {shown} 个段落。建好之后才能按意思搜索，这期间全文搜索照常可用。',
        pausedTitle: '语义索引的建立已暂停',
        paused_one: '已读了 {shown} 个段落。可以在“设置 › Agent 对话”里继续。',
        paused_other:
          '已读了 {shown} 个段落。可以在“设置 › Agent 对话”里继续。',
        failedTitle: '上次建立语义索引失败了',
        failed: '可以在“设置 › Agent 对话”里再试一次。',
        failedWhy: '{reason}。{fix}',
        notBuiltTitle: '对话还没有语义索引',
        notBuilt: '可以在“设置 › Agent 对话”里建立。',
        notReadyTitle: '语义索引还不能用',
        notReady:
          '它可能是用别的模型建立的，或者正在重新建立。到“设置 › Agent 对话”看看。',
        unknownTitle: '读不到语义索引的状态',
      },
    },
  },
  'zh-TW': {
    box: {
      label: '搜尋對話',
      placeholder: '搜尋全部對話…',
      placeholderProject: '搜尋這個專案的對話…',
      placeholderSemantic: '描述你要找的內容…',
      placeholderSemanticProject: '描述你要在這個專案裡找的內容…',
      clear: '清除搜尋',
    },
    mode: {
      label: '搜尋方式',
      text: '全文',
      semantic: '語意',
    },
    tools: {
      label: '工具',
      all: '全部',
    },
    order: {
      label: '結果排序：{order}',
      lastActivity: '最近活動',
      relevance: '最相關',
      about: {
        lastActivity: '最近用過的對話在前',
        relevance: '完全符合的在前，其次是標題裡有的',
      },
      regexNote: '正規表示式只有符合或不符合，所以沒有最相關。',
    },
    tips: {
      intro:
        '用空格分開的詞要出現在同一則訊息裡；沒有空格的，要連在一起出現。點一條試試。',
      words: '兩個詞都在同一則訊息裡',
      phrase: '完整的這幾個詞，照這個順序',
      or: '任一個詞',
      exclude: '排除有這個詞的訊息',
      title: '對話標題裡有這個詞',
      dates: '最後活動在兩個日期之間（這裡是上個月）',
      regex: '前後加斜線就是正規表示式',
      footer:
        '英文打三個字母以上，開頭對上就找得到：backup 也會找到 backups，user 會找到 fetchUserData。加引號就只找完整的詞。繁體和簡體互通。全部都在這台電腦上搜尋。',
    },
    hint: {
      everything: '搜尋全部對話',
      project: '搜尋這個專案的對話',
    },
    results: '搜尋結果',
    roles: {
      label: '搜哪些內容',
      user: '你說的',
      agent: 'Agent 說的',
      thinking: '思考',
      lastOne: '至少留一顆開著',
    },
    scope: {
      user: '你說的',
      agent: 'Agent 說的',
      thinking: '思考',
    },
    status: {
      starting: '搜尋中…',
      found_one: '{shown} 段',
      found_other: '{shown} 段',
      conversations_one: '{shown} 段對話',
      conversations_other: '{shown} 段對話',
      matches_one: '{shown} 處',
      matches_other: '{shown} 處',
      searching: '已找到 {found}、{matches} · 搜尋中 {progress}',
      stopped: '已停止：找到 {found}、{matches} · 搜過 {progress}',
      done: '{conversations}、共 {matches}符合 · 搜完{searched}',
      searchedAll_one: ' {shown} 段',
      searchedAll_other: ' {shown} 段',
      searchedFiltered_one: '篩選後的 {shown} 段',
      searchedFiltered_other: '篩選後的 {shown} 段',
    },
    stop: '停止',
    progress: '搜尋進度',
    halted: {
      changed: '搜尋途中對話有了變動，所以停在這裡。',
      failed: '搜尋沒辦法從這裡繼續。',
    },
    indexLag_one:
      '還有 {count} 段對話沒進索引（備份正在存）；這次搜的是上一次存好的索引。',
    indexLag_other:
      '還有 {count} 段對話沒進索引（備份正在存）；這次搜的是上一次存好的索引。',
    excluded: '已排除有{words}的訊息',
    excludedWord: '「{word}」',
    similar: {
      looking: '沒有完全符合的，正在找拼法相近的詞…',
      found: '沒有完全符合的，改搜拼法相近的詞：{changes}',
    },
    preparing: {
      status: '正在更新搜尋索引，更新好就會開始搜尋。',
      progress: '搜尋索引的更新進度',
    },
    partlyRead: {
      some: '有些對話沒能完整讀進來，沒讀進來的部分搜不到。',
      conversations_one: '{count} 段對話沒能完整讀進來，沒讀進來的部分搜不到。',
      conversations_other:
        '{count} 段對話沒能完整讀進來，沒讀進來的部分搜不到。',
      show_one: '列出這段對話',
      show_other: '列出這些對話',
      folders_one:
        '上次備份有 {count} 個資料夾或檔案沒能完整讀完，裡面的對話可能搜不到。',
      folders_other:
        '上次備份有 {count} 個資料夾或檔案沒能完整讀完，裡面的對話可能搜不到。',
      backup: '查看備份',
    },
    card: {
      matches_one: '{shown} 處',
      matches_other: '{shown} 處',
      more_one: '這段對話裡還有 {shown} 處，打開後按 Enter 逐一看',
      more_other: '這段對話裡還有 {shown} 處，打開後按 Enter 逐一看',
      titleOnly: '標題符合',
      subagent: '子代理',
    },
    role: {
      user: '你',
      agent: 'Agent',
      tool: '工具',
      thinking: '思考',
      title: '標題',
    },
    empty: {
      literal: '改搜「{text}」這幾個字',
      title: '沒有對話提到「{query}」。',
      titleBehind: '已進索引的對話都沒有提到「{query}」。',
      all_one: '搜尋涵蓋全部 {count} 段對話裡你說的、Agent 說的和思考。',
      all_other: '搜尋涵蓋全部 {count} 段對話裡你說的、Agent 說的和思考。',
      some_one: '搜尋涵蓋符合篩選的 {count} 段對話裡{kinds}。',
      some_other: '搜尋涵蓋符合篩選的 {count} 段對話裡{kinds}。',
    },
    error: {
      nothing: '還缺一個要找的詞',
      nothingBody: '這裡只寫了要排除什麼，或是哪些日期。',
      prepare: '沒能更新搜尋索引',
      regex: '這個正規表示式寫錯了',
      index: '讀不到搜尋索引',
      failed: '搜尋失敗了',
    },
    semantic: {
      status: {
        starting: '按意思搜尋中…',
        more_one: '{shown} 個段落，最相近的在前 · 往下捲會繼續載入',
        more_other: '{shown} 個段落，最相近的在前 · 往下捲會繼續載入',
        stopped_one: '已停止：找到 {shown} 個段落',
        stopped_other: '已停止：找到 {shown} 個段落',
        done_one: '{shown} 個段落 · 已全部載入',
        done_other: '{shown} 個段落，最相近的在前 · 已全部載入',
        halted_one: '{shown} 個段落 · 沒能載入更多',
        halted_other: '{shown} 個段落，最相近的在前 · 沒能載入更多',
      },
      more: {
        loading: '正在載入更多段落…',
        failed: '沒能載入更多段落',
        resume: '繼續搜尋',
      },
      using: '語意搜尋用{model}，{when}建立',
      stale: '建立之後對話有變動，最新的內容可能還找不到。',
      updating: '建立之後對話有變動，正在更新。',
      empty: {
        title: '語意索引裡沒有可以和「{query}」比對的內容。',
        body: '搜尋的對話裡，你選的那幾種內容都不在索引裡。換別的內容種類或篩選試試，或者改搜全文。',
      },
      textInstead: '改搜全文',
      settings: '設定 › {section}',
      blocked: {
        buildingTitle: '語意索引正在建立',
        building_one:
          '已讀了 {shown} 個段落。建好之後才能按意思搜尋，這段期間全文搜尋照常可用。',
        building_other:
          '已讀了 {shown} 個段落。建好之後才能按意思搜尋，這段期間全文搜尋照常可用。',
        pausedTitle: '語意索引的建立已暫停',
        paused_one:
          '已讀了 {shown} 個段落。可以在「設定 › Agent 對話」裡繼續。',
        paused_other:
          '已讀了 {shown} 個段落。可以在「設定 › Agent 對話」裡繼續。',
        failedTitle: '上次建立語意索引失敗了',
        failed: '可以在「設定 › Agent 對話」裡再試一次。',
        failedWhy: '{reason}。{fix}',
        notBuiltTitle: '對話還沒有語意索引',
        notBuilt: '可以在「設定 › Agent 對話」裡建立。',
        notReadyTitle: '語意索引還不能用',
        notReady:
          '它可能是用別的模型建立的，或者正在重新建立。到「設定 › Agent 對話」看看。',
        unknownTitle: '讀不到語意索引的狀態',
      },
    },
  },
})
