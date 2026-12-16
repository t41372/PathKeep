/**
 * Antigravity, a tool that turns up after Agent conversations were turned on
 * (`agent-history.md`, Antigravity): its folders appear under the fake home,
 * the backup page offers it, a look at its folders comes before anything is
 * saved, and the backup reads the conversation bodies Antigravity keeps as
 * SQLite databases of steps (`scripts/fixtures/synthetic-agents/
 * antigravity.mjs`).
 *
 * Proves:
 * - choosing the folders again after Start Fresh shows that save to its end
 *   in the dialog (it used to vanish when the save finished);
 * - switching Antigravity on asks for a look at its folders first; the look
 *   lists the CLI's folder and the IDE's migration copy, and Add approves
 *   them;
 * - the backup saves Antigravity's conversations: one, its subagent, and one
 *   whose body the tool encrypted. The run succeeds; the encrypted body is a
 *   note that says the tool encrypted it, not a format PathKeep can't read
 *   yet;
 * - the reader shows the conversation's steps (the prompt, the reply, the
 *   tool call with its result), its picture as a saved attachment, and the
 *   subagent as a subagent whose prompt a program sent;
 * - the reply's step holds its tool call and the next step holds the
 *   result: the call drawn with the reply shows that result, and the step
 *   that holds it does not list it again as a tool with no name;
 * - the encrypted conversation has its title from the tool's own list and
 *   says why its messages can't be shown;
 * - with Antigravity's folders deleted and another backup run, both read
 *   the same as before: the reader works from what PathKeep saved.
 *
 * Runs after repair and before wipe: the conversations it adds would change
 * what the specs before it count. It deletes the folders it wrote. Repair's
 * Start Fresh leaves the kind on with this computer's folders to choose
 * again, which locks the tool switches; the spec chooses the four tools'
 * folders first, as a person would, so Antigravity turns up after that.
 */
import { expect, test, type Page } from '@playwright/test'
import {
  ANTIGRAVITY,
  removeAntigravity,
  writeAntigravity,
} from '../../scripts/fixtures/synthetic-agents/antigravity.mjs'
import {
  agentRun,
  agentRuns,
  chooseAndStart,
  openBackupPage,
  waitForRunAfter,
} from './support/agent-backup'
import { enableDialog } from './support/agent-tools'
import {
  openChat,
  personRows,
  programRows,
  reader,
  readerRow,
  readerTitle,
  rowText,
  transcript,
  wireChildren,
  wireHeader,
  wireList,
  wireTranscript,
  type WireRow,
} from './support/agent-chats'
import { backend, fixture } from './support/fixture'

const ENCRYPTED_LINE =
  'The tool saved this conversation encrypted, so PathKeep can’t show its messages. The file is backed up as it is; the title and dates come from the tool’s own list.'

async function backUpNow(page: Page) {
  const [previous] = await agentRuns(1)
  await openBackupPage(page)
  await page.getByRole('button', { name: 'Back up now' }).click()
  return waitForRunAfter(previous?.runRef)
}

/** Antigravity's saved conversations, by the tool's own ID. */
async function savedAntigravity() {
  const rows = await wireList({ harnesses: ['antigravity'] })
  const byNative = new Map<string, (typeof rows)[number]>()
  for (const row of rows) {
    const native = (await wireHeader(row.id)).nativeSessionId
    if (native) byNative.set(native, row)
  }
  return byNative
}

/** What the reader shows of a conversation, for comparing before and after. */
function shape(rows: readonly WireRow[]) {
  return rows.map((row) => ({
    sender: row.sender,
    role: row.role,
    parts: row.parts.map((part) => `${part.kind}:${part.text}`),
  }))
}

/** A row with its calls and results, as the reader gets it. */
type StepRow = WireRow & {
  operations: { kind: string; name?: string; callId?: string | null }[]
}

