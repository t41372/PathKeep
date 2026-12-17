/**
 * What Records search reads (`agent-history.md` §3.4): what the person
 * said, what the agent said, its thinking, and the command lines it ran in
 * the tool's own shell, which count as the agent's words; a command line
 * the person ran themselves (pi's `!`) counts as theirs. Other tool input
 * (a file's contents, say), tool output, text a tool or hook injected into
 * the conversation, attachments and metadata are kept and shown in the
 * reader, but a search by words does not look at them; find in one
 * conversation still does, and so does an app reading one conversation
 * through MCP. MCP search reads what Records search reads.
 *
 * Runs on the fixture's search-scope conversations (`scenes.searchScope`),
 * which hold a word of their own in each kind of text, written in the
 * tools' own fields. Claude Code, Codex and Pi are the tools the agent
 * projects backed up; DeepSeek Harness is never switched on in this chain
 * (switching it on here would leave its conversations for every project
 * after this one), so its search-scope conversation is checked by the
 * development-archive test in vault-worker instead.
 *
 * Proves, against what the backend's own search returns
 * (`search_agent_conversations` read to its last frame, sent without
 * roles so it reads everything the index holds):
 * - each word the person typed, the agent replied, the agent thought or the
 *   agent ran as a shell command is found in exactly one card, the
 *   conversation that says it, and opening that card lights the word in the
 *   reader;
 * - so is the word of a command the person ran with pi's `!`, filed under
 *   "Your words";
 * - each word that only another tool's input, tool output, injected text,
 *   an attachment or metadata holds finds nothing, on screen and on the
 *   wire, and the empty state says which kinds of text were searched;
 * - a shell command is the agent's words: "Agent’s words" alone finds it,
 *   "Your words" with "Thinking" does not;
 * - "What to search" offers three kinds of text and no tool output; a link
 *   saved by an older version with `roles=…,tool,…` opens with the tool
 *   part dropped, and one that asked only for tool output searches all
 *   three;
 * - find in the conversation (⌘F) still finds the tool-output word, and
 *   opens the folded tool call to show it;
 * - a word only in a title the person gave the conversation finds it;
 * - the kinds of text and the empty state read in zh-TW and zh-CN;
 * - with Agent conversations open to MCP, an app reading one conversation
 *   (`read-conversation`) gets all of it, tool input and output included,
 *   page by page and record by record, and its search
 *   (`search-conversations`) finds what the person said and the shell
 *   commands, the agent's and the person's, but no tool output, other tool
 *   input, injected text or metadata;
 * - with "MCP can read Agent conversations" turned off in Settings, the
 *   same connected app can no longer read or search them, while its
 *   browsing-history search still answers; turned on again, it reads them.
 */
import { expect, test, type Page, type TestInfo } from '@playwright/test'
import type {
  AgentTool,
  TextKind,
} from '../../scripts/fixtures/synthetic-agents.mjs'
import type { AppSnapshot } from '../../src/lib/types'
import {
  agentChat,
  clearMarks,
  hashParam,
  openChat,
  openHistory,
  savedChat,
  transcript,
} from './support/agent-chats'
import { findHighlights, wireFind, wireSearch } from './support/agent-search'
import { unlockIfLocked } from './support/app'
import { backend, fixture } from './support/fixture'
import { searchFor } from './support/search-box'
import { startMcpClient } from './support/mcp-client'

const TOOLS: AgentTool[] = ['claude-code', 'codex', 'pi']
const SEARCHED: TextKind[] = ['person', 'assistant', 'thinking', 'shellCommand']
const NOT_SEARCHED: TextKind[] = [
  'toolInput',
  'toolOutput',
  'injected',
  'attachment',
  'metadata',
]
/** A word no synthetic conversation holds: theirs are syllables without q or w. */
const TITLE_WORD = 'quillwort'

const scope = (tool: AgentTool) => fixture().agents.scenes.searchScope[tool]
const number = (n: number) => new Intl.NumberFormat('en-US').format(n)
const plural = (n: number, one: string, other: string) =>
  `${number(n)} ${n === 1 ? one : other}`

async function zone() {
  return (await backend<{ shown: string }>('get_insights_time_zone', {})).shown
}

/** A search of everything the index holds: no roles, no filters. */
async function everything(query: string) {
  return wireSearch({
    query,
    filters: { harnesses: [], flags: [], range: 'all', timeZone: await zone() },
  })
}

