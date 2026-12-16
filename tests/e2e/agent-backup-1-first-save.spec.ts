/**
 * From the Agent space's off page to a finished first save of Agent
 * conversations (`data-spaces.md` §3, `agent-history.md` §6), against the
 * synthetic tool folders (`CHB_AGENT_TOOLS_HOME`). The capture is slowed
 * per file (`PATHKEEP_TEST_AGENT_CAPTURE_FILE_DELAY_US`) so its progress can
 * be seen. (The Home card was put away for good by spaces-agent-intro.spec;
 * the off page's button opens the same dialog.)
 *
 * Proves:
 * - ticking Claude Code and Codex with `.git` off and starting saves both
 *   tools. That the kind is on at once is checked in agent-backup-2: the
 *   switcher behind this dialog can be opened only once the dialog is put
 *   away;
 * - the Run step shows each ticked tool's progress in files (found, then
 *   saved with their size), never a percentage, and no row for the others;
 * - while it saves and keeps publishing conversations, every page of the
 *   list answers to the cursor the page before gave; with the dialog put
 *   away, History lists what is saved so far and a search answers to the
 *   end; when the save ends, that answer stays and offers to search again,
 *   which answers in full; the dialog opened again shows the same save;
 * - Done's numbers are the run's (`get_archive_run`), and those are what
 *   the fixture says the two tools hold: every conversation and subagent;
 * - "View conversations" opens the space at Insights; History lists them;
 *   scrolled to the end, its last row is the backend's last; its backup
 *   page's header counts the same conversations and its recent
 *   backups list the run;
 *   its details name only the two tools and say `.git` was not read;
 * - Pi and DeepSeek Harness were not read: their rows say not backed up,
 *   and the archive holds nothing of them;
 * - the fixture's 0-byte Claude Code transcript and its Codex rollout with a
 *   line cut off in the middle are saved, and leave notes, not a problem:
 *   the run succeeded with nothing unsaved, every note is new, nothing asks
 *   for a look; nothing was left for the next backup (no file kept
 *   changing), so Done says everything was saved with that many notes and
 *   the details have no "Left for the next backup"; the
 *   run's row and the header count them; the run's details list both in
 *   plain words and say the files are saved as they are; each tool's
 *   source row counts its notes and, unfolded, names them;
 * - the Codex Desktop conversation, whose context Codex labels as its own
 *   and whose pasted screenshot's temporary file is gone, leaves no note.
 */
import { expect, test } from '@playwright/test'
import { unlockIfLocked } from './support/app'
import {
  chatList,
  expectLastRow,
  wireList,
  wirePage,
} from './support/agent-chats'
import { enableDialog, TOOL_NAMES } from './support/agent-tools'
import {
  agentOverview,
  agentRun,
  agentRunWhole,
  agentSources,
  agentTasks,
  chooseAndStart,
  conversationsText,
  count,
  heldBy,
  noteIsAbout,
  notesText,
  sourceNotes,
  sourceRow,
  subagentsText,
  waitForRunAfter,
} from './support/agent-backup'
import { fixture } from './support/fixture'
import { searchFor } from './support/search-box'

const CHOSEN = ['claude-code', 'codex'] as const

