/**
 * The reader's actions that leave PathKeep (`agent-history.md` §4.2, §4.3):
 * Export ▸, Show in Finder / File Explorer / file manager, and Continue.
 *
 * Proves:
 * - the long conversation (112 turns, about 2 MB) exported as Markdown and
 *   as HTML: each file is where the app said, as big as the backend said,
 *   starts with the conversation's title, and holds its first, middle and
 *   last turn; the HTML opens nothing from the network and runs nothing,
 *   uses the window's language, and, opened in a browser, has every turn
 *   as the reader draws it: the person's bubble, the Agent's two replies
 *   and the step of tool calls between them, in order; JSON Lines is one
 *   event per line;
 * - the HTML of the conversation with three subagents reads like the
 *   reader: the header names the title, the tool and the project; the
 *   person's prompt is a filled bubble on the right of the column and the
 *   Agent's replies are plain text across it (Markdown lists included);
 *   the three `Task` calls and their results fold into one "Used 3 tools"
 *   group, open or folded as Settings › Agent conversations says, each
 *   call named with the task it gave and opening to its output; the three
 *   subagents fold into one "Sent 3 subagents" group with their type and
 *   Agent-hours, closed until clicked, then a card for each by name; the
 *   bubble flips with the system's dark mode;
 * - an output kept without its call is called a tool's output in the HTML
 *   too, not left without a name;
 * - Stop on a running export: the notice offers it while the file is
 *   written; the backend takes it, the export ends as stopped, the notice
 *   says nothing was written and a file already there is as it was, and
 *   the save folder holds exactly what it held before (that file, byte for
 *   byte, and nothing half written);
 * - the original files of a conversation with three subagents: the tar
 *   holds the conversation's transcript and every subagent's, byte for
 *   byte what the tool wrote, under the tool's name;
 * - the result's "Show in …" and the menu's "Show in …" ask the system to
 *   select the file itself (`reveal_file` with that path), not to open a
 *   folder; the OS side can't be watched here, so the call is answered at
 *   the transport;
 * - Continue on a Claude Code conversation recorded by a CLI release whose
 *   resume command was checked shows and copies exactly `cd <folder> &&
 *   CLAUDE_CONFIG_DIR=<root> claude --resume <session>`; so does a Codex
 *   thread from a checked CLI release that was continued into three
 *   rollouts, with `CODEX_HOME=<root> codex resume <thread>`; a Cowork task
 *   (the Claude desktop app, not the CLI) and a Codex conversation started
 *   in the desktop app only copy their session ID.
 *
 * In the agent-chats project, on the conversations the projects before it
 * backed up. Exports go to PATHKEEP_TEST_SAVE_DIR under the name the save
 * dialog suggests (`conversation.<ext>`); each test deletes the file first.
 * An exported HTML file is opened from disk (`file://`) in a second page of
 * the same browser, light unless a check says otherwise.
 * The backend holds each export two seconds before it puts the file in
 * place (`PATHKEEP_TEST_AGENT_EXPORT_DELAY_US` in playwright.config.ts), so
 * Stop reaches the export while it can still stop.
 */
import { existsSync, readdirSync, readFileSync, writeFileSync } from 'node:fs'
import path from 'node:path'
import { pathToFileURL } from 'node:url'
import { expect, test, type Locator, type Page } from '@playwright/test'
import { resolveDesktopBridgeEnv } from '../../scripts/pathkeep-dev-desktop-bridge.mjs'
import { TOOL_NAMES } from './support/agent-tools'
import {
  agentChat,
  exportConversation as exportAs,
  openChat,
  reader,
  savedChat,
  savedDir,
  tarMembers,
  toast,
  wireHeader,
  wireList,
} from './support/agent-chats'
import { backend, fixture } from './support/fixture'

test.use({ permissions: ['clipboard-read', 'clipboard-write'] })