/** A search of these kinds of text only, with no filters. */
async function only(query: string, roles: string[]) {
  return wireSearch({
    query,
    roles,
    filters: { harnesses: [], flags: [], range: 'all', timeZone: await zone() },
  })
}

const results = (page: Page) =>
  page.getByRole('feed', { name: 'Search results' })
const cards = (page: Page) => results(page).locator('[data-result-id]')
const status = (page: Page) => page.locator('[data-search-status]')
const findBar = (page: Page) =>
  page.getByRole('search', { name: 'Find in this conversation' })
const findInput = (page: Page) =>
  findBar(page).getByRole('textbox', { name: 'Find in this conversation' })

function doneLine(found: Awaited<ReturnType<typeof wireSearch>>) {
  return `${plural(found.conversations, 'conversation', 'conversations')}, ${plural(found.hits, 'match', 'matches')} in all · searched ${plural(found.searched, 'conversation', 'conversations')}`
}

/** Every word of these kinds in the search-scope conversations, with whose it is. */
function words(kinds: TextKind[]) {
  return TOOLS.flatMap((tool) =>
    kinds.flatMap((kind) =>
      scope(tool).words[kind].map((word) => ({ tool, kind, word })),
    ),
  )
}

/** Each word of these kinds finds its conversation alone, and opening it lights the word. */
async function foundAndLit(page: Page, testInfo: TestInfo, kinds: TextKind[]) {
  const found: unknown[] = []
  for (const { tool, kind, word } of words(kinds)) {
    const chat = await savedChat(agentChat(scope(tool).conversation))
    const expected = await everything(word)
    expect(expected.order, `${tool} ${kind} “${word}”`).toEqual([chat.id])
    found.push({ tool, kind, word, id: chat.id, hits: expected.hits })

    await openHistory(page, `?q=${encodeURIComponent(word)}`)
    await expect(status(page)).toHaveText(doneLine(expected), {
      timeout: 60_000,
    })
    await expect(cards(page)).toHaveCount(1)
    await expect(cards(page).first()).toHaveAttribute('data-result-id', chat.id)
    await cards(page).first().locator('li').first().getByRole('button').click()
    await expect.poll(() => hashParam(page, 'chat')).toBe(chat.id)
    await expect
      .poll(async () => (await findHighlights(page)).current?.toLowerCase(), {
        message: `${tool} ${kind} “${word}” lit in the reader`,
      })
      .toBe(word.toLowerCase())
    if (kind !== 'person' && kind !== 'assistant')
      await testInfo.attach(`${tool}: a ${kind} word, lit`, {
        body: await page.screenshot(),
        contentType: 'image/png',
      })
  }
  await testInfo.attach(`words found: ${kinds.join(', ')}`, {
    body: JSON.stringify(found, null, 2),
    contentType: 'application/json',
  })
}

test('what the person said, what the agent said and ran, and its thinking are found, and open lit', async ({
  page,
}, testInfo) => {
  await foundAndLit(page, testInfo, SEARCHED)
})

test('a command the person ran themselves is found as their words, and opens lit', async ({
  page,
}, testInfo) => {
  const filed: unknown[] = []
  const wrong: string[] = []
  for (const { tool, word } of words(['personCommand'])) {
    const chat = await savedChat(agentChat(scope(tool).conversation))
    const theirs = await only(word, ['user'])
    const others = await only(word, ['agent', 'thinking'])
    filed.push({ tool, word, user: theirs.order, others: others.order })
    if (theirs.order.join() !== chat.id)
      wrong.push(
        `${tool} “${word}” with the person’s words finds ${theirs.order.join() || 'nothing'}`,
      )
    if (others.conversations !== 0)
      wrong.push(`${tool} “${word}” without them finds ${others.order.join()}`)
  }
  await testInfo.attach('commands the person ran, by kind of text', {
    body: JSON.stringify(filed, null, 2),
    contentType: 'application/json',
  })
  expect(wrong, 'commands the person ran not filed under their words').toEqual(
    [],
  )
  await foundAndLit(page, testInfo, ['personCommand'])
})

