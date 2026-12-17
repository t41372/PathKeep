/**
 * The conversation reader (`agent-history.md` §4) on the fixture's scenes,
 * beside the list and as a full page.
 *
 * Proves:
 * - a long conversation (112 turns, about 2 MB) opens at its start; "Jump
 *   to the end" shows the last turn; scrolling up reads the turns before
 *   the last window back in; the outline lists every prompt, highlights
 *   the one on screen and goes to a prompt in the middle;
 * - the raw records list every record PathKeep keeps; a record the reader
 *   could not read is marked so and opens to exactly the JSON the tool wrote; "See in
 *   conversation" goes back to the conversation; the header says how many
 *   records could not be read, as the backend counts them;
 * - Pi's rewritten prompt shows the version the tool used last, and the
 *   other version with the branch that followed it; opened at a record at
 *   the newer version's end (as a search result links to it), the reader
 *   goes there once: looking at the version before and back again leaves
 *   the view where the person scrolled;
 * - opened at one record of a long conversation, then at another far below
 *   it (a second search result or citation in the same conversation), and
 *   then finding a word far above: each goes where it was asked, none goes
 *   back to the record before;
 * - the three subagents sent together fold into one line; one opens in a
 *   side sheet with its own transcript, whose task (the parent agent wrote
 *   it) says it was sent by a program; Esc closes the sheet, not the
 *   reader;
 * - the info panel shows the tokens and the cost Pi recorded, and where
 *   it happened; its project opens the project's page, and Back returns
 *   to the conversation; Continue copies the session ID the tool gave;
 * - a conversation only PathKeep still has says so, cannot be continued,
 *   and has no file to show in the file manager;
 * - a pasted screenshot is drawn from the saved bytes at its own size;
 *   one pasted into Codex Desktop, whose temporary file is gone, is drawn
 *   from the copy Codex sent the model, under the prompt shown once, and
 *   is not said to be missing;
 * - each command Codex's exec tool ran is a step of its own beside the exec
 *   call, by name with what it ran, whether it failed and how long it took,
 *   the one that ended after its call answered too;
 * - what Codex Desktop notes about its open app page, two outputs with no
 *   call and so no tool's name, is called a tool's output, in the group's
 *   summary and on each row;
 * - a conversation whose working folder is gone says so in Continue and
 *   in the info panel;
 * - "Open full page" opens it at its own address with the outline, with
 *   History current in the rail; its project opens the project's page;
 *   Esc goes back; an address naming no conversation says so and leads to
 *   History.
 */
import { expect, test } from '@playwright/test'
import { TOOL_NAMES } from './support/agent-tools'
import {
  agentChat,
  hashParam,
  openChat,
  openHistory,
  reader,
  readerMenu,
  readerRow,
  readerTitle,
  rowText,
  savedChat,
  transcript,
  wireHeader,
  wireTranscript,
  wireWindow,
} from './support/agent-chats'
import { unlockIfLocked } from './support/app'
import { fixture } from './support/fixture'
import { searchFor } from './support/search-box'

test.use({ permissions: ['clipboard-read', 'clipboard-write'] })

const WINDOW = 100