const REVEAL = /^Show in (Finder|File Explorer|file manager)$/

/**
 * Answers `reveal_file` at the transport (the OS's file manager can't be
 * watched from here) and collects the paths it was asked to select.
 */
async function watchReveals(page: Page) {
  const { devIpcUrl } = resolveDesktopBridgeEnv(process.env)
  const asked: string[] = []
  const folders: string[] = []
  await page.route(`${devIpcUrl}/commands/reveal_file`, async (route) => {
    const { path: file } = route.request().postDataJSON() as { path: string }
    asked.push(file)
    await route.fulfill({
      status: 200,
      contentType: 'application/json',
      body: JSON.stringify(file),
    })
  })
  await page.route(
    `${devIpcUrl}/commands/open_path_in_file_manager`,
    async (route) => {
      const { path: folder } = route.request().postDataJSON() as {
        path: string
      }
      folders.push(folder)
      await route.fulfill({ status: 200, body: '""' })
    },
  )
  return { asked, folders }
}

/**
 * An exported HTML file as a browser opens it from disk: in a page of its
 * own, with the system's light colours unless the check asks for dark.
 */
async function openExport(page: Page, file: string) {
  const view = await page.context().newPage()
  await view.emulateMedia({ colorScheme: 'light' })
  await view.goto(pathToFileURL(file).href)
  return view
}

