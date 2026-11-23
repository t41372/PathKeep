/**
 * A pi session in a format version PathKeep cannot read yet
 * (`agent-history.md` §6): a newer pi wrote it (the fixture's
 * `addAgentConversation` with `formatVersion`). Pi is switched on from the
 * backup page's sources ("Back up Pi": look at its folder, then add it).
 *
 * Proves, with a notice alone:
 * - the backup that meets the version succeeds: nothing went unsaved, and
 *   it raises one notice, for Pi and that version;
 * - that notice is one more item needing a look (`get_task_summary`, the
 *   rail), listed on the background tasks page with the sentence that the
 *   files are saved as they are and will be readable after an update, and
 *   only the notice's own Dismiss (`dismiss-notice`); the backup page shows
 *   the same notice, and the run's details list it and note the file in
 *   that format version, as new;
 * - that Dismiss clears it everywhere: the item, the count, the backup
 *   page's notice, the run's pending notice;
 * - the next backup reads the same file again and brings nothing back: no
 *   notice, no item needing a look, the file's note listed but not new.
 *
 * And with a notice and a save failure in one backup (a newer version 1001,
 * and Codex's folder unreadable; POSIX only):
 * - the backup is partial and offers Try again, Dismiss and the notice's
 *   own Dismiss;
 * - dismissing the notice on the backup page leaves the save failure under
 *   Needs a look, with Try again and Dismiss (the bug this fixes: one
 *   Dismiss used to put both away);
 * - the run's details, from the run's own task, still offer Dismiss, which
 *   then puts the save failure away.
 *
 * And a newer Claude Code and Codex that write records PathKeep does not
 * know, in a format version it reads (`changeAgentFormat`: an unknown
 * record type and an assistant message whose only block is of an unknown
 * type in one Claude Code transcript, an unknown `response_item` type in
 * one Codex rollout, each followed by an ordinary turn):
 * - the backup succeeds and leaves the tools' files as they were, bytes
 *   and modification time;
 * - the conversation reads as before, the turn after the unknown records
 *   too, and the reader's header counts the records it could not read;
 *   the raw records mark each of them as not read;
 * - Original files gives the transcript byte for byte;
 * - every other conversation reads as it did before.
 *
 * And a newer Codex that changed its format altogether
 * (`writeUnreadableAgentFile`: one rollout, no record of a kind PathKeep
 * knows, nothing that says its thread):
 * - the backup succeeds and leaves the file as it was;
 * - it raises a notice for Codex with no version, notes the file as in a
 *   form PathKeep can't read yet, and adds no conversation; every other
 *   conversation reads as before;
 * - the backup page, the run's details and the background tasks page say
 *   so in plain words, and the notice's own Dismiss puts it away.
 *
 * Pi is switched off again at the end, so the specs after this one back up
 * the tools they expect. agent-backup-restart.spec checks the dismissals
 * hold across a restart.
 */
import { createHash } from 'node:crypto'
import { readFileSync, statSync } from 'node:fs'
import path from 'node:path'
import { expect, test, type Page } from '@playwright/test'
import {
  addAgentConversation,
  changeAgentFormat,
  setAgentToolReadable,
  writeUnreadableAgentFile,
  type AgentConversation,
} from '../../scripts/fixtures/synthetic-agents.mjs'
import {
  agentRunWhole,
  agentRuns,
  agentSources,
  agentTasks,
  count,
  idleIndicatorName,
  newestRunRef,
  noteIsAbout,
  openBackupPage,
  railAttention,
  sourceNotes,
  sourceRow,
  taskIndicator,
  waitForRunAfter,
} from './support/agent-backup'
import {
  agentChat,
  exportConversation,
  openChat,
  reader,
  savedChat,
  tarMembers,
  wireHeader,
  wireList,
} from './support/agent-chats'
import { wireFind } from './support/agent-search'
import { agentSettings, TOOL_NAMES } from './support/agent-tools'
import { unlockIfLocked } from './support/app'
import { backend, fixture, replaceAgents } from './support/fixture'