test('a long conversation: the end, back up through the windows, the outline', async ({
  page,
}, testInfo) => {
  const large = fixture().agents.scenes.large
  const chat = await savedChat(agentChat(large.conversation))
  await openChat(page, chat.id)
  const header = await wireHeader(chat.id)
  expect(header.promptCount).toBe(large.turns)
  expect(header.visibleRecords, 'several windows of rows').toBeGreaterThan(
    3 * WINDOW,
  )
  const rows = transcript(page)
  await expect(readerTitle(page)).toHaveText(chat.title!)
  await expect(rows.getByText(`(${large.firstWord})`)).toBeVisible()

  // The end: the last turn, and nothing of the first is drawn any more.
  await readerMenu(page, 'Jump to the end')
  await expect(rows.getByText(`(${large.lastWord})`)).toBeVisible()
  await expect(
    rows.getByText(`Running run ${large.turns} now.`, { exact: true }),
  ).toBeVisible()
  await expect(rows.getByText(`(${large.firstWord})`)).toHaveCount(0)
  await testInfo.attach('the end of the long conversation', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })

  // Back up past the last window: a turn whose prompt is in the one before.
  const prompts = await wireWindow<{ turn: number; visibleRank: number }>({
    id: chat.id,
    publication: header.publication,
    view: 'prompts',
    anchor: { kind: 'end' },
    limit: 200,
  })
  const lastWindow = Math.floor((header.visibleRecords - 1) / WINDOW) * WINDOW
  const before = prompts.rows.filter((row) => row.visibleRank < lastWindow)
  const earlier = before.at(-1)!
  expect(earlier, 'a prompt before the last window').toBeDefined()
  const earlierReply = rows.getByText(`Running run ${earlier.turn} now.`, {
    exact: true,
  })
  await expect(earlierReply).toHaveCount(0)
  await expect(async () => {
    await rows.evaluate((element) => element.scrollBy(0, -400))
    await expect(earlierReply).toBeVisible({ timeout: 1_500 })
  }).toPass({ timeout: 60_000 })

  // The outline: every prompt, the one on screen highlighted, the middle one.
  await readerMenu(page, 'What you said (outline)')
  const outline = reader(page).getByRole('navigation', {
    name: 'What you said',
  })
  await expect(outline.getByRole('heading')).toHaveText(
    `What you said · ${large.turns}`,
  )
  await expect(outline.locator('button[aria-current="true"]')).toBeVisible()
  await outline.locator(':scope > div').evaluate((element) => {
    element.scrollTop = (element.scrollHeight - element.clientHeight) / 2
  })
  const middle = outline.getByRole('button', {
    name: new RegExp(`\\(${large.middleWord}\\)`),
  })
  await middle.click()
  await expect(rows.getByText(`(${large.middleWord})`)).toBeVisible()
  await expect(middle).toHaveAttribute('aria-current', 'true')
  await testInfo.attach('the middle prompt, from the outline', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
})

test('the raw records: every record as written, and back to the conversation', async ({
  page,
}) => {
  const scene = fixture().agents.scenes.unknownEvents
  const chat = await savedChat(agentChat(scene.conversation))
  await openChat(page, chat.id)
  const header = await wireHeader(chat.id)

  // The header says how many records the conversation could not use.
  const unparsed = reader(page).getByText(
    /couldn’t be read into the conversation/,
  )
  if (header.unparsedRecords > 0)
    await expect(unparsed).toContainText(
      `${header.unparsedRecords} record${header.unparsedRecords === 1 ? '' : 's'}`,
    )
  else await expect(unparsed).toHaveCount(0)

  await readerMenu(page, `Raw records (${header.physicalRecords})`)
  await expect(reader(page).getByText('Viewing the raw records.')).toBeVisible()
  const raw = reader(page).getByRole('region', { name: 'Raw records' })
  await expect(raw).toContainText(
    `${header.physicalRecords} raw records, kept by PathKeep exactly as written.`,
  )

  // A record no reader knows: marked as not read, and its JSON is what the
  // tool wrote.
  const unknown = scene.records[0]
  const item = raw.locator('[data-index]').filter({
    has: page.getByRole('button', {
      name: `Show record #${unknown.line + 1}`,
      exact: true,
    }),
  })
  await expect(item).toContainText('Couldn’t be read')
  await item
    .getByRole('button', {
      name: `Show record #${unknown.line + 1}`,
      exact: true,
    })
    .click()
  const json = item.locator('pre')
  await expect(json).toBeVisible()
  expect(JSON.parse((await json.textContent()) ?? '')).toEqual(unknown.record)

  // A record the conversation shows leads back to it.
  const window = await wireWindow<{
    ordinal: number
    visible: boolean
    visibleRank: number | null
  }>({
    id: chat.id,
    publication: header.publication,
    view: 'raw',
    anchor: { kind: 'start' },
    limit: 20,
  })
  const shown = window.rows.find((row) => row.visible)!
  expect(shown, 'a record the conversation shows').toBeDefined()
  await raw
    .locator('[data-index]')
    .filter({
      has: page.getByRole('button', {
        name: `Show record #${shown.ordinal + 1}`,
        exact: true,
      }),
    })
    .getByRole('button', { name: 'See in conversation' })
    .click()
  await expect(raw).toHaveCount(0)
  await expect(reader(page).getByText('Viewing the raw records.')).toHaveCount(
    0,
  )
  await expect(transcript(page)).toBeVisible()
})