test('other tool input, tool output, injected text, attachments and metadata are not searched', async ({
  page,
}, testInfo) => {
  const searched: unknown[] = []
  const wrong: string[] = []
  for (const { tool, kind, word } of words(NOT_SEARCHED)) {
    const wire = await everything(word)
    searched.push({ tool, kind, word, conversations: wire.order })
    if (wire.conversations !== 0)
      wrong.push(`${tool} ${kind} “${word}” finds ${wire.conversations}`)
  }
  await testInfo.attach('words not searched, on the wire', {
    body: JSON.stringify(searched, null, 2),
    contentType: 'application/json',
  })
  expect(
    wrong,
    'words outside the search scope that the backend finds',
  ).toEqual([])

  for (const { tool, kind, word } of words(NOT_SEARCHED)) {
    await openHistory(page, `?q=${encodeURIComponent(word)}`)
    await expect(
      page.getByText(`No conversation mentions “${word}”.`),
      `${tool} ${kind} “${word}”`,
    ).toBeVisible({ timeout: 60_000 })
    await expect(cards(page)).toHaveCount(0)
  }
  const last = await everything(words(NOT_SEARCHED).at(-1)!.word)
  await expect(
    page.getByText(
      `Searched what you said, what the agent said and thinking in all ${number(last.searched)} conversations.`,
    ),
  ).toBeVisible()
  await testInfo.attach('a metadata word finds nothing', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
})

test('three kinds of text to choose, and an older link that asked for tool output', async ({
  page,
}, testInfo) => {
  const claude = scope('claude-code')
  const chat = await savedChat(agentChat(claude.conversation))
  const roles = page.getByRole('group', { name: 'What to search' })
  const [person] = claude.words.person
  const [reply] = claude.words.assistant

  await openHistory(page, `?q=${encodeURIComponent(person)}`)
  await expect(roles.getByRole('button')).toHaveText([
    'Your words',
    'Agent’s words',
    'Thinking',
  ])
  await expect(roles.getByRole('button', { name: 'Tool output' })).toHaveCount(
    0,
  )

  // A link from before: the tool part is dropped, the rest is kept.
  await openHistory(
    page,
    `?q=${encodeURIComponent(person)}&roles=user,tool,thinking`,
  )
  await expect(roles.getByRole('button')).toHaveCount(3)
  await expect(
    roles.getByRole('button', { name: 'Your words' }),
  ).toHaveAttribute('aria-pressed', 'true')
  await expect(
    roles.getByRole('button', { name: 'Agent’s words' }),
  ).toHaveAttribute('aria-pressed', 'false')
  await expect(roles.getByRole('button', { name: 'Thinking' })).toHaveAttribute(
    'aria-pressed',
    'true',
  )
  await expect(cards(page)).toHaveCount(1, { timeout: 60_000 })
  await expect(cards(page).first()).toHaveAttribute('data-result-id', chat.id)
  await testInfo.attach('an older link with tool output in it', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })

  // A link that asked for tool output alone asks for nothing that is left,
  // so it searches everything: the agent's reply is found.
  await openHistory(page, `?q=${encodeURIComponent(reply)}&roles=tool`)
  for (const name of ['Your words', 'Agent’s words', 'Thinking'])
    await expect(roles.getByRole('button', { name })).toHaveAttribute(
      'aria-pressed',
      'true',
    )
  await expect(cards(page)).toHaveCount(1, { timeout: 60_000 })
  await expect(cards(page).first()).toHaveAttribute('data-result-id', chat.id)
})