const VERSION = 1000
const NOTICE =
  'PathKeep can’t read Pi format 1000 yet. Its files are saved as they are and will be readable after an update.'
const DISMISS_NOTICE = (version: number) =>
  `Dismiss the notice about Pi format ${version}`
const DISMISS_TASK = 'Dismiss “Back up Agent conversations” from Needs a look'

async function attentionCount() {
  const summary = await backend<{ attentionCount: string }>(
    'get_task_summary',
    { request: {} },
  )
  return count(summary.attentionCount)
}

/** "Back up now" on the backup page, to its end. */
async function backUpNow(page: Page) {
  const previous = await newestRunRef()
  await page.getByRole('button', { name: 'Back up now' }).click()
  return waitForRunAfter(previous)
}

/** Setting up for the specs after this one, not what is tested. */
async function switchPiOff() {
  const now = await agentSettings()
  if (!now.policy.enabledTools.includes('pi')) return
  await backend('update_agent_sources', {
    request: { expectedToken: now.policyToken, toolChanges: { pi: false } },
  })
}

test.afterAll(async () => {
  await switchPiOff()
})

test('a format version PathKeep can’t read yet asks for a look once, and Dismiss keeps it away', async ({
  page,
}, testInfo) => {
  const attentionBefore = (await agentTasks('attention')).length
  const countBefore = await attentionCount()
  const runsBefore = (await agentRuns()).length

  const agents = addAgentConversation(fixture().agents, 'pi', {
    formatVersion: VERSION,
  })
  replaceAgents(agents)
  const written = agents.conversations.find((c) => c.formatVersion === VERSION)!
  expect(written.files).toHaveLength(1)

  // Pi is switched on: its folder is looked at first, then added.
  await openBackupPage(page)
  await sourceRow(page, 'pi')
    .getByRole('switch', { name: 'Back up Pi' })
    .click()
  const look = page.getByRole('dialog', { name: 'Back up Pi' })
  await expect(look).toBeVisible()
  await look
    .getByRole('button', { name: 'Add', exact: true })
    .click({ timeout: 60_000 })
  await expect(look).toBeHidden()
  await expect
    .poll(async () => (await agentSettings()).policy.enabledTools)
    .toContain('pi')

  // The backup that meets the version: saved, and one notice.
  const run = await backUpNow(page)
  const detail = await agentRunWhole(run.runRef)
  expect(detail.warnings).toEqual([])
  expect(run.result).toBe('success')
  expect(detail.formatNotices).toEqual([
    { tool: 'pi', version: String(VERSION) },
  ])
  const noted = detail.notes.filter((note) =>
    noteIsAbout(note, written.files[0]),
  )
  expect(
    noted.map((note) => [note.code, note.detail, note.isNew]),
  ).toContainEqual(['pi-unsupported-version', String(VERSION), true])

  // One more needs a look, and it offers only the notice's Dismiss.
  const waiting = await agentTasks('attention')
  expect(waiting).toHaveLength(attentionBefore + 1)
  const task = waiting.find((item) => item.runRef === run.runRef)
  expect(task).toMatchObject({
    state: 'succeeded',
    attention: true,
    actions: ['dismiss-notice'],
    formatNotices: [{ tool: 'pi', version: String(VERSION) }],
  })
  expect(await attentionCount()).toBe(countBefore + 1)
  await expect(taskIndicator(page)).toHaveAccessibleName(
    idleIndicatorName(await railAttention()),
  )

  // The backup page: the notice, and Pi kept as it is, not a problem.
  const card = page.locator('[data-format-notice-task]')
  await expect(card).toHaveCount(1)
  await expect(card).toContainText(NOTICE)
  await expect(
    card.getByRole('button', { name: DISMISS_NOTICE(VERSION) }),
  ).toBeVisible()
  const pi = sourceRow(page, 'pi')
  await expect(pi).not.toContainText('Needs a look')
  expect(sourceNotes(await agentSources(), 'pi').codes).toContain(
    'pi-unsupported-version',
  )
  await testInfo.attach('the backup page with the notice', {
    body: await page.screenshot({ fullPage: true }),
    contentType: 'image/png',
  })

  // The run's details: the notice, and the file's note in plain words.
  await page.getByRole('button', { name: /^Recent backups/ }).click()
  await page
    .locator(`li[data-run-ref="${run.runRef}"]`)
    .getByRole('button', { name: /^Details of the backup at / })
    .click()
  const sheet = page.getByRole('dialog')
  await expect(
    sheet.getByRole('region', { name: 'Formats PathKeep can’t read yet' }),
  ).toContainText(NOTICE)
  const note = sheet
    .getByRole('region', { name: 'Notes' })
    .locator('li[data-code="pi-unsupported-version"]')
  await expect(note).toContainText(
    'Pi: In format version 1000, which PathKeep can’t read yet; it will be readable after an update.',
  )
  await expect(note).toContainText('New')
  await testInfo.attach('the run’s details', {
    body: await sheet.screenshot(),
    contentType: 'image/png',
  })
  await page.keyboard.press('Escape')

  // Background tasks: listed under Needs a look, with the notice's Dismiss.
  await page.goto('/#/tasks')
  await unlockIfLocked(page)
  const row = page
    .locator('section[data-task-group="attention"]')
    .locator(`li[data-run-ref="${run.runRef}"]`)
  await expect(row).toContainText(NOTICE)
  await expect(row.getByRole('button')).toHaveCount(1)
  await expect(
    row.getByRole('button', { name: DISMISS_NOTICE(VERSION) }),
  ).toHaveText('Dismiss')
  await testInfo.attach('the notice on the background tasks page', {
    body: await page.screenshot({ fullPage: true }),
    contentType: 'image/png',
  })
  await row.getByRole('button', { name: DISMISS_NOTICE(VERSION) }).click()
  await expect(row).toHaveCount(0)
  expect(await agentTasks('attention')).toHaveLength(attentionBefore)
  expect(await attentionCount()).toBe(countBefore)
  expect((await agentRunWhole(run.runRef)).formatNotices ?? []).toEqual([])
  await openBackupPage(page)
  await expect(page.locator('[data-format-notice-task]')).toHaveCount(0)

  // The next backup reads the same file and brings nothing back.
  const next = await backUpNow(page)
  const nextDetail = await agentRunWhole(next.runRef)
  expect(nextDetail.warnings).toEqual([])
  expect(next.result).toBe('success')
  expect(nextDetail.formatNotices ?? []).toEqual([])
  expect(count(nextDetail.newNoteCount)).toBe(0)
  expect(
    nextDetail.notes
      .filter((item) => noteIsAbout(item, written.files[0]))
      .map((item) => [item.code, item.isNew]),
  ).toContainEqual(['pi-unsupported-version', false])
  expect(await agentTasks('attention')).toHaveLength(attentionBefore)
  expect(await attentionCount()).toBe(countBefore)
  await expect(page.locator('[data-format-notice-task]')).toHaveCount(0)
  await expect(taskIndicator(page)).toHaveAccessibleName(
    idleIndicatorName(await railAttention()),
  )
  expect(await agentRuns()).toHaveLength(runsBefore + 2)
  await testInfo.attach('the backup page after the next backup', {
    body: await page.screenshot({ fullPage: true }),
    contentType: 'image/png',
  })
})