test('a rewritten prompt: the version the tool used last, and the one before', async ({
  page,
}, testInfo) => {
  const branch = fixture().agents.scenes.branch
  const [older, newer] = branch.words
  const chat = await savedChat(agentChat(branch.conversation))
  await openChat(page, chat.id)
  const rows = transcript(page)
  await expect(rows.getByText('Version 2 of 2')).toBeVisible()
  await expect(rows.getByText(newer).first()).toBeVisible()
  await expect(rows.getByText(older)).toHaveCount(0)

  await rows.getByRole('button', { name: 'Previous version' }).click()
  await expect(rows.getByText('Version 1 of 2')).toBeVisible()
  await expect(rows.getByText(older).first()).toBeVisible()
  await expect(rows.getByText(newer)).toHaveCount(0)
  await expect(
    rows.getByText(/^This is the version before you rewrote it;/),
  ).toBeVisible()
  await testInfo.attach('the version before the rewrite', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })

  await rows.getByRole('button', { name: 'Next version' }).click()
  await expect(rows.getByText('Version 2 of 2')).toBeVisible()
  await expect(rows.getByText(newer).first()).toBeVisible()
  await expect(rows.getByText(older)).toHaveCount(0)
  await expect(
    rows.getByText(/^This is the version before you rewrote it;/),
  ).toHaveCount(0)
})