/** The file's own claims: one document, nothing loaded, nothing run. */
function expectSelfContained(source: string) {
  expect(source.startsWith('<!doctype html>')).toBe(true)
  expect(source).toContain("default-src 'none'")
  expect(source).not.toMatch(/<script|<link|<iframe|src="https?:/i)
}

async function box(locator: Locator) {
  const found = await locator.boundingBox()
  expect(found, 'drawn on the page').not.toBeNull()
  return found!
}

function background(locator: Locator) {
  return locator.evaluate(
    (element) => getComputedStyle(element).backgroundColor,
  )
}

interface ViewerPrefs {
  readerCollapseToolCalls: boolean
}

test('the long conversation exported as Markdown, HTML and JSON Lines', async ({
  page,
}, testInfo) => {
  const large = fixture().agents.scenes.large
  const conversation = agentChat(large.conversation)
  const chat = await savedChat(conversation)
  const header = await wireHeader(chat.id)
  const reveals = await watchReveals(page)
  await openChat(page, chat.id)

  const markdown = await exportAs(page, /^Markdown/, 'md')
  await expect(toast(page, 'Exported as Markdown')).toContainText(markdown.path)
  const text = readFileSync(markdown.path, 'utf8')
  expect(text.split('\n')[0]).toBe(`# ${chat.title}`)
  for (const word of [large.firstWord, large.middleWord, large.lastWord])
    expect(text, word).toContain(word)
  expect(text.indexOf(large.firstWord)).toBeLessThan(
    text.indexOf(large.lastWord),
  )

  // The result's own "Show in …" selects the file it wrote.
  await toast(page, 'Exported as Markdown')
    .getByRole('button', { name: REVEAL })
    .click()
  await expect.poll(() => reveals.asked).toEqual([markdown.path])

  const html = await exportAs(page, /^HTML/, 'html')
  await expect(toast(page, 'Exported as HTML')).toBeVisible()
  const source = readFileSync(html.path, 'utf8')
  expectSelfContained(source)
  for (const word of [large.firstWord, large.middleWord, large.lastWord])
    expect(source, word).toContain(word)

  // Every turn as the reader draws it: a bubble for each message the person
  // typed, the Agent's replies as text, and (the scene runs one benchmark a
  // turn, between its two replies) one step of tool calls per turn.
  const view = await openExport(page, html.path)
  await expect(view.locator('html')).toHaveAttribute('lang', 'en')
  await expect(view.getByRole('heading', { level: 1 })).toHaveText(chat.title!)
  const prompts = view.locator('[data-sender="person"]')
  expect(conversation.userMessages).toBe(large.turns)
  await expect(prompts).toHaveCount(conversation.userMessages)
  await expect(view.locator('.reply')).toHaveCount(
    conversation.assistantMessages,
  )
  await expect(view.locator('details.tools')).toHaveCount(large.turns)
  await expect(prompts.first()).toContainText(large.firstWord)
  await expect(prompts.nth(Math.floor(large.turns / 2))).toContainText(
    large.middleWord,
  )
  await expect(prompts.last()).toContainText(large.lastWord)
  await view.close()

  const jsonl = await exportAs(page, /^JSON Lines/, 'jsonl')
  const lines = readFileSync(jsonl.path, 'utf8').split('\n').filter(Boolean)
  expect(lines.length).toBeGreaterThanOrEqual(header.visibleRecords)
  for (const line of lines)
    expect(() => JSON.parse(line) as unknown).not.toThrow()
  expect(lines.join('\n')).toContain(large.lastWord)

  await testInfo.attach('the HTML export', {
    path: html.path,
    contentType: 'text/html',
  })
  await testInfo.attach('the reader after exporting', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
})

test('the HTML export reads like the reader: the prompt, the replies, a step of tool calls and the subagents it sent', async ({
  page,
}, testInfo) => {
  const conversation = agentChat(fixture().agents.scenes.subagents.conversation)
  const subagents = conversation.subagents
  expect(subagents.length).toBe(3)
  expect(conversation.userMessages).toBe(1)
  const chat = await savedChat(conversation)
  const { readerCollapseToolCalls } = await backend<ViewerPrefs>(
    'get_agent_viewer_preferences',
    { request: {} },
  )
  await openChat(page, chat.id)
  const html = await exportAs(page, /^HTML/, 'html')
  await expect(toast(page, 'Exported as HTML')).toBeVisible()
  expectSelfContained(readFileSync(html.path, 'utf8'))
  const view = await openExport(page, html.path)

  // The header: what the reader's header says.
  await expect(view.getByRole('heading', { level: 1 })).toHaveText(chat.title!)
  const context = view.locator('header .context')
  await expect(context).toContainText('Claude Code')
  await expect(context).toContainText(chat.project!.label)

  // The person's prompt is a filled bubble on the right of the column; the
  // Agent's replies are plain text across it.
  const prompt = view.locator('[data-sender="person"]')
  await expect(prompt).toHaveCount(1)
  await expect(prompt).toHaveText(conversation.firstUserMessage)
  await expect(view.locator('.who').first()).toHaveText(/^You · /)
  const replies = view.locator('.reply')
  await expect(replies).toHaveCount(conversation.assistantMessages)
  await expect(replies.last().locator('ol > li')).toHaveCount(subagents.length)
  const bubble = await box(prompt)
  const reply = await box(replies.first())
  expect(bubble.x, 'the bubble starts right of the reply').toBeGreaterThan(
    reply.x + 40,
  )
  expect(
    Math.abs(bubble.x + bubble.width - (reply.x + reply.width)),
    'the bubble ends at the column’s right edge',
  ).toBeLessThan(1)
  expect(await background(prompt)).toBe('rgb(24, 24, 27)')
  expect(await background(replies.first())).toBe('rgba(0, 0, 0, 0)')

  // The three Task calls and their results are one step of work.
  const tools = view.locator('details.tools')
  await expect(tools).toHaveCount(1)
  const toolsLine = tools.locator(':scope > summary')
  await expect(toolsLine).toHaveText('Used 3 tools')
  // The subagents they sent fold into one group, closed as in the reader.
  const sent = view.locator('details.agents')
  await expect(sent).toHaveCount(1)
  const sentLine = sent.locator(':scope > summary')
  await expect(sentLine).toContainText(`Sent ${subagents.length} subagents`)
  await expect(sentLine).toContainText('general-purpose')
  await expect(sentLine).toContainText('Agent-hours')
  await expect(sent).not.toHaveAttribute('open')
  await expect(sent.locator('.agent').first()).toBeHidden()

  // In the reader's order: the prompt, the first reply, the step, the
  // subagents, the reply that puts the findings together.
  const tops: number[] = []
  for (const part of [prompt, replies.first(), tools, sent, replies.last()])
    tops.push((await box(part)).y)
  expect(tops).toEqual([...tops].sort((a, b) => a - b))

  // Folded or open as Settings › Agent conversations says.
  if (readerCollapseToolCalls) {
    await expect(tools).not.toHaveAttribute('open')
    await toolsLine.click()
  }
  await expect(tools).toHaveAttribute('open', '')
  await expect(tools.locator('.names')).toHaveText('Task ×3')
  const calls = tools.locator('details.call')
  await expect(calls).toHaveCount(subagents.length)
  for (const [index, subagent] of subagents.entries()) {
    await expect(calls.nth(index).locator('.name')).toHaveText('Task')
    // The task it gave, the line the reader shows for the call.
    await expect(calls.nth(index).locator('.arg')).toHaveText(subagent.title)
  }
  const output = calls.first().locator('pre.out')
  await expect(output).toBeHidden()
  await calls.first().locator(':scope > summary').click()
  await expect(output).toBeVisible()
  await expect(output).not.toBeEmpty()

  await sentLine.click()
  await expect(sent.locator('.agent')).toHaveCount(subagents.length)
  for (const subagent of subagents) {
    const card = sent.locator('.agent', { hasText: subagent.title })
    await expect(card).toBeVisible()
    await expect(card.locator('.kind')).toHaveText('subagent')
  }
  await testInfo.attach('the HTML export, opened in a browser', {
    body: await view.screenshot({ fullPage: true }),
    contentType: 'image/png',
  })

  // The system's dark mode turns the bubble light, as in the reader.
  await view.emulateMedia({ colorScheme: 'dark' })
  expect(await background(prompt)).toBe('rgb(244, 244, 245)')
  await testInfo.attach('the HTML export, dark', {
    body: await view.screenshot({ fullPage: true }),
    contentType: 'image/png',
  })
  await testInfo.attach('the HTML export file', {
    path: html.path,
    contentType: 'text/html',
  })
  await view.close()
})

test('the HTML export names an output kept without its call as the reader does', async ({
  page,
}) => {
  const scene = fixture().agents.scenes.codexDesktopTasks
  const chat = await savedChat(agentChat(scene.conversation))
  await openChat(page, chat.id)
  const html = await exportAs(page, /^HTML/, 'html')
  const view = await openExport(page, html.path)
  const groups = view.locator('details.tools', {
    hasText: 'No app page is open.',
  })
  await expect(groups).toHaveCount(
    scene.tasks.filter((task) => task.appsPage).length,
  )
  for (const group of await groups.all()) {
    await expect(group.locator('p.names')).toHaveText('tool output ×2')
    await expect(group.locator('.call .name')).toHaveText([
      'tool output',
      'tool output',
    ])
  }
  await view.close()
})

test('Stop ends an export: nothing is written, and a file already there is as it was', async ({
  page,
}, testInfo) => {
  const large = fixture().agents.scenes.large
  const chat = await savedChat(agentChat(large.conversation))
  await openChat(page, chat.id)
  const file = path.join(savedDir(), 'conversation.html')
  const earlier = '<!doctype html><title>An earlier export</title>\n'
  writeFileSync(file, earlier)
  const folder = readdirSync(savedDir()).sort()
  const stopped = page.waitForResponse((response) =>
    response.url().endsWith('/commands/cancel_agent_export'),
  )
  const exported = page.waitForResponse((response) =>
    response.url().endsWith('/commands/export_agent_conversation'),
  )
  await reader(page).getByRole('button', { name: 'More', exact: true }).click()
  await page.getByRole('menuitem', { name: 'Export', exact: true }).click()
  await page.getByRole('menuitem', { name: /^HTML/ }).click()
  await toast(page, 'Exporting as HTML')
    .getByRole('button', { name: 'Stop', exact: true })
    .click()
  const answer = (await (await stopped).json()) as { cancelled: boolean }
  expect(answer.cancelled, 'the backend took the Stop').toBe(true)
  const response = await exported
  expect(response.ok()).toBe(false)
  const body = (await response.json()) as { code?: string } | null
  expect(body?.code).toBe('cancelled')
  await expect(toast(page, 'Export stopped')).toContainText(
    'Nothing was written. A file that was already there is as it was.',
  )
  expect(readFileSync(file, 'utf8')).toBe(earlier)
  expect(readdirSync(savedDir()).sort()).toEqual(folder)
  await testInfo.attach('the export stopped', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
})

test('the original files: the transcript and every subagent’s, as the tool wrote them', async ({
  page,
}, testInfo) => {
  const conversation = agentChat(fixture().agents.scenes.subagents.conversation)
  expect(conversation.subagents.length).toBe(3)
  expect(conversation.appendedTurns, 'its files are as first saved').toBe(0)
  const chat = await savedChat(conversation)
  await openChat(page, chat.id)

  const tar = await exportAs(page, /^Original files/, 'tar')
  await expect(toast(page, 'Exported as Original files')).toBeVisible()
  const members = tarMembers(readFileSync(tar.path))
  const root = fixture().agents.roots['claude-code']
  const relative = (file: string) =>
    path.relative(root, file).split(path.sep).join('/')
  // Each member is `claude-code/<the folder's digest>/<path in the folder>`.
  const inFolder = (member: string) => member.split('/').slice(2).join('/')
  for (const name of members.keys()) {
    expect(name.startsWith('claude-code/'), name).toBe(true)
    const file = path.join(root, ...inFolder(name).split('/'))
    expect(
      members.get(name)!.equals(readFileSync(file)),
      `${name}: the bytes the tool wrote`,
    ).toBe(true)
  }
  const names = [...members.keys()].map(inFolder)
  for (const file of [
    ...conversation.files,
    ...conversation.subagents.map((subagent) => subagent.file),
  ])
    expect(names, relative(file)).toContain(relative(file))
  await testInfo.attach('tar members', {
    body: [...members.keys()].join('\n'),
    contentType: 'text/plain',
  })
})

test('Show in … selects the tool’s file', async ({ page }) => {
  const conversation = agentChat(fixture().agents.scenes.subagents.conversation)
  const chat = await savedChat(conversation)
  const info = await backend<{ sourcePath: string | null }>(
    'get_agent_conversation_info',
    { request: { id: chat.id } },
  )
  expect(info.sourcePath).toBe(conversation.files.at(-1))
  expect(existsSync(info.sourcePath!)).toBe(true)
  const reveals = await watchReveals(page)
  await openChat(page, chat.id)

  await reader(page).getByRole('button', { name: 'More', exact: true }).click()
  await page.getByRole('menuitem', { name: REVEAL }).click()
  await expect.poll(() => reveals.asked).toEqual([info.sourcePath])
  expect(reveals.folders, 'no folder opened instead').toEqual([])
  await expect(toast(page, 'Couldn’t show the file')).toHaveCount(0)
})

test('Continue copies the checked resume command, or else the session ID', async ({
  page,
}, testInfo) => {
  // Claude Code 2.1.322 from the command line: a checked release.
  const claude = agentChat(fixture().agents.scenes.subagents.conversation)
  const chat = await savedChat(claude)
  const header = await wireHeader(chat.id)
  const root = fixture().agents.roots['claude-code']
  const quote = (text: string) => `'${text.replace(/'/g, `'"'"'`)}'`
  if (process.platform !== 'win32')
    expect(header.resumeCommand).toBe(
      `cd ${quote(claude.projectFolder)} && CLAUDE_CONFIG_DIR=${quote(root)} claude --resume ${claude.nativeId}`,
    )
  await openChat(page, chat.id)
  await reader(page).getByRole('button', { name: 'Continue' }).click()
  let popover = page.getByRole('dialog')
  await expect(popover).toContainText(
    `Continue this conversation in a terminal with ${TOOL_NAMES['claude-code']}:`,
  )
  await expect(popover.locator('pre')).toHaveText(header.resumeCommand!)
  await expect(
    popover.getByRole('button', { name: 'Copy session ID' }),
  ).toHaveCount(0)
  await testInfo.attach('Continue with a checked command', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
  await popover.getByRole('button', { name: 'Copy command' }).click()
  await expect(
    toast(page, 'Command copied. Paste it in a terminal to continue.'),
  ).toBeVisible()
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(
    header.resumeCommand,
  )
  await page.keyboard.press('Escape')
  // The next copy's toast must be the only one: wait until this one goes.
  await expect(
    toast(page, 'Command copied. Paste it in a terminal to continue.'),
  ).toHaveCount(0)

  // Codex 0.167.1 from the command line, a thread continued into three
  // rollouts: checked too, and resumed by its thread id.
  const codex = agentChat(fixture().agents.scenes.codexResumed.conversation)
  const codexChat = await savedChat(codex)
  const codexHeader = await wireHeader(codexChat.id)
  if (process.platform !== 'win32')
    expect(codexHeader.resumeCommand).toBe(
      `cd ${quote(codex.projectFolder)} && CODEX_HOME=${quote(fixture().agents.roots.codex)} codex resume ${codex.nativeId}`,
    )
  await openChat(page, codexChat.id)
  await reader(page).getByRole('button', { name: 'Continue' }).click()
  popover = page.getByRole('dialog')
  await expect(popover).toContainText(
    `Continue this conversation in a terminal with ${TOOL_NAMES.codex}:`,
  )
  await expect(popover.locator('pre')).toHaveText(codexHeader.resumeCommand!)
  await popover.getByRole('button', { name: 'Copy command' }).click()
  await expect(
    toast(page, 'Command copied. Paste it in a terminal to continue.'),
  ).toBeVisible()
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(
    codexHeader.resumeCommand,
  )
  await page.keyboard.press('Escape')

  // A Cowork task (the Claude desktop app) and a Codex conversation whose
  // release or origin wasn't checked (the fixture starts some in the Codex
  // desktop app): the session ID only.
  const cowork = agentChat(
    fixture().agents.scenes.claudeDesktop.cowork.conversation,
  )
  const codexDesktop = await (async () => {
    for (const row of await wireList({ harnesses: ['codex'] })) {
      const found = await wireHeader(row.id)
      if (
        !found.summary.onlyInPathKeep &&
        found.resumeCommand === null &&
        found.nativeSessionId
      )
        return row
    }
    return null
  })()
  expect(codexDesktop, 'a Codex conversation from the desktop app').not.toBe(
    null,
  )
  for (const other of [await savedChat(cowork), codexDesktop!]) {
    const otherHeader = await wireHeader(other.id)
    expect(otherHeader.resumeCommand).toBe(null)
    await openChat(page, other.id)
    await reader(page).getByRole('button', { name: 'Continue' }).click()
    popover = page.getByRole('dialog')
    await expect(popover.locator('pre')).toHaveCount(0)
    await popover.getByRole('button', { name: 'Copy session ID' }).click()
    await expect(toast(page, 'Session ID copied')).toBeVisible()
    expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(
      otherHeader.nativeSessionId,
    )
    await page.keyboard.press('Escape')
    // The next copy's toast must be the only one: wait until this one goes.
    await expect(toast(page, 'Session ID copied')).toHaveCount(0)
  }
})