test('dismissing a notice leaves what was not saved under Needs a look', async ({
  page,
}, testInfo) => {
  test.skip(process.platform === 'win32', 'chmod does not stop reads there')
  const NEWER = 1001
  const attentionBefore = (await agentTasks('attention')).length
  const countBefore = await attentionCount()
  expect(
    (await agentSettings()).policy.enabledTools,
    'the test before switched Pi on',
  ).toContain('pi')

  let agents = addAgentConversation(fixture().agents, 'pi', {
    formatVersion: NEWER,
  })
  agents = setAgentToolReadable(agents, 'codex', false)
  replaceAgents(agents)
  try {
    await openBackupPage(page)
    const run = await backUpNow(page)
    const detail = await agentRunWhole(run.runRef)
    expect(run.result).toBe('partial')
    expect(count(detail.warningCount)).toBeGreaterThan(0)
    expect(detail.formatNotices).toEqual([
      { tool: 'pi', version: String(NEWER) },
    ])
    const waiting = await agentTasks('attention')
    expect(waiting).toHaveLength(attentionBefore + 1)
    const task = waiting.find((item) => item.runRef === run.runRef)!
    expect(task.state).toBe('partial')
    expect([...task.actions].sort()).toEqual(
      ['dismiss', 'dismiss-notice', 'retry'].sort(),
    )

    // The notice's own Dismiss on the backup page.
    const card = page.locator('[data-format-notice-task]')
    await expect(card).toHaveCount(1)
    await card.getByRole('button', { name: DISMISS_NOTICE(NEWER) }).click()
    await expect(card).toHaveCount(0)

    // What was not saved still needs a look.
    await expect
      .poll(async () =>
        (await agentTasks('attention')).find(
          (item) => item.runRef === run.runRef,
        ),
      )
      .toMatchObject({ state: 'partial', attention: true })
    const left = (await agentTasks('attention')).find(
      (item) => item.runRef === run.runRef,
    )!
    expect(left.formatNotices ?? []).toEqual([])
    expect([...left.actions].sort()).toEqual(['dismiss', 'retry'])
    expect(await attentionCount()).toBe(countBefore + 1)
    await expect(
      page.getByText('The last backup didn’t save everything.'),
    ).toBeVisible()
    await testInfo.attach('the notice dismissed, the failure kept', {
      body: await page.screenshot({ fullPage: true }),
      contentType: 'image/png',
    })

    // The run's details offer Dismiss from the run's own task.
    await page.getByRole('button', { name: 'See what happened' }).click()
    const sheet = page.getByRole('dialog')
    await expect(page).toHaveURL(/\?run=agent-history/)
    await expect(
      sheet.getByRole('region', { name: 'Formats PathKeep can’t read yet' }),
    ).toHaveCount(0)
    await expect(
      sheet.getByRole('button', {
        name: 'Try “Back up Agent conversations” again',
      }),
    ).toBeVisible()
    await sheet.getByRole('button', { name: DISMISS_TASK }).click()
    await expect(sheet.getByRole('button', { name: DISMISS_TASK })).toHaveCount(
      0,
    )
    await expect
      .poll(async () => (await agentTasks('attention')).length)
      .toBe(attentionBefore)
    expect(await attentionCount()).toBe(countBefore)
    await testInfo.attach('the run’s details after Dismiss', {
      body: await sheet.screenshot(),
      contentType: 'image/png',
    })
  } finally {
    replaceAgents(setAgentToolReadable(agents, 'codex', true))
  }
})