test('opened at the newer version’s end: switching versions doesn’t go back there', async ({
  page,
}, testInfo) => {
  const branch = fixture().agents.scenes.branch
  const chat = await savedChat(agentChat(branch.conversation))
  const end = (await wireTranscript(chat.id)).at(-1)!
  expect(end.parts.map((part) => part.text).join(' ')).toContain(
    branch.lastWord,
  )
  await openHistory(
    page,
    `?chat=${encodeURIComponent(chat.id)}&at=${encodeURIComponent(
      `${end.ordinal}:${end.sourceId}`,
    )}`,
  )
  const rows = transcript(page)
  const opened = rows.locator('[data-opened-at="true"]')
  await expect(opened).toContainText(branch.lastWord, { timeout: 30_000 })
  await expect(opened).toBeInViewport()
  const version = rows.getByText(/^Version \d of 2$/)
  await expect(version).not.toBeInViewport()

  // Up to the rewritten prompt, the version before, and back.
  await rows.evaluate((element) => element.scrollTo({ top: 0 }))
  await expect(version).toBeInViewport()
  await rows.getByRole('button', { name: 'Previous version' }).click()
  await expect(version).toHaveText('Version 1 of 2')
  await rows.getByRole('button', { name: 'Next version' }).click()
  await expect(version).toHaveText('Version 2 of 2')
  // Longer than the reader takes to go to a record and light it.
  await page.waitForTimeout(2_000)
  await expect(version).toBeInViewport()
  await expect(rows.getByText(branch.lastWord)).not.toBeInViewport()
  await testInfo.attach('back on the newer version, where the person was', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
})

test('opened at one record, then another and a find: each goes where it was asked', async ({
  page,
}, testInfo) => {
  const large = fixture().agents.scenes.large
  const chat = await savedChat(agentChat(large.conversation))
  const records = await wireTranscript(chat.id)
  const at = (word: string) => {
    const record = records.find((row) => rowText(row).includes(`(${word})`))
    expect(record, `the prompt saying (${word})`).toBeDefined()
    const address = `${record!.ordinal}:${record!.sourceId}`
    return `?chat=${encodeURIComponent(chat.id)}&at=${encodeURIComponent(address)}`
  }
  await openHistory(page, at(large.firstWord))
  const rows = transcript(page)
  const opened = rows.locator('[data-opened-at="true"]')
  await expect(opened).toContainText(`(${large.firstWord})`, {
    timeout: 30_000,
  })
  await expect(opened).toBeInViewport()

  // Another record of the same conversation, the reader still open.
  await page.evaluate(
    (hash) => (window.location.hash = hash),
    `#/agent/chats${at(large.lastWord)}`,
  )
  await expect(opened).toContainText(`(${large.lastWord})`, {
    timeout: 30_000,
  })
  await expect(opened).toBeInViewport()

  // A word far above it.
  await page.keyboard.press('ControlOrMeta+f')
  const find = page.getByRole('search', { name: 'Find in this conversation' })
  await searchFor(
    find.getByRole('textbox', { name: 'Find in this conversation' }),
    large.middleWord,
  )
  await expect(find).toContainText('1 / 1', { timeout: 30_000 })
  await expect(rows.getByText(`(${large.middleWord})`)).toBeInViewport()
  await expect(rows.getByText(`(${large.lastWord})`)).not.toBeInViewport()
  await testInfo.attach('the word found, not the record before', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
})

test('subagents sent together, one opened in the side sheet', async ({
  page,
}, testInfo) => {
  const parent = agentChat(fixture().agents.scenes.subagents.conversation)
  const chat = await savedChat(parent)
  expect(chat.childCount).toBe(parent.subagents.length)
  await openChat(page, chat.id)
  const rows = transcript(page)
  await rows
    .getByRole('button', {
      name: new RegExp(`^Sent ${parent.subagents.length} subagents`),
    })
    .click()
  const sub = parent.subagents[1]
  // Its title is what the parent wrote when it sent it, not its prompt.
  expect(sub.title).not.toBe(sub.firstUserMessage)
  await rows.getByRole('button', { name: sub.title, exact: false }).click()
  const sheet = page.getByRole('dialog')
  await expect(sheet.getByRole('heading', { name: sub.title })).toBeVisible()
  await expect(sheet).toContainText('subagent · general-purpose')
  // Its task, written by the agent that sent it, is a program's message.
  await expect(
    sheet.locator('[data-sender="program"]', {
      hasText: sub.firstUserMessage.slice(0, 40),
    }),
  ).toBeVisible()
  await expect(sheet.getByText(/^Sent by a program · /).first()).toBeVisible()
  await expect(
    sheet.locator('[data-transcript]').getByText(sub.words[0]).first(),
  ).toBeVisible()
  await testInfo.attach('a subagent in the side sheet', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
  await page.keyboard.press('Escape')
  await expect(sheet).toHaveCount(0)
  await expect(readerTitle(page)).toHaveText(chat.title!)
  expect(hashParam(page, 'chat')).toBe(chat.id)
})

test('the info panel and Continue, on what Pi recorded', async ({
  page,
}, testInfo) => {
  const scene = fixture().agents.scenes.piUsage
  const conversation = agentChat(scene.conversation)
  const chat = await savedChat(conversation)
  await openChat(page, chat.id)

  await reader(page).getByRole('button', { name: 'Info', exact: true }).click()
  const panel = page.getByRole('complementary', {
    name: 'About this conversation',
  })
  const { input, output, cacheRead, cacheWrite, cost } = scene.usage
  await expect(panel).toContainText(
    (input + output + cacheRead + cacheWrite).toLocaleString('en-US'),
  )
  await expect(panel).toContainText(
    new Intl.NumberFormat('en-US', {
      style: 'currency',
      currency: 'USD',
      maximumFractionDigits: 4,
    }).format(cost!),
  )
  await expect(panel).toContainText('Pi recorded this amount at API prices')
  await expect(panel).toContainText(conversation.projectFolder)
  await panel.getByRole('button', { name: 'Saved', exact: true }).click()
  await expect(panel).toContainText('Still in the tool’s folder too')
  await testInfo.attach('the info panel', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })

  // Its project, from the panel: the project's page, then Back.
  const project = chat.project!
  expect(project, 'Pi recorded a working folder').toBeTruthy()
  await panel.getByRole('button', { name: project.label, exact: true }).click()
  await expect(page).toHaveURL(
    new RegExp(`#/agent/projects/${encodeURIComponent(project.id)}$`),
  )
  await expect(
    page.getByRole('heading', { name: project.label, level: 1 }),
  ).toBeVisible()
  await page.goBack()
  await expect.poll(() => hashParam(page, 'chat')).toBe(chat.id)
  await expect(readerTitle(page)).toBeVisible()

  // Continue: Pi's resume command is not confirmed, so the session ID.
  await reader(page).getByRole('button', { name: 'Continue' }).click()
  const popover = page.getByRole('dialog')
  await expect(popover).toContainText(
    `PathKeep hasn’t confirmed how this version of ${TOOL_NAMES.pi} resumes a conversation, so it can only copy the session ID.`,
  )
  await popover.getByRole('button', { name: 'Copy session ID' }).click()
  await expect(
    page
      .locator('[data-sonner-toast]')
      .filter({ hasText: 'Session ID copied' }),
  ).toBeVisible()
  expect(await page.evaluate(() => navigator.clipboard.readText())).toBe(
    conversation.nativeId,
  )
})

test('a conversation only PathKeep still has', async ({ page }) => {
  const removed = fixture().agents.removed.find(
    (conversation) => conversation.tool === 'codex',
  )!
  expect(removed, 'the conversation deleted from Codex’s folder').toBeDefined()
  const chat = await savedChat(removed)
  expect(chat.onlyInPathKeep).toBe(true)
  await openChat(page, chat.id)
  await expect(reader(page)).toContainText(
    `${TOOL_NAMES.codex} has deleted this conversation; this is the version PathKeep saved`,
  )
  await reader(page).getByRole('button', { name: 'Continue' }).click()
  await expect(page.getByRole('dialog')).toContainText(
    `${TOOL_NAMES.codex}’s folder no longer has this conversation, so it can’t be continued in ${TOOL_NAMES.codex}.`,
  )
  await page.keyboard.press('Escape')
  await reader(page).getByRole('button', { name: 'More', exact: true }).click()
  await expect(
    page.getByRole('menuitem', {
      name: /^Show in (Finder|File Explorer|file manager)$/,
    }),
  ).toBeDisabled()
  await page.keyboard.press('Escape')
})

test('a pasted screenshot, drawn from the bytes PathKeep saved', async ({
  page,
}) => {
  const scene = fixture().agents.scenes.attachments
  const chat = await savedChat(agentChat(scene.conversation))
  await openChat(page, chat.id)
  const image = transcript(page).locator('img').first()
  await expect(image).toBeVisible()
  await expect
    .poll(() =>
      image.evaluate((element) => [
        (element as HTMLImageElement).naturalWidth,
        (element as HTMLImageElement).naturalHeight,
      ]),
    )
    .toEqual([scene.image.width, scene.image.height])
})

test('a screenshot pasted into Codex, its temporary file gone, drawn from the conversation', async ({
  page,
}, testInfo) => {
  const scene = fixture().agents.scenes.codexDesktopTasks
  const chat = await savedChat(agentChat(scene.conversation))
  await openChat(page, chat.id)
  const row = await readerRow(page, scene.pasted.prompt)
  // Once, as the person wrote it: no image delimiters, no second copy.
  await expect(
    transcript(page).locator('[data-sender="person"]', {
      hasText: scene.pasted.prompt,
    }),
  ).toHaveCount(1)
  await expect(row.locator('[data-sender="person"]')).toHaveText(
    scene.pasted.prompt,
  )
  const image = row.locator('img')
  await expect(image).toHaveCount(1)
  await expect(image).toBeVisible()
  await expect
    .poll(() =>
      image.evaluate((element) => [
        (element as HTMLImageElement).naturalWidth,
        (element as HTMLImageElement).naturalHeight,
      ]),
    )
    .toEqual([scene.pasted.width, scene.pasted.height])
  await expect(row).not.toContainText(/doesn’t have it|didn’t keep it/)
  await testInfo.attach('the screenshot pasted into Codex', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
})

test('each command Codex’s exec tool ran is a named step with its exit and its time', async ({
  page,
}, testInfo) => {
  const scene = fixture().agents.scenes.codexDesktopTasks
  const { before, served } = scene.commands
  const chat = await savedChat(agentChat(scene.conversation))
  await openChat(page, chat.id)
  await readerRow(page, before)
  const view = transcript(page)
  // The last task's two groups each hold the exec call and the command it
  // ran. The command isn't a call the agent made, so it is counted apart.
  // They are drawn after the row above them: wait for both before opening.
  const groups = view.getByRole('button', {
    name: /^Used 1 tool · ran 1 command/,
  })
  await expect(groups).toHaveCount(2)
  // ("Fold tool calls" may be off after the settings spec: open only a
  // closed group.)
  for (const group of await groups.all())
    if ((await group.getAttribute('aria-expanded')) === 'false')
      await group.click()
  // Both are listed by name, neither as an output without its call.
  await expect(
    view.locator('p').filter({ hasText: /^exec · command/ }),
  ).toHaveCount(2)
  // The server's command ended after its call had answered: it shows what it
  // ran, that it failed, and its own time; the call shows none of that.
  const steps = view.locator('li > button').filter({ hasText: served.line })
  await expect(steps).toHaveCount(2)
  const command = steps.filter({ hasText: 'Failed' })
  await expect(command).toHaveCount(1)
  await expect(command).toContainText('command')
  await expect(command).toContainText(`${served.seconds} s`)
  await expect(steps.filter({ hasNotText: 'Failed' })).toContainText('exec')
  await command.click()
  await expect(view.getByText(/Interrupted\./)).toBeVisible()
  await testInfo.attach('the commands Codex’s exec tool ran', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
})

test('an output kept without its call is called a tool’s output', async ({
  page,
}, testInfo) => {
  const scene = fixture().agents.scenes.codexDesktopTasks
  const chat = await savedChat(agentChat(scene.conversation))
  await openChat(page, chat.id)
  await readerRow(page, scene.commands.before)
  // The last task starts with them.
  const group = transcript(page)
    .getByRole('button', { name: /^Used 2 tools$/ })
    .last()
  await expect(group).toBeVisible()
  // ("Fold tool calls" may be off after the settings spec: open only a
  // closed group.)
  if ((await group.getAttribute('aria-expanded')) === 'false')
    await group.click()
  const opened = group.locator('xpath=..')
  await expect(opened.locator('p').first()).toHaveText('tool output ×2')
  const rows = opened.locator('li > button')
  await expect(rows).toHaveText(['tool output', 'tool output'])
  await rows.first().click()
  await expect(opened.getByText('No app page is open.')).toBeVisible()
  await testInfo.attach('outputs kept without their call', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
})

test('an edit that failed says why before the change it asked for, and changed no lines', async ({
  page,
}, testInfo) => {
  const scene = fixture().agents.scenes.failedEdit
  const chat = await savedChat(agentChat(scene.conversation))
  await openChat(page, chat.id)
  const view = transcript(page)
  // The edit failed and the retry worked, both on the same line: the group
  // counts that line once.
  const group = view.getByRole('button', {
    name: /^Used 2 tools · changed \+1 −1 lines/,
  })
  await expect(group).toBeVisible()
  // ("Fold tool calls" may be off after the settings spec: open only a
  // closed group.)
  if ((await group.getAttribute('aria-expanded')) === 'false')
    await group.click()
  const steps = view.locator('li > button').filter({ hasText: scene.path })
  await expect(steps).toHaveCount(2)
  const failed = steps.filter({ hasText: 'Failed' })
  await expect(failed).toHaveCount(1)
  await expect(failed).not.toContainText('+1')
  await expect(steps.filter({ hasNotText: 'Failed' })).toContainText('+1 −1')
  await failed.click()
  // The step's item: what it shows below its line.
  const call = failed.locator('xpath=..')
  const why = call.getByText(scene.error)
  const named = call.getByText('Proposed change, not made')
  const asked = call.getByText(`-${scene.asked}`, { exact: true })
  await expect(why).toBeVisible()
  await expect(named).toBeVisible()
  await expect(asked).toBeVisible()
  // Why it failed, then the change it asked for.
  const top = async (shown: typeof why) => (await shown.boundingBox())!.y
  expect(await top(why)).toBeLessThan(await top(named))
  expect(await top(named)).toBeLessThan(await top(asked))
  await testInfo.attach('an edit that failed, then the retry that worked', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
})

test('a conversation whose working folder was deleted', async ({ page }) => {
  const scene = fixture().agents.scenes.missingFolder
  const chat = await savedChat(agentChat(scene.conversation))
  await openChat(page, chat.id)
  await reader(page).getByRole('button', { name: 'Continue' }).click()
  await expect(page.getByRole('dialog')).toContainText(
    'The working folder has been deleted. To continue where it was, make the folder again at the same path first',
  )
  await page.keyboard.press('Escape')
  await reader(page).getByRole('button', { name: 'Info', exact: true }).click()
  const panel = page.getByRole('complementary', {
    name: 'About this conversation',
  })
  await expect(panel).toContainText(scene.folder)
  await expect(panel).toContainText('folder no longer on disk')
})

test('the full page, its project, and an address with no conversation', async ({
  page,
}, testInfo) => {
  const conversation = agentChat(fixture().agents.scenes.subagents.conversation)
  const chat = await savedChat(conversation)
  await openChat(page, chat.id)
  await readerMenu(page, 'Open full page')
  await expect(page).toHaveURL(
    new RegExp(
      `#/agent/chat/${encodeURIComponent(chat.id).replace(/[.*+?^${}()|[\]\\]/g, '\\$&')}$`,
    ),
  )
  await expect(
    page.getByRole('heading', { name: chat.title!, level: 1 }),
  ).toBeVisible()
  await expect(
    page.getByRole('navigation', { name: 'What you said' }),
  ).toBeVisible()
  await expect(page.getByRole('button', { name: 'Close (Esc)' })).toHaveCount(0)
  await expect(
    page
      .getByRole('navigation', { name: 'Main navigation' })
      .getByRole('link', { name: 'History', exact: true }),
  ).toHaveAttribute('aria-current', 'page')
  await testInfo.attach('the full page', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })

  // Its project: the project's page.
  await reader(page)
    .locator('header')
    .getByRole('button', { name: chat.project!.label, exact: true })
    .click()
  await expect(page).toHaveURL(
    new RegExp(`#/agent/projects/${encodeURIComponent(chat.project!.id)}$`),
  )
  await expect(
    page.getByRole('heading', { name: chat.project!.label, level: 1 }),
  ).toBeVisible()
  await expect(
    page
      .getByRole('navigation', { name: 'Main navigation' })
      .getByRole('link', { name: 'Projects', exact: true }),
  ).toHaveAttribute('aria-current', 'page')
  await page.goBack()
  await expect(
    page.getByRole('heading', { name: chat.title!, level: 1 }),
  ).toBeVisible()

  // Esc goes back to where it was opened from.
  await page.keyboard.press('Escape')
  await expect.poll(() => hashParam(page, 'chat')).toBe(chat.id)
  await expect(readerTitle(page)).toHaveText(chat.title!)

  // An address that names no conversation.
  await page.goto('/#/agent/chat/no-such-conversation')
  await unlockIfLocked(page)
  await expect(page.getByText('Couldn’t find this conversation')).toBeVisible()
  await page.getByRole('link', { name: 'Open History' }).click()
  await expect(page).toHaveURL(/#\/agent\/chats$/)
  await openHistory(page)
})