const attachments = (rows: readonly WireRow[]) =>
  rows.flatMap(
    (row) =>
      (row as WireRow & { attachments?: { availability: string }[] })
        .attachments ?? [],
  )

test.afterAll(() => {
  removeAntigravity(fixture().agents.home)
})

test('Antigravity’s conversations are backed up, read from the backup, and an encrypted one says why', async ({
  page,
}, testInfo) => {
  // Several backups, each reading every tool's files with the E2E's 0.3 s delay per file
  // (about 130 files here): a minute or so each.
  test.setTimeout(900_000)
  const home = fixture().agents.home
  await openBackupPage(page)
  await page.getByRole('button', { name: 'Choose folders…' }).click()
  await chooseAndStart(page, ['claude-code', 'codex', 'pi', 'deepseek'], false)
  const setUp = enableDialog(page)
  await expect(setUp.getByRole('heading', { name: 'Saved' })).toBeVisible({
    timeout: 300_000,
  })
  // The footer's Close; the × in the corner has the same name.
  await setUp.getByRole('button', { name: 'Close' }).first().click()
  await expect(setUp).toBeHidden()

  const { cli, ide } = writeAntigravity(home)

  // Switching the tool on asks for a look at its folders before anything is saved.
  // The page looks for tools each time it opens; going to the same address
  // doesn't open it again, a reload does.
  await page.reload()
  await openBackupPage(page)
  const row = page
    .getByRole('region', { name: 'Sources' })
    .locator('li[data-tool="antigravity"]')
  await expect(row).toContainText('Antigravity')
  await expect(async () => {
    await page.reload()
    await expect(row.getByRole('switch', { name: /Antigravity/ })).toBeEnabled({
      timeout: 2_000,
    })
  }).toPass({ timeout: 30_000 })
  await row.getByRole('switch', { name: /Antigravity/ }).click()
  const dialog = page.getByRole('dialog', { name: 'Back up Antigravity' })
  await expect(dialog).toBeVisible()
  await expect(dialog.getByText(cli)).toBeVisible({ timeout: 60_000 })
  await expect(dialog.getByText(ide)).toBeVisible()
  await dialog.getByRole('button', { name: 'Add', exact: true }).click()
  await expect(dialog).toBeHidden()

  // The backup saves all three; the encrypted body is a note, not a failure.
  const run = await backUpNow(page)
  expect(run.result).toBe('success')
  const detail = await agentRun(run.runRef)
  expect(
    detail.perTool?.find((item) => item.tool === ('antigravity' as never))
      ?.availability,
  ).toBe('available')
  expect(detail.notes?.map((note) => note.code)).toContain(
    'tool_encrypted_body',
  )

  const saved = await savedAntigravity()
  const main = saved.get(ANTIGRAVITY.main)
  const encrypted = saved.get(ANTIGRAVITY.encrypted)
  expect(main?.title).toBe(ANTIGRAVITY.mainTitle)
  expect(encrypted?.title).toBe(ANTIGRAVITY.encryptedTitle)
  if (!main || !encrypted) throw new Error('Antigravity was not saved')

  // The conversation's steps, its picture and its subagent.
  const before = await wireTranscript(main.id)
  expect(personRows(before).map(rowText)).toEqual([ANTIGRAVITY.prompt])
  expect(JSON.stringify(before)).toContain(ANTIGRAVITY.callId)
  // The reply's step holds the call; a later step holds its result.
  const steps = before as StepRow[]
  const replyStep = steps.find((wire) => rowText(wire) === ANTIGRAVITY.reply)
  const resultStep = steps.find((wire) =>
    wire.operations.some(
      (op) => op.kind === 'result' && op.callId === ANTIGRAVITY.callId,
    ),
  )
  if (!replyStep || !resultStep)
    throw new Error('The reply or its call’s result is not a row')
  expect(replyStep.operations).toContainEqual(
    expect.objectContaining({
      kind: 'call',
      name: ANTIGRAVITY.callName,
      callId: ANTIGRAVITY.callId,
    }),
  )
  expect(replyStep.parts.map((part) => part.kind)).not.toContain('callResult')
  expect(resultStep.parts).toContainEqual(
    expect.objectContaining({ kind: 'callResult', text: ANTIGRAVITY.result }),
  )
  expect(resultStep.ordinal).toBeGreaterThan(replyStep.ordinal)
  expect(attachments(before).map((chip) => chip.availability)).toEqual([
    'retained',
  ])
  const children = await wireChildren(main.id)
  expect(children).toHaveLength(1)
  const childRows = await wireTranscript(children[0].id)
  expect(personRows(childRows)).toHaveLength(0)
  expect(programRows(childRows).length).toBeGreaterThan(0)

  await openChat(page, main.id)
  await expect(readerTitle(page)).toHaveText(ANTIGRAVITY.mainTitle)
  await expect(await readerRow(page, ANTIGRAVITY.prompt)).toBeVisible()
  const reply = await readerRow(page, ANTIGRAVITY.reply)
  await expect(reply).toBeVisible()

  // The call drawn with the reply shows the result the next step holds.
  // ("Fold tool calls" may be off after the settings spec: open only a
  // closed group.)
  const replyTools = reply.getByRole('button', { name: /^Used 1 tool/ })
  if ((await replyTools.getAttribute('aria-expanded')) === 'false')
    await replyTools.click()
  const call = reply.getByRole('button', {
    name: new RegExp(ANTIGRAVITY.callName),
  })
  await call.click()
  await expect(call).toHaveAttribute('aria-expanded', 'true')
  await expect(reply.getByText(ANTIGRAVITY.result)).toBeVisible()
  // With every group and every call open, the result is there once: the
  // step that holds it doesn't list it again as a tool with no name.
  const view = transcript(page)
  for (const group of await view
    .getByRole('button', { name: /^Used \d+ tools?/ })
    .all())
    if ((await group.getAttribute('aria-expanded')) === 'false')
      await group.click()
  for (const each of await view.locator('li > button').all())
    if ((await each.getAttribute('aria-expanded')) === 'false')
      await each.click()
  await expect(view.getByText(ANTIGRAVITY.result)).toHaveCount(1)
  await testInfo.attach('the reply’s call with the result from the next step', {
    body: await page.screenshot(),
    contentType: 'image/png',
  })

  await openChat(page, encrypted.id)
  await expect(readerTitle(page)).toHaveText(ANTIGRAVITY.encryptedTitle)
  await expect(reader(page).getByText(ENCRYPTED_LINE)).toBeVisible()

  // Without the tool's folders, the next backup keeps both, and they read the same.
  removeAntigravity(home)
  const after = await backUpNow(page)
  expect(['success', 'partial']).toContain(after.result)
  const kept = await savedAntigravity()
  expect(kept.get(ANTIGRAVITY.main)?.id).toBe(main.id)
  expect(kept.get(ANTIGRAVITY.encrypted)?.id).toBe(encrypted.id)
  expect(shape(await wireTranscript(main.id))).toEqual(shape(before))

  await openChat(page, main.id)
  await expect(await readerRow(page, ANTIGRAVITY.reply)).toBeVisible()
  await openChat(page, encrypted.id)
  await expect(reader(page).getByText(ENCRYPTED_LINE)).toBeVisible()

  // The picture is still served from the archive.
  const header = await wireHeader(main.id)
  const chip = attachments(await wireTranscript(main.id))[0] as unknown as {
    sourceId: string
    ordinal: number
    key: string
  }
  const bytes = await backend<{ bytes: number[] }>('read_agent_attachment', {
    request: {
      id: main.id,
      publication: header.publication,
      sourceId: chip.sourceId,
      ordinal: chip.ordinal,
      key: chip.key,
      offset: 0,
      limit: 64,
    },
  })
  expect(bytes.bytes.slice(0, 4)).toEqual([0x89, 0x50, 0x4e, 0x47])
})