const sha256 = (bytes: Buffer) =>
  createHash('sha256').update(bytes).digest('hex')

/** A tool's file as it is on disk now: its digest and modification time. */
function onDisk(file: string) {
  return { sha256: sha256(readFileSync(file)), mtimeMs: statSync(file).mtimeMs }
}

/** What the reader makes of each saved conversation, by ID. */
async function readings() {
  const read = new Map<string, unknown>()
  for (const row of await wireList()) {
    const header = await wireHeader(row.id)
    read.set(row.id, {
      visible: header.visibleRecords,
      physical: header.physicalRecords,
      unparsed: header.unparsedRecords,
      prompts: header.promptCount,
    })
  }
  return read
}

// Red until records of an unknown type are counted as not read
// (`@archive-size`, see playwright.config.ts).
test(
  'records a newer tool writes are kept, counted as not read, and the rest reads as before',
  {
    tag: '@archive-size',
  },
  async ({ page }, testInfo) => {
    const keys = Object.values(fixture().agents.scenes.formatChange)
    const before = new Map<string, { id: string; unparsed: number }>()
    for (const key of keys) {
      const chat = await savedChat(agentChat(key))
      before.set(key, {
        id: chat.id,
        unparsed: (await wireHeader(chat.id)).unparsedRecords,
      })
    }
    const neighboursBefore = await readings()

    const agents = changeAgentFormat(fixture().agents)
    replaceAgents(agents)
    const changed = keys.map((key) => agentChat(key))
    const files = new Map(
      changed.map((conversation) => [
        conversation.files[0],
        onDisk(conversation.files[0]),
      ]),
    )

    await openBackupPage(page)
    const run = await backUpNow(page)
    const detail = await agentRunWhole(run.runRef)
    await testInfo.attach('the backup after the tools changed format', {
      body: JSON.stringify(detail, null, 2),
      contentType: 'application/json',
    })
    expect(run.result).toBe('success')
    // A notice this backup raised is put away, so the specs after this one
    // start without it.
    for (const notice of detail.formatNotices ?? [])
      await page
        .getByRole('button', {
          name: `Dismiss the notice about ${TOOL_NAMES[notice.tool]} format ${notice.version}`,
        })
        .click()
    for (const [file, was] of files)
      expect(onDisk(file), `${file} as the tool left it`).toEqual(was)

    for (const conversation of changed) {
      const { id, unparsed } = before.get(conversation.key)!
      await checkChanged(page, conversation, id, unparsed, testInfo)
      expect(onDisk(conversation.files[0])).toEqual(
        files.get(conversation.files[0]),
      )
    }

    const ids = new Set([...before.values()].map((item) => item.id))
    const neighboursAfter = await readings()
    for (const [id, was] of neighboursBefore)
      if (!ids.has(id)) expect(neighboursAfter.get(id), id).toEqual(was)
  },
)