test('a shell command counts as the agent’s words', async ({
  page,
}, testInfo) => {
  const searched: unknown[] = []
  const wrong: string[] = []
  for (const { tool, word } of words(['shellCommand'])) {
    const chat = await savedChat(agentChat(scope(tool).conversation))
    const agent = await only(word, ['agent'])
    const others = await only(word, ['user', 'thinking'])
    searched.push({ tool, word, agent: agent.order, others: others.order })
    if (agent.order.join() !== chat.id)
      wrong.push(
        `${tool} “${word}” with the agent’s words finds ${agent.order.join() || 'nothing'}`,
      )
    if (others.conversations !== 0)
      wrong.push(`${tool} “${word}” without them finds ${others.order.join()}`)
  }
  await testInfo.attach('shell commands by kind of text', {
    body: JSON.stringify(searched, null, 2),
    contentType: 'application/json',
  })
  expect(wrong, 'shell commands not filed under the agent’s words').toEqual([])

  const claude = scope('claude-code')
  const chat = await savedChat(agentChat(claude.conversation))
  const [command] = claude.words.shellCommand
  await openHistory(page, `?q=${encodeURIComponent(command)}&roles=agent`)
  await expect(cards(page)).toHaveCount(1, { timeout: 60_000 })
  await expect(cards(page).first()).toHaveAttribute('data-result-id', chat.id)
  await testInfo.attach('a shell command, found with the agent’s words only', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
})

test('find in the conversation still finds tool output, in the folded call', async ({
  page,
}, testInfo) => {
  const claude = scope('claude-code')
  const chat = await savedChat(agentChat(claude.conversation))
  const [output] = claude.words.toolOutput
  const [command] = claude.words.shellCommand
  const occurrences = await wireFind(chat.id, output)
  expect(occurrences, 'the tool output says it').toBeGreaterThan(0)

  await openChat(page, chat.id)
  await page.keyboard.press('ControlOrMeta+f')
  await expect(findInput(page)).toBeFocused()
  await searchFor(findInput(page), output)
  await expect(findBar(page)).toContainText(`1 / ${occurrences}`, {
    timeout: 30_000,
  })
  await expect
    .poll(async () => (await findHighlights(page)).current?.toLowerCase())
    .toBe(output.toLowerCase())
  await expect(
    transcript(page).getByRole('button', {
      name: new RegExp(command),
      expanded: true,
    }),
  ).toBeVisible()
  await testInfo.attach('the tool output word, found in its call', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
})

test('a word only in the title the person gave is found', async ({
  page,
}, testInfo) => {
  const chat = await savedChat(agentChat(scope('pi').conversation))
  expect((await everything(TITLE_WORD)).conversations).toBe(0)
  try {
    await backend('edit_agent_conversation', {
      request: {
        id: chat.id,
        action: 'rename',
        title: `Certificate renewal ${TITLE_WORD}`,
      },
    })
    const expected = await everything(TITLE_WORD)
    expect(expected.order).toEqual([chat.id])

    await openHistory(page, `?q=${TITLE_WORD}`)
    await expect(status(page)).toHaveText(doneLine(expected), {
      timeout: 60_000,
    })
    await expect(cards(page)).toHaveCount(1)
    await expect(cards(page).first()).toHaveAttribute('data-result-id', chat.id)
    await testInfo.attach('found by its title', {
      body: await page.screenshot(),
      contentType: 'image/png',
    })
  } finally {
    await clearMarks(chat.id)
  }
})

const LOCALES = [
  {
    language: 'zh-TW',
    group: '搜哪些內容',
    kinds: ['你說的', 'Agent 說的', '思考'],
    tool: '工具輸出',
    nothing: (query: string) => `沒有對話提到「${query}」。`,
    searched: (count: number) =>
      `搜尋涵蓋全部 ${count} 段對話裡你說的、Agent 說的和思考。`,
  },
  {
    language: 'zh-CN',
    group: '搜哪些内容',
    kinds: ['你说的', 'Agent 说的', '思考'],
    tool: '工具输出',
    nothing: (query: string) => `没有对话提到「${query}」。`,
    searched: (count: number) =>
      `搜索涵盖全部 ${count} 段对话里你说的、Agent 说的和思考。`,
  },
] as const

for (const locale of LOCALES) {
  test(`the kinds of text and the empty state in ${locale.language}`, async ({
    page,
  }, testInfo) => {
    const [output] = scope('codex').words.toolOutput
    const before = await backend<AppSnapshot>('app_snapshot')
    try {
      await backend('save_config', {
        config: { ...before.config, preferredLanguage: locale.language },
      })
      await page.addInitScript((language) => {
        localStorage.setItem('pathkeep-language-preference', language)
      }, locale.language)
      const wire = await everything(output)

      await page.goto(`/#/agent/chats?q=${encodeURIComponent(output)}`)
      await unlockIfLocked(page)
      const roles = page.getByRole('group', { name: locale.group })
      await expect(roles.getByRole('button')).toHaveText([...locale.kinds], {
        timeout: 60_000,
      })
      await expect(
        roles.getByRole('button', { name: locale.tool }),
      ).toHaveCount(0)
      await expect(page.getByText(locale.nothing(output))).toBeVisible({
        timeout: 60_000,
      })
      await expect(page.getByText(locale.searched(wire.searched))).toBeVisible()
      await testInfo.attach(`nothing found, in ${locale.language}`, {
        body: await page.screenshot(),
        contentType: 'image/png',
      })
    } finally {
      const now = await backend<AppSnapshot>('app_snapshot')
      await backend('save_config', {
        config: {
          ...now.config,
          preferredLanguage: before.config.preferredLanguage,
        },
      })
    }
  })
}

type McpClient = Awaited<ReturnType<typeof startMcpClient>>

/**
 * Runs `run` with an MCP client allowed to read Agent conversations: AI and
 * the MCP server on in Settings › AI, and "MCP can read Agent
 * conversations" on. Puts all three back as it found them.
 */
async function withMcp(page: Page, run: (client: McpClient) => Promise<void>) {
  // The server refuses while the app is locked.
  await page.goto('/#/agent/chats')
  await unlockIfLocked(page)
  const { config } = await backend<AppSnapshot>('app_snapshot')
  const { mcpMayRead } = await backend<{ mcpMayRead: boolean }>(
    'get_agent_viewer_preferences',
    { request: {} },
  )
  let client: McpClient | null = null
  try {
    await backend('save_config', {
      config: {
        ...config,
        ai: { ...config.ai, enabled: true, mcpEnabled: true },
      },
    })
    await backend('set_agent_viewer_preferences', {
      request: { mcpMayRead: true },
    })
    const { mcpCommand } = await backend<{ mcpCommand: string }>(
      'preview_ai_integrations',
    )
    client = await startMcpClient(mcpCommand)
    await run(client)
  } finally {
    await client?.close()
    await backend('set_agent_viewer_preferences', { request: { mcpMayRead } })
    const now = await backend<AppSnapshot>('app_snapshot')
    await backend('save_config', {
      config: {
        ...now.config,
        ai: {
          ...now.config.ai,
          enabled: config.ai.enabled,
          mcpEnabled: config.ai.mcpEnabled,
        },
      },
    })
  }
}

interface McpRow {
  sourceId: string
  ordinal: number
  parts: { text: string }[]
  truncated: boolean
}

/** One record's typed text, chunk by chunk, as `read-conversation` continues a row. */
async function recordOverMcp(
  client: McpClient,
  id: string,
  publication: string,
  row: McpRow,
) {
  const texts: string[] = []
  let chunk: number | null = 0
  while (chunk !== null) {
    const read = (await client.call('read-conversation', {
      id,
      publication,
      record: { sourceId: row.sourceId, ordinal: row.ordinal, chunk },
      limit: 50,
    })) as { chunks: { text: string }[]; nextChunk: number | null }
    texts.push(...read.chunks.map((part) => part.text))
    chunk = read.nextChunk
  }
  return texts
}

/**
 * One conversation read both ways an app can: page by page (`pages`, a long
 * row continued in chunks), and every row as a record in chunks (`records`).
 * The rows here are short, so only the second way reaches the chunk reader.
 */
async function readOverMcp(client: McpClient, id: string) {
  const pages: string[] = []
  const records: string[] = []
  let publication: string | undefined
  let start = 0
  for (;;) {
    const page = (await client.call('read-conversation', {
      id,
      start,
      limit: 50,
      ...(publication ? { publication } : {}),
    })) as { publication: string; next: number | null; rows: McpRow[] }
    publication = page.publication
    for (const row of page.rows) {
      if (row.parts.length === 0 && !row.truncated) continue
      const whole = await recordOverMcp(client, id, publication, row)
      records.push(...whole)
      pages.push(...(row.truncated ? whole : row.parts.map((p) => p.text)))
    }
    if (page.next === null || page.next === undefined) break
    start = page.next
  }
  return {
    pages: pages.join('\n').toLowerCase(),
    records: records.join('\n').toLowerCase(),
  }
}

interface McpSearch {
  total: number
  items: { conversationId: string; passage: string }[]
}

/** MCP search finds each word in its conversation alone. */
async function foundOverMcp(
  client: McpClient,
  tool: AgentTool,
  chatId: string,
  word: string,
  evidence: unknown[],
) {
  const found = (await client.call('search-conversations', {
    query: word,
    limit: 50,
  })) as McpSearch
  evidence.push({ tool, searched: word, total: found.total })
  expect(
    found.items.map((item) => item.conversationId),
    `${tool} “${word}” over MCP`,
  ).toContain(chatId)
  expect(
    found.items.every((item) => item.conversationId === chatId),
    `${tool} “${word}” only in its conversation`,
  ).toBe(true)
}

test('an app reading one conversation through MCP gets all of it, and its search finds what the person said', async ({
  page,
}, testInfo) => {
  const evidence: unknown[] = []
  await withMcp(page, async (client) => {
    for (const tool of TOOLS) {
      const { words, conversation } = scope(tool)
      const chat = await savedChat(agentChat(conversation))
      const read = await readOverMcp(client, chat.id)
      for (const kind of ['shellCommand', 'toolInput', 'toolOutput'] as const)
        for (const word of words[kind]) {
          const lower = word.toLowerCase()
          evidence.push({
            tool,
            kind,
            word,
            inPages: read.pages.includes(lower),
            inRecords: read.records.includes(lower),
          })
          expect(
            read.pages.includes(lower),
            `${tool} ${kind} “${word}” in the conversation MCP read`,
          ).toBe(true)
          expect(
            read.records.includes(lower),
            `${tool} ${kind} “${word}” in the records MCP read`,
          ).toBe(true)
        }
      for (const word of words.person)
        await foundOverMcp(client, tool, chat.id, word, evidence)
    }
  })
  await testInfo.attach('MCP reads and searches', {
    body: JSON.stringify(evidence, null, 2),
    contentType: 'application/json',
  })
})

/** Whether MCP may read conversations, as saved. */
const mcpMaySaved = async () =>
  (
    await backend<{ mcpMayRead: boolean }>('get_agent_viewer_preferences', {
      request: {},
    })
  ).mcpMayRead

test('turned off in Settings, MCP can no longer read or search conversations', async ({
  page,
}, testInfo) => {
  const { words, conversation } = scope('claude-code')
  const chat = await savedChat(agentChat(conversation))
  const word = words.person[0]
  const refused: string[] = []
  const refusal = (call: Promise<unknown>) =>
    call.then(
      () => {
        throw new Error('MCP answered with the switch off')
      },
      (error: Error) => {
        refused.push(error.message)
      },
    )
  await withMcp(page, async (client) => {
    await foundOverMcp(client, 'claude-code', chat.id, word, [])

    // Off, from Settings, with the app still connected.
    await page.goto('/#/settings/agent')
    await unlockIfLocked(page)
    const mayRead = page.getByRole('switch', {
      name: 'MCP can read Agent conversations',
      exact: true,
    })
    await expect(mayRead).toHaveAttribute('aria-checked', 'true')
    await mayRead.click()
    await expect(mayRead).toHaveAttribute('aria-checked', 'false')
    // The switch shows the new value while it is still being saved; MCP reads
    // the saved one. On macOS a call 60 ms after the click was refused.
    await expect.poll(mcpMaySaved).toBe(false)
    await refusal(
      client.call('read-conversation', { id: chat.id, start: 0, limit: 50 }),
    )
    await refusal(
      client.call('search-conversations', { query: word, limit: 50 }),
    )
    expect(refused).toHaveLength(2)
    // Browsing history is a separate permission: it still answers.
    const history = (await client.call('search-history', {
      query: 'a',
      limit: 1,
    })) as { items?: unknown[] }
    expect(Array.isArray(history.items)).toBe(true)

    // On again: the same app reads them.
    await mayRead.click()
    await expect(mayRead).toHaveAttribute('aria-checked', 'true')
    await expect.poll(mcpMaySaved).toBe(true)
    await foundOverMcp(client, 'claude-code', chat.id, word, [])
  })
  await testInfo.attach('what MCP said with the switch off', {
    body: JSON.stringify(refused, null, 2),
    contentType: 'application/json',
  })
})

test('MCP search finds the shell commands, the agent’s and the person’s', async ({
  page,
}, testInfo) => {
  const evidence: unknown[] = []
  await withMcp(page, async (client) => {
    for (const { tool, word } of words(['shellCommand', 'personCommand'])) {
      const chat = await savedChat(agentChat(scope(tool).conversation))
      await foundOverMcp(client, tool, chat.id, word, evidence)
    }
  })
  await testInfo.attach('MCP searches for shell commands', {
    body: JSON.stringify(evidence, null, 2),
    contentType: 'application/json',
  })
})

test('MCP search does not find tool output, other tool input, injected text or metadata', async ({
  page,
}, testInfo) => {
  const found: unknown[] = []
  const wrong: string[] = []
  await withMcp(page, async (client) => {
    for (const { tool, kind, word } of words(NOT_SEARCHED)) {
      const result = (await client.call('search-conversations', {
        query: word,
      })) as McpSearch
      found.push({ tool, kind, word, total: result.total })
      if (result.total !== 0)
        wrong.push(`${tool} ${kind} “${word}” finds ${result.total}`)
    }
  })
  await testInfo.attach('MCP search for words outside the scope', {
    body: JSON.stringify(found, null, 2),
    contentType: 'application/json',
  })
  expect(wrong, 'words outside the search scope that MCP search finds').toEqual(
    [],
  )
})