test('a first save from the off page, with two tools and no .git, leaves notes and no problem', async ({
  page,
}, testInfo) => {
  await page.goto('/#/agent/backup')
  await unlockIfLocked(page)
  await page
    .getByRole('button', { name: 'Preview and turn on Agent conversations' })
    .click()
  await expect(enableDialog(page)).toBeVisible()
  await chooseAndStart(page, CHOSEN, false)

  // Progress in files for each ticked tool, and no percentage.
  const dialog = enableDialog(page)
  const tools = dialog.getByRole('list', { name: 'Saving, by tool' })
  await expect(tools.getByRole('listitem')).toHaveCount(CHOSEN.length)
  for (const tool of CHOSEN)
    await expect(tools.locator(`li[data-tool="${tool}"]`)).toContainText(
      TOOL_NAMES[tool],
    )
  await expect(
    tools.getByText(/\d+ files? (found so far|saved, )/).first(),
  ).toBeVisible()
  expect(await tools.innerText()).not.toMatch(/\d+\s*%/)
  await testInfo.attach('the first save running', {
    body: await dialog.screenshot(),
    contentType: 'image/png',
  })

  // While it saves: once a few conversations are out, the list read in
  // pages of five, each page asked for with the cursor the one before gave,
  // while the save goes on publishing.
  await expect
    .poll(
      async () => (await wirePage({ group: 'none', limit: 6 })).items.length,
      {
        timeout: 60_000,
      },
    )
    .toBe(6)
  expect(await agentTasks('running'), 'still saving').toHaveLength(1)
  let cursor: string | null = null
  let pages = 0
  do {
    const listPage: Awaited<ReturnType<typeof wirePage>> = await wirePage({
      group: 'none',
      limit: 5,
      ...(cursor ? { cursor } : {}),
    })
    pages += 1
    cursor = listPage.nextCursor
  } while (cursor)
  expect(pages).toBeGreaterThan(1)

  // Put away and opened again, the dialog shows the same save.
  await dialog
    .getByRole('button', { name: 'Keep going in the background' })
    .click()
  await expect(dialog).toBeHidden()
  await page.evaluate(() => {
    window.location.hash = '#/agent/backup?enable=agent'
  })
  await expect(dialog).toBeVisible()
  await expect(tools.getByRole('listitem')).toHaveCount(CHOSEN.length)
  await dialog
    .getByRole('button', { name: 'Keep going in the background' })
    .click()
  await expect(dialog).toBeHidden()

  // History lists what is saved so far. A search answers from the index the
  // save started with and says how many conversations that index doesn't
  // have yet. When the save ends, the answer stays as it was and offers to
  // search again (a search never starts over by itself); searching again
  // answers in full.
  await page.getByRole('link', { name: 'History', exact: true }).click()
  await expect(chatList(page).locator('[data-chat-id]').first()).toBeVisible()
  await searchFor(
    page.getByRole('searchbox', { name: 'Search conversations' }),
    'the',
  )
  const status = page.locator('[data-search-status]')
  const behind = page.getByText(
    /^[\d,]+ conversations? (isn’t|aren’t) in the search index yet/,
  )
  await expect(status).toHaveText(
    /^[\d,]+ conversations?, [\d,]+ match(es)? in all · searched [\d,]+ conversations?$/,
    { timeout: 60_000 },
  )
  await expect(behind).toBeVisible()
  await testInfo.attach('a search while the first save runs', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
  await waitForRunAfter(undefined)
  const newer = page.getByRole('status').filter({
    hasText: 'Newer changes aren’t in these results.',
  })
  await expect(newer).toBeVisible({ timeout: 60_000 })
  await expect(behind).toBeVisible()
  await newer.getByRole('button', { name: 'Search again' }).click()
  await expect(behind).toBeHidden({ timeout: 120_000 })
  await expect(status).toHaveText(
    /^[1-9][\d,]* conversations?, [\d,]+ match(es)? in all · searched [1-9][\d,]* conversations?$/,
  )
  await testInfo.attach('the same search once the save ended', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
  await page.getByRole('link', { name: 'Backup', exact: true }).click()
  await expect(page).toHaveURL(/#\/agent\/backup$/)
  await page.evaluate(() => {
    window.location.hash = '#/agent/backup?enable=agent'
  })
  await expect(dialog).toBeVisible()

  // Done: the run's numbers, which are what the two tools hold.
  await expect(dialog.getByRole('heading', { name: 'Saved' })).toBeVisible({
    timeout: 120_000,
  })
  const run = await waitForRunAfter(undefined)
  expect(run.trigger).toBe('enable')
  const detail = await agentRunWhole(run.runRef)
  // Everything chosen was saved: no warning, so nothing makes it partial.
  // (Listed first, so a red run says which codes it left.)
  expect(detail.warnings).toEqual([])
  expect(run.result).toBe('success')
  expect(count(run.warningCount)).toBe(0)
  // Nothing kept changing: "everything was saved" below is true.
  expect(count(run.deferredCount)).toBe(0)
  expect(detail.deferred).toEqual([])
  const held = heldBy(fixture().agents, CHOSEN)
  const conversations =
    count(detail.summary.newRoots) + count(detail.summary.updatedRoots)
  expect(conversations).toBe(held.conversations)
  expect(count(detail.summary.newChildren)).toBe(held.subagents)
  await expect(dialog).toContainText(
    `Saved ${conversationsText(held.conversations)} and ${subagentsText(held.subagents)}`,
  )
  // The empty file and the cut-off line are notes on saved files, all new.
  const { emptyFile, malformed } = fixture().agents.scenes
  const notes = count(detail.noteCount)
  expect(detail.notes.length).toBeGreaterThanOrEqual(2)
  expect(notes).toBe(detail.notes.length)
  expect(count(detail.newNoteCount)).toBe(notes)
  expect(detail.notes.every((note) => note.isNew)).toBe(true)
  const empty = detail.notes.find((note) => noteIsAbout(note, emptyFile.file))
  expect(empty?.code).toBe('empty_transcript')
  expect(empty?.tool).toBe('claude-code')
  const cutOff = detail.notes.filter((note) =>
    noteIsAbout(note, malformed.file),
  )
  expect(cutOff.map((note) => note.code)).toContain('malformed_record')
  expect(cutOff.every((note) => note.tool === 'codex')).toBe(true)
  // Codex Desktop's own context and a screenshot whose temporary file is
  // gone: the conversation holds the picture, so nothing is worth a note.
  expect(
    detail.notes
      .filter((note) =>
        noteIsAbout(note, fixture().agents.scenes.codexDesktopTasks.file),
      )
      .map((note) => [note.code, note.detail]),
  ).toEqual([])
  expect(detail.formatNotices ?? []).toEqual([])
  // Nothing asks for a look.
  expect(
    (await agentTasks('attention')).filter((t) => t.runRef === run.runRef),
  ).toEqual([])
  const task = (await agentTasks('today')).find((t) => t.runRef === run.runRef)
  expect(task?.state).toBe('succeeded')
  expect(task?.attention).toBe(false)
  await expect(
    dialog.getByText(
      `Everything was saved, with ${notesText(notes)} about reading it; the backup page lists ${notes === 1 ? 'it' : 'them'}.`,
    ),
  ).toBeVisible()
  await expect(
    dialog.getByText(/Not everything was saved|Until it is saved in full/),
  ).toHaveCount(0)
  // Only the two tools were read, and `.git` was not.
  expect(detail.readGit).toBe(false)
  expect((detail.perTool ?? []).map((tool) => tool.tool).sort()).toEqual(
    [...CHOSEN].sort(),
  )
  await testInfo.attach('Done', {
    body: await dialog.screenshot(),
    contentType: 'image/png',
  })

  // The space opens at Insights (`data-spaces.md` §3.2); History lists what
  // the first save saved; its backup page shows the same run.
  await dialog.getByRole('button', { name: 'View conversations' }).click()
  await expect(page).toHaveURL(/#\/agent\/insights$/)
  await page.getByRole('link', { name: 'History', exact: true }).click()
  await expect(page).toHaveURL(/#\/agent\/chats$/)
  await expect(
    page.getByRole('heading', { name: 'History', level: 1 }),
  ).toBeVisible()
  await expect(chatList(page).locator('[data-chat-id]').first()).toBeVisible()
  await expectLastRow(page, (await wireList()).at(-1)!.id)
  await page.getByRole('link', { name: 'Backup', exact: true }).click()
  await expect(page).toHaveURL(/#\/agent\/backup$/)
  await expect(
    page.getByRole('heading', { name: 'Backup', level: 1 }),
  ).toBeVisible()
  await expect(
    page.getByText(
      `Agent conversations · ${conversationsText(held.conversations)}.`,
    ),
  ).toBeVisible()
  const runs = page.getByRole('button', { name: /^Recent backups/ })
  await runs.click()
  // Health checks and clean-ups of the whole archive are listed too.
  const row = page.locator('li[data-run-ref^="agent-history:"]')
  await expect(row).toHaveCount(1)
  await expect(row).toHaveAttribute('data-run-ref', run.runRef)
  await expect(row).toContainText(`${notesText(notes)} · ${notes} new`)
  await expect(
    page.getByRole('button', {
      name: new RegExp(`^Last backup: .* · ${notesText(notes)}$`),
    }),
  ).toBeVisible()
  await row.getByRole('button', { name: /^Details of the backup at / }).click()
  const sheet = page.getByRole('dialog')
  await expect(sheet.getByText(`Done · ${notesText(notes)}`)).toBeVisible()
  const notSaved = sheet.getByRole('region', { name: 'Not saved' })
  await expect(notSaved).toContainText('Everything it read was saved.')
  await expect(
    sheet.getByRole('region', { name: 'Left for the next backup' }),
  ).toHaveCount(0)
  const listed = sheet.getByRole('region', { name: 'Notes' })
  await expect(listed).toContainText(
    'These files are saved as they are. The notes say what PathKeep couldn’t make sense of while reading them; nothing is missing because of them.',
  )
  // The sheet shows the first page of notes until "Show more", under the
  // table that counts them by reason.
  const firstPage = (await agentRun(run.runRef)).notes ?? []
  await expect(listed.locator('li[data-code]')).toHaveCount(firstPage.length)
  await expect(
    listed.getByRole('list', { name: 'By reason' }).getByRole('listitem'),
  ).not.toHaveCount(0)
  await expect(
    listed.locator('li[data-code="empty_transcript"]').first(),
  ).toContainText('Claude Code: An empty file: it holds no conversation yet.')
  await expect(
    listed.locator('li[data-code="malformed_record"]').first(),
  ).toContainText(
    'Codex: Part of it couldn’t be read, such as a damaged or cut-off line; the rest was read.',
  )
  await expect(sheet).toContainText(
    'First save, when Agent conversations were turned on',
  )
  await expect(sheet.locator('li[data-tool]')).toHaveCount(CHOSEN.length)
  await expect(sheet).toContainText(/Read \.git\s*No/)
  await expect(page).toHaveURL(/\?run=agent-history/)
  await testInfo.attach('the run’s details', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })
  await page.keyboard.press('Escape')
  await expect(page).not.toHaveURL(/\?run=/)

  // Each tool's row counts its notes, and unfolded names them by kind.
  const sources = await agentSources()
  const rowNotes = {
    'claude-code': sourceNotes(sources, 'claude-code'),
    codex: sourceNotes(sources, 'codex'),
  }
  expect(rowNotes['claude-code'].codes).toContain('empty_transcript')
  expect(rowNotes.codex.codes).toContain('malformed_record')
  expect(rowNotes['claude-code'].count + rowNotes.codex.count).toBe(notes)
  for (const tool of CHOSEN) {
    const mine = rowNotes[tool]
    await expect(sourceRow(page, tool)).toContainText(notesText(mine.count))
    await sourceRow(page, tool)
      .getByRole('button', { name: `${TOOL_NAMES[tool]}: see what is kept` })
      .click()
    const kept = sourceRow(page, tool).getByRole('region', {
      name: 'Notes from its last backup',
    })
    await expect(kept).toContainText('These files are saved as they are.')
    await expect(kept.locator('li[data-note-code]')).toHaveCount(
      mine.codes.length,
    )
  }
  await expect(
    sourceRow(page, 'claude-code').locator(
      'li[data-note-code="empty_transcript"]',
    ),
  ).toContainText('An empty file: it holds no conversation yet.')
  await expect(
    sourceRow(page, 'codex').locator('li[data-note-code="malformed_record"]'),
  ).toContainText('Part of it couldn’t be read')
  // Notes are no problem: neither row asks for a look.
  for (const tool of CHOSEN)
    await expect(sourceRow(page, tool)).not.toContainText('Needs a look')
  await testInfo.attach('notes on the source rows', {
    body: await page.getByRole('region', { name: 'Sources' }).screenshot(),
    contentType: 'image/png',
  })

  // The tools left unticked were not read.
  for (const tool of ['pi', 'deepseek'] as const)
    await expect(sourceRow(page, tool)).toContainText('Not backed up')
  for (const tool of CHOSEN)
    await expect(sourceRow(page, tool)).not.toContainText('Not backed up')
  const overview = await agentOverview()
  for (const tool of ['pi', 'deepseek'] as const) {
    const totals = overview.perTool.find((item) => item.tool === tool)
    expect(count(totals?.roots), `${tool} holds nothing`).toBe(0)
  }
  expect(count(overview.roots)).toBe(held.conversations)
  await testInfo.attach('the backup page after the first save', {
    body: await page.screenshot({ fullPage: true }),
    contentType: 'image/png',
  })
})