/** One changed conversation: what it reads, what it says it could not, its original file. */
async function checkChanged(
  page: Page,
  conversation: AgentConversation,
  id: string,
  unparsedBefore: number,
  testInfo: { attach: (name: string, options: object) => Promise<void> },
) {
  const newer = conversation.newerRecords ?? []
  expect(newer.length, `${conversation.key} has newer records`).toBeGreaterThan(
    0,
  )
  const header = await wireHeader(id)
  expect(header.unparsedRecords, `${conversation.key}: records not read`).toBe(
    unparsedBefore + newer.length,
  )
  // The earlier turns and the turn after the unknown records read as text.
  for (const word of conversation.words)
    expect(
      await wireFind(id, word),
      `${conversation.key} “${word}”`,
    ).toBeGreaterThan(0)

  await openChat(page, id)
  await expect(
    reader(page).getByText(/couldn’t be read into the conversation/),
  ).toContainText(
    `${header.unparsedRecords} record${header.unparsedRecords === 1 ? '' : 's'}`,
  )
  await testInfo.attach(
    `${conversation.tool}: the reader after a format change`,
    {
      body: await page.screenshot(),
      contentType: 'image/png',
    },
  )

  // The raw records name each record the header counted.
  await reader(page)
    .getByRole('button', { name: 'See the raw records' })
    .click()
  const raw = reader(page).getByRole('region', { name: 'Raw records' })
  await expect(raw).toBeVisible()
  // The newer records are near the end of the file: bring the end in.
  await raw
    .locator('.overflow-y-auto')
    .evaluate((list) => list.scrollTo(0, list.scrollHeight))
  for (const record of newer) {
    const name = `Show record #${record.line + 1}`
    const row = raw.locator('[data-index]').filter({
      has: page.getByRole('button', { name, exact: true }),
    })
    await expect(row, `${conversation.key} ${record.type}`).toContainText(
      record.type,
    )
    const status = row.getByRole('button', { name: 'See in conversation' })
    // A record with a block PathKeep reads still feeds the conversation.
    if (await status.count())
      await expect(status).toHaveAttribute(
        'title',
        'Part of this record couldn’t be read into the conversation.',
      )
    else await expect(row).toContainText('Couldn’t be read')
  }
  await testInfo.attach(`${conversation.tool}: the raw records not read`, {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
  await reader(page)
    .getByRole('button', { name: 'Back to the conversation' })
    .click()

  // Original files: the transcript, byte for byte.
  const [file] = conversation.files
  const tar = await exportConversation(page, /^Original files/, 'tar')
  const members = tarMembers(readFileSync(tar.path))
  const root =
    fixture().agents.roots[
      conversation.tool === 'codex' ? 'codex' : 'claude-code'
    ]
  const relative = path.relative(root, file).split(path.sep).join('/')
  // Each member is `<tool>/<the folder's digest>/<path in the folder>`.
  const member = [...members].find(
    ([name]) => name.split('/').slice(2).join('/') === relative,
  )
  expect(member, `${relative} in Original files`).toBeDefined()
  expect(sha256(member![1])).toBe(sha256(readFileSync(file)))
}

const CHANGED_NOTICE =
  'PathKeep can’t read some Codex files yet. They are saved as they are and will be readable after an update.'
const DISMISS_CHANGED =
  'Dismiss the notice about Codex files PathKeep can’t read'

// Red until a file no record of which PathKeep knows is said so
// (`@archive-size`, see playwright.config.ts).
test(
  'a file in a format changed altogether is saved as it is and said so, though no conversation holds it',
  {
    tag: '@archive-size',
  },
  async ({ page }, testInfo) => {
    const attentionBefore = (await agentTasks('attention')).length
    const before = await readings()

    const agents = writeUnreadableAgentFile(fixture().agents)
    replaceAgents(agents)
    const [unreadable] = agents.unreadableFiles!
    const was = onDisk(unreadable.file)

    await openBackupPage(page)
    const run = await backUpNow(page)
    const detail = await agentRunWhole(run.runRef)
    await testInfo.attach('the backup that met the file', {
      body: JSON.stringify(detail, null, 2),
      contentType: 'application/json',
    })
    // Saved, and not a failure: the bytes are kept as the tool wrote them.
    expect(run.result).toBe('success')
    expect(detail.warnings).toEqual([])
    expect(onDisk(unreadable.file), 'the file as Codex left it').toEqual(was)

    // Said three ways: a notice with no version, the file's note, the count.
    expect(detail.formatNotices).toEqual([{ tool: 'codex', version: null }])
    const noted = detail.notes.filter((note) =>
      noteIsAbout(note, unreadable.file),
    )
    expect(
      noted.map((note) => [note.code, note.isNew]),
      'the file’s note',
    ).toContainEqual([expect.stringMatching(/unsupported/), true])

    // No conversation holds it, and every other one reads as before.
    const after = await readings()
    expect([...after.keys()].sort()).toEqual([...before.keys()].sort())
    for (const [id, reading] of before)
      expect(after.get(id), id).toEqual(reading)

    // The backup page and the run's details say it in plain words.
    const card = page.locator('[data-format-notice-task]')
    await expect(card).toContainText(CHANGED_NOTICE)
    await page.getByRole('button', { name: /^Recent backups/ }).click()
    await page
      .locator(`li[data-run-ref="${run.runRef}"]`)
      .getByRole('button', { name: /^Details of the backup at / })
      .click()
    const sheet = page.getByRole('dialog')
    await expect(
      sheet.getByRole('region', { name: 'Formats PathKeep can’t read yet' }),
    ).toContainText(CHANGED_NOTICE)
    await expect(sheet.getByRole('region', { name: 'Notes' })).toContainText(
      'Codex: In a form PathKeep can’t read yet; it will be readable after an update.',
    )
    await testInfo.attach('the run’s details', {
      body: await sheet.screenshot(),
      contentType: 'image/png',
    })
    await page.keyboard.press('Escape')

    // One more needs a look, put away by the notice's own Dismiss.
    expect(await agentTasks('attention')).toHaveLength(attentionBefore + 1)
    await page.goto('/#/tasks')
    await unlockIfLocked(page)
    const row = page
      .locator('section[data-task-group="attention"]')
      .locator(`li[data-run-ref="${run.runRef}"]`)
    await expect(row).toContainText(CHANGED_NOTICE)
    await testInfo.attach('the notice on the background tasks page', {
      body: await page.screenshot({ fullPage: true }),
      contentType: 'image/png',
    })
    await row.getByRole('button', { name: DISMISS_CHANGED }).click()
    await expect(row).toHaveCount(0)
    expect(await agentTasks('attention')).toHaveLength(attentionBefore)
  },
)
