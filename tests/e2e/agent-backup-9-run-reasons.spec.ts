/**
 * What a backup's details say when a conversation points to an image that
 * is gone and one of a tool's two folders can't be read (`agent-history.md`
 * §6). A new Codex conversation's first prompt carries two pasted images
 * (`addAgentConversation` with `goneImage`): one the conversation holds,
 * whose temporary file is gone, and one pasted as a path that isn't there,
 * which Codex couldn't read when the prompt was sent. Claude Code's second
 * folder, the Claude desktop app's, loses its permissions
 * (`setAgentToolReadable`). POSIX only, like that mutator.
 *
 * The user's real backups all ended "not everything was saved", Codex
 * "some files couldn't be read" and Claude Code "some of its folders were
 * read, some weren't", with every file saved: the images were gone before
 * PathKeep read them, and the sentences said nothing more specific.
 *
 * Proves:
 * - the image the conversation holds is no note. The gone one is a note on
 *   its conversation, not something the backup failed to save: Codex reads
 *   as it did in the backup before (earlier specs leave it a file in a
 *   format PathKeep can't read yet), never "some files couldn't be read",
 *   and the run's notes count it by reason and name the conversation's
 *   file;
 * - the message that pasted it counts as the user's: its file has no other
 *   note (Codex labels each block of the copy it sends the model);
 * - Claude Code says how many of its folders weren't read, and the run's
 *   warnings are counted by tool and reason;
 * - with the folder readable again, "Try again" ends like the backup
 *   before this spec and the run leaves Needs a look.
 */
import path from 'node:path'
import { expect, test } from '@playwright/test'
import {
  addAgentConversation,
  setAgentToolReadable,
} from '../../scripts/fixtures/synthetic-agents.mjs'
import {
  agentRunWhole,
  agentRuns,
  agentTasks,
  noteIsAbout,
  openBackupPage,
  waitForRunAfter,
} from './support/agent-backup'
import { fixture, replaceAgents } from './support/fixture'

const GONE =
  'Codex: An attachment it points to was already gone when PathKeep read it, so there was nothing to copy.'

test('a gone image is a note, and a folder that can’t be read is counted by reason', async ({
  page,
}, testInfo) => {
  test.skip(process.platform === 'win32', 'chmod does not stop reads there')
  const [previous] = await agentRuns(1)
  const attentionBefore = (await agentTasks('attention')).length
  const codexBefore = (await agentRunWhole(previous.runRef)).perTool?.find(
    (item) => item.tool === 'codex',
  )?.availability
  expect(codexBefore).toBeDefined()
  expect(['unreadable', 'partial']).not.toContain(codexBefore)

  let agents = addAgentConversation(fixture().agents, 'codex', {
    goneImage: 'shot.png',
  })
  replaceAgents(agents)
  const written = agents.conversations.find((c) => c.goneImage)!
  agents = setAgentToolReadable(agents, 'claude-desktop', false)
  try {
    await openBackupPage(page)
    await page.getByRole('button', { name: 'Back up now' }).click()
    const run = await waitForRunAfter(previous.runRef)
    const detail = await agentRunWhole(run.runRef)
    const tool = (id: string) =>
      detail.perTool?.find((item) => item.tool === id)
    expect(run.result).toBe('partial')
    expect(tool('codex')?.availability).toBe(codexBefore)
    expect(tool('claude-code')?.rootOutcomes).toEqual({
      available: '1',
      'root-unreadable': '1',
    })
    const about = detail.notes.filter((note) =>
      noteIsAbout(note, written.files[0]),
    )
    expect(about.map((note) => [note.code, note.detail])).toEqual([
      ['attachment_not_retained', 'missing'],
    ])
    expect(detail.noteGroups).toContainEqual({
      tool: 'codex',
      code: 'attachment_not_retained',
      detail: 'missing',
      count: '1',
    })
    expect(detail.warningGroups).toEqual([
      {
        tool: 'claude-code',
        code: detail.warnings[0].code,
        detail: null,
        count: '1',
      },
    ])

    // The run's details, as the user reads them.
    await page.getByRole('button', { name: 'See what happened' }).click()
    const sheet = page.getByRole('dialog')
    await expect(sheet.locator('li[data-tool="codex"]')).not.toContainText(
      'couldn’t be read',
    )
    const claude = sheet.locator('li[data-tool="claude-code"]')
    await expect(claude).toContainText(
      'PathKeep didn’t read 1 of its 2 folders; the folder list below says why.',
    )
    await expect(claude).not.toContainText('some weren’t')
    const notSaved = sheet
      .getByRole('region', { name: 'Not saved' })
      .getByRole('list', { name: 'By reason' })
    await expect(notSaved.getByRole('listitem')).toHaveCount(1)
    await expect(
      notSaved.locator('li[data-reason-tool="claude-code"]'),
    ).toContainText(/^Claude Code: .+1$/)
    const notes = sheet.getByRole('region', { name: 'Notes' })
    await expect(
      notes
        .getByRole('list', { name: 'By reason' })
        .locator(
          'li[data-reason-tool="codex"][data-reason-code="attachment_not_retained"]',
        ),
    ).toHaveText(new RegExp(`^${GONE.replace(/[.?]/g, '\\$&')}\\s*1$`))
    const more = sheet.getByRole('button', { name: 'Show more' })
    while (await more.isVisible()) await more.click()
    await expect(
      notes
        .locator('li[data-code="attachment_not_retained"]')
        .filter({ hasText: path.basename(written.files[0]) }),
    ).toContainText(GONE)
    await testInfo.attach('the run’s details', {
      body: await sheet.screenshot(),
      contentType: 'image/png',
    })

    // Readable again: Try again ends like the backup before this spec.
    agents = setAgentToolReadable(agents, 'claude-desktop', true)
    await sheet
      .getByRole('button', {
        name: 'Try “Back up Agent conversations” again',
      })
      .click()
    const retried = await waitForRunAfter(run.runRef)
    expect(retried.trigger).toBe('retry')
    expect(retried.result).toBe(previous.result)
    await expect
      .poll(async () => (await agentTasks('attention')).length)
      .toBe(attentionBefore)
  } finally {
    setAgentToolReadable(agents, 'claude-desktop', true)
  }
})
